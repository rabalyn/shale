//! The status of the notes of the home folder (XWIKI-097, XWIKI-098, #1155): the push writes it per vault to `.shale/xwiki-status.json`, beside the
//! state file, in the source-neutral shape of [`crate::push_status`] that the XWiki add-on will write after the move (EXT-138); and the file
//! list's marks are worked out from it here, off the UI thread ([`marks_of`]).

use super::plan::Plan;
use super::publish::{page_hash, Outcome, State as Pushed};
use crate::push_status::model::{self, key_ok, Entry, State, Status, MAX_ORPHANS, MAX_TEXT};
use crate::push_status::{marks, Marks};
use crate::vault::{rel_to_string, FileKind, Vault};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// The status file below the vault, beside [`super::publish::STATE_FILE`].
pub const STATUS_FILE: &str = ".shale/xwiki-status.json";

/// What the file list calls the source.
pub const SOURCE: &str = "XWiki";

fn cut(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).take(MAX_TEXT).collect()
}

/// The entries of a run: for every page of the plan that was refused or failed, or whose hash is stored (sent at some push), and for every
/// stored page whose note is not in the plan an orphan entry with the former vault path. A page with no stored hash and no problem has no entry
/// (never sent: N). `state` is what the run keeps (a dry run keeps nothing, so it says what the last push sent).
pub fn entries(plan: &Plan, state: &Pushed, out: &Outcome) -> Vec<Entry> {
    let refused: HashMap<&str, &str> = out.refused.iter().map(|(p, w)| (p.as_str(), w.as_str())).collect();
    let failed: HashMap<&str, &str> = out.failed.iter().map(|(p, w)| (p.as_str(), w.as_str())).collect();
    let mut entries = Vec::new();
    let mut keys = HashSet::new();
    let mut planned = HashSet::new();
    for page in &plan.pages {
        let reference = page.page.reference();
        let key = rel_to_string(&page.note);
        planned.insert(reference.clone());
        let sent = state.pages.get(&reference).map(|s| s.hash.clone()).filter(|h| !h.is_empty());
        let (kind, text) = match (refused.get(reference.as_str()), failed.get(reference.as_str())) {
            (Some(why), _) => (State::Refused, cut(why)),
            (None, Some(why)) => (State::Failed, cut(why)),
            (None, None) if sent.is_some() => (State::InSync, String::new()),
            (None, None) => continue,
        };
        if key_ok(&key) && keys.insert(key.clone()) {
            entries.push(Entry { entry: key, state: kind, sent, text, url: None });
        }
    }
    // XWIKI-004, XWIKI-099: a page whose note is gone stays in the XWiki; its former vault path is the key, only drawn
    let mut orphans = 0;
    for (reference, stored) in &state.pages {
        if orphans >= MAX_ORPHANS {
            break;
        }
        if !planned.contains(reference) && key_ok(&stored.note) && keys.insert(stored.note.clone()) {
            orphans += 1;
            entries.push(Entry { entry: stored.note.clone(), state: State::Orphan, sent: None, text: cut(reference), url: None });
        }
    }
    entries
}

/// Write the status after a run (XWIKI-097), also after one that stopped or was cancelled, for what it did. Writing it never fails the push:
/// the caller says why it could not be written.
pub(super) fn write(root: &Path, plan: &Plan, state: &Pushed, out: &Outcome) -> Result<(), String> {
    let status = Status { at: crate::time::now(), entries: entries(plan, state, out) };
    model::write(&root.join(STATUS_FILE), &status)
}

/// The hash of every page of the plan as a push would send it (XWIKI-006), by the note's vault path.
pub fn hashes(plan: &Plan) -> HashMap<PathBuf, String> {
    plan.pages.iter().map(|p| (p.note.clone(), page_hash(p))).collect()
}

/// The marks of the file list for the vault at `root` (XWIKI-094 to XWIKI-099): the notes of the home folder against the status file, the
/// current hash of each chosen note and the rules. Reads the vault from disk as a push does and writes nothing, so it runs on a thread of
/// its own; an export that is off or a settings error gives no marks, not an error.
pub fn marks_of(root: &Path) -> Result<Marks, String> {
    let settings = crate::publish_rules::rules::read_settings(root)?;
    if !settings.xwiki.enabled {
        return Ok(Marks::default());
    }
    let vault = Vault::open(root).map_err(|e| format!("could not open {}: {e}", root.display()))?;
    let plan = super::plan::build(&vault, &settings)?;
    let (status, dropped) = model::read(&root.join(STATUS_FILE))?.unwrap_or_default();
    let by_note = hashes(&plan);
    let home = plan.home.clone();
    let notes: Vec<PathBuf> = vault.files.iter().filter(|f| f.kind == FileKind::Note && f.rel.starts_with(&home)).map(|f| f.rel.clone()).collect();
    let folders: HashSet<&Path> = vault.folders.iter().map(PathBuf::as_path).collect();
    let inputs = marks::Inputs {
        status: &status,
        notes: &notes,
        scope: &|p| p.starts_with(&home),
        current: &|p| by_note.get(p).cloned(),
        chosen: &|p| by_note.contains_key(p),
        exists: &|p| vault.file(p).is_some(),
        folder_shown: &|p| folders.contains(p),
    };
    let mut marks = marks::compute(&inputs, SOURCE);
    // XWIKI-099: what the file held over its limit is counted with the ghost rows that are not drawn
    marks.more_ghosts += dropped.orphans;
    marks.unused = dropped.entries;
    Ok(marks)
}
