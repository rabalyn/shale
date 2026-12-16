//! The automatic colours (PPL-007, PPL-008, ADR-0070 section 4): the 12 person notes linked from the most distinct notes dated in the last
//! 90 days each get one palette colour. The count and the choice are pure functions of the notes and of "today" (given, so that no test
//! reads the clock); [`State`] runs them in the background after a change of the vault, at most every 10 minutes, keeps the choice in the cache
//! `.shale/person-colours.json` (never in a note, never synced) and hands the colours to the snapshot every view asks (`snapshot.rs`).
//!
//! A person keeps their palette index while they stay among the 12; a newcomer takes the lowest free index; people with an own colour take
//! no slot; ties go by count, then by name. So a colour changes only when someone enters or leaves the 12.

use super::snapshot::{self, Snapshot};
use super::{is_person, own_of, Mode, Own};
use crate::busy::{Busy, Cancel, LISTED_AFTER};
use crate::vault::{rel_to_string, NoteIndex, Vault};
use crate::vault_state::VaultSettings;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How many days back a note counts (PPL-007).
pub const WINDOW_DAYS: i64 = 90;
/// How many people have an automatic colour: the size of the palette (PPL-006).
pub const SLOTS: usize = 12;
/// How long after a count the next one may start (PPL-008).
pub const RECOUNT_AFTER: Duration = Duration::from_secs(10 * 60);

/// The task of counting (listed in the busy indicator after 2 s, like the learning of the tag words).
pub const PERSON_COLOURS: crate::busy::Key = crate::busy::Key::new("person-colours");

/// The choice of the automatic colours: the vault-relative path of a person note (with `/`) and its palette index (0 to 11).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct Assigned {
    pub people: BTreeMap<String, u8>,
}

impl Assigned {
    /// The palette index of the person note at `rel`.
    pub fn index_of(&self, rel: &Path) -> Option<u8> {
        self.people.get(&rel_to_string(rel)).copied()
    }
}

/// The name of the cache file. The git sync leaves it out by this name (`git::WHOLE_VAULT`): it holds the paths of person notes.
const FILE: &str = "person-colours.json";

/// Where the choice is kept (PPL-008, listed in the data usage as a cache): with the other files of the vault that belong to this device,
/// so outside a vault that another app syncs (NET-016).
pub fn file_in(vault_root: &Path) -> PathBuf {
    crate::device_local::local_dir(vault_root).join(FILE)
}

/// The kept choice; empty when there is none or it cannot be read (the cache is made again).
pub fn load(vault_root: &Path) -> Assigned {
    read(&file_in(vault_root))
}

/// [`load`] without a window, which is what decides where the device's files of a vault are: the file in the vault, else the one below
/// `base` (`device_local::default_base`), where the window keeps it for a vault that another app syncs.
pub(super) fn load_unplaced(vault_root: &Path, base: &Path) -> Assigned {
    let here = file_in(vault_root);
    match crate::git::history::vault_id(vault_root) {
        Some(id) if !here.exists() => read(&base.join(id).join(FILE)),
        _ => read(&here),
    }
}

fn read(file: &Path) -> Assigned {
    crate::fsutil::read_to_string(file).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

pub fn save(vault_root: &Path, a: &Assigned) -> std::io::Result<()> {
    let p = crate::device_local::write_path(vault_root, &file_in(vault_root))?;
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d)?;
    }
    crate::fsutil::write_atomic(&p, serde_json::to_string_pretty(a).unwrap_or_default().as_bytes())
}

/// The order of two people that are linked equally often: by name (the file name without its extension, any case), then by path.
fn name_order(path: &str) -> (String, String) {
    let stem = Path::new(path).file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
    (stem, path.to_string())
}

/// The new choice from the old one and the counts (PPL-007, PPL-008). `counts` holds the people who may have a colour (none with an own
/// colour): the path and the number of distinct notes that link to them. The 12 with the most links (ties by name) are chosen; each who
/// was chosen before keeps the index, each newcomer takes the lowest free one, in the order of the ranking.
pub fn assign(previous: &Assigned, counts: &BTreeMap<String, usize>) -> Assigned {
    let mut ranked: Vec<(&String, usize)> = counts.iter().filter(|(_, c)| **c > 0).map(|(p, c)| (p, *c)).collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| name_order(a.0).cmp(&name_order(b.0))));
    ranked.truncate(SLOTS);
    let mut people = BTreeMap::new();
    let mut used = [false; SLOTS];
    for (path, idx) in &previous.people {
        let i = usize::from(*idx);
        if i < SLOTS && !used[i] && ranked.iter().any(|(p, _)| *p == path) {
            used[i] = true;
            people.insert(path.clone(), *idx);
        }
    }
    for (path, _) in &ranked {
        if people.contains_key(*path) {
            continue;
        }
        if let Some(i) = used.iter().position(|u| !u) {
            used[i] = true;
            people.insert((*path).clone(), i as u8);
        }
    }
    Assigned { people }
}

/// One note of the vault as the count needs it: its index (the `Arc` of the vault's, no text is copied, PERF-044) and its file's
/// modification day, the date of a note that has no `date`.
pub struct InputNote {
    pub(super) path: PathBuf,
    pub(super) note: Arc<NoteIndex>,
    pub(super) modified_day: Option<i64>,
}

/// What the counting job needs of the vault, taken on the main thread.
pub struct Input {
    pub(super) notes: Vec<InputNote>,
    /// the folders of the address books (PPL-001)
    pub(super) books: Vec<String>,
    /// today as a day number (days since 1970-01-01); given, never read from the clock in here
    pub(super) today: i64,
}

/// The day of the modification time `t` as a day number.
fn day_of_time(t: std::time::SystemTime) -> Option<i64> {
    t.duration_since(std::time::UNIX_EPOCH).ok().map(|d| (d.as_secs() / 86_400) as i64)
}

impl Input {
    pub fn of(vault: &Vault, books: &[String], today: i64) -> Input {
        let notes = vault.notes.iter().filter(|(p, _)| !vault.is_shadow_copy(p)).map(|(p, n)| InputNote { path: p.clone(), note: Arc::clone(n), modified_day: vault.file(p).and_then(|f| f.modified).and_then(day_of_time) }).collect();
        Input { notes, books: books.to_vec(), today }
    }
}

/// The date of a note as a day number (PPL-007): the day of its `date` property, else the day of its file's modification time.
fn day_of(n: &InputNote) -> Option<i64> {
    let date = crate::markdown::front_matter_values(&n.note.text).into_iter().find(|(k, _)| k == "date").and_then(|(_, v)| v.into_iter().next());
    date.and_then(|d| d.trim().get(..10).and_then(crate::time::parse_ymd)).or(n.modified_day)
}

/// The new choice from the notes (PPL-007): the number of distinct notes dated in the last 90 days (today included) that link to each person
/// note without an own colour, then [`assign`]. `None` when `cancel` was asked for, looked at between two notes.
pub fn compute(input: &Input, previous: &Assigned, cancel: &Cancel) -> Option<Assigned> {
    // the person notes, and whether each has an own colour
    let mut people: HashMap<&PathBuf, bool> = HashMap::new();
    for n in &input.notes {
        if cancel.is_cancelled() {
            return None;
        }
        if is_person(&n.path, &n.note.text, &input.books) {
            people.insert(&n.path, matches!(own_of(&n.note.text), Own::Is(_)));
        }
    }
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for n in &input.notes {
        if cancel.is_cancelled() {
            return None;
        }
        if !day_of(n).is_some_and(|d| d >= input.today - WINDOW_DAYS && d <= input.today) {
            continue;
        }
        let mut seen: HashSet<&PathBuf> = HashSet::new();
        for target in n.note.resolved.iter().flatten() {
            if *target != n.path && people.get(target) == Some(&false) && seen.insert(target) {
                *counts.entry(rel_to_string(target)).or_default() += 1;
            }
        }
    }
    Some(assign(previous, &counts))
}

/// The running count and the task that keeps it listed (it ends with the job, also when the vault changes and the state is dropped).
struct Counting {
    rx: Receiver<Result<Option<Assigned>, String>>,
    _task: crate::busy::Task,
}

/// What makes the snapshot again when it changes: the vault, its index, the setting, the address books and the choice.
type SnapshotKey = Option<(u64, u64, Mode, Vec<String>, u64)>;

/// The automatic colours of the open vault: the kept choice, the background count, and the snapshot of the colours (PPL-008, PPL-011).
#[derive(Default)]
pub struct State {
    assigned: Assigned,
    /// changes whenever `assigned` does
    assigned_gen: u64,
    job: Option<Counting>,
    /// the vault the choice belongs to
    root: Option<PathBuf>,
    /// the vault generation the last count started for
    generation: u64,
    /// when the last count started
    at: Option<Instant>,
    /// changed, but not saved because the vault has no `.shale/` of its own yet (VAULT-033, #595)
    unsaved: bool,
    /// the key of the snapshot that was set last; `None` before the first frame
    snapshot_key: Option<SnapshotKey>,
}

impl State {
    pub fn new() -> State {
        State::default()
    }

    /// A state that already has this choice (for the tests of the views, which need an automatic colour without a count).
    #[cfg(test)]
    pub(super) fn with_assigned(assigned: Assigned) -> State {
        State { assigned, assigned_gen: 1, ..State::default() }
    }

    /// The cache was deleted: forget the choice, so that it is counted again at once (the colours change only for what the count finds new).
    pub fn forget(&mut self) {
        self.assigned = Assigned::default();
        self.assigned_gen += 1;
        self.generation = u64::MAX;
        self.at = None;
        self.unsaved = false;
    }

    /// The entries follow a rename or move done in Shale (PPL-008): `remap` gives the new path of a path that moved (a folder moves its notes
    /// with it). A rename done outside Shale is a new person.
    pub fn moved(&mut self, remap: impl Fn(&Path) -> Option<PathBuf>) -> bool {
        let mut changed = false;
        let mut people = BTreeMap::new();
        for (key, idx) in &self.assigned.people {
            match remap(Path::new(key)) {
                Some(to) => {
                    people.insert(rel_to_string(&to), *idx);
                    changed = true;
                }
                None => {
                    people.insert(key.clone(), *idx);
                }
            }
        }
        if changed {
            self.assigned.people = people;
            self.assigned_gen += 1;
            self.unsaved = true;
        }
        changed
    }

    /// Whether the vault changed since the last count started and the last count is old enough (or there was none): the next `tick` starts one.
    pub(super) fn due_at(&self, vault_generation: u64, now: Instant) -> bool {
        self.job.is_none() && vault_generation != self.generation && self.at.is_none_or(|t| now.duration_since(t) > RECOUNT_AFTER)
    }

    /// Whether a count runs or the next frame starts one (a vault not seen yet): the cache file may still be written (DEV-041).
    #[cfg(test)]
    pub(crate) fn pending(&self, vault: Option<&Vault>, mode: Mode) -> bool {
        mode == Mode::Auto && (self.job.is_some() || vault.is_some_and(|v| self.root.as_deref() != Some(v.root.as_path()) || self.due_at(v.generation, Instant::now())))
    }

    /// Keep the choice in the vault: only when the vault has a `.shale/` of its own, so that opening a folder as a vault writes nothing into it
    /// (VAULT-033, #595); until then it stays in memory and the next tick after the folder is there saves it.
    fn keep(&mut self, root: &Path, problems: &mut Vec<String>) {
        if !root.join(".shale").is_dir() {
            self.unsaved = true;
            return;
        }
        self.unsaved = false;
        if let Err(e) = save(root, &self.assigned) {
            problems.push(format!("Could not save the person colours: {e}"));
        }
    }

    /// One step of the counting: take in the result of a finished count, load the cache of a vault not seen yet, save, and start a count when
    /// the vault changed and the last one is old enough (PPL-008). `now` and `today` are given. What went wrong is returned, for the person to see.
    pub fn tick(&mut self, vault: Option<&Vault>, mode: Mode, books: &[String], busy: &Busy, now: Instant, today: i64) -> Vec<String> {
        let mut problems = Vec::new();
        if let Some(c) = &self.job {
            match c.rx.try_recv() {
                Ok(Err(e)) => {
                    self.job = None;
                    problems.push(format!("Counting the people for their colours failed: {e}"));
                }
                // cancelled: nothing changes, and it is counted again after the next change of the vault
                Ok(Ok(None)) | Err(std::sync::mpsc::TryRecvError::Disconnected) => self.job = None,
                Ok(Ok(Some(a))) => {
                    self.job = None;
                    if a != self.assigned {
                        self.assigned = a;
                        self.assigned_gen += 1;
                        self.unsaved = true;
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }
        let Some(v) = vault else { return problems };
        if self.root.as_deref() != Some(v.root.as_path()) {
            // another vault: start with what was kept there before
            self.root = Some(v.root.clone());
            self.assigned = load(&v.root);
            self.assigned_gen += 1;
            self.unsaved = false;
            self.generation = u64::MAX;
            self.at = None;
        }
        if self.unsaved {
            self.keep(&v.root, &mut problems);
        }
        if mode == Mode::Auto && self.due_at(v.generation, now) {
            if let Some(mut task) = busy.begin_listed_after(PERSON_COLOURS, "Counting who is linked most…", LISTED_AFTER) {
                let cancel = task.cancellable();
                self.generation = v.generation;
                self.at = Some(now);
                let input = Input::of(v, books, today);
                let previous = self.assigned.clone();
                self.job = Some(Counting { rx: crate::jobs::spawn(move || compute(&input, &previous, &cancel), crate::jobs::wake_window), _task: task });
            }
        }
        problems
    }

    /// Make the snapshot of the colours again when what it depends on changed (PPL-011: `off` gives none, `set` no automatic colours).
    pub fn refresh(&mut self, vault: Option<&Vault>, mode: Mode, books: &[String]) {
        let key: SnapshotKey = vault.map(|v| (v.uid, v.index_epoch(), mode, books.to_vec(), self.assigned_gen));
        if self.snapshot_key.as_ref() == Some(&key) {
            return;
        }
        let s = match vault {
            Some(v) => Snapshot::build(v, books, mode, &self.assigned),
            None => Snapshot::default(),
        };
        snapshot::set(Arc::new(s));
        self.snapshot_key = Some(key);
    }

    /// One frame of the window: count (in the background), save, and keep the snapshot current. What went wrong is returned.
    pub fn frame(&mut self, vault: Option<&Vault>, settings: &VaultSettings, busy: &Busy) -> Vec<String> {
        let (mode, books) = (settings.person_colours, settings.book_folders());
        let today = crate::time::now().div_euclid(86_400);
        let problems = self.tick(vault, mode, &books, busy, Instant::now(), today);
        self.refresh(vault, mode, &books);
        problems
    }
}

#[cfg(test)]
#[path = "auto_tests.rs"]
mod tests;
