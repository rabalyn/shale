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

use crate::addons::layout;
use crate::addons::path::{addon_path, check_relative};
use crate::import::{self, Item, Options, Source};
use crate::vault::Vault;
use serde_json::Value;
use shale_source_protocol::framing::{RpcError, INTERNAL_ERROR, INVALID_PARAMS};
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{ProposeStatus, VaultPropose, VaultProposed};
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

/// The proposals of one extension.
pub struct Propose {
    extension: String,
    /// The extension's folder below the addons folder (the manifest's default, or the person's rename, EXT-038).
    folder: String,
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
    pub fn new(extension: &str, folder: &str) -> Result<Arc<Propose>, String> {
        check_relative(folder).map_err(|r| format!("the folder of {extension}: {r}"))?;
        Ok(Arc::new(Propose { extension: extension.to_string(), folder: folder.to_string(), state: Mutex::new(State::default()) }))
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

    /// How many proposals wait.
    pub fn waiting(&self) -> usize {
        lock(&self.state).queue.len()
    }

    /// Proposals are held and the person has not allowed this extension to write: the UI asks (EXT-033).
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
        for p in queue {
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

    fn write(&self, vault: &mut Vault, addons_folder: &str, grant: &Grant, p: &VaultPropose, known: Option<PathBuf>) -> Result<(PathBuf, bool), String> {
        let free = p.folder.as_deref().map(str::trim).filter(|f| !f.is_empty());
        if !grant.covers(free) {
            return Err("the person has not allowed this add-on to write there".into());
        }
        let setting = "Add-on folder";
        let root = vault.root.clone();
        let source = addon_path(&root, addons_folder, setting, &self.folder).map_err(|e| e.to_string())?.into_path_buf();
        if let Some(free) = free {
            // the free subfolder is checked on the resolved path together with the extension's folder (ADDON-006)
            addon_path(&root, addons_folder, setting, &format!("{}/{free}", self.folder)).map_err(|e| e.to_string())?;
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
}
