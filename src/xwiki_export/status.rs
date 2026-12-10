//! The status of the notes of the home folder (XWIKI-097, XWIKI-098, #1155): the push writes it per vault to `.shale/xwiki-status.json`, beside the
//! state file, in the source-neutral shape of [`crate::push_status`] that the XWiki add-on will write after the move (EXT-138); and the file
//! list's marks are worked out from it here, from the open vault and a light plan ([`Light`], [`marks_from`]).

use super::plan::{self, Layout, Plan};
use super::publish::{page_hash, text_hash, Outcome, State as Pushed};
use crate::push_status::model::{self, key_ok, Entry, State, Status, MAX_ORPHANS, MAX_TEXT};
use crate::push_status::{marks, Marks};
use crate::vault::{rel_to_string, FileKind, Vault};
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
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

fn fingerprint<T: Hash + ?Sized>(x: &T) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    x.hash(&mut h);
    h.finish()
}

/// The hash of every chosen note of the home folder as a push would send it, kept between runs (XWIKI-098). It is made from the **open vault**
/// (never a new scan) with the light plan ([`plan::light_page`]: no attachment is read, no diagram drawn, so the hash is of the converted
/// title and text only), and a note is converted again only when its own text changed or the layout changed: link resolution depends only on
/// which notes are chosen and their page names, so those make the key of the whole cache. [`Light::step`] works on a budget, so a first run over
/// a big vault is spread over frames.
#[derive(Default)]
pub struct Light {
    /// the pages (note and page reference) that the cache is valid for
    layout: u64,
    /// per note: the fingerprint of its text and the hash of its page
    notes: HashMap<PathBuf, (u64, String)>,
    /// how many notes were converted since the start (tests)
    pub converted: usize,
}

impl Light {
    /// Start a run for `layout`: a cache made for other pages is dropped.
    pub fn begin(&mut self, layout: &Layout) {
        let mut pages: Vec<(&PathBuf, String)> = layout.inside.iter().filter_map(|r| layout.refs.get(r).map(|p| (r, p.reference()))).collect();
        pages.sort();
        let key = fingerprint(&pages);
        if key != self.layout {
            self.notes.clear();
            self.layout = key;
        }
    }

    /// Convert the notes of `layout.inside` from `*next` on that are not cached, stopping after a conversion when `over()` says the budget
    /// is spent. Whether every note is done.
    pub fn step(&mut self, vault: &Vault, layout: &Layout, next: &mut usize, mut over: impl FnMut() -> bool) -> bool {
        while let Some(rel) = layout.inside.get(*next) {
            *next += 1;
            let Some(note) = vault.notes.get(rel) else { continue };
            let stamp = fingerprint(note.text.as_str());
            if self.notes.get(rel).is_some_and(|(s, _)| *s == stamp) {
                continue;
            }
            if let Some((title, content)) = plan::light_page(vault, rel, &layout.refs) {
                self.notes.insert(rel.clone(), (stamp, text_hash(&title, &content)));
                self.converted += 1;
                if over() {
                    return *next >= layout.inside.len();
                }
            }
        }
        true
    }

    /// The hash of each note of `layout.inside` that was converted.
    pub fn hashes(&self, layout: &Layout) -> HashMap<PathBuf, String> {
        layout.inside.iter().filter_map(|r| self.notes.get(r).map(|(_, h)| (r.clone(), h.clone()))).collect()
    }
}

/// The marks of the file list (XWIKI-094 to XWIKI-099) from the open `vault`: the notes of the home folder against the status file, the hash
/// of each chosen note (`hashes`, from [`Light`]) and the rules (`layout.refs` holds the notes they choose). Reads only the status file.
pub fn marks_from(vault: &Vault, layout: &Layout, hashes: &HashMap<PathBuf, String>) -> Result<Marks, String> {
    let (status, dropped) = model::read(&vault.root.join(STATUS_FILE))?.unwrap_or_default();
    let home = &layout.home;
    let notes: Vec<PathBuf> = vault.files.iter().filter(|f| f.kind == FileKind::Note && f.rel.starts_with(home)).map(|f| f.rel.clone()).collect();
    let folders: HashSet<&Path> = vault.folders.iter().map(PathBuf::as_path).collect();
    let inputs = marks::Inputs {
        status: &status,
        notes: &notes,
        scope: &|p| p.starts_with(home),
        current: &|p| hashes.get(p).cloned(),
        chosen: &|p| layout.refs.contains_key(p),
        exists: &|p| vault.file(p).is_some(),
        folder_shown: &|p| folders.contains(p),
    };
    let mut out = marks::compute(&inputs, SOURCE);
    // XWIKI-099: what the file held over its limit is counted with the ghost rows that are not drawn
    out.more_ghosts += dropped.orphans;
    out.unused = dropped.entries;
    Ok(out)
}
