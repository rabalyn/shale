//! The trail of changes to private notes that are not synced (SYNC-215 to SYNC-226, ADR-0084):
//! which device changed a note and on which day, encrypted. **It never changes, copies or moves a
//! note**, and nothing in it can hold a note's text or name.

mod code;
mod format;
mod keep;
mod keys;
mod merge;
mod scan;
mod store;
#[cfg(test)]
mod tests;

pub use code::CodeError;
pub use keep::Kept;
pub use merge::Verdict;

use crate::git::{Git, TreeLock};
use crate::secret::Secret;
use format::{Kind, Record, Trail};
use keys::Keys;
use std::path::{Path, PathBuf};
use store::{Local, Own};
use zeroize::Zeroizing;

/// What a sync did with the trail.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Done {
    /// The key is older than the newest one: nothing was written (SYNC-217).
    pub stale: bool,
    /// Notes that are not listed because they are too big or too many.
    pub left_out: usize,
    /// This device's file in the vault was written.
    pub wrote: bool,
}

const NOT_A_KEY: &str = "The kept key of the private notes' trail is not a key";
const NO_ID: &str = "The vault has no ID";

/// The code to type into another device (SYNC-216, **Show the code**).
pub fn shown_code(vault: &Path) -> Result<Option<Zeroizing<String>>, String> {
    Ok(code_of(vault)?.map(|c| Zeroizing::new(c.expose().to_string())))
}

/// Today, as the records count days.
pub fn today() -> u16 {
    u16::try_from(crate::time::now().div_euclid(86_400)).unwrap_or(0)
}

/// Where this vault's things are outside of it.
struct Place {
    id: String,
    keys: PathBuf,
    state: PathBuf,
}

impl Place {
    fn of(id: String, vault: &Path) -> Place {
        Place { keys: store::key_dir(&id), state: store::state_dir(&id, vault), id }
    }

    /// None: the vault has no ID, so no key was ever kept for it.
    fn existing(vault: &Path) -> Option<Place> {
        crate::git::history::vault_id(vault).map(|id| Place::of(id, vault))
    }
}

fn keys_of(code: &str) -> Result<Keys, CodeError> {
    let key = code::read(code)?;
    Ok(Keys::new(&key))
}

/// The code this device keeps for the vault; none: it takes no part. The keyring is asked only for
/// a vault that was switched on here (SYNC-215: off by default).
pub fn code_of(vault: &Path) -> Result<Option<Secret>, String> {
    match Place::existing(vault).filter(|p| p.keys.is_dir()) {
        Some(p) => keep::load(&p.id, &p.keys),
        None => Ok(None),
    }
}

/// Adds what changed since the last look to this device's file (SYNC-220). Called by a sync before
/// it commits; the tree lock is held for the write only. Without a key nothing happens.
pub fn record(git: &Git, vault: &Path, computer: &str, tree: &TreeLock) -> Result<Done, String> {
    let Some(code) = code_of(vault)? else { return Ok(Done::default()) };
    let dir = Place::existing(vault).ok_or(NO_ID)?.state;
    let keys = keys_of(code.expose()).map_err(|_| NOT_A_KEY.to_string())?;
    let folder = store::read(vault, &keys)?;
    let mut local = Local::load(&dir)?;
    let kept = local.clone();
    local.take(keys.id());
    let generation = folder.generation_of(keys.id()).unwrap_or(0).max(local.generation).max(1);
    if folder.newest() > generation {
        return Ok(Done { stale: true, left_out: 0, wrote: false });
    }
    let (expected, written_generation, mut trail) = own_trail(vault, &keys, &mut local)?;
    let scan = scan::scan(git, vault, &keys, &local.seen)?;
    let left_out = scan.left_out;
    let today = today();
    let (records, seen) = scan::changes(vault, &local.seen, scan, today);
    let added = append(&mut trail.records, records);
    local.generation = generation;
    local.seen = seen;
    let wrote = added || written_generation != Some(generation) || trail.computer != computer;
    if wrote {
        merge::trim(&mut trail.records, today);
        trail.computer = computer.to_string();
        let bytes = format::encode(&keys, &local.device, generation, &trail)?;
        store::write_own(&tree.hold(), vault, &local.device, expected.as_deref(), &bytes)?;
    }
    // (kept only after the file is written: what a failed write did not take in is found again)
    if local != kept {
        local.save(&dir)?;
    }
    Ok(Done { stale: false, left_out, wrote })
}

/// The bytes the checked replace expects, the generation and the content of this device's file.
type OwnFile = (Option<Vec<u8>>, Option<u32>, Trail);

/// This device's file: what the checked replace expects, its generation and its content. A device
/// without an ID gets one, and so does one whose file does not open: that file is left (SYNC-217).
/// Without a file of its own, what it saw before counts for nothing.
fn own_trail(vault: &Path, keys: &Keys, local: &mut Local) -> Result<OwnFile, String> {
    let found = if local.device.is_empty() { None } else { Some(store::own(vault, keys, &local.device)?) };
    match found {
        Some(Own::Is(bytes, head, trail)) => return Ok((Some(bytes), Some(head.generation), trail)),
        // no ID yet, or a file that does not open: that one is left
        None => local.renew()?,
        Some(Own::Closed(why)) => {
            tracing::warn!("this device's list of private notes does not open ({why:?}); it is left and a new one is started");
            local.renew()?;
        }
        Some(Own::None) => {}
    }
    // the new file holds nothing: every note gets its first entry again
    local.seen.clear();
    Ok((None, None, Trail::default()))
}

/// Appends the records that are not the last one of their note already (a state that was not kept
/// after a write would find them again). Whether any was added.
fn append(records: &mut Vec<Record>, new: Vec<Record>) -> bool {
    let before = records.len();
    let last: std::collections::HashMap<keys::Id, &Record> = records.iter().map(|r| (r.note, r)).collect();
    let new: Vec<Record> = new.into_iter().filter(|r| last.get(&r.note) != Some(&r)).collect();
    records.extend(new);
    records.len() > before
}

/// Why a typed code was not taken.
#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    Code(CodeError),
    /// It opens none of the files that are there (SYNC-217).
    WrongKey,
    Failed(String),
}

/// A typed code, for this device: checked against the files that are there, then kept.
pub fn adopt(vault: &Path, typed: &str, tree: &TreeLock) -> Result<Kept, Refused> {
    let key = code::read(typed).map_err(Refused::Code)?;
    let keys = Keys::new(&key);
    let id = crate::git::history::ensure_vault_id(vault).map_err(Refused::Failed)?;
    let folder = store::read(vault, &keys).map_err(Refused::Failed)?;
    let generation = match folder.generation_of(keys.id()) {
        Some(g) => g,
        None if folder.headers.is_empty() => 1,
        None => return Err(Refused::WrongKey),
    };
    take_key(&Place::of(id, vault), vault, &code::show(&key), &keys, generation, tree).map_err(Refused::Failed)
}

/// Makes a new key: the first one, a new one, or one to start again (SYNC-216, SYNC-217). Gives the
/// code to show.
pub fn create(vault: &Path, tree: &TreeLock) -> Result<(Zeroizing<String>, Kept), String> {
    let id = crate::git::history::ensure_vault_id(vault)?;
    let mut key = Zeroizing::new([0u8; code::KEY_BYTES]);
    let random = Zeroizing::new(crate::random::random_bytes(code::KEY_BYTES)?);
    key.copy_from_slice(&random);
    let keys = Keys::new(&key);
    let folder = store::read(vault, &keys)?;
    let text = code::show(&key);
    let kept = take_key(&Place::of(id, vault), vault, &text, &keys, folder.newest().saturating_add(1), tree)?;
    Ok((text, kept))
}

/// Keeps a key for this device. When it had another one, its own file is written anew under the new
/// key, empty, and every note is seen for the first time again: IDs and values are those of a key.
///
/// Whatever stops this half way heals at the next look (SYNC-217): the state names the key it
/// belongs to and is saved first, so the state of a key that was not kept counts for nothing; the
/// file is written only once its key is kept, and a file that is left under the old key is one
/// that does not open.
fn take_key(place: &Place, vault: &Path, code: &str, keys: &Keys, generation: u32, tree: &TreeLock) -> Result<Kept, String> {
    let mut local = Local::load(&place.state)?;
    let old = keep::load(&place.id, &place.keys)?.and_then(|c| keys_of(c.expose()).ok()).filter(|old| old.id() != keys.id());
    local.take(keys.id());
    local.generation = generation;
    local.save(&place.state)?;
    let kept = keep::save(&place.id, &place.keys, code)?;
    if let Some(old) = old {
        // (the key is kept by now: a failure here must not hide its code from the person)
        if let Err(e) = start_own_anew(vault, &old, keys, &local.device, generation, tree) {
            tracing::warn!("this device's list of private notes stays under the old key: {e}");
        }
    }
    Ok(kept)
}

/// Writes this device's file, which opens with `old`, empty under `keys`.
fn start_own_anew(vault: &Path, old: &Keys, keys: &Keys, device: &str, generation: u32, tree: &TreeLock) -> Result<(), String> {
    if device.is_empty() {
        return Ok(());
    }
    let Own::Is(bytes, _, trail) = store::own(vault, old, device)? else { return Ok(()) };
    let empty = Trail { computer: trail.computer, records: Vec::new() };
    let new = format::encode(keys, device, generation, &empty)?;
    store::write_own(&tree.hold(), vault, device, Some(&bytes), &new)
}

/// **Stop on this device**: forgets the key; with `remove_list` also deletes this device's own file
/// (SYNC-224).
pub fn stop(vault: &Path, tree: &TreeLock, remove_list: bool) -> Result<(), String> {
    let Some(place) = Place::existing(vault) else { return Ok(()) };
    if remove_list {
        let mut local = Local::load(&place.state)?;
        if !local.device.is_empty() {
            store::delete_own(&tree.hold(), vault, &local.device)?;
            local.seen.clear();
            local.save(&place.state)?;
        }
    }
    keep::forget(&place.id, &place.keys)
}

/// One record as the person sees it.
#[derive(Debug, PartialEq, Eq)]
pub struct Line {
    pub computer: String,
    pub day: u16,
    pub deleted: bool,
    pub renamed: bool,
    pub first: bool,
}

/// What the trail says about one note (SYNC-223).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct View {
    /// The newest first.
    pub lines: Vec<Line>,
    /// (computer, how this device stands against it), for each other device that knows the note.
    pub others: Vec<(String, Verdict)>,
}

/// The files read once, to say things about many notes.
pub struct Reading {
    keys: Keys,
    device: String,
    devices: std::collections::BTreeMap<String, (Trail, merge::Index)>,
    books: Vec<String>,
}

impl Reading {
    /// None: this device takes no part.
    pub fn open(vault: &Path) -> Result<Option<Reading>, String> {
        let Some(code) = code_of(vault)? else { return Ok(None) };
        let dir = Place::existing(vault).ok_or(NO_ID)?.state;
        let keys = keys_of(code.expose()).map_err(|_| NOT_A_KEY.to_string())?;
        let files = store::read(vault, &keys)?.files.into_iter().map(|(d, _, t)| (d, t)).collect();
        let devices = merge::union(files)
            .into_iter()
            .map(|(d, t)| {
                let index = merge::Index::new(&t.records);
                (d, (t, index))
            })
            .collect();
        Ok(Some(Reading { device: Local::load(&dir)?.device, devices, books: scan::books(vault), keys }))
    }

    /// What is said about the note `rel` with the text `text` (none: it is not there).
    pub fn view(&self, rel: &Path, text: Option<&[u8]>) -> View {
        let note = self.keys.note_id(rel);
        let book = self.books.iter().find(|b| crate::people::books::in_books(rel, std::slice::from_ref(b)));
        let source = text.and_then(|t| scan::number(&String::from_utf8_lossy(t))).zip(book).map(|(n, b)| self.keys.source_id(b, &n));
        let here = text.map(|t| self.keys.version(t));
        let own = self.devices.get(&self.device);
        let mine = own.map(|(t, i)| i.of_note(&t.records, note, source)).unwrap_or_default();
        let mut view = View::default();
        for (device, (trail, index)) in &self.devices {
            let records = index.of_note(&trail.records, note, source);
            view.lines.extend(records.iter().map(|r| Line { computer: trail.computer.clone(), day: r.day, deleted: r.kind == Kind::Deleted, renamed: r.kind == Kind::Renamed, first: r.kind == Kind::FirstSeen }));
            if *device != self.device {
                view.others.extend(merge::verdict(here, &mine, &records).map(|v| (trail.computer.clone(), v)));
            }
        }
        view.lines.sort_by(|a, b| b.day.cmp(&a.day).then_with(|| a.computer.cmp(&b.computer)));
        view
    }

    /// How many notes other devices list that are neither here nor renamed to one that is.
    fn elsewhere(&self, here: &std::collections::HashSet<keys::Id>) -> usize {
        let records = || self.devices.iter().filter(|(d, _)| **d != self.device).flat_map(|(_, (t, _))| &t.records);
        let renamed: std::collections::HashSet<_> = records().filter_map(|r| r.earlier).collect();
        records().map(|r| r.note).filter(|n| !here.contains(n) && !renamed.contains(n)).collect::<std::collections::HashSet<_>>().len()
    }
}

/// How this vault stands on this device.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub on: bool,
    /// Another device made a newer key: this one writes nothing until it has it (SYNC-217).
    pub newer_key: bool,
    /// There are files of the trail in the vault, this device's or another's.
    pub files: bool,
}

pub fn status(vault: &Path) -> Result<Status, String> {
    let files = std::fs::read_dir(store::folder(vault)).is_ok_and(|d| d.flatten().any(|e| e.file_name().to_str().and_then(crate::git::trail_file::device_of).is_some()));
    let Some(code) = code_of(vault)? else { return Ok(Status { on: false, newer_key: false, files }) };
    let keys = keys_of(code.expose()).map_err(|_| NOT_A_KEY.to_string())?;
    let folder = store::read(vault, &keys)?;
    let dir = Place::existing(vault).ok_or(NO_ID)?.state;
    let local = Local::load(&dir)?;
    let own = if local.key == Some(keys.id()) { local.generation } else { 0 };
    let generation = folder.generation_of(keys.id()).unwrap_or(0).max(own).max(1);
    Ok(Status { on: true, newer_key: folder.newest() > generation, files })
}

/// The notes of this device that another one has differently (SYNC-223).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Differing {
    /// (path, computer, newer there or just different).
    pub notes: Vec<(PathBuf, String, Verdict)>,
    /// Notes other devices list that are not here: they cannot be named.
    pub elsewhere: usize,
}

/// None: this device takes no part.
pub fn differing(vault: &Path) -> Result<Option<Differing>, String> {
    let Some(reading) = Reading::open(vault)? else { return Ok(None) };
    let dir = Place::existing(vault).ok_or(NO_ID)?.state;
    let seen = Local::load(&dir)?.seen;
    let mut out = Differing::default();
    // (a key is not always the path's text: a name that is not UTF-8 is kept as its bytes)
    for rel in seen.keys().filter_map(|k| crate::git::names::path_of_key(k)) {
        let Ok(text) = crate::fsutil::read(vault.join(&rel)) else { continue };
        let others = reading.view(&rel, Some(&text)).others;
        out.notes.extend(others.into_iter().filter(|(_, v)| matches!(v, Verdict::Theirs | Verdict::Differ)).map(|(computer, v)| (rel.clone(), computer, v)));
    }
    let here: std::collections::HashSet<_> = seen.values().map(|s| s.note).collect();
    out.elsewhere = reading.elsewhere(&here);
    Ok(Some(out))
}
