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
use crate::fsutil::{replace_if_unchanged_in, Replaced};
use crate::git::{TreeGuard, TreeLock};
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

/// The choice kept for the vault; empty when there is none or it cannot be read (the cache is made again).
#[cfg(test)]
pub fn load(vault_root: &Path) -> Assigned {
    parse(read(&file_in(vault_root)).as_deref())
}

/// The choice that a command without a window finds. The window is what decides where the device's files of a vault are: the file in the
/// vault, else the one below `base` (`device_local::default_base`), where the window keeps it for a vault that another app syncs.
pub(super) fn load_unplaced(vault_root: &Path, base: &Path) -> Assigned {
    let here = file_in(vault_root);
    let found = match crate::git::history::vault_id(vault_root) {
        Some(id) if !here.exists() => read(&base.join(id).join(FILE)),
        _ => read(&here),
    };
    parse(found.as_deref())
}

/// The bytes of the cache file `file`; `None` when there is none or it cannot be read.
fn read(file: &Path) -> Option<Vec<u8>> {
    crate::fsutil::read(file).ok()
}

/// The choice in the bytes of the cache; empty for none and for bytes that make no sense.
fn parse(bytes: Option<&[u8]>) -> Assigned {
    bytes.and_then(|b| serde_json::from_slice(b).ok()).unwrap_or_default()
}

/// How a [`save`] ended, with the bytes that are in the file now.
enum Saved {
    /// the choice is in the file
    Written(Vec<u8>),
    /// another program (a second window of Shale) wrote the file after it was read: its bytes stay, the choice was not written
    Theirs(Vec<u8>),
    /// another program changed the file after it was read, and it was gone before its bytes could be looked at: there is no file now
    Gone,
}

/// What another program left at `p`, the path of the cache, after a checked write found the file changed.
fn left_by_others(p: &Path) -> std::io::Result<Saved> {
    match crate::fsutil::read(p) {
        Ok(bytes) => Ok(Saved::Theirs(bytes)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Saved::Gone),
        Err(e) => Err(e),
    }
}

/// Write the choice `a` for the vault at `vault_root`, under the lock `held` of that vault (SYNC-145), and only when the file still holds
/// `seen`, the bytes that were read or written last (`None`: there was no file); a file that was deleted meanwhile is written anew. The path is worked out here, so under the lock.
/// A version that the checked write set aside under a hidden name is removed: this is a cache with the names of people, which is counted
/// again, and the sweep would make a conflict copy of it.
fn save(held: &TreeGuard, vault_root: &Path, a: &Assigned, seen: Option<&[u8]>) -> std::io::Result<Saved> {
    held.covers(vault_root)?;
    let p = crate::device_local::write_path(vault_root, &file_in(vault_root))?;
    let folder = p.parent().unwrap_or(vault_root);
    crate::fsutil::make_dirs_for(vault_root, folder)?;
    // (a vault that another app syncs has its device files outside, in a folder of Shale's own, NET-016)
    let root = if p.starts_with(vault_root) { vault_root } else { folder };
    let bytes = serde_json::to_vec_pretty(a).map_err(std::io::Error::other)?;
    match replace_if_unchanged_in(root, &p, seen, &bytes)? {
        Replaced::Done => Ok(Saved::Written(bytes)),
        Replaced::Swapped { theirs } => {
            std::fs::remove_file(theirs)?;
            Ok(Saved::Written(bytes))
        }
        Replaced::Changed { kept } => {
            if let Some(k) = kept {
                std::fs::remove_file(k)?;
            }
            left_by_others(&p)
        }
    }
}

/// [`save`] for a test that has no window: `a` is kept for the vault, whatever was there.
#[cfg(test)]
pub fn save_choice(vault_root: &Path, a: &Assigned) {
    let held = crate::git::TreeLock::default().hold();
    let seen = read(&file_in(vault_root));
    assert!(matches!(save(&held, vault_root, a, seen.as_deref()), Ok(Saved::Written(_))), "the choice is written");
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
    /// changed, but not saved yet: the vault has no `.shale/` of its own (VAULT-033, #595), or somebody else has its lock (SYNC-145)
    unsaved: bool,
    /// the bytes of the cache file as they were read or written last: what a save compares with (`None`: no file)
    on_disk: Option<Vec<u8>>,
    /// the message of the last save that failed, told once and not again with every change; none after a save that worked
    told: Option<String>,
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
        self.on_disk = None;
    }

    /// The entries follow a rename or move done in Shale (PPL-008): `remap` gives the new path of a path that moved (a folder moves its notes
    /// with it). A rename done outside Shale is a new person. A count that runs has the old paths: it is dropped and started again with the
    /// next tick, so that its result never brings an old path back into the cache.
    pub fn moved(&mut self, remap: impl Fn(&Path) -> Option<PathBuf>) -> bool {
        if self.job.take().is_some() {
            self.generation = u64::MAX;
            self.at = None;
        }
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

    /// Whether a count runs or the next frame starts one (a vault not seen yet), or a choice waits for the lock to be written into the vault's `.shale/` folder: the cache
    /// file may still be written (DEV-041).
    #[cfg(test)]
    pub(crate) fn pending(&self, vault: Option<&Vault>, mode: Mode) -> bool {
        let waits_to_be_written = || self.unsaved && vault.is_some_and(|v| self.root.as_deref() == Some(v.root.as_path()) && v.root.join(".shale").is_dir());
        mode == Mode::Auto && (self.job.is_some() || vault.is_some_and(|v| self.root.as_deref() != Some(v.root.as_path()) || self.due_at(v.generation, Instant::now())) || waits_to_be_written())
    }

    /// Keep the choice in the vault: only when the vault has a `.shale/` of its own, so that opening a folder as a vault writes nothing into it
    /// (VAULT-033, #595), and only under the lock of that vault, which is tried once and never waited for (SYNC-145). Until then the choice
    /// stays in memory, and a later tick saves it. When another program wrote the file meanwhile, its choice is taken over, so that two
    /// windows on one vault show the same colours; a file that makes no sense is replaced with the next tick.
    fn keep(&mut self, root: &Path, tree: &TreeLock, problems: &mut Vec<String>) {
        let has_folder = || root.join(".shale").is_dir();
        if !has_folder() {
            return;
        }
        let Some(held) = tree.try_hold_for(root) else { return };
        // (looked at again under the lock: a sync may have changed the folder)
        if !has_folder() {
            return;
        }
        self.unsaved = false;
        let outcome = save(&held, root, &self.assigned, self.on_disk.as_deref());
        problems.extend(self.saved(outcome));
    }

    /// Take in how a save ended. A failure is returned for the person to see, but the same one only once until a save works again.
    fn saved(&mut self, outcome: std::io::Result<Saved>) -> Option<String> {
        match outcome {
            Ok(Saved::Written(bytes)) => {
                self.on_disk = Some(bytes);
                self.told = None;
            }
            // no file now: the next tick writes it
            Ok(Saved::Gone) => {
                self.on_disk = None;
                self.unsaved = true;
            }
            Ok(Saved::Theirs(bytes)) => {
                match serde_json::from_slice::<Assigned>(&bytes) {
                    Ok(theirs) if theirs != self.assigned => {
                        self.assigned = theirs;
                        self.assigned_gen += 1;
                    }
                    Ok(_) => {}
                    Err(_) => self.unsaved = true,
                }
                self.on_disk = Some(bytes);
            }
            Err(e) => {
                let message = format!("Could not save the person colours: {e}");
                if self.told.as_ref() != Some(&message) {
                    self.told = Some(message.clone());
                    return Some(message);
                }
            }
        }
        None
    }

    /// One step of the counting: take in the result of a finished count, load the cache of a vault not seen yet, save, and start a count when
    /// the vault changed and the last one is old enough (PPL-008). `tree` is the lock of the open vault; `now` and `today` are given. What went
    /// wrong is returned, for the person to see.
    pub fn tick(&mut self, vault: Option<(&Vault, &TreeLock)>, mode: Mode, books: &[String], busy: &Busy, now: Instant, today: i64) -> Vec<String> {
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
        let Some((v, tree)) = vault else { return problems };
        if self.root.as_deref() != Some(v.root.as_path()) {
            // another vault: start with what was kept there before; a count of the vault that was left is dropped, its people are not of this one
            self.job = None;
            self.root = Some(v.root.clone());
            self.on_disk = read(&file_in(&v.root));
            self.told = None;
            self.assigned = parse(self.on_disk.as_deref());
            self.assigned_gen += 1;
            self.unsaved = false;
            self.generation = u64::MAX;
            self.at = None;
        }
        if self.unsaved {
            self.keep(&v.root, tree, &mut problems);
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

    /// One frame of the window: count (in the background), save under the lock `tree` of the open vault, and keep the snapshot current. What went
    /// wrong is returned.
    pub fn frame(&mut self, vault: Option<&Vault>, tree: &TreeLock, settings: &VaultSettings, busy: &Busy) -> Vec<String> {
        let (mode, books) = (settings.person_colours, settings.book_folders());
        let today = crate::time::now().div_euclid(86_400);
        let problems = self.tick(vault.map(|v| (v, tree)), mode, &books, busy, Instant::now(), today);
        self.refresh(vault, mode, &books);
        problems
    }
}

#[cfg(test)]
#[path = "auto_tests.rs"]
mod tests;
