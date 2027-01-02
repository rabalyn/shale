//! The push (XWIKI-003 to XWIKI-006, EXT-142): for every page of the plan the server is asked first, and a page that was changed in the XWiki since the
//! last push is refused and reported, never overwritten. The version the server answered at the last push is kept per page in the state (`state.json` of
//! the output folder, kept by the host per vault, EXT-138). Pages of notes that are gone are only reported: **the add-on never deletes a page**, asks the
//! server only about the pages of the plan, and nothing is read back into a note. The one `DELETE` it sends is of an attachment that a note no longer uses
//! (XWIKI-063 to XWIKI-067, [`clean_up_attachments`]).

use crate::client::{Client, Error, Here, Kind, Put, Remote, RemoteAttachment, Revision};
use crate::config::Config;
use crate::files;
use crate::names::{attachment_name, PageRef};
use crate::one_version::{self, Ended};
use crate::overwrite;
use crate::plan::{build_page, Attached, Entries, Layout, LeftOut, Page};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use shale_addon_sdk::host::{notify, request, Host};
use shale_source_protocol::doc::Doc;
use shale_source_protocol::words::same_name;
use shale_source_protocol::{methods, SinkHeld, SinkOpen, SinkOpened, SinkOutside, SinkOverwrite, TaskProgress, SINK_OPEN};
use std::collections::{BTreeMap, HashSet};

/// What the add-on knows of the last push, per page by its reference.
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
    /// the note it came from (plan key), for the report of a page that stays when its note is gone
    pub note: String,
    /// the hash of the plan entry at the last push, which the host compares to say M (XWIKI-097, EXT-138); empty before it was recorded
    pub sent: String,
    /// the hash of every attachment that was sent
    pub attachments: BTreeMap<String, String>,
    /// the version the server gave every attachment that was sent (`<major>.<minor>`), to tell at a delete that it is still the one that was sent (XWIKI-064)
    pub attachment_versions: BTreeMap<String, String>,
}

/// A note that was not sent, with the reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// the plan key of the note
    pub note: String,
    /// the page it would be
    pub reference: String,
    pub why: String,
}

/// What a run did, by page reference.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    /// the version of the XWiki
    pub server_version: String,
    pub created: Vec<String>,
    pub changed: Vec<String>,
    pub unchanged: usize,
    /// refused: changed in the XWiki, deleted there, or there and not made by this add-on (XWIKI-003)
    pub refused: Vec<Problem>,
    /// not sent for another reason
    pub failed: Vec<Problem>,
    /// attachments sent
    pub attachments: usize,
    /// attachments that a note no longer uses and that were (or, in a dry run, would be) deleted: page reference and name (XWIKI-063)
    pub deleted: Vec<(String, String)>,
    /// attachments that a note no longer uses and that were not deleted: page reference, name and why (XWIKI-064, XWIKI-066, XWIKI-067); also a file that the host holds back (XWIKI-191)
    pub not_deleted: Vec<(String, String, String)>,
    /// pages whose note is gone or no longer chosen: they stay in the XWiki (XWIKI-004): page reference and the note's former key
    pub orphans: Vec<(String, String)>,
    /// pages whose note exists but is not sent in this run (EXT-204, #1470): they stay in the XWiki as they were, and are no orphans: page reference and the note's key
    pub not_sent: Vec<(String, String)>,
    /// the host's list of notes that are not sent was cut, so an orphan may be one of them (EXT-204)
    pub left_out_truncated: bool,
    /// the references among the orphans whose note still exists, but outside every home folder now (XWIKI-159): it is in the plan as a note that is
    /// not pushed, or the host lists it as outside (by key, or by the hash that was sent); the page is not deleted (XWIKI-067)
    pub moved_out: Vec<String>,
    /// what was written plainly or left out, with the note it is in
    pub warnings: Vec<String>,
    /// the run was cancelled before the end
    pub cancelled: bool,
    /// how many times the state file was written, and how many pages were done since the last time
    pub state_writes: usize,
    pub unsaved: usize,
    /// pages whose confirmed overwrite was **not** written because the page is no longer what was shown (XWIKI-183, EXT-329): the note's key and why
    pub stale: Vec<(String, String)>,
    /// pages that were overwritten on purpose (XWIKI-188): the note's key and the words that name the version holding the old text
    pub overwritten: Vec<(String, String)>,
}

/// The state is written after this many pages, and at the end of the run, also one that failed or was cancelled: writing it after every page costs
/// the size of the whole state each time (a plan of 20 000 pages, EXT-134), and a crash then loses at most this many pages, which the next run asks
/// the XWiki about and refuses as changed by somebody else, never overwrites (XWIKI-003).
pub const SAVE_EVERY: usize = 50;

/// The hash of a page's title and text, the one that is stored and compared (XWIKI-006).
pub fn text_hash(title: &str, content: &str) -> String {
    Sha256::digest(format!("{title}\0{content}").as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// What is to be done with a page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    Create,
    Update,
    /// the text and the version are the stored ones (the attachments may still differ)
    Same,
    /// XWIKI-166: the version is not the stored one, but the server's title and text are exactly what Shale would send now: the version is taken over and
    /// nothing is sent. It holds the reason of the refusal for the case that the attachments do not allow it (see [`attachments_as_sent`]).
    TakeOver(String),
    Refuse(String),
}

/// Whether the page on the server is exactly what Shale would send now: the same title, the same text and the syntax `xwiki/2.1`, compared as they are (no
/// trimming, no change of line ends). What the answer does not show is not equal (XWIKI-166).
pub(crate) fn is_what_we_send(remote: &Remote, (title, content): (&str, &str)) -> bool {
    remote.title.as_deref() == Some(title) && remote.content.as_deref() == Some(content) && remote.syntax.as_deref() == Some("xwiki/2.1")
}

/// XWIKI-003: compare what the server has with what was stored at the last push; `sent` is the title and the text Shale would send now (XWIKI-166).
pub fn decide(remote: Option<&Remote>, stored: Option<&Stored>, hash: &str, sent: (&str, &str)) -> Decision {
    match (remote, stored) {
        (None, None) => Decision::Create,
        (None, Some(_)) => Decision::Refuse("it was deleted in the XWiki after Shale pushed it".into()),
        (Some(r), None) => Decision::Refuse(format!("it is in the XWiki and Shale did not make it (version {}, by {}, {})", r.version, who(&r.author), r.modified)),
        (Some(r), Some(s)) if r.version != s.version => {
            let why = changed_since(r, &s.version);
            if is_what_we_send(r, sent) {
                Decision::TakeOver(why)
            } else {
                Decision::Refuse(why)
            }
        }
        (Some(_), Some(s)) if s.hash == hash => Decision::Same,
        (Some(_), Some(_)) => Decision::Update,
    }
}

/// The words of the refusal for a page whose version is not the one Shale knows (XWIKI-003): the version it has, the one Shale holds, who made it and when.
pub(crate) fn changed_since(r: &Remote, held: &str) -> String {
    format!("it was changed in the XWiki since Shale's last push (version {} instead of {held}, by {}, {})", r.version, who(&r.author), r.modified)
}

pub(crate) fn who(author: &str) -> &str {
    let a = author.rsplit('.').next().unwrap_or(author);
    if a.is_empty() {
        "somebody"
    } else {
        a
    }
}

/// What a run needs besides the plan.
pub struct Run<'a> {
    /// the id of the run, which `sink/open` names (EXT-134)
    pub run: &'a str,
    /// the run's input folder and output folder, as the host gave them
    pub input: &'a str,
    pub output: &'a str,
    pub dry_run: bool,
    pub cfg: &'a Config,
    pub entries: &'a Entries<'a>,
    pub layout: &'a Layout,
    /// the key of the task that `progress` names
    pub task: &'a str,
    /// when the run ends, seconds since 1970 (UTC), for the status
    pub now: i64,
    /// a push of only these notes (EXT-151): the other notes of the plan are read for links and never written or reported
    pub only: Option<&'a HashSet<String>>,
    /// the notes the host says lie outside every home folder (XWIKI-159, EXT-156): key and hash, never in the plan
    pub outside: &'a [SinkOutside],
    /// the pages the person confirmed to overwrite, as they were shown (EXT-329, XWIKI-183): only a page the decision refuses and that is named here is written
    pub overwrite: &'a [SinkOverwrite],
    /// the files a note still shows that the host holds back because a private note links them (XWIKI-191, EXT-200): never deleted, whatever the page names
    pub held: &'a [SinkHeld],
    /// the notes that exist and are chosen but that the host does not send in this run (EXT-204, #1470): a page whose note is one of these is not a page whose note is gone
    pub left_out: &'a [String],
    /// the host's list of those notes is cut: a page whose note is not in the plan and not in the list may be gone or left out
    pub left_out_truncated: bool,
}

impl Run<'_> {
    /// Whether the note `key` is written in this run: every note of a full push, the chosen ones of a push of only some (EXT-151).
    fn chosen(&self, key: &str) -> bool {
        self.only.is_none_or(|only| only.contains(key))
    }
}

/// The copy `sink/open` makes of an entry (a diagram's picture: the note's key and its `block`), as the plain name in the input folder.
pub fn open(host: &mut dyn Host, run: &str, key: &str, block: Option<u32>) -> Result<String, String> {
    let opened: SinkOpened = request(host, SINK_OPEN, &SinkOpen { run: run.to_string(), key: key.to_string(), block }).map_err(|e| e.message)?;
    Ok(opened.spool_path)
}

/// The page of the note `key`: its tree is opened, read and written as XWiki 2.1.
pub fn load_page(host: &mut dyn Host, r: &Run, key: &str) -> Result<Page, String> {
    let entry = r.entries.notes.get(key).copied().ok_or("the note is not in the plan")?;
    let copy = open(host, r.run, key, None)?;
    let bytes = files::read_copy(r.input, &copy)?;
    let doc: Doc = serde_json::from_slice(&bytes).map_err(|e| format!("the tree of the note could not be read ({e})"))?;
    build_page(key, entry, &doc, r.layout, r.entries).ok_or_else(|| "the note has no page".to_string())
}

/// A push that stops at the error `e` keeps the state of what it already pushed (XWIKI-003); when that cannot be saved either, the error says so,
/// since the next push then takes those pages for pages changed in the XWiki.
fn stopped(r: &Run, state: &State, mut e: Error) -> Error {
    if !r.dry_run {
        if let Err(saved) = files::save_state(r.output, state) {
            e.message.push_str(&format!("; and what was already pushed could not be recorded: {saved}"));
        }
    }
    e
}

/// Push the plan. `dry_run` asks the server and lists what would happen, changing nothing. A login or server problem ends the run (what was pushed stays in
/// the state); a problem of one page is listed and the next page goes on. The outcome says what was done; the error, if any, why the run stopped.
pub fn run(host: &mut dyn Host, client: &mut Client, r: &Run, previous: State) -> (Outcome, Option<Error>) {
    let mut out = Outcome::default();
    match client.check(host) {
        Ok(v) => out.server_version = v,
        Err(e) => return (out, Some(e)),
    }
    let mut state = previous;
    let wiki = client.wiki().to_string();
    if state.server != r.cfg.server || !state.wiki.eq_ignore_ascii_case(&wiki) {
        // another server or wiki: nothing stored is about it
        state = State { version: 1, server: r.cfg.server.clone(), wiki, pages: BTreeMap::new() };
    } else if state.wiki != wiki {
        // XWIKI-145: the same wiki written in another case: the state is kept under the server's id, and what was sent under the wrong one is checked once
        state.wiki = wiki;
        client.check_stored_attachments();
        out.warnings.push("the wiki was named in another case than the server's: every stored attachment is checked once".to_string());
    }
    let result = push_pages(host, client, r, &mut state, &mut out);
    // the pages since the last write, whether the run ended well, was cancelled or stopped
    if !r.dry_run && out.unsaved > 0 {
        match files::save_state(r.output, &state) {
            Ok(()) => out.state_writes += 1,
            Err(e) => out.warnings.push(format!("the state of the pages could not be recorded: {e}")),
        }
        out.unsaved = 0;
    }
    // XWIKI-004: a page of a note that is not in the plan stays, and is said
    let planned: HashSet<String> = r.layout.inside.iter().filter_map(|k| r.layout.refs.get(k)).map(|p| p.reference()).collect();
    // (a push of only some notes reports none: they are not among the chosen, EXT-151)
    // XWIKI-159: a page whose note is in the plan but outside every home folder was not deleted: the note moved out of the home
    // (a note outside the homes is told by the plan, or by the host's list of keys and hashes: the same key, or the hash of what was sent, since a moved note has a new key)
    let outside: HashSet<&str> = r.layout.outside.iter().map(String::as_str).chain(r.outside.iter().map(|o| o.key.as_str())).collect();
    let outside_hashes: HashSet<&str> = r.outside.iter().map(|o| o.sha256.as_str()).filter(|h| !h.is_empty()).collect();
    // EXT-204: a page whose note exists and is not sent in this run is not one whose note is gone
    let left: HashSet<&str> = r.left_out.iter().map(String::as_str).collect();
    out.left_out_truncated = r.left_out_truncated;
    for (reference, s) in state.pages.iter().filter(|_| r.only.is_none()) {
        if !planned.contains(reference) {
            if left.contains(s.note.as_str()) {
                out.not_sent.push((reference.clone(), s.note.clone()));
                continue;
            }
            out.orphans.push((reference.clone(), s.note.clone()));
            if outside.contains(s.note.as_str()) || (!s.sent.is_empty() && outside_hashes.contains(s.sent.as_str())) {
                out.moved_out.push(reference.clone());
            }
        }
    }
    // XWIKI-097: the status of the notes for the file list, after every run (a failed or cancelled one too, for what it did)
    let pages: Vec<(String, String)> = r.layout.inside.iter().filter_map(|k| r.layout.refs.get(k).map(|p| (k.clone(), p.reference()))).collect();
    // XWIKI-106: a note that was sent has the address of its page, so the host can offer a link
    let mut status = crate::status::status(r.now, &pages, &state, &out);
    for e in status.entries.iter_mut().filter(|e| e.state != crate::status::State::Orphan) {
        e.url = r.layout.refs.get(&e.entry).map(|p| crate::names::view_url(&r.cfg.server, &state.wiki, p));
    }
    // EXT-151: a push of only some notes says nothing of the others, not even an orphan
    status.entries.retain(|e| r.chosen(&e.entry));
    if let Err(e) = files::save_status(r.output, &status) {
        out.warnings.push(format!("the status of the notes could not be written: {e}"));
    }
    (out, result.err())
}

pub(crate) fn problem(note: &str, reference: &str, why: String) -> Problem {
    Problem { note: note.to_string(), reference: reference.to_string(), why }
}

/// What the push of one page knows once the server was asked about it (XWIKI-003).
#[derive(Clone, Copy)]
pub(crate) struct Seen<'a> {
    pub state: &'a State,
    pub decision: &'a Decision,
    pub key: &'a str,
    pub reference: &'a str,
    pub page: &'a Page,
    /// the hash of the title and text (XWIKI-006)
    pub hash: &'a str,
    pub remote: Option<&'a Remote>,
    pub stored: Option<&'a Stored>,
}

fn push_pages(host: &mut dyn Host, client: &mut Client, r: &Run, state: &mut State, out: &mut Outcome) -> Result<(), Error> {
    let todo: Vec<&String> = r.layout.inside.iter().filter(|k| r.chosen(k)).collect();
    let total = todo.len();
    for (n, key) in todo.into_iter().enumerate() {
        if host.cancelled() {
            out.cancelled = true;
            return Ok(());
        }
        let Some(page_ref) = r.layout.refs.get(key) else { continue };
        let reference = page_ref.reference();
        notify(host, methods::PROGRESS, &TaskProgress { key: r.task.to_string(), label: "Pushing to the XWiki".into(), step: Some(format!("{} of {total}: {reference}", n + 1)), cancellable: true });
        let page = match load_page(host, r, key) {
            Ok(p) => p,
            Err(why) => {
                out.failed.push(problem(key, &reference, why));
                continue;
            }
        };
        out.warnings.extend(page.warnings.iter().cloned());
        let hash = text_hash(&page.title, &page.content);
        let remote = match client.page_and_files(host, &page.page) {
            Ok(found) => found,
            Err(e) if e.kind == Kind::Page => {
                out.failed.push(problem(key, &reference, e.message));
                continue;
            }
            Err(e) => return Err(stopped(r, state, e)),
        };
        let stored = state.pages.get(&reference).cloned();
        let mut decision = decide(remote.as_ref(), stored.as_ref(), &hash, (&page.title, &page.content));
        // XWIKI-166: a version is only taken over when no attachment of the page was touched either (a colleague's file is never overwritten or deleted)
        if let (Decision::TakeOver(why), Some(st)) = (decision.clone(), &stored) {
            match attachments_as_sent(host, client, &page.page, st, remote.as_ref()) {
                Ok(true) => {}
                Ok(false) => decision = Decision::Refuse(why),
                Err(e) if e.kind == Kind::Page => decision = Decision::Refuse(why),
                Err(e) => return Err(stopped(r, state, e)),
            }
        }
        // XWIKI-183: a refused page that the person confirmed to overwrite, exactly as it was shown, is written by the guarded save; any difference is `stale`
        if let (Decision::Refuse(why), Some(o)) = (&decision, r.overwrite.iter().find(|o| o.key == *key)) {
            overwrite::go(host, client, r, (&mut *state, &mut *out), (key, &reference, &page, why), (remote.as_ref(), stored.as_ref()), o).map_err(|e| stopped(r, state, e))?;
            continue;
        }
        // XWIKI-190: a page that an earlier Shale sent with a private comment is told, whether it is updated now or refused
        out.warnings.extend(crate::sent_before::warning(key, stored.as_ref(), remote.as_ref(), (&page.title, &page.content), &decision, r.dry_run));
        let mut now = stored.clone().unwrap_or_default();
        let seen = Seen { state: &*state, decision: &decision, key, reference: &reference, page: &page, hash: &hash, remote: remote.as_ref(), stored: stored.as_ref() };
        // the attachments whose hash is not the stored one, or that the server does not have (XWIKI-141, XWIKI-171)
        let mut wanted = if matches!(decision, Decision::Refuse(_)) {
            Vec::new()
        } else {
            wanted_files(host, client, r, (&reference, &page), matches!(decision, Decision::Create), (&now, &*state, remote.as_ref().and_then(|x| x.files.as_deref())), out)?
        };
        // XWIKI-172: a page with a file to send is saved with its files as one version; when that is not possible the page goes the old way
        let tried = try_one_version(host, client, r, &seen, &mut wanted, &mut now, out)?;
        if matches!(tried, Tried::Done) || (!matches!(tried, Tried::Saved(_)) && !put_text(host, client, r, &seen, &mut now, out)?) {
            continue;
        }
        let saved = if let Tried::Saved(n) = tried { n } else { 0 };
        if let (Tried::Legacy(Some(version)), Decision::Same | Decision::TakeOver(_)) = (&tried, &decision) {
            // XWIKI-174: the upload that the server stored at once is Shale's own version of the page
            now.version = version.clone();
        }
        let planned_before = out.attachments;
        // XWIKI-003: the version we know now (the put's answer, or the stored one) is the base: only versions above it can be Shale's own uploads
        let known_version = now.version.clone();
        let Uploaded { sent: sent_old, puts, names: sent_names, taken, failed: upload_failed, stored_one } = upload_attachments(host, client, r, (key, &reference, &page), &wanted, (&mut now, &*state), out)?;
        out.attachments += sent_old;
        let sent = sent_old + saved;
        // XWIKI-065: the text and the uploads came first; a page that had a failure deletes nothing
        let deleted = if upload_failed { 0 } else { clean_up_attachments(host, client, r, (&page, &reference, remote.as_ref().and_then(|x| x.files.as_deref())), &mut now, out).map_err(|e| stopped(r, state, e))? };
        if r.dry_run {
            // XWIKI-144: a page with an attachment that would be sent is not unchanged
            if matches!(decision, Decision::Same | Decision::TakeOver(_)) && out.attachments == planned_before {
                out.unchanged += 1;
            }
            continue;
        }
        if matches!(decision, Decision::Same | Decision::TakeOver(_)) && sent == 0 {
            out.unchanged += 1;
        }
        if (sent_old > 0 || deleted > 0 || stored_one) && settle_version(host, client, &page.page, (&reference, &known_version, puts + deleted), &mut now, out) {
            // the versions are Shale's own: so are the versions of the files whose upload the server took but whose content did not check out (XWIKI-177)
            remember_attachment_versions(host, client, &page.page, &taken, &mut now);
        }
        // the version the server gave an attachment is the one that a later delete compares (XWIKI-064)
        remember_attachment_versions(host, client, &page.page, &sent_names, &mut now);
        now.note = key.clone();
        // XWIKI-097: what the status says was sent is the hash of the plan entry, the one the host computes itself
        now.sent = page.entry_hash.clone();
        state.pages.insert(reference, now);
        out.unsaved += 1;
        if out.unsaved >= SAVE_EVERY {
            files::save_state(r.output, state).map_err(|e| Error { kind: Kind::Server, message: e })?;
            out.state_writes += 1;
            out.unsaved = 0;
        }
    }
    Ok(())
}

/// The page's title and text, as the decision says (XWIKI-003, XWIKI-006, XWIKI-166): a refusal is listed, a page that is new or changed is sent as a
/// `PUT` (a dry run only lists it), a page whose version is taken over takes it. `false` when the page is done (refused, or it failed) and the next one goes on.
fn put_text(host: &mut dyn Host, client: &mut Client, r: &Run, seen: &Seen, now: &mut Stored, out: &mut Outcome) -> Result<bool, Error> {
    let Seen { state, decision, key, reference, page, hash, remote, stored } = *seen;
    match decision {
        Decision::Refuse(why) => {
            let said = match (remote, stored) {
                (Some(rem), Some(st)) if rem.version != st.version => format!("{why}{}", changed_attachments(host, client, &page.page, remote.and_then(|x| x.files.as_deref()), st)),
                _ => why.clone(),
            };
            out.refused.push(problem(key, reference, said));
            return Ok(false);
        }
        Decision::Create | Decision::Update if r.dry_run => {
            let list = if matches!(decision, Decision::Create) { &mut out.created } else { &mut out.changed };
            list.push(reference.to_string());
        }
        Decision::Create | Decision::Update => {
            let comment = format!("Shale: {}", &hash[..8]);
            match client.put_page(host, &page.page, &page.title, &page.content, &comment, matches!(decision, Decision::Update)) {
                Ok(put) => {
                    // (a page made by an upload that the server stored at once is a new page too: XWIKI-174)
                    let list = if matches!(put, Put::Created(_)) || matches!(decision, Decision::Create) { &mut out.created } else { &mut out.changed };
                    list.push(reference.to_string());
                    now.version = put.remote().version.clone();
                    now.hash = hash.to_string();
                    now.note = key.to_string();
                }
                Err(e) if e.kind == Kind::Page || e.kind == Kind::Locked => {
                    out.failed.push(problem(key, reference, e.message));
                    return Ok(false);
                }
                Err(e) => return Err(stopped(r, state, e)),
            }
        }
        Decision::TakeOver(_) => {
            // XWIKI-166: nothing is sent; the version and the hash are the ones of the page as it is
            if let Some(rem) = remote {
                now.version = rem.version.clone();
                now.hash = hash.to_string();
            }
        }
        Decision::Same => {}
    }
    Ok(true)
}

/// What the one-version save made of a page (XWIKI-172).
enum Tried {
    /// the page and its files are saved as one version and read back; this many files are there with their content
    Saved(usize),
    /// the page goes the old way (a `PUT` of the text, then the files one by one); with the version the page has after an upload that the server stored at once
    Legacy(Option<String>),
    /// the page is done: refused, or it failed, and the line is in the result
    Done,
}

/// XWIKI-172: a page that has a file to send is saved with its files as one version ([`one_version::save`]); the list of what was made, the count of the files
/// and what is still to be sent the old way are kept here. A dry run, a page without a file and a refused page are not touched.
fn try_one_version<'a>(host: &mut dyn Host, client: &mut Client, r: &Run, seen: &Seen, wanted: &mut Vec<Wanted<'a>>, now: &mut Stored, out: &mut Outcome) -> Result<Tried, Error> {
    if wanted.is_empty() || r.dry_run || matches!(seen.decision, Decision::Refuse(_)) {
        return Ok(Tried::Legacy(None));
    }
    Ok(match one_version::save(host, client, r, seen, wanted, now, out)? {
        Ended::Saved(arrived) => {
            match seen.decision {
                Decision::Create => out.created.push(seen.reference.to_string()),
                Decision::Update => out.changed.push(seen.reference.to_string()),
                _ => {}
            }
            out.attachments += arrived.len();
            forget_unarrived(wanted, &arrived);
            Tried::Saved(arrived.len())
        }
        Ended::Fallback(why) => {
            if !why.is_empty() {
                out.warnings.push(why);
            }
            Tried::Legacy(None)
        }
        Ended::AtOnce(version, arrived) => {
            // the file the server stored at once is there, checked and counted; the others go the old way
            out.attachments += arrived.len();
            forget_unarrived(wanted, &arrived);
            Tried::Legacy(Some(version))
        }
        Ended::Refused(why) => {
            out.refused.push(problem(seen.key, seen.reference, why));
            Tried::Done
        }
        Ended::Failed(why) => {
            out.failed.push(problem(seen.key, seen.reference, why));
            Tried::Done
        }
    })
}

/// XWIKI-177: what is still to be sent the old way is every wanted file that did **not** arrive in this run (the names `arrived` were read back with their content),
/// never by what the state says: a file that was wanted because it was missing, or unreadable, has the stored hash of the file it should be. What the state says
/// of a file that did not arrive was settled where it was read back (`one_version::claim_after_failure`, [`claim_after_failed_upload`]).
fn forget_unarrived(wanted: &mut Vec<Wanted>, arrived: &[String]) {
    wanted.retain(|w| !arrived.contains(&w.file.name));
}

/// XWIKI-177: what the state says of a file whose upload by the old way failed. The upload was **taken** by the server (its content did not check out) or an
/// **unreadable** file was to be sent again: the entry stays, with the hash `""`, which no file has, so that the next push sends it again; its version is the old one
/// until the page's history explains the new one as Shale's own ([`push_pages`] then notes it), so a colleague's replacement is still refused. A file that was
/// **missing** is no longer claimed. A changed file whose upload was not taken keeps its entry: the older copy on the server is still the one the state says.
fn claim_after_failed_upload(now: &mut Stored, w: &Wanted, taken: bool) {
    let name = &w.file.name;
    if taken || w.unreadable {
        now.attachments.insert(name.clone(), String::new());
    } else if w.missing {
        now.attachments.remove(name);
        now.attachment_versions.remove(name);
    }
}

/// An attachment makes a new version of the page too: the stored version is the one the server has now, or the next run would take the add-on's own upload
/// for an edit of somebody else... but only when the versions since `known` are all Shale's own (`ops` uploads and deletes): a colleague's edit made while
/// the files went up is no upload of ours, and the old version stays, so the next push refuses the page as for any other edit (#1388).
fn settle_version(host: &mut dyn Host, client: &mut Client, page: &PageRef, (reference, known, ops): (&str, &str, usize), now: &mut Stored, out: &mut Outcome) -> bool {
    if let Ok(Some(remote)) = client.page(host, page) {
        let me = client.session_user().map(str::to_string);
        let history = client.history(host, page, ops + HISTORY_SLACK).ok();
        if explained_by_us(known, history.as_deref(), ops, me.as_deref()) {
            now.version = remote.version;
            return true;
        }
        out.warnings.push(format!("{reference}: the page has versions that Shale's own uploads do not explain (or the history could not be read): the next push refuses it until its version is taken in"));
    }
    false
}

/// XWIKI-166: whether the attachments of the page on the server are exactly the ones Shale sent, each still in the version it got: no name more, none
/// missing, none with another version. Only then may a page whose text is Shale's own be taken over although its version moved on: the version also moves
/// when a colleague replaces, adds or deletes a file, and the push that follows must never overwrite or delete such a file (XWIKI-064, #1388). A state with
/// no version stored for an attachment (an older Shale) cannot tell, so it does not allow it. The error is the one of the listing. The files are those of the
/// answer that has the page's version (`?attachments=true`), also for a hidden page (XWIKI-171); **without them a hidden page lists no file whatever it has
/// (#1413), so what is not listed cannot tell: it does not allow it.**
pub(crate) fn attachments_as_sent(host: &mut dyn Host, client: &mut Client, page: &PageRef, stored: &Stored, remote: Option<&Remote>) -> Result<bool, Error> {
    let list = match remote.and_then(|r| r.files.clone()) {
        Some(list) => list,
        // an answer without the files (an older XWiki): the listing of a hidden page is empty whatever it holds, so it cannot tell
        None if remote.is_some_and(|r| r.hidden) => return Ok(false),
        None => client.attachments(host, page)?,
    };
    let same_version = |a: &RemoteAttachment| stored.attachment_versions.get(&a.name) == Some(&a.version);
    Ok(list.len() == stored.attachments.len() && list.iter().all(|a| stored.attachments.contains_key(&a.name) && same_version(a)) && stored.attachments.keys().all(|n| list.iter().any(|a| &a.name == n)))
}

/// The version the server gave each attachment just sent is the one a later delete compares (XWIKI-064). A file the listing does not show (a hidden page,
/// #1413) has no known version: a version stored for it earlier is dropped, so that a later delete cannot take an old one for the file's own.
pub(crate) fn remember_attachment_versions(host: &mut dyn Host, client: &mut Client, page: &PageRef, sent_names: &[String], now: &mut Stored) {
    if sent_names.is_empty() {
        return;
    }
    if let Ok(list) = client.files_of(host, page) {
        note_versions(&list, sent_names, now);
    }
}

/// The version each of `names` has in `list` is the one a later delete compares (XWIKI-064); a name that `list` lacks has no known version, and an old one is dropped.
pub(crate) fn note_versions(list: &[RemoteAttachment], names: &[String], now: &mut Stored) {
    for name in names {
        match list.iter().find(|a| &a.name == name) {
            Some(a) => now.attachment_versions.insert(name.clone(), a.version.clone()),
            None => now.attachment_versions.remove(name),
        };
    }
}

/// How many more versions than Shale's own operations the history is asked for (XWiki's REST history lists the newest first, in pages).
const HISTORY_SLACK: usize = 10;

/// A version `<major>.<minor>` as numbers, to compare them as numbers (`1.10` is above `1.9`).
pub(crate) fn version_parts(v: &str) -> Option<(u32, u32)> {
    let (major, minor) = v.trim().split_once('.')?;
    Some((major.parse().ok()?, minor.parse().ok()?))
}

/// Whether every version of the page above `known` (the version Shale knew before its uploads and deletes) was made by this session's user and there
/// are not more of them than `ops`, the uploads and deletes Shale made (each makes one): then the page's new version is Shale's own and may be stored
/// (XWIKI-003, #1388). `known` itself must be in the list, else the list is cut off and nothing is explained; a history that could not be read, or an
/// unknown session user, and a history with an entry whose version does not parse, explain nothing.
pub(crate) fn explained_by_us(known: &str, history: Option<&[Revision]>, ops: usize, me: Option<&str>) -> bool {
    let (Some(history), Some(me), Some(base)) = (history, me, version_parts(known)) else { return false };
    let user = |u: &str| u.trim().trim_start_matches("xwiki:").to_ascii_lowercase();
    // an entry whose version does not parse could be anything (an edit of another included): it explains nothing (#1388)
    let Some(parsed) = history.iter().map(|v| Some((version_parts(&v.version)?, v))).collect::<Option<Vec<((u32, u32), &Revision)>>>() else { return false };
    if !parsed.iter().any(|(p, _)| *p == base) {
        return false;
    }
    let newer: Vec<&Revision> = parsed.iter().filter(|(p, _)| *p > base).map(|(_, v)| *v).collect();
    newer.len() <= ops && newer.iter().all(|v| user(&v.modifier) == user(me))
}

/// What the uploads of a page came to: how many were sent, their names and whether one failed.
struct Uploaded {
    sent: usize,
    /// how many uploads the server took, whether or not their content was checked well (each makes a version of the page)
    puts: usize,
    names: Vec<String>,
    /// the files whose upload the server took but whose content did not check out
    taken: Vec<String>,
    failed: bool,
    /// an upload was taken by the server (the page has a new version), whether or not its content was checked well
    stored_one: bool,
}

/// A file of a page that is to be sent, and why it is not just a changed one (XWIKI-141, XWIKI-145, #1413).
pub(crate) struct Wanted<'a> {
    pub file: &'a Attached,
    /// its hash is the stored one, and the request for the file itself is answered 404
    pub missing: bool,
    /// its hash is the stored one, but its download is not what was sent (XWIKI-145)
    pub unreadable: bool,
}

/// The attachments of `page` that are to be sent: those whose hash is not the stored one (all of a page that was just made, XWIKI-006), and those whose
/// hash is the stored one but the server **answers 404 for the file itself** (XWIKI-141, #1413: a name that the listing lacks is asked for singly, since the
/// listing of a hidden page is empty; an answer other than 200 and 404 proves nothing, so that file is not sent and a line says so). A listing that cannot
/// be read sends what the hashes say, with a line of the result.
pub(crate) fn wanted_files<'a>(
    host: &mut dyn Host,
    client: &mut Client,
    r: &Run,
    (reference, page): (&str, &'a Page),
    create: bool,
    (now, state, known): (&Stored, &State, Option<&[RemoteAttachment]>),
    out: &mut Outcome,
) -> Result<Vec<Wanted<'a>>, Error> {
    let unchanged = |a: &Attached| now.attachments.get(&a.name) == Some(&a.hash) && !create;
    let names: Vec<&str> = page.attachments.iter().filter(|a| unchanged(a)).map(|a| a.name.as_str()).collect();
    let mut here: Vec<(String, Here)> = Vec::new();
    if !names.is_empty() {
        match client.attachments_named(host, &page.page, known, &names) {
            Ok(found) => here = found,
            Err(e) if e.kind == Kind::Page => out.warnings.push(format!("{reference}: the attachments could not be listed, so those that are missing are not found ({})", e.message)),
            Err(e) => return Err(stopped(r, state, e)),
        }
    }
    let mut wanted = Vec::new();
    for file in &page.attachments {
        let seen = here.iter().find(|(n, _)| *n == file.name).map(|(_, h)| h);
        if let Some(Here::Unclear(why)) = seen {
            out.warnings.push(format!("{reference}: the attachment {} could not be asked for, so it is not sent ({why})", file.name));
            continue;
        }
        let missing = seen == Some(&Here::Gone);
        // XWIKI-145: after a wiki that was named in another case, what was stored is read back once
        let unreadable = unchanged(file) && !missing && client.stored_attachments_are_checked() && client.verify_attachment(host, &page.page, &file.name, file.size, &file.content_sha256).is_err();
        if !unchanged(file) || missing || unreadable {
            wanted.push(Wanted { file, missing, unreadable });
        }
    }
    Ok(wanted)
}

/// Sends the `wanted` attachments of `page`. A problem of one file is a line of the result and the next goes on; a login or server problem ends the run, and
/// what was already pushed stays in the state.
fn upload_attachments(host: &mut dyn Host, client: &mut Client, r: &Run, (key, reference, page): (&str, &str, &Page), wanted: &[Wanted], (now, state): (&mut Stored, &State), out: &mut Outcome) -> Result<Uploaded, Error> {
    let mut up = Uploaded { sent: 0, puts: 0, names: Vec::new(), taken: Vec::new(), failed: false, stored_one: false };
    for w in wanted {
        let Wanted { file: a, missing, unreadable } = w;
        if r.dry_run {
            if *missing {
                out.warnings.push(format!("{reference}: the attachment {} is missing in the XWiki and would be sent", a.name));
            }
            if *unreadable {
                out.warnings.push(format!("{reference}: the attachment {} would be sent (unreadable in the XWiki)", a.name));
            }
            out.attachments += 1;
            continue;
        }
        let mut taken_now = false;
        let put = match open(host, r.run, &a.key, a.block) {
            Ok(copy) => client.put_attachment(host, &page.page, &a.name, &copy, a.size).and_then(|()| {
                // the upload made a new version of the page even when its content did not arrive
                up.stored_one = true;
                up.puts += 1;
                taken_now = true;
                client.verify_attachment(host, &page.page, &a.name, a.size, &a.content_sha256)
            }),
            Err(why) => Err(Error { kind: Kind::Page, message: format!("{}: {why}", a.name) }),
        };
        match put {
            Ok(()) => {
                now.attachments.insert(a.name.clone(), a.hash.clone());
                up.names.push(a.name.clone());
                up.sent += 1;
            }
            Err(e) if e.kind == Kind::Page || e.kind == Kind::Locked => {
                up.failed = true;
                // the state never says what was not checked (XWIKI-177)
                claim_after_failed_upload(now, w, taken_now);
                if taken_now {
                    up.taken.push(a.name.clone());
                }
                out.failed.push(problem(key, reference, e.message));
            }
            Err(e) => return Err(stopped(r, state, e)),
        }
    }
    Ok(up)
}

/// XWIKI-142: what a refusal for a newer version adds: which of the attachments Shale sent are missing in the XWiki (the file itself is answered 404,
/// #1413) or have another version than the one it stored. Empty when none is, or when the server cannot list them (the refusal stands without it). A file
/// that the listing lacks but that is there (a hidden page) is not said to be deleted.
fn changed_attachments(host: &mut dyn Host, client: &mut Client, page: &PageRef, known: Option<&[RemoteAttachment]>, stored: &Stored) -> String {
    let names: Vec<&str> = stored.attachments.keys().map(String::as_str).collect();
    let Ok(there) = client.attachments_named(host, page, known, &names) else { return String::new() };
    let mut said: Vec<String> = Vec::new();
    for (name, here) in &there {
        match here {
            Here::Gone => said.push(format!("{name} was deleted in the XWiki")),
            Here::Listed(v) if stored.attachment_versions.get(name).is_some_and(|sent| sent != v) => said.push(format!("{name} was changed in the XWiki")),
            _ => {}
        }
    }
    if said.is_empty() {
        String::new()
    } else {
        format!("; {}", said.join(", "))
    }
}

/// The words for an attachment that was sent before and that the host holds back now (XWIKI-191).
const KEPT_HELD: &str =
    "kept: the note still shows this file, but Shale does not send it now, because it is missing or cannot be read, because it may not be sent, or because a private note links it too (the result says which). The XWiki still has the version sent earlier. Bring the file back, put one there that may be sent or publish the private note too, or delete it there if nobody should see it there";

/// XWIKI-194: the words for an attachment that the note shows or may show and this push does not attach.
const KEPT_LEFT_OUT: &str = "kept: the note still shows this file or diagram, or may show it, but this push leaves it out (the result says why, or the page as written has no place for it). The XWiki still has the version sent earlier. Make the file smaller or mend the diagram or the note and push again, or delete it there if nobody should see it there";

/// The words for an attachment whose name the page shows only in another letter case or Unicode form (XWIKI-193).
const KEPT_TWIN: &str = "kept: the page now shows a file whose name differs from this one only in letter case or in how its characters are written. Some XWiki databases take both for one file, so deleting this one could take the other. If the XWiki shows both and nobody needs this one, delete it there";

/// Whether the attachment `name` can be the one of a file whose own attachment name is `own`: the same name in any letter case and Unicode form, or
/// that name with six hexadecimal digits in front (what two files of one name on a page are given).
fn is_name_of(name: &str, own: &str) -> bool {
    same_name(name, own) || name.split_once('-').is_some_and(|(hash, rest)| hash.len() == 6 && hash.bytes().all(|b| b.is_ascii_hexdigit()) && same_name(rest, own))
}

/// XWIKI-194: whether the page shows or may show the attachment `name` though this push does not attach it. Of the pictures of diagrams,
/// `mermaid-<number>.<ending>`, none is told apart from another, so all stay when one diagram of the page has no picture.
fn may_show(left: &LeftOut, name: &str) -> bool {
    let picture = || name.strip_prefix("mermaid-").and_then(|rest| rest.split_once('.')).is_some_and(|(n, _)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    left.all || (left.diagrams && picture()) || left.names.iter().any(|own| is_name_of(name, own))
}

/// Whether the attachment `name` is the one that a file of the host's held-back list of `note` has or had on a page (XWIKI-191): its own name (`attachment_name` of the file's name,
/// as `PlanResolver::attachment` makes it), or that with six hexadecimal digits and a `-` in front (what `free_name` makes of two files of one name). A name that could be both
/// a held file's and another's is kept: a doubtful match never deletes, so names are compared ignoring letter case and Unicode form (XWIKI-193).
pub(crate) fn is_held(held: &[SinkHeld], note: &str, name: &str) -> bool {
    held.iter().filter(|h| h.note == note).flat_map(|h| h.files.iter()).any(|key| is_name_of(name, &attachment_name(key)))
}

/// XWIKI-193: the names of `unused` that are another spelling (letter case, Unicode form) of one the page shows are kept and said, without a
/// request about them; the others are returned.
fn keep_twins(page: &Page, reference: &str, unused: Vec<String>, out: &mut Outcome) -> Vec<String> {
    let (twins, unused): (Vec<String>, Vec<String>) = unused.into_iter().partition(|n| page.attachments.iter().any(|a| same_name(&a.name, n)));
    out.not_deleted.extend(twins.into_iter().map(|name| (reference.to_string(), name, KEPT_TWIN.to_string())));
    unused
}

/// XWIKI-063 to XWIKI-067: delete from the page the attachments that were sent and that its note no longer uses, after the page's text and its
/// uploads. Only a name that the state lists for this page is considered (what a colleague attached is never touched), and only when the server's
/// version of it is the one stored when it was sent (a replaced file is kept and said; the page's own version was checked by [`decide`] already).
/// The version is compared, not a hash: the stock REST API reports no hash of an attachment, only its version, which every upload raises. A
/// state of an older Shale that stored no version is taken as unchanged, since the page's version, which every attachment change raises too,
/// is the stored one. **A file is gone only when the request for the file itself is answered 404 (#1413); a file that is there but whose version cannot be
/// learned (the listing of a hidden page is empty), or that could not be asked for, is never deleted** and stays in the state. An attachment that another page
/// shows (`Client::shown_elsewhere`), or that the server refuses to delete, is kept and said, and the push goes on. With `dry_run` nothing is sent and the
/// lists say what would happen. **A file that the host holds back (`Run::held`, XWIKI-191) is never deleted, asked for or sent a request about:** it is kept, stays in `now` with its hash and
/// version, and is said in `not_deleted` with its own words, in a dry run too. **Nor is one whose name the page shows in another letter case or
/// Unicode form** (XWIKI-193, [`keep_twins`]): some databases take both for one file. Returns how many were deleted; `now` loses them, and the ones that were replaced (no longer the add-on's).
fn clean_up_attachments(host: &mut dyn Host, client: &mut Client, r: &Run, (page, reference, known): (&Page, &str, Option<&[RemoteAttachment]>), now: &mut Stored, out: &mut Outcome) -> Result<usize, Error> {
    let (kept, unused): (Vec<String>, Vec<String>) = now.attachments.keys().filter(|n| !page.attachments.iter().any(|a| &a.name == *n)).cloned().partition(|n| is_held(r.held, &page.note, n));
    out.not_deleted.extend(kept.into_iter().map(|name| (reference.to_string(), name, KEPT_HELD.to_string())));
    let unused = keep_twins(page, reference, unused, out);
    // XWIKI-194: only a file or diagram that the note no longer shows is deleted
    let (left, unused): (Vec<String>, Vec<String>) = unused.into_iter().partition(|n| may_show(&page.left, n));
    out.not_deleted.extend(left.into_iter().map(|name| (reference.to_string(), name, KEPT_LEFT_OUT.to_string())));
    if unused.is_empty() {
        return Ok(0);
    }
    let names: Vec<&str> = unused.iter().map(String::as_str).collect();
    let there = match client.attachments_named(host, &page.page, known, &names) {
        Ok(list) => list,
        Err(e) if e.kind == Kind::Page => {
            out.not_deleted.extend(unused.into_iter().map(|n| (reference.to_string(), n, e.message.clone())));
            return Ok(0);
        }
        Err(e) => return Err(e),
    };
    let mut deleted = 0;
    for name in unused {
        let here = there.iter().find(|(n, _)| *n == name).map_or_else(|| Here::Unclear("it was not asked for".into()), |(_, h)| h.clone());
        let version = match here {
            Here::Listed(v) => v,
            Here::Gone => {
                // gone from the server already (the request for the file itself is answered 404): nothing to do, and it is no longer the add-on's
                now.attachments.remove(&name);
                now.attachment_versions.remove(&name);
                continue;
            }
            Here::Unlisted => {
                out.not_deleted.push((reference.to_string(), name, "kept: it is there, but the XWiki does not list it (a hidden page lists none), so it cannot be told whether it is still the one that was sent".into()));
                continue;
            }
            Here::Unclear(why) => {
                out.not_deleted.push((reference.to_string(), name, format!("kept: the XWiki could not be asked for it ({why})")));
                continue;
            }
        };
        if let Some(sent) = now.attachment_versions.get(&name).filter(|v| **v != version) {
            out.not_deleted.push((reference.to_string(), name.clone(), format!("it was replaced in the XWiki since Shale sent it (version {version} instead of {sent})")));
            now.attachments.remove(&name);
            now.attachment_versions.remove(&name);
            continue;
        }
        match client.shown_elsewhere(host, &page.page, &name) {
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
        match client.delete_attachment(host, &page.page, &name) {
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
