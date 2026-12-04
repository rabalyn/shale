//! `vault/propose` (EXT-020, EXT-033, EXT-057): an extension never writes into the vault. It proposes a note; the
//! service checks the proposal, queues it, and the UI thread (which owns the vault) writes it through the import
//! pipeline into the extension's folder below the addons folder, in the dated layout of ADR-0058, with the path
//! checks of ADDON-006 applied by the host and not trusted to the extension.
//!
//! The first write per extension asks: until the person has granted it, proposals are held (the answer says
//! `waiting`), [`Propose::needs_consent`] tells the UI to ask, and a [`Grant`] lets the held ones through. A grant may
//! be limited to folders. Where a grant is stored (the settings, #990) and the dialog that asks are not here.
//!
//! The personal-data rules of the vault (publishing, the push check) need nothing here: they treat everything below
//! the addons folder as source data without per-extension code (ADR-0058).
//!
//! An add-on whose manifest declares a `note_layout` (EXT-095, feature `vault-layout`) proposes the owned parts of a note
//! (`layout`, EXT-096). The proposal is checked against the layout, held for the grant like any other, and written by
//! [`crate::addons::layout_note`]: found by its identity keys, merged into the person's note, its changed sections' files
//! fetched and written with the media dedup (EXT-097 to EXT-101).

use super::folders::AccountFolders;
use crate::addons::layout;
use crate::addons::layout_note::files::Fetch;
use crate::addons::layout_note::find::Index;
use crate::addons::layout_note::write::{self as layout_write, Change};
use crate::addons::layout_note::{check as layout_check, find};
use crate::addons::path::{addon_path, check_relative};
use crate::import::{self, Item, Options, Source};
use crate::vault::Vault;
use serde_json::Value;
use shale_source_protocol::framing::{RpcError, INTERNAL_ERROR, INVALID_PARAMS};
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{LayoutProposal, NoteLayout, ProposeStatus, VaultPropose, VaultProposed};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

/// The most proposals that wait; more are refused (a flood is not trusted).
pub const MAX_QUEUE: usize = 1000;

/// What the person allowed an extension to write (EXT-033).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Grant {
    /// The person said yes; the first write asks.
    pub allowed: bool,
    /// Limits the free subfolders (below the extension's own folder) a proposal may name; empty: no limit.
    pub folders: Vec<String>,
}

impl Grant {
    fn covers(&self, free: Option<&str>) -> bool {
        if !self.allowed {
            return false;
        }
        if self.folders.is_empty() {
            return true;
        }
        let free = free.map(|f| f.trim().trim_matches('/')).unwrap_or("");
        self.folders.iter().map(|f| f.trim().trim_matches('/')).any(|f| !f.is_empty() && (free == f || free.strip_prefix(f).is_some_and(|rest| rest.starts_with('/'))))
    }
}

/// What became of one proposal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Written to `path` (vault-relative); `replaced`: it replaced the note the same id made before.
    Written { id: String, path: PathBuf, replaced: bool },
    /// A layout note (EXT-096): written, kept as it is, or left alone; with what the write counted (EXT-098, EXT-101). `account` is
    /// the account the note is of, so the window adds what was counted to the account's last result (ZAM-035).
    Layout { account: String, id: String, path: PathBuf, change: Change, conflicts: u32, files_skipped: u32 },
    /// Not written, with the reason in words.
    Refused { id: String, why: String },
}

#[derive(Default)]
struct State {
    grant: Grant,
    queue: VecDeque<VaultPropose>,
    /// The note each proposed id made, so the same id again replaces it.
    written: HashMap<String, PathBuf>,
}

/// The parts of [`LayoutSupport`] as the app hands them to [`Propose::build`]: the layout, the way to run the file requests, the cap per file.
pub type LayoutParts = (NoteLayout, Option<Arc<dyn Fetch>>, u64);

/// What a layout proposal needs: the manifest's layout, and the way to run the file requests of a proposal.
struct LayoutSupport {
    layout: NoteLayout,
    fetch: Option<Arc<dyn Fetch>>,
    max_file_bytes: u64,
}

/// The proposals of one extension.
pub struct Propose {
    extension: String,
    /// The folder of each account's notes below the addons folder: the account's own, else the extension's (the manifest's
    /// default, or the person's rename, EXT-038, ZAM-045).
    folders: Arc<AccountFolders>,
    /// The manifest's `note_layout` and what the files of a proposal need; none: the add-on writes whole notes only.
    layout: Option<LayoutSupport>,
    state: Mutex<State>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn invalid(why: impl Into<String>) -> RpcError {
    RpcError::new(INVALID_PARAMS, why)
}

/// `a-z`, digits, `-` and `_` only, so a tag never breaks the front matter.
fn clean_tag(tag: &str) -> String {
    tag.trim().chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).collect::<String>().trim_matches('-').to_string()
}

/// `YYYY-MM-DD` of the UTC instant `utc` (seconds), in this computer's time zone.
fn day_text(utc: i64) -> String {
    let (days, _) = crate::time::utc_to_local(utc);
    let (y, m, d) = crate::time::civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}")
}

impl Propose {
    /// `folder` is the extension's folder below the addons folder; a folder that is not a plain relative one is refused.
    /// Built for tests only: the app builds its proposals with [`Propose::build`], with the folders it shares with the retirement.
    #[cfg(test)]
    pub fn new(extension: &str, folder: &str) -> Result<Arc<Propose>, String> {
        Propose::build(extension, AccountFolders::new(folder), None)
    }

    /// The proposals of an extension whose accounts' folders are `folders` (the add-on's own folder is checked now, each account's
    /// each time it is used, ADDON-006) and, for an add-on whose manifest declares a `note_layout`, the layout, the way to run the
    /// file requests and the cap per file. The app builds it with the folders it shares with the retirement (EXT-102).
    pub fn build(extension: &str, folders: Arc<AccountFolders>, layout: Option<LayoutParts>) -> Result<Arc<Propose>, String> {
        check_relative(folders.own()).map_err(|r| format!("the folder of {extension}: {r}"))?;
        let layout = layout.map(|(layout, fetch, max_file_bytes)| LayoutSupport { layout, fetch, max_file_bytes });
        Ok(Arc::new(Propose { extension: extension.to_string(), folders, layout, state: Mutex::new(State::default()) }))
    }

    /// [`Propose::new`] for an add-on whose manifest declares a `note_layout` (EXT-095): it may propose layout notes.
    /// `fetch` runs the file requests of a proposal (through the account's `http/request`, into the host's spool, EXT-101)
    /// and `max_file_bytes` is the account's cap per file.
    /// Built for tests only, like [`Propose::new`].
    #[cfg(test)]
    pub fn with_layout(extension: &str, folder: &str, layout: NoteLayout, fetch: Option<Arc<dyn Fetch>>, max_file_bytes: u64) -> Result<Arc<Propose>, String> {
        Propose::build(extension, AccountFolders::new(folder), Some((layout, fetch, max_file_bytes)))
    }

    /// The function a [`Dispatch`](super::Dispatch) routes `vault/propose` to.
    pub fn route(self: &Arc<Self>) -> impl Fn(&Value) -> Result<Value, RpcError> + Send + Sync + 'static {
        let me = Arc::clone(self);
        move |params| me.propose(params).and_then(|r| serde_json::to_value(r).map_err(|e| RpcError::new(INTERNAL_ERROR, e.to_string())))
    }

    /// Checks and queues one proposal. The answer is `queued`, or `waiting` while there is no grant.
    pub fn propose(&self, params: &Value) -> Result<VaultProposed, RpcError> {
        let p: VaultPropose = serde_json::from_value(params.clone()).map_err(|e| invalid(e.to_string()))?;
        p.validate().map_err(|e| invalid(e.to_string()))?;
        if let Some(l) = &p.layout {
            self.check_layout(&p, l)?;
        }
        if let Some(free) = p.folder.as_deref().map(str::trim).filter(|f| !f.is_empty()) {
            check_relative(free).map_err(|r| invalid(format!("vault.folder: {r}")))?;
        }
        let mut state = lock(&self.state);
        if state.queue.len() >= MAX_QUEUE {
            return Err(RpcError::new(INTERNAL_ERROR, "too many proposals wait to be written"));
        }
        let status = if state.grant.allowed { ProposeStatus::Queued } else { ProposeStatus::Waiting };
        state.queue.push_back(p);
        Ok(VaultProposed { status, conflicts: 0, files_skipped: 0 })
    }

    /// A layout proposal needs the manifest's layout, which it must keep to (EXT-095, EXT-096). Where the add-on lists the
    /// account and the item among the identity keys (the first and the last), they must be the ones of the proposal.
    fn check_layout(&self, p: &VaultPropose, l: &LayoutProposal) -> Result<(), RpcError> {
        let Some(support) = &self.layout else { return Err(invalid("vault.layout: the manifest of this add-on has no note_layout")) };
        // a part after the first names no identity key: the note is the one of the proposal's account and id (EXT-096)
        if layout_check::is_part(&support.layout, l) {
            return layout_check::check_part(&support.layout, l).map_err(invalid);
        }
        layout_check::check(&support.layout, l).map_err(invalid)?;
        let Some(identity) = find::identity_of_proposal(&support.layout, l) else { return Err(invalid("vault.layout: no identity")) };
        if identity.len() >= 2 && identity.first().map(String::as_str) != Some(p.account.as_str()) {
            return Err(invalid("vault.layout: the account key of the proposal is not the account it names"));
        }
        if identity.last().map(String::as_str) != Some(p.id.as_str()) {
            return Err(invalid("vault.layout: the id key of the proposal is not the id it names"));
        }
        Ok(())
    }

    /// How many proposals wait.
    /// Built for tests only until the window asks the person for the grant (EXT-033).
    #[cfg(test)]
    pub fn waiting(&self) -> usize {
        lock(&self.state).queue.len()
    }

    /// Proposals are held and the person has not allowed this extension to write: the UI asks (EXT-020, EXT-033).
    pub fn needs_consent(&self) -> bool {
        let s = lock(&self.state);
        !s.grant.allowed && !s.queue.is_empty()
    }

    /// The person's answer; a revoke is a grant with `allowed: false`. What waits is written on the next [`Propose::apply`].
    pub fn set_grant(&self, grant: Grant) {
        lock(&self.state).grant = grant;
    }

    /// Writes what waits, on the thread that owns `vault` (the import pipeline, EXT-020): each proposal into
    /// `<addons folder>/<extension folder>[/<free>]/<YYYY>/<MM>/<YYYY-MM-DD Title>.md`, with `imported`, `source` and
    /// `source_id` in its front matter. Nothing is written without a grant that covers the proposal; a proposal the
    /// grant does not cover is refused (it is not held for a later grant, the extension proposes again).
    pub fn apply(&self, vault: &mut Vault, addons_folder: &str) -> Vec<Outcome> {
        let (grant, queue) = {
            let mut s = lock(&self.state);
            if !s.grant.allowed {
                return Vec::new();
            }
            (s.grant.clone(), std::mem::take(&mut s.queue))
        };
        let mut out = Vec::new();
        // the notes of an account's folder by identity, scanned once per batch (EXT-099)
        let mut indexes: HashMap<PathBuf, Index> = HashMap::new();
        for p in queue {
            if let Some(parts) = &p.layout {
                out.push(self.write_layout(vault, addons_folder, &grant, &p, parts, &mut indexes));
                continue;
            }
            let key = format!("{}\u{1f}{}", p.account, p.id);
            let known = lock(&self.state).written.get(&key).cloned();
            let outcome = match self.write(vault, addons_folder, &grant, &p, known) {
                Ok((path, replaced)) => {
                    lock(&self.state).written.insert(key, path.clone());
                    Outcome::Written { id: p.id.clone(), path, replaced }
                }
                Err(why) => Outcome::Refused { id: p.id.clone(), why },
            };
            out.push(outcome);
        }
        out
    }

    /// The folder of the account's notes (vault-relative): below the account's own folder (a layout proposal names no free
    /// subfolder, ZAM-045), checked against the grant and on the resolved path (ADDON-006).
    fn account_folder(&self, vault: &Vault, addons_folder: &str, grant: &Grant, account: &str) -> Result<PathBuf, String> {
        if !grant.covers(None) {
            return Err("the person has not allowed this add-on to write there".into());
        }
        addon_path(&vault.root, addons_folder, "Account folder", &self.folders.of(account)).map(|p| p.into_path_buf()).map_err(|e| e.to_string())
    }

    fn write_layout(&self, vault: &mut Vault, addons_folder: &str, grant: &Grant, p: &VaultPropose, parts: &LayoutProposal, indexes: &mut HashMap<PathBuf, Index>) -> Outcome {
        let refused = |why: String| Outcome::Refused { id: p.id.clone(), why };
        let Some(support) = &self.layout else { return refused("the manifest of this add-on has no note_layout".into()) };
        let account = match self.account_folder(vault, addons_folder, grant, &p.account) {
            Ok(a) => a,
            Err(why) => return refused(why),
        };
        let index = indexes.entry(account.clone()).or_insert_with(|| Index::scan(&vault.root.join(&account), &support.layout));
        let item = layout_check::is_part(&support.layout, parts).then_some((p.account.as_str(), p.id.as_str()));
        let ctx = layout_write::Ctx { layout: &support.layout, account: &account, fetch: support.fetch.as_deref(), max_file_bytes: support.max_file_bytes, item };
        match layout_write::write(vault, &ctx, index, parts) {
            Ok(w) => Outcome::Layout { account: p.account.clone(), id: p.id.clone(), path: w.path, change: w.change, conflicts: w.conflicts, files_skipped: w.files_skipped },
            Err(why) => refused(why),
        }
    }

    fn write(&self, vault: &mut Vault, addons_folder: &str, grant: &Grant, p: &VaultPropose, known: Option<PathBuf>) -> Result<(PathBuf, bool), String> {
        let free = p.folder.as_deref().map(str::trim).filter(|f| !f.is_empty());
        if !grant.covers(free) {
            return Err("the person has not allowed this add-on to write there".into());
        }
        let setting = "Add-on folder";
        let root = vault.root.clone();
        let folder = self.folders.of(&p.account);
        let source = addon_path(&root, addons_folder, setting, &folder).map_err(|e| e.to_string())?.into_path_buf();
        if let Some(free) = free {
            // the free subfolder is checked on the resolved path together with the account's folder (ADDON-006)
            addon_path(&root, addons_folder, setting, &format!("{folder}/{free}")).map_err(|e| e.to_string())?;
        }
        let utc = p.time.map(|ms| ms.div_euclid(1000)).unwrap_or_else(crate::time::now);
        let notes = layout::notes_dir(&source, free, layout::month_of(utc)).map_err(|r| format!("{setting}: {r}"))?;
        let tags: Vec<String> = p.tags.iter().map(|t| clean_tag(t)).filter(|t| !t.is_empty()).collect();
        let front = import::front(&[("imported", day_text(crate::time::now())), ("source", import::yaml(&self.extension)), ("source_id", import::yaml(&p.id))], &tags);
        let text = format!("{front}\n# {}\n\n{}\n", p.title.trim(), p.text.trim_end());
        // the person may have deleted it: then it is written as a new note
        if let Some(rel) = known.filter(|rel| root.join(rel).is_file()) {
            return vault.edit_note(&rel, |_| Some(text.clone())).map(|_| (rel, true)).map_err(|e| format!("could not replace the note: {e}"));
        }
        let title = import::safe_title(&format!("{} {}", day_text(utc), p.title.trim()));
        let item = Item { source: Source::Markdown { name: format!("{title}.md"), text, lift: false }, include: true, title, att_on: vec![], already: None, people: vec![], continues: None };
        let options = Options { folder: notes, addons_folder: addons_folder.to_string(), ..Default::default() };
        let done = import::import(vault, &[item], &options);
        match done.notes.into_iter().next() {
            Some(path) => Ok((path, false)),
            None => Err(done.errors.join("; ")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extension::services::testkit::{answer, host, invoke};
    use crate::extension::services::Dispatch;
    use serde_json::json;
    use shale_source_protocol::framing::Message;
    use shale_source_protocol::methods;

    fn vault(tag: &str) -> (Vault, test_dir::TestDir) {
        let d = test_dir::TestDir::new(&format!("ext-propose-{tag}"));
        (Vault::open(&d).unwrap(), d)
    }

    fn proposal(id: &str, title: &str, text: &str) -> Value {
        json!({"account": "a", "id": id, "title": title, "text": text, "tags": ["Open Ticket", "x"], "time": 1_000_040_000_000_i64})
    }

    fn rel(path: &std::path::Path) -> String {
        crate::vault::rel_to_string(path)
    }

    // spec: EXT-057, EXT-020
    #[test]
    fn ext_057_a_proposal_through_the_host_waits_for_the_grant_and_is_then_written_below_the_extension_folder() {
        let (mut v, dir) = vault("flow");
        let propose = Propose::new("zammad", "Zammad").unwrap();
        let handler = Arc::new(Dispatch::new().route(methods::VAULT_PROPOSE, propose.route()));
        let sent = vec![Message::request(7, methods::VAULT_PROPOSE, proposal("t1", "Printer broken", "The printer **does not** work."))];
        let (h, rx) = host("zammad", Some(handler), sent);
        h.allow_account("a");
        invoke(&h);
        assert_eq!(answer(&rx).unwrap(), json!({"status": "waiting"}));
        assert!(propose.needs_consent() && propose.waiting() == 1);
        assert!(propose.apply(&mut v, "addons").is_empty(), "nothing is written without a grant");
        assert_eq!(propose.waiting(), 1, "and it is still held");
        propose.set_grant(Grant { allowed: true, folders: vec![] });
        assert!(!propose.needs_consent());
        let out = propose.apply(&mut v, "addons");
        let [Outcome::Written { id, path, replaced: false }] = &out[..] else { panic!("one written note: {out:?}") };
        assert_eq!(id, "t1");
        let shown = rel(path);
        assert!(shown.starts_with("addons/Zammad/2001/09/") && shown.ends_with("Printer broken.md"), "{shown}");
        let text = std::fs::read_to_string(dir.join(path)).unwrap();
        assert!(text.contains("source: \"zammad\"") && text.contains("source_id: \"t1\"") && text.contains("imported: "), "{text}");
        assert!(text.contains("tags: [Open-Ticket, x]") && text.contains("# Printer broken") && text.contains("**does not**"), "{text}");
        assert!(crate::source_folders::is_imported(&text), "the note is marked as source data (IMP-076)");
        assert_eq!(propose.waiting(), 0);
        drop(h);
    }

    // spec: EXT-005, EXT-057
    #[test]
    fn ext_005_a_proposal_for_a_foreign_account_is_refused_and_nothing_is_queued_or_written() {
        let (mut v, _dir) = vault("foreign");
        let propose = Propose::new("zammad", "Zammad").unwrap();
        propose.set_grant(Grant { allowed: true, folders: vec![] });
        let handler = Arc::new(Dispatch::new().route(methods::VAULT_PROPOSE, propose.route()));
        let sent = vec![Message::request(7, methods::VAULT_PROPOSE, proposal("t1", "Mine", "x")), Message::request(8, methods::VAULT_PROPOSE, json!({"account": "other", "id": "t2", "title": "Theirs", "text": "x"}))];
        let (h, rx) = host("zammad", Some(handler), sent);
        h.allow_account("a");
        invoke(&h);
        assert_eq!(answer(&rx).unwrap(), json!({"status": "queued"}));
        assert_eq!(answer(&rx).unwrap_err().code, INVALID_PARAMS);
        assert_eq!(propose.waiting(), 1);
        let out = propose.apply(&mut v, "addons");
        assert!(matches!(&out[..], [Outcome::Written { id, .. }] if id == "t1"), "{out:?}");
    }

    // spec: EXT-057
    #[test]
    fn ext_057_the_same_id_again_replaces_its_note_and_a_deleted_note_is_written_new() {
        let (mut v, dir) = vault("replace");
        let propose = Propose::new("zammad", "Zammad").unwrap();
        propose.set_grant(Grant { allowed: true, folders: vec![] });
        assert_eq!(propose.propose(&proposal("t1", "One", "first")).unwrap().status, ProposeStatus::Queued);
        let Outcome::Written { path: first, .. } = propose.apply(&mut v, "addons").remove(0) else { panic!("written") };
        propose.propose(&proposal("t1", "One", "second")).unwrap();
        let out = propose.apply(&mut v, "addons");
        assert_eq!(out, vec![Outcome::Written { id: "t1".into(), path: first.clone(), replaced: true }]);
        assert!(std::fs::read_to_string(dir.join(&first)).unwrap().contains("second"));
        std::fs::remove_file(dir.join(&first)).unwrap();
        propose.propose(&proposal("t1", "One", "third")).unwrap();
        let out = propose.apply(&mut v, "addons");
        assert!(matches!(&out[..], [Outcome::Written { replaced: false, .. }]), "{out:?}");
    }

    // spec: EXT-057
    #[test]
    fn ext_057_a_bad_proposal_is_refused_with_the_field_and_a_path_is_never_taken_from_it() {
        let propose = Propose::new("zammad", "Zammad").unwrap();
        for bad in [
            json!({}),
            json!("text"),
            json!({"account": "a", "id": "i", "title": " ", "text": "x"}),
            json!({"account": "a", "id": "i", "title": "t", "text": "x", "folder": "../escape"}),
            json!({"account": "a", "id": "i", "title": "t", "text": "x", "folder": "/abs"}),
        ] {
            assert_eq!(propose.propose(&bad).unwrap_err().code, INVALID_PARAMS, "{bad}");
        }
        assert_eq!(propose.waiting(), 0);
        assert!(Propose::new("x", "../out").is_err() && Propose::new("x", "").is_err());
        let (mut v, dir) = vault("path");
        propose.set_grant(Grant { allowed: true, folders: vec![] });
        propose.propose(&json!({"account": "a", "id": "i", "title": "t", "text": "x", "path": "../../outside.md"})).unwrap();
        let out = propose.apply(&mut v, "addons");
        assert!(matches!(&out[..], [Outcome::Written { .. }]));
        assert!(!dir.join("..").join("..").join("outside.md").exists());
    }

    // spec: EXT-033, EXT-057
    #[test]
    fn ext_033_a_grant_limited_to_folders_refuses_a_proposal_outside_them_and_a_revoked_one_writes_nothing() {
        let (mut v, _dir) = vault("limit");
        let propose = Propose::new("zammad", "Zammad").unwrap();
        propose.set_grant(Grant { allowed: true, folders: vec!["Open/".into()] });
        let with = |id: &str, folder: Option<&str>| {
            let mut p = proposal(id, "T", "x");
            if let Some(f) = folder {
                p["folder"] = json!(f);
            }
            p
        };
        for (id, folder) in [("a", None), ("b", Some("Closed")), ("c", Some("Open")), ("d", Some("Open/Sub")), ("e", Some("Opened"))] {
            propose.propose(&with(id, folder)).unwrap();
        }
        let out = propose.apply(&mut v, "addons");
        let written: Vec<&str> = out.iter().filter_map(|o| if let Outcome::Written { id, .. } = o { Some(id.as_str()) } else { None }).collect();
        assert_eq!(written, ["c", "d"], "{out:?}");
        assert!(out.iter().any(|o| matches!(o, Outcome::Refused { id, why } if id == "a" && why.contains("not allowed"))));
        let Outcome::Written { path, .. } = &out[3] else { panic!("d is written: {out:?}") };
        assert!(rel(path).starts_with("addons/Zammad/Open/Sub/2001/09/"), "{}", rel(path));
        propose.set_grant(Grant::default());
        propose.propose(&with("f", None)).unwrap();
        assert!(propose.apply(&mut v, "addons").is_empty());
        assert!(propose.needs_consent());
    }

    // spec: EXT-057
    #[test]
    fn ext_057_the_queue_is_bounded_and_the_addons_folder_setting_is_checked_each_time() {
        let propose = Propose::new("zammad", "Zammad").unwrap();
        for i in 0..MAX_QUEUE {
            propose.propose(&proposal(&format!("t{i}"), "T", "x")).unwrap();
        }
        assert_eq!(propose.propose(&proposal("over", "T", "x")).unwrap_err().code, INTERNAL_ERROR);
        let (mut v, _dir) = vault("setting");
        propose.set_grant(Grant { allowed: true, folders: vec![] });
        // an addons folder setting that is not usable refuses every proposal and writes nothing
        let out = propose.apply(&mut v, "../outside");
        assert_eq!(out.len(), MAX_QUEUE);
        assert!(out.iter().all(|o| matches!(o, Outcome::Refused { .. })));
    }

    // ---------------------------------------------------------------- layout notes (EXT-096 to EXT-101)

    use crate::addons::layout_note::zammad_fixture::{sample, section};
    use crate::addons::layout_note::zammad_layout;
    use shale_source_protocol::{FileRequest, HttpRequest, KeyValue, LayoutKey, TooBigFile};
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A fake for the file requests: the bytes by address (`None`: the source does not give it), the calls counted.
    #[derive(Default)]
    struct FakeFetch {
        bodies: Mutex<HashMap<String, Option<Vec<u8>>>>,
        calls: AtomicUsize,
    }

    impl FakeFetch {
        fn with(list: &[(&str, Option<&[u8]>)]) -> Arc<FakeFetch> {
            let f = FakeFetch::default();
            *lock(&f.bodies) = list.iter().map(|(u, b)| (u.to_string(), b.map(<[u8]>::to_vec))).collect();
            Arc::new(f)
        }

        fn calls(&self) -> usize {
            self.calls.load(Ordering::SeqCst)
        }
    }

    impl Fetch for FakeFetch {
        fn fetch(&self, request: &HttpRequest, _max_bytes: u64) -> Result<Option<Vec<u8>>, String> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            lock(&self.bodies).get(&request.url).cloned().ok_or_else(|| format!("no file at {}", request.url))
        }
    }

    fn file(key: &str, section: &str, name: &str, url: &str, size: Option<u64>) -> FileRequest {
        FileRequest {
            key: key.into(),
            section: section.into(),
            name: name.into(),
            display: None,
            picture: name.ends_with(".png"),
            content_id: None,
            url_tail: None,
            size,
            skip_repeat_below: None,
            request: HttpRequest { account: "Work".into(), method: "GET".into(), url: url.into(), headers: vec![], body: None, follow: true, to_blob: true },
        }
    }

    fn layout_params(p: &LayoutProposal) -> Value {
        json!({"account": "Work", "id": "4711", "layout": p})
    }

    fn layout_propose(fetch: Option<Arc<FakeFetch>>) -> Arc<Propose> {
        let propose = Propose::with_layout("zammad", "Zammad", zammad_layout(), fetch.map(|f| f as Arc<dyn Fetch>), 1_000_000).unwrap();
        propose.set_grant(Grant { allowed: true, folders: vec![] });
        propose
    }

    fn written(out: &[Outcome]) -> (&PathBuf, Change, u32, u32) {
        match out {
            [Outcome::Layout { path, change, conflicts, files_skipped, .. }] => (path, *change, *conflicts, *files_skipped),
            other => panic!("one layout note: {other:?}"),
        }
    }

    // spec: EXT-096, EXT-099
    #[test]
    fn ext_096_a_layout_proposal_is_held_for_the_grant_and_then_written_below_the_account_folder_in_its_month() {
        let (mut v, dir) = vault("layout-flow");
        let propose = Propose::with_layout("zammad", "Zammad", zammad_layout(), None, 1000).unwrap();
        let handler = Arc::new(Dispatch::new().route(methods::VAULT_PROPOSE, propose.route()));
        let sent = vec![Message::request(7, methods::VAULT_PROPOSE, layout_params(&sample()))];
        let (h, rx) = host("zammad", Some(handler), sent);
        h.allow_account("Work");
        invoke(&h);
        assert_eq!(answer(&rx).unwrap(), json!({"status": "waiting"}));
        assert!(propose.apply(&mut v, "addons").is_empty(), "nothing is written without a grant");
        propose.set_grant(Grant { allowed: true, folders: vec![] });
        let out = propose.apply(&mut v, "addons");
        let (path, change, conflicts, skipped) = written(&out);
        assert_eq!((change, conflicts, skipped), (Change::New, 0, 0));
        assert_eq!(rel(path), "addons/Zammad/2026/10/20264711 Printer.md");
        let text = std::fs::read_to_string(dir.join(path)).unwrap();
        assert!(text.starts_with("---\ntype: zammad-ticket\nzammad-account: Work\nzammad-id: 4711\nnumber: \"20264711\"\n") && text.contains("zammad-hash: ") && text.ends_with("## My notes\n"), "{text}");
        drop(h);
    }

    // spec: EXT-094, EXT-096
    #[test]
    fn ext_096_a_layout_proposal_from_an_add_on_without_a_layout_or_against_it_is_refused() {
        let plain = Propose::new("zammad", "Zammad").unwrap();
        assert_eq!(plain.propose(&layout_params(&sample())).unwrap_err().code, INVALID_PARAMS, "the manifest has no note_layout");
        let propose = layout_propose(None);
        propose.propose(&layout_params(&sample())).unwrap();
        let mut foreign = sample();
        foreign.keys.push(LayoutKey { key: "rating".into(), value: KeyValue::Text("5".into()) });
        assert!(propose.propose(&layout_params(&foreign)).unwrap_err().message.contains("rating"), "a key the add-on does not own");
        let mut other_account = sample();
        other_account.keys.iter_mut().find(|k| k.key == "zammad-account").unwrap().value = KeyValue::Text("Other".into());
        assert!(propose.propose(&layout_params(&other_account)).unwrap_err().message.contains("account"));
        assert!(propose.propose(&json!({"account": "Work", "id": "99", "layout": sample()})).unwrap_err().message.contains("id"));
        let mut with_text = layout_params(&sample());
        with_text["text"] = json!("a text of its own");
        assert_eq!(propose.propose(&with_text).unwrap_err().code, INVALID_PARAMS, "the layout carries its own title and text");
        assert_eq!(propose.waiting(), 1, "only the good one waits");
    }

    // spec: EXT-099, ADDON-012
    #[test]
    fn ext_099_the_note_is_found_by_its_identity_where_the_person_put_it_and_a_conflict_copy_is_never_the_note() {
        let (mut v, dir) = vault("layout-find");
        let propose = layout_propose(None);
        propose.propose(&layout_params(&sample())).unwrap();
        let out = propose.apply(&mut v, "addons");
        let first = dir.join(written(&out).0);
        // the person moves and renames it, and a copy of an earlier version lies next to it
        let moved = dir.join("addons/Zammad/Archive/Mine.md");
        std::fs::create_dir_all(moved.parent().unwrap()).unwrap();
        std::fs::rename(&first, &moved).unwrap();
        std::fs::copy(&moved, dir.join("addons/Zammad/Archive/Mine (my edit 2026-12-01 1000).md")).unwrap();
        let mut again = sample();
        again.keys.iter_mut().find(|k| k.key == "title").unwrap().value = KeyValue::Text("Printer is back".into());
        again.title = "Printer is back".into();
        propose.propose(&layout_params(&again)).unwrap();
        let out = propose.apply(&mut v, "addons");
        let (path, change, ..) = written(&out);
        assert_eq!((change, rel(path).as_str()), (Change::Changed, "addons/Zammad/Archive/Mine.md"), "updated where it is, the name stays");
        assert!(!first.exists(), "never moved back, no second note");
        assert!(std::fs::read_to_string(&moved).unwrap().contains("title: Printer is back\n"));
        // the same proposal again changes nothing
        propose.propose(&layout_params(&again)).unwrap();
        let out = propose.apply(&mut v, "addons");
        assert_eq!(written(&out).1, Change::Unchanged);
    }

    // spec: EXT-099
    #[test]
    fn ext_099_the_name_is_frozen_at_creation_a_taken_name_gets_a_number_and_the_month_is_the_proposals() {
        let (mut v, _dir) = vault("layout-name");
        let propose = layout_propose(None);
        propose.propose(&layout_params(&sample())).unwrap();
        // two other items with the same name hint, one in the same month and one in another
        let item = |id: u64, month: &str| {
            let mut p = sample();
            for (k, value) in [("zammad-id", KeyValue::Number(id.into())), ("number", KeyValue::Quoted(format!("2026{id}")))] {
                p.keys.iter_mut().find(|x| x.key == k).unwrap().value = value;
            }
            p.name = "20264711 Printer".into();
            p.month = month.into();
            json!({"account": "Work", "id": id.to_string(), "layout": p})
        };
        propose.propose(&item(4712, "2026-10")).unwrap();
        propose.propose(&item(4713, "2025-02")).unwrap();
        let out = propose.apply(&mut v, "addons");
        let paths: Vec<String> = out.iter().map(|o| if let Outcome::Layout { path, .. } = o { rel(path) } else { panic!("{o:?}") }).collect();
        assert_eq!(paths[0], "addons/Zammad/2026/10/20264711 Printer.md");
        assert!(paths[1].starts_with("addons/Zammad/2026/10/20264711 Printer") && paths[1] != paths[0] && paths[1].ends_with(".md"), "a taken name gets a number: {paths:?}");
        assert_eq!(paths[2], "addons/Zammad/2025/02/20264711 Printer.md");
        // a name hint that changes later does not rename the note
        let mut renamed = sample();
        renamed.name = "20264711 Other title".into();
        propose.propose(&layout_params(&renamed)).unwrap();
        let out = propose.apply(&mut v, "addons");
        assert_eq!(rel(written(&out).0), paths[0]);
    }

    // spec: EXT-098
    #[test]
    fn ext_098_a_person_edit_of_an_owned_part_is_kept_as_a_copy_and_a_text_of_the_persons_part_is_not() {
        let (mut v, dir) = vault("layout-conflict");
        let propose = layout_propose(None);
        propose.propose(&layout_params(&sample())).unwrap();
        let out = propose.apply(&mut v, "addons");
        let note = dir.join(written(&out).0);
        let original = std::fs::read_to_string(&note).unwrap();
        // text under the person's heading: kept, no copy
        std::fs::write(&note, format!("{original}my own thoughts\n")).unwrap();
        let mut changed = sample();
        changed.sections[0].body.text = "The printer works again.".into();
        propose.propose(&layout_params(&changed)).unwrap();
        let out = propose.apply(&mut v, "addons");
        assert_eq!((written(&out).1, written(&out).2), (Change::Changed, 0));
        assert!(std::fs::read_to_string(&note).unwrap().ends_with("## My notes\nmy own thoughts\n"));
        // an edit of an owned part: the person's version is kept next to the note
        let edited = std::fs::read_to_string(&note).unwrap().replace("works again", "was fixed by me");
        std::fs::write(&note, &edited).unwrap();
        changed.sections[0].body.text = "Third text.".into();
        propose.propose(&layout_params(&changed)).unwrap();
        let out = propose.apply(&mut v, "addons");
        let (_, change, conflicts, _) = written(&out);
        assert_eq!((change, conflicts), (Change::Changed, 1));
        let copies: Vec<String> = std::fs::read_dir(note.parent().unwrap()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.contains(" (my edit ")).collect();
        assert_eq!(copies.len(), 1, "{copies:?}");
        assert_eq!(std::fs::read_to_string(note.with_file_name(&copies[0])).unwrap(), edited);
        let text = std::fs::read_to_string(&note).unwrap();
        assert!(text.contains("Third text.") && !text.contains("was fixed by me") && text.ends_with("my own thoughts\n"), "{text}");
    }

    // spec: EXT-101
    #[test]
    fn ext_101_a_file_is_fetched_only_when_its_section_is_new_or_changed_and_written_below_the_files_folder() {
        let (mut v, dir) = vault("layout-files");
        let fetch = FakeFetch::with(&[("https://z.example/f/1", Some(&b"PNGDATA1"[..]))]);
        let propose = layout_propose(Some(Arc::clone(&fetch)));
        let mut p = sample();
        p.files = vec![file("f1", "1", "shot.png", "https://z.example/f/1", Some(8))];
        let go = |p: &LayoutProposal, v: &mut Vault| {
            propose.propose(&layout_params(p)).unwrap();
            propose.apply(v, "addons")
        };
        let out = go(&p, &mut v);
        let (path, change, ..) = written(&out);
        assert_eq!((change, fetch.calls()), (Change::New, 1));
        let files = "addons/Zammad/data/2026/10/20264711 Printer files/shot.png";
        assert_eq!(std::fs::read(dir.join(files)).unwrap(), b"PNGDATA1");
        let note = dir.join(path);
        let text = std::fs::read_to_string(&note).unwrap();
        assert!(text.contains(&format!("The printer is broken.\n\n- ![[{files}]]\n\n## My notes")), "{text}");
        // the same proposal: the section is kept, the file is not asked for again
        assert_eq!((written(&go(&p, &mut v)).1, fetch.calls()), (Change::Unchanged, 1));
        // the section changes: it is rewritten, but the file is there with its size, so it is not downloaded again
        p.sections[0].body.text = "Changed.".into();
        let out = go(&p, &mut v);
        assert_eq!((written(&out).1, fetch.calls()), (Change::Changed, 1));
        assert!(std::fs::read_to_string(&note).unwrap().contains(&format!("Changed.\n\n- ![[{files}]]\n")));
        // a file whose size the source does not say is downloaded again when its section changes, into the same file
        p.files[0].size = None;
        p.sections[0].body.text = "Changed twice.".into();
        assert_eq!((written(&go(&p, &mut v)).1, fetch.calls()), (Change::Changed, 2));
        assert_eq!(std::fs::read_dir(dir.join("addons/Zammad/data/2026/10/20264711 Printer files")).unwrap().count(), 1, "the same bytes are the same file, not a second one");
    }

    // spec: EXT-101
    #[test]
    fn ext_101_a_new_section_fetches_only_its_own_files_and_a_placeholder_puts_the_link_in_the_text() {
        let (mut v, dir) = vault("layout-new-section");
        let fetch = FakeFetch::with(&[("https://z.example/f/1", Some(&b"AAAA"[..])), ("https://z.example/f/2", Some(&b"BBBB"[..]))]);
        let propose = layout_propose(Some(Arc::clone(&fetch)));
        let mut p = sample();
        p.files = vec![file("f1", "1", "one.txt", "https://z.example/f/1", None)];
        propose.propose(&layout_params(&p)).unwrap();
        propose.apply(&mut v, "addons");
        assert_eq!(fetch.calls(), 1);
        p.sections.push(section("2", "See {{file:f2}} here"));
        p.files.push(file("f2", "2", "two.png", "https://z.example/f/2", None));
        propose.propose(&layout_params(&p)).unwrap();
        let out = propose.apply(&mut v, "addons");
        assert_eq!(fetch.calls(), 2, "section 1 is kept: only the new section's file is asked for");
        let text = std::fs::read_to_string(dir.join(written(&out).0)).unwrap();
        let dir_rel = "addons/Zammad/data/2026/10/20264711 Printer files";
        assert!(text.contains(&format!("The printer is broken.\n\n- [[{dir_rel}/one.txt]]\n\n## 2. ")) && text.contains(&format!("See ![[{dir_rel}/two.png]] here\n\n## My notes")), "{text}");
        assert!(!text.contains("- ![[addons/Zammad/data/2026/10/20264711 Printer files/two.png]]"), "a file in the text is not listed below it too");
    }

    // spec: EXT-101, ZAM-054
    #[test]
    fn ext_101_a_small_file_that_repeats_an_earlier_one_of_the_item_is_left_out_and_counted() {
        let (mut v, dir) = vault("layout-logo");
        let logo = &b"\x89PNG tiny logo"[..];
        let fetch = FakeFetch::with(&[("https://z.example/l/1", Some(logo)), ("https://z.example/l/2", Some(logo)), ("https://z.example/l/3", Some(&b"other bytes"[..]))]);
        let propose = layout_propose(Some(Arc::clone(&fetch)));
        let mut p = sample();
        p.sections = vec![section("1", "a"), section("2", "b"), section("3", "c")];
        p.files = (1..=3).map(|i| FileRequest { skip_repeat_below: Some(10_000), ..file(&format!("l{i}"), &i.to_string(), &format!("logo{i}.png"), &format!("https://z.example/l/{i}"), None) }).collect();
        propose.propose(&layout_params(&p)).unwrap();
        let out = propose.apply(&mut v, "addons");
        let (path, _, _, skipped) = written(&out);
        assert_eq!(skipped, 1, "the second logo is the first one again");
        let text = std::fs::read_to_string(dir.join(path)).unwrap();
        assert!(text.contains("logo1.png]]") && !text.contains("logo2.png") && text.contains("logo3.png]]"), "{text}");
        let folder = dir.join("addons/Zammad/data/2026/10/20264711 Printer files");
        assert_eq!(std::fs::read_dir(folder).unwrap().count(), 2);
    }

    // spec: EXT-101, ZAM-121, IMP-102, IMP-103
    #[test]
    fn ext_101_a_file_whose_bytes_the_vault_holds_is_linked_with_its_name_and_not_stored_again() {
        let (mut v, dir) = vault("layout-dedup");
        let data: Vec<u8> = (0..6000u32).map(|i| (i % 251) as u8).collect();
        let old = std::path::Path::new("z_media/2026/11/261101_old.pdf");
        std::fs::create_dir_all(dir.join("z_media/2026/11")).unwrap();
        std::fs::write(dir.join(old), &data).unwrap();
        crate::media::dedup::record(dir.path(), old);
        let fetch = FakeFetch::with(&[("https://z.example/f/1", Some(&data[..]))]);
        let propose = layout_propose(Some(fetch));
        let mut p = sample();
        p.files = vec![file("f1", "1", "report.pdf", "https://z.example/f/1", None)];
        propose.propose(&layout_params(&p)).unwrap();
        let out = propose.apply(&mut v, "addons");
        let text = std::fs::read_to_string(dir.join(written(&out).0)).unwrap();
        assert!(text.contains("\n\n- [[z_media/2026/11/261101_old.pdf|report.pdf]]\n"), "{text}");
        assert!(!dir.join("addons/Zammad/data").exists(), "no files folder for it");
    }

    // spec: EXT-101, ZAM-053
    #[test]
    fn ext_101_a_file_over_the_cap_is_a_line_with_the_address_and_asks_for_nothing_and_a_file_the_source_does_not_give_is_left_out() {
        let (mut v, dir) = vault("layout-big");
        let fetch = FakeFetch::with(&[("https://z.example/f/gone", None)]);
        let propose = layout_propose(Some(Arc::clone(&fetch)));
        let mut p = sample();
        p.too_big = vec![TooBigFile { key: "big".into(), section: "1".into(), name: "big: one.csv".into(), size: 31_200_000, url: "https://z.example/#ticket/zoom/4711".into() }];
        p.files = vec![file("gone", "1", "gone.png", "https://z.example/f/gone", None)];
        propose.propose(&layout_params(&p)).unwrap();
        let out = propose.apply(&mut v, "addons");
        let text = std::fs::read_to_string(dir.join(written(&out).0)).unwrap();
        assert!(text.contains("The printer is broken.\n\n- Not downloaded: big: one.csv, 31.2 MB, [open in Zammad](https://z.example/#ticket/zoom/4711)\n\n## My notes"), "{text}");
        assert!(!text.contains("gone.png") && fetch.calls() == 1, "{text}");
    }

    // spec: EXT-101
    #[test]
    fn ext_101_a_failed_request_writes_nothing_so_the_next_run_tries_again_and_no_connection_refuses_a_file() {
        let (mut v, dir) = vault("layout-fail");
        let propose = layout_propose(Some(FakeFetch::with(&[])));
        let mut p = sample();
        p.files = vec![file("f1", "1", "shot.png", "https://z.example/f/1", None)];
        propose.propose(&layout_params(&p)).unwrap();
        let out = propose.apply(&mut v, "addons");
        assert!(matches!(&out[..], [Outcome::Refused { why, .. }] if why.contains("no file at")), "{out:?}");
        assert!(!dir.join("addons/Zammad").exists(), "no note, no folder");
        let no_net = layout_propose(None);
        no_net.propose(&layout_params(&p)).unwrap();
        let out = no_net.apply(&mut v, "addons");
        assert!(matches!(&out[..], [Outcome::Refused { why, .. }] if why.contains("no connection")), "{out:?}");
    }

    // spec: EXT-033, EXT-096
    #[test]
    fn ext_033_a_layout_proposal_outside_the_granted_folders_is_refused() {
        let (mut v, _dir) = vault("layout-grant");
        let propose = layout_propose(None);
        propose.set_grant(Grant { allowed: true, folders: vec!["Open".into()] });
        propose.propose(&layout_params(&sample())).unwrap();
        let out = propose.apply(&mut v, "addons");
        assert!(matches!(&out[..], [Outcome::Refused { why, .. }] if why.contains("not allowed")), "{out:?}");
        // (a layout proposal names no free subfolder, so only a grant without folder limits covers it)
        propose.set_grant(Grant { allowed: true, folders: vec![] });
        propose.propose(&layout_params(&sample())).unwrap();
        assert_eq!(rel(written(&propose.apply(&mut v, "addons")).0), "addons/Zammad/2026/10/20264711 Printer.md");
    }
}
