//! The push (XWIKI-003 to XWIKI-006): for every page of the plan the server is asked first, and a page that was changed in the XWiki since
//! Shale's last push is refused and reported, never overwritten. The version the server answered at the last push is kept per page in
//! `.shale/xwiki-state.json`. Pages of notes that are gone are only reported, Shale never deletes a page, and nothing is read back into a note.
//! The one `DELETE` it sends is of an attachment that a note no longer uses (XWIKI-063 to XWIKI-067, [`clean_up_attachments`]).

use super::client::{Client, Error, Kind};
use super::plan::{Page, Plan};
use crate::busy::Cancel;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

/// The state file below the vault.
pub const STATE_FILE: &str = ".shale/xwiki-state.json";

/// What Shale knows of the last push, per page by its reference.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct State {
    pub version: u32,
    pub server: String,
    pub wiki: String,
    pub pages: BTreeMap<String, Stored>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct Stored {
    /// the version the server answered at the last push, `<major>.<minor>`
    pub version: String,
    /// the hash of the title and text that was sent
    pub hash: String,
    /// the note it came from (vault path), for the report of a page that stays when its note is gone
    pub note: String,
    /// the light hash of the page at the last push, which the file list compares to say M (XWIKI-097); empty before it was recorded
    pub light: String,
    /// the hash of every attachment that was sent
    pub attachments: BTreeMap<String, String>,
    /// the version the server gave every attachment that was sent (`<major>.<minor>`), to tell at a delete that it is still the one Shale sent (XWIKI-064)
    pub attachment_versions: BTreeMap<String, String>,
}

pub fn load_state(root: &Path) -> State {
    crate::fsutil::read(root.join(STATE_FILE)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// A push that stops at the error `e` keeps the state of what it already pushed (XWIKI-003); when that cannot be
/// saved either, the error says so, since the next push then takes those pages for pages changed in the XWiki.
pub(super) fn stopped(root: &Path, state: &State, mut e: Error) -> Error {
    if let Err(saved) = save_state(root, state) {
        e.message.push_str(&format!("; and what was already pushed could not be recorded: {saved}"));
    }
    e
}

pub fn save_state(root: &Path, state: &State) -> Result<(), String> {
    let text = serde_json::to_string_pretty(state).map_err(|e| e.to_string())? + "\n";
    let path = root.join(STATE_FILE);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{} could not be made ({e})", dir.display()))?;
    }
    crate::fsutil::write_atomic(&path, text.as_bytes()).map_err(|e| format!("{} could not be written ({e})", path.display()))
}

/// What a run did, by page reference.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    /// the version of the XWiki
    pub server_version: String,
    pub created: Vec<String>,
    pub changed: Vec<String>,
    pub unchanged: usize,
    /// refused, with the reason: changed in the XWiki, deleted there, or there and not made by Shale (XWIKI-003)
    pub refused: Vec<(String, String)>,
    /// not sent for another reason, with it
    pub failed: Vec<(String, String)>,
    /// attachments sent
    pub attachments: usize,
    /// attachments that a note no longer uses and that were (or, in a dry run, would be) deleted: page reference and name (XWIKI-063)
    pub deleted: Vec<(String, String)>,
    /// attachments that a note no longer uses and that were not deleted: page reference, name and why (XWIKI-064, XWIKI-066, XWIKI-067)
    pub not_deleted: Vec<(String, String, String)>,
    /// pages whose note is gone or no longer chosen: they stay in the XWiki (XWIKI-004)
    pub orphans: Vec<(String, String)>,
    /// the run was cancelled before the end
    pub cancelled: bool,
}

pub(super) fn page_hash(p: &Page) -> String {
    text_hash(&p.title, &p.content)
}

/// The hash of a page's title and text, the one that is stored and compared (XWIKI-006); the status of the file list works it out the same way.
pub(super) fn text_hash(title: &str, content: &str) -> String {
    crate::digest::sha256_hex(format!("{title}\0{content}").as_bytes())
}

/// What is to be done with a page.
#[derive(Debug, PartialEq, Eq)]
pub enum Decision {
    Create,
    Update,
    /// the text and the version are the stored ones (the attachments may still differ)
    Same,
    Refuse(String),
}

/// XWIKI-003: compare what the server has with what was stored at the last push.
pub fn decide(remote: Option<&super::client::Remote>, stored: Option<&Stored>, hash: &str) -> Decision {
    match (remote, stored) {
        (None, None) => Decision::Create,
        (None, Some(_)) => Decision::Refuse("it was deleted in the XWiki after Shale pushed it".into()),
        (Some(r), None) => Decision::Refuse(format!("it is in the XWiki and Shale did not make it (version {}, by {}, {})", r.version, who(&r.author), r.modified)),
        (Some(r), Some(s)) if r.version != s.version => Decision::Refuse(format!("it was changed in the XWiki since Shale's last push (version {} instead of {}, by {}, {})", r.version, s.version, who(&r.author), r.modified)),
        (Some(_), Some(s)) if s.hash == hash => Decision::Same,
        (Some(_), Some(_)) => Decision::Update,
    }
}

fn who(author: &str) -> &str {
    let a = author.rsplit('.').next().unwrap_or(author);
    if a.is_empty() {
        "somebody"
    } else {
        a
    }
}

/// What a run needs besides the plan.
pub struct Run<'a> {
    pub client: &'a Client,
    /// the vault's folder (the state is below it)
    pub root: &'a Path,
    /// the address and the wiki that the state is about
    pub server: &'a str,
    pub wiki: &'a str,
    pub dry_run: bool,
    pub cancel: &'a Cancel,
    /// progress, one line per page
    pub say: &'a dyn Fn(&str),
}

/// Push the plan. `dry_run` asks the server and lists what would happen, changing nothing. A login or server problem ends the run (what was
/// pushed stays in the state); a problem of one page is listed and the next page goes on.
pub fn run(plan: &Plan, r: &Run) -> Result<Outcome, Error> {
    let mut out = Outcome { server_version: r.client.check()?, ..Outcome::default() };
    let mut state = load_state(r.root);
    if state.server != r.server || state.wiki != r.wiki {
        // another server or wiki: nothing stored is about it
        state = State { version: 1, server: r.server.to_string(), wiki: r.wiki.to_string(), pages: BTreeMap::new() };
    }
    let result = push_pages(plan, r, &mut state, &mut out);
    // XWIKI-004: a page of a note that is not in the plan stays, and is said
    let planned: std::collections::HashSet<String> = plan.pages.iter().map(|p| p.page.reference()).collect();
    for (reference, s) in &state.pages {
        if !planned.contains(reference) {
            out.orphans.push((reference.clone(), s.note.clone()));
        }
    }
    // XWIKI-097: the status of the notes for the file list, after every run (a failed or cancelled one too, for what it did)
    if let Err(e) = super::status::write(r.root, plan, &state, &out) {
        (r.say)(&format!("the status of the notes could not be written: {e}"));
    }
    result.map(|()| out)
}

fn push_pages(plan: &Plan, r: &Run, state: &mut State, out: &mut Outcome) -> Result<(), Error> {
    let (client, root, dry_run) = (r.client, r.root, r.dry_run);
    for page in &plan.pages {
        if r.cancel.is_cancelled() {
            out.cancelled = true;
            return Ok(());
        }
        let reference = page.page.reference();
        (r.say)(&reference);
        let hash = page_hash(page);
        let remote = match client.page(&page.page) {
            Ok(r) => r,
            Err(e) if e.kind == Kind::Page => {
                out.failed.push((reference, e.message));
                continue;
            }
            Err(e) => return Err(e),
        };
        let stored = state.pages.get(&reference).cloned();
        let decision = decide(remote.as_ref(), stored.as_ref(), &hash);
        let mut now = stored.clone().unwrap_or_default();
        match &decision {
            Decision::Refuse(why) => {
                out.refused.push((reference, why.clone()));
                continue;
            }
            Decision::Create | Decision::Update => {
                if dry_run {
                    let list = if matches!(decision, Decision::Create) { &mut out.created } else { &mut out.changed };
                    list.push(reference.clone());
                } else {
                    let comment = format!("Shale: {}", &hash[..8]);
                    match client.put_page(&page.page, &page.title, &page.content, &comment, matches!(decision, Decision::Update)) {
                        Ok(put) => {
                            let list = if matches!(put, super::client::Put::Created(_)) { &mut out.created } else { &mut out.changed };
                            list.push(reference.clone());
                            now = Stored {
                                version: put.remote().version.clone(),
                                hash: hash.clone(),
                                note: crate::vault::rel_to_string(&page.note),
                                light: now.light,
                                attachments: now.attachments,
                                attachment_versions: now.attachment_versions,
                            };
                        }
                        Err(e) if e.kind == Kind::Page || e.kind == Kind::Locked => {
                            out.failed.push((reference, e.message));
                            continue;
                        }
                        Err(e) => return Err(stopped(root, state, e)),
                    }
                }
            }
            Decision::Same => {}
        }
        // the attachments whose hash is not the stored one
        let mut sent = 0;
        let mut sent_names: Vec<String> = Vec::new();
        let mut upload_failed = false;
        for a in &page.attachments {
            if now.attachments.get(&a.name) == Some(&a.hash) && !matches!(decision, Decision::Create) {
                continue;
            }
            if dry_run {
                out.attachments += 1;
                continue;
            }
            let put = match &a.bytes {
                Some(bytes) => client.put_attachment_bytes(&page.page, &a.name, bytes),
                None => client.put_attachment(&page.page, &a.name, &a.file),
            };
            match put {
                Ok(()) => {
                    now.attachments.insert(a.name.clone(), a.hash.clone());
                    sent_names.push(a.name.clone());
                    sent += 1;
                }
                Err(e) if e.kind == Kind::Page || e.kind == Kind::Locked => {
                    upload_failed = true;
                    out.failed.push((reference.clone(), e.message));
                }
                Err(e) => return Err(stopped(root, state, e)),
            }
        }
        out.attachments += sent;
        // XWIKI-065: the text and the uploads came first; a page that had a failure deletes nothing
        let deleted = if upload_failed { 0 } else { clean_up_attachments(r, page, &reference, &mut now, out).map_err(|e| stopped(root, state, e))? };
        if dry_run {
            if matches!(decision, Decision::Same) {
                out.unchanged += 1;
            }
            continue;
        }
        if matches!(decision, Decision::Same) && sent == 0 {
            out.unchanged += 1;
        }
        // an attachment makes a new version of the page too: the stored version is the one the server has now, or the next run would
        // take Shale's own upload for an edit of somebody else
        if sent > 0 || deleted > 0 {
            if let Ok(Some(r)) = client.page(&page.page) {
                now.version = r.version;
            }
        }
        // the version the server gave an attachment is the one that a later delete compares (XWIKI-064)
        if !sent_names.is_empty() {
            if let Ok(list) = client.attachments(&page.page) {
                for name in &sent_names {
                    if let Some(a) = list.iter().find(|a| &a.name == name) {
                        now.attachment_versions.insert(name.clone(), a.version.clone());
                    }
                }
            }
        }
        now.note = crate::vault::rel_to_string(&page.note);
        // XWIKI-097: what the status says was sent is the light hash of the page, so the file list and the push agree by construction
        now.light = plan.light.get(&page.note).cloned().unwrap_or_default();
        state.pages.insert(reference, now);
        if let Err(e) = save_state(root, state) {
            return Err(Error { kind: Kind::Server, message: e });
        }
    }
    Ok(())
}

/// XWIKI-063 to XWIKI-067: delete from the page the attachments that Shale sent and that its note no longer uses, after the page's text and its
/// uploads. Only a name that the state lists for this page is considered (what a colleague attached is never touched), and only when the server's
/// version of it is the one stored when Shale sent it (a replaced file is kept and said; the page's own version was checked by [`decide`] already).
/// The version is compared, not a hash: the stock REST API reports no hash of an attachment, only its version, which every upload raises. A
/// state of an older Shale that stored no version is taken as unchanged, since the page's version, which every attachment change raises too,
/// is the stored one. An attachment that another page shows (`Client::shown_elsewhere`), or that the server refuses to delete, is kept and
/// said, and the push goes on. With `dry_run` nothing is sent and the lists say what would happen. Returns how many were deleted; `now` loses
/// them, and the ones that were replaced (no longer Shale's).
fn clean_up_attachments(r: &Run, page: &Page, reference: &str, now: &mut Stored, out: &mut Outcome) -> Result<usize, Error> {
    let unused: Vec<String> = now.attachments.keys().filter(|n| !page.attachments.iter().any(|a| &a.name == *n)).cloned().collect();
    if unused.is_empty() {
        return Ok(0);
    }
    let there = match r.client.attachments(&page.page) {
        Ok(list) => list,
        Err(e) if e.kind == Kind::Page => {
            out.not_deleted.extend(unused.into_iter().map(|n| (reference.to_string(), n, e.message.clone())));
            return Ok(0);
        }
        Err(e) => return Err(e),
    };
    let mut deleted = 0;
    for name in unused {
        let Some(remote) = there.iter().find(|a| a.name == name) else {
            // gone from the server already (somebody deleted it): nothing to do, and it is no longer Shale's
            now.attachments.remove(&name);
            now.attachment_versions.remove(&name);
            continue;
        };
        if let Some(sent) = now.attachment_versions.get(&name).filter(|v| **v != remote.version) {
            out.not_deleted.push((reference.to_string(), name.clone(), format!("it was replaced in the XWiki since Shale sent it (version {} instead of {sent})", remote.version)));
            now.attachments.remove(&name);
            now.attachment_versions.remove(&name);
            continue;
        }
        match r.client.shown_elsewhere(&page.page, &name) {
            Ok(None) => {}
            Ok(Some(other)) => {
                out.not_deleted.push((reference.to_string(), name, format!("another page shows it ({other})")));
                continue;
            }
            Err(_) => {
                // a passing error is no reason to delete: kept this run, and in the state, so the next push asks again
                out.not_deleted.push((reference.to_string(), name, "kept: could not ask the XWiki whether another page shows it".into()));
                continue;
            }
        }
        if r.dry_run {
            out.deleted.push((reference.to_string(), name));
            continue;
        }
        match r.client.delete_attachment(&page.page, &name) {
            Ok(()) => {
                out.deleted.push((reference.to_string(), name.clone()));
                now.attachments.remove(&name);
                now.attachment_versions.remove(&name);
                deleted += 1;
            }
            Err(e) if e.kind == Kind::Page || e.kind == Kind::Locked => out.not_deleted.push((reference.to_string(), name, e.message)),
            Err(e) => return Err(e),
        }
    }
    Ok(deleted)
}
