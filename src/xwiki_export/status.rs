//! The status of the notes of the home folder (XWIKI-097, XWIKI-098, #1155): the push writes it per vault to `.shale/xwiki-status.json`, beside the
//! state file, in the source-neutral shape of [`crate::push_status`] that the XWiki add-on will write after the move (EXT-138); and the file
//! list's marks are worked out from it here, from the open vault and a light plan ([`Light`], [`marks_from`]).

use super::plan::{self, Layout, Oracle, Plan, VaultOracle};
use super::publish::{Outcome as Ran, State as Pushed};
use crate::push_status::model::{self, key_ok, Entry, State, Status, MAX_ORPHANS, MAX_TEXT};
use crate::push_status::{marks, Marks};
use crate::vault::{rel_to_string, FileKind, Vault};
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The status file below the vault, beside [`super::publish::STATE_FILE`].
pub const STATUS_FILE: &str = ".shale/xwiki-status.json";

/// What the file list calls the source.
pub const SOURCE: &str = "XWiki";

fn cut(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).take(MAX_TEXT).collect()
}

/// The entries of a run: for every page of the plan that was refused or failed, or whose light hash is stored (sent at some push), and for every
/// stored page whose note is not in the plan an orphan entry with the former vault path. A page with no stored hash and no problem has no entry
/// (never sent: N). `state` is what the run keeps (a dry run keeps nothing, so it says what the last push sent).
pub fn entries(plan: &Plan, state: &Pushed, out: &Ran) -> Vec<Entry> {
    let refused: HashMap<&str, &str> = out.refused.iter().map(|(p, w)| (p.as_str(), w.as_str())).collect();
    let failed: HashMap<&str, &str> = out.failed.iter().map(|(p, w)| (p.as_str(), w.as_str())).collect();
    let mut entries = Vec::new();
    let mut keys = HashSet::new();
    let mut planned = HashSet::new();
    for page in &plan.pages {
        let reference = page.page.reference();
        let key = rel_to_string(&page.note);
        planned.insert(reference.clone());
        let sent = state.pages.get(&reference).map(|s| s.light.clone()).filter(|h| !h.is_empty());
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
        if !planned.contains(reference) && !plan.kept.iter().any(|k| rel_to_string(k) == stored.note) && key_ok(&stored.note) && keys.insert(stored.note.clone()) {
            orphans += 1;
            entries.push(Entry { entry: stored.note.clone(), state: State::Orphan, sent: None, text: cut(reference), url: None });
        }
    }
    entries
}

/// Write the status after a run (XWIKI-097), also after one that stopped or was cancelled, for what it did. Writing it never fails the push:
/// the caller says why it could not be written.
pub(super) fn write(root: &Path, plan: &Plan, state: &Pushed, out: &Ran) -> Result<(), String> {
    let mut entries = entries(plan, state, out);
    if !plan.kept.is_empty() {
        // a run narrowed to one note (XWIKI-104) says nothing of the others: what the status said of them stays
        let old = model::read(&root.join(STATUS_FILE)).ok().flatten().map(|(s, _)| s.entries).unwrap_or_default();
        for e in old {
            if plan.kept.iter().any(|k| rel_to_string(k) == e.entry) && !entries.iter().any(|n| n.entry == e.entry) {
                entries.push(e);
            }
        }
    }
    let status = Status { at: crate::time::now(), entries };
    model::write(&root.join(STATUS_FILE), &status)
}

fn fingerprint<T: Hash + ?Sized>(x: &T) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    x.hash(&mut h);
    h.finish()
}

/// The answers the light conversion got from the vault so far: for a link or an embed (the target as written, and the note it is in) the page
/// it names and the file it names. Valid while the names and links of the vault stay (`Vault::index_epoch`).
#[derive(Default, Clone)]
struct Table {
    pages: HashMap<(String, PathBuf), Option<String>>,
    files: HashMap<(String, PathBuf), Option<PathBuf>>,
}

/// A question the table could not answer.
struct Miss {
    target: String,
    from: PathBuf,
    file: bool,
}

/// The answers of a [`Table`], which asks nothing of the vault: a question it does not know is noted and answered "none", so the conversion
/// that asked is provisional and is done again once the window has asked the vault.
struct TableOracle<'a> {
    table: &'a Table,
    missed: Vec<Miss>,
}

impl Oracle for TableOracle<'_> {
    fn page(&mut self, target: &str, from: &Path) -> Option<String> {
        let key = (target.to_string(), from.to_path_buf());
        self.table.pages.get(&key).cloned().unwrap_or_else(|| {
            self.missed.push(Miss { target: key.0, from: key.1, file: false });
            None
        })
    }

    fn file(&mut self, target: &str, from: &Path) -> Option<PathBuf> {
        let key = (target.to_string(), from.to_path_buf());
        self.table.files.get(&key).cloned().unwrap_or_else(|| {
            self.missed.push(Miss { target: key.0, from: key.1, file: true });
            None
        })
    }
}

/// A note to convert, as owned data: its text is a copy, so the work needs no vault.
pub struct Todo {
    rel: PathBuf,
    stamp: u64,
    text: String,
}

/// The work for a thread of its own: owned notes, the table of answers and the vault's folder. Nothing in it is the open vault.
pub struct Job {
    todo: Vec<Todo>,
    table: Arc<Table>,
    root: PathBuf,
}

/// What a [`Job`] made.
#[derive(Default)]
pub struct Outcome {
    /// the notes that were converted with every answer known: the note, the fingerprint of its text and its hash
    done: Vec<(PathBuf, u64, String)>,
    /// the notes that asked what the table did not know, with the hash they got meanwhile
    retry: Vec<(Todo, String)>,
    misses: Vec<Miss>,
}

impl Job {
    /// Convert the notes (the work of the task).
    pub fn run(self) -> Outcome {
        let mut out = Outcome::default();
        for todo in self.todo {
            let mut oracle = TableOracle { table: &self.table, missed: Vec::new() };
            let hash = plan::light_hash(&todo.text, &todo.rel, &self.root, &mut oracle);
            if oracle.missed.is_empty() {
                out.done.push((todo.rel, todo.stamp, hash));
            } else {
                out.misses.extend(oracle.missed);
                out.retry.push((todo, hash));
            }
        }
        out
    }

    /// How many notes it converts (tests).
    #[cfg(test)]
    pub fn notes(&self) -> usize {
        self.todo.len()
    }
}

/// How many times a note is converted again after the vault answered what it asked: the questions are finite, so a few rounds end it.
const MAX_ROUNDS: usize = 8;

/// The hash of every chosen note of the home folder as a push would send it, kept between runs (XWIKI-098). The window's part is cheap and runs
/// on the UI thread: [`Light::start`] works out the layout's key, the fingerprint of each note's text and copies the text of the notes whose
/// fingerprint differs from the cache, nothing else; after the first run that is the edited note. The conversion ([`Job::run`], with
/// [`plan::light_hash`]: no attachment read, no diagram drawn) is a task on its own thread with owned data. The vault's answers to the links of a
/// note come in a [`Table`]: what it does not know the worker notes, [`Light::finish`] asks the vault and the note is converted again. A note
/// is converted again only when its own text changed or the pages the links resolve to changed (the cache's key: which notes are chosen and
/// their page names).
#[derive(Default)]
pub struct Light {
    /// the pages (note and page reference) that the cache is valid for
    layout: u64,
    /// `Vault::index_epoch` that the table is valid for
    epoch: u64,
    /// per note: the fingerprint of its text and the hash of its page
    notes: HashMap<PathBuf, (u64, String)>,
    table: Arc<Table>,
    /// how many notes were converted since the start (tests)
    pub converted: usize,
}

impl Light {
    /// The work for the notes whose text is not in the cache, or none when nothing changed. Converts nothing.
    pub fn start(&mut self, vault: &Vault, layout: &Layout) -> Option<Job> {
        let mut pages: Vec<(&PathBuf, String)> = layout.inside.iter().filter_map(|r| layout.refs.get(r).map(|p| (r, p.reference()))).collect();
        pages.sort();
        let key = fingerprint(&pages);
        if key != self.layout {
            self.notes.clear();
            self.layout = key;
            self.table = Arc::default();
        }
        if vault.index_epoch() != self.epoch {
            self.epoch = vault.index_epoch();
            self.table = Arc::default();
        }
        let todo: Vec<Todo> = layout
            .inside
            .iter()
            .filter_map(|rel| {
                let text = &vault.notes.get(rel)?.text;
                let stamp = fingerprint(text.as_str());
                (self.notes.get(rel).is_none_or(|(s, _)| *s != stamp)).then(|| Todo { rel: rel.clone(), stamp, text: text.clone() })
            })
            .collect();
        (!todo.is_empty()).then(|| self.job(todo, vault))
    }

    fn job(&self, todo: Vec<Todo>, vault: &Vault) -> Job {
        Job { todo, table: self.table.clone(), root: vault.root.clone() }
    }

    /// Take what a job made. Whether a note asked what the table did not know: the vault answers (cheap lookups) and the work for those notes
    /// is given back, to run again (`round` counts the runs so far).
    pub fn finish(&mut self, vault: &Vault, layout: &Layout, out: Outcome, round: usize) -> Option<Job> {
        self.converted += out.done.len() + out.retry.len();
        for (rel, stamp, hash) in out.done {
            self.notes.insert(rel, (stamp, hash));
        }
        if out.retry.is_empty() {
            return None;
        }
        if round + 1 >= MAX_ROUNDS {
            for (todo, hash) in out.retry {
                self.notes.insert(todo.rel, (todo.stamp, hash));
            }
            return None;
        }
        let table = Arc::make_mut(&mut self.table);
        let mut oracle = VaultOracle { vault, refs: &layout.refs };
        for miss in out.misses {
            let key = (miss.target, miss.from);
            if miss.file {
                let answer = oracle.file(&key.0, &key.1);
                table.files.insert(key, answer);
            } else {
                let answer = oracle.page(&key.0, &key.1);
                table.pages.insert(key, answer);
            }
        }
        let todo = out.retry.into_iter().map(|(todo, _)| todo).collect();
        Some(self.job(todo, vault))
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
