//! Calendar sources (local .ics files and the calendars of add-ons such as CalDAV), their loaded events, background
//! refresh of remote calendars, and sample events for trying the views out.

use crate::busy::{Busy, Job as BusyJob, Key, LISTED_AFTER};
use crate::calendar::ics::{self, Event};
use crate::git::TreeGuard;
use crate::http_curl;
use crate::i18n::tr;
use crate::time::{self as t, days_from_civil};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::TryRecvError;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

#[derive(Serialize, Deserialize, Clone, PartialEq)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum SourceKind {
    /// an .ics file on this computer
    Local { file: PathBuf },
    /// a calendar on a CalDAV server, as the settings of Shale before the CalDAV add-on held it (EXT-196, EXT-199). Shale has no client of its own for it any
    /// more: it is moved to the add-on at the start (`app/migrate_caldav.rs`) and until then it says so (`unavailable`). The record stays so that an old
    /// settings file is read, and the move can read it. (The password is kept in the system keyring when there is one; see `secrets`.)
    Caldav { url: String, username: String, password: crate::secret::Secret },
    /// a calendar that an add-on offers (EXT-195): `addon` is its id, `account` the id of the add-on's account (its server and login are the
    /// account's, EXT-194) and `collection` the add-on's own id for the calendar. Which events it has is the add-on's; the store loads it by a
    /// `sync` of the collection and writes it by `put` and `delete`.
    Addon { addon: String, account: String, collection: String },
}

impl std::fmt::Debug for SourceKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SourceKind::Local { file } => f.debug_struct("Local").field("file", file).finish(),
            SourceKind::Caldav { url, username, password } => f.debug_struct("Caldav").field("url", url).field("username", username).field("password", &http_curl::redacted(password.expose())).finish(),
            SourceKind::Addon { addon, account, collection } => f.debug_struct("Addon").field("addon", addon).field("account", account).field("collection", collection).finish(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct CalendarSource {
    pub id: String,
    pub name: String,
    /// "#rrggbb"
    pub color: String,
    pub enabled: bool,
    /// CalDAV: load the calendar again every this many minutes (0 = only on start / by hand)
    #[serde(default = "default_sync")]
    pub sync_minutes: u32,
    #[serde(flatten)]
    pub kind: SourceKind,
}

/// Auto-sync interval for new CalDAV calendars, in minutes.
pub const DEFAULT_SYNC_MINUTES: u32 = 15;

fn default_sync() -> u32 {
    DEFAULT_SYNC_MINUTES
}

/// A background save or delete. Holds the result once it is done: Ok(message) or Err(reason).
pub type Job = Arc<Mutex<Option<Result<String, String>>>>;

/// Take the result of a finished job.
pub fn job_result(j: &Job) -> Option<Result<String, String>> {
    j.lock().unwrap().take()
}

fn run_job(f: impl FnOnce() -> Result<String, String> + Send + 'static, ctx: Option<eframe::egui::Context>) -> Job {
    let job: Job = Arc::new(Mutex::new(None));
    let j2 = job.clone();
    // the job records in the dispatcher of whoever started it (DEV-026, DEV-028)
    let dispatch = tracing::dispatcher::get_default(|d| d.clone());
    crate::jobs::run(
        move || tracing::dispatcher::with_default(&dispatch, f),
        move |r| {
            *j2.lock().unwrap() = Some(r.and_then(|r| r));
            if let Some(c) = ctx {
                c.request_repaint();
            }
        },
    );
    job
}

mod backend;
#[cfg(test)]
mod drive_tests;
mod reschedule;
#[cfg(test)]
mod reschedule_tests;
#[cfg(test)]
pub(crate) use backend::fake;
pub use backend::{AddonCall, AddonLink, CalendarAccount, Offered, Synced, Unavailable, STOPPED};
pub use reschedule::{Scope, UndoStep};

/// What a started job stands for until it has ended (CAL-040).
enum Pending {
    /// a move or resize: when it worked it can be undone
    Step(UndoStep),
    /// an undo: when it failed it can be tried again
    Undone(UndoStep),
}

/// A new server address / version tag for the event with this uid, learned from a write.
type Fix = (String, String, String, Option<String>);

/// The result of loading one CalDAV calendar.
#[derive(Debug)]
pub(crate) struct Loaded {
    /// None: unchanged since the last load
    pub(crate) events: Option<Vec<Event>>,
    tag: Option<String>,
    read_only: Option<bool>,
}

/// The job of a look for calendars: what the add-on offers, or why it cannot.
type FindJob = BusyJob<Result<Vec<Offered>, String>>;
/// Where a calendar's events are loaded from and written to (EXT-195): one backend for each kind of source.
type Target = Arc<dyn backend::CalendarBackend>;

fn local_read(file: &std::path::Path) -> Result<Vec<Event>, String> {
    match ics::read_file(file) {
        Ok(t) => Ok(ics::parse_ics(&t)),
        Err(_) if !file.exists() => Ok(vec![]),
        Err(e) => Err(format!("could not read {}: {e}", file.display())),
    }
}

/// A local calendar file as one read saw it: its bytes (`None`: there is no file), the events, and the other lines it holds (tasks, properties of another program, CAL-012).
struct FileRead {
    bytes: Option<Vec<u8>>,
    events: Vec<Event>,
    other: Vec<String>,
}

/// [`local_read`] for a read that is followed by a write, in one read for the events and the other lines (#1433): a file over the cap (SEC-059) is refused before it is read, and a file with more events than Shale reads is an error, so the next
/// save never drops the events above the limit (CAL-053). A file that cannot be read, or is no text, is an error and is not written over; no file is an empty calendar.
fn local_read_all(file: &std::path::Path) -> Result<FileRead, String> {
    let bytes = match crate::limits::read_capped(file, crate::limits::MAX_ICS_FILE_BYTES as u64) {
        Ok(bytes) => Some(bytes),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("could not read {}: {e}", file.display())),
    };
    let text = match &bytes {
        Some(b) => String::from_utf8(b.clone()).map_err(|_| format!("could not read {}: it is not valid UTF-8 text", file.display()))?,
        None => String::new(),
    };
    let events = ics::parse_ics(&text);
    let in_file = text.lines().filter(|l| l.trim().eq_ignore_ascii_case("BEGIN:VEVENT")).count();
    if events.len() >= ics::MAX_ICS_EVENTS && in_file > events.len() {
        return Err(format!("{} holds more events than Shale reads ({}), so it is not changed", file.display(), ics::MAX_ICS_EVENTS));
    }
    let other = ics::parse_calendar(&text).other;
    Ok(FileRead { bytes, events, other })
}

/// The one lock of a calendar file (CAL-053): a change reads the file, changes the events and writes it back, and each one runs on a thread of its own, so two
/// at a time would lose one of them.
fn file_lock(file: &std::path::Path) -> Arc<Mutex<()>> {
    static LOCKS: Mutex<Vec<(PathBuf, Arc<Mutex<()>>)>> = Mutex::new(Vec::new());
    let key = crate::fsutil::plain_path(file.to_path_buf());
    let mut all = LOCKS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, lock)) = all.iter().find(|(k, _)| *k == key) {
        return lock.clone();
    }
    let lock = Arc::new(Mutex::new(()));
    all.push((key, lock.clone()));
    lock
}

/// Whether a calendar file lies in the vault, which the sync and the window's saves share the tree lock of (SYNC-013).
fn in_vault(file: &std::path::Path, vault: Option<&std::path::Path>) -> bool {
    // (a file that a link outside the vault leads into it is in it too)
    vault.is_some_and(|v| crate::vault::ExportPlace::lies_in(v, &crate::fsutil::plain_path(file.to_path_buf())))
}

/// Change the events of a local calendar file under its locks (CAL-053): the vault's tree lock when the file is in the vault, then the file's own. `change` gets the events
/// as the file holds them now and says what to write (None: nothing). The file is read again under the lock, so a change that another program or a sync made since the
/// window loaded it is seen by `change`, which refuses or keeps a copy. The file is read **once** and replaced only if it still holds the bytes that were read (#1433): when
/// another program saved it meanwhile its version stays, it is read again and `change` runs again on the new events (so `change` may run more than once and must refuse by
/// itself an event that is not what was loaded), at most `NOTE_TRIES` times in all; then it is an error and nothing was written. A file that was there at the read and is gone
/// at the replace is an error and is not made again; one that was not there is made (CAL-021).
///
/// `seen` is the count of moves of the vault's lock ([`crate::git::TreeLock::moves`]) at the last time the store read the file and it was there (None: it never was seen there,
/// a new calendar). A file in the vault that was seen there and is not there under the lock is moved or renamed when its folder is gone or the count is another one: nothing is
/// written and the folder is never made again at the old place (SYNC-145). One that never was seen there, or whose folder is still there with no move since (deleted by hand),
/// is made as before, its folder included (CAL-021). A file outside the vault is as before.
fn local_update(file: &std::path::Path, vault: Option<&std::path::Path>, tree: &crate::git::TreeLock, seen: Option<u64>, name: &str, mut change: impl FnMut(Vec<Event>) -> Result<Option<Vec<Event>>, String>) -> Result<(), String> {
    let held = if in_vault(file, vault) { Some(tree.hold_for(Duration::from_secs(30)).ok_or("the sync is still changing files in the vault; try again in a moment")?) } else { None };
    // the vault itself is looked at, whatever spelling of its path the calendar is set to (CAL-062)
    if let (Some(_), Some(root)) = (&held, vault) {
        crate::vault::place::check(root).map_err(|e| e.to_string())?;
    }
    if let (Some(h), Some(n)) = (&held, seen) {
        let folder_there = file.parent().is_some_and(std::path::Path::exists);
        if !file.exists() && (!folder_there || h.moves() != n) {
            return Err(FILE_MOVED.to_string());
        }
    }
    let lock = file_lock(file);
    let _one = lock.lock().unwrap_or_else(|e| e.into_inner());
    for _ in 0..crate::vault::NOTE_TRIES {
        let FileRead { bytes, events, other } = local_read_all(file)?;
        let Some(events) = change(events)? else { return Ok(()) };
        if local_write(file, vault, held.as_ref(), name, &events, bytes.as_deref(), &other)? {
            return Ok(());
        }
    }
    Err(format!("{} was changed by another program again and again; nothing was written, try again", file.display()))
}

/// What a person is told when the file of a local calendar in the vault was moved or renamed while they edited (SYNC-145): nothing was saved, and the event stays in the dialog.
pub(crate) const FILE_MOVED: &str = "the calendar file was moved or renamed meanwhile, so nothing was saved; choose the calendar again and save once more";

/// What a person is told when an event in a local calendar file is not the one that was loaded (CAL-053).
pub(crate) const CHANGED_IN_FILE: &str = "the event was changed in the calendar file meanwhile; refresh the calendar and try again";

/// What a person is told when a local calendar file holds two different events that a write takes for one and the same date of one event (CAL-063).
pub(crate) const TWO_WITH_ONE_ID: &str = "the calendar file holds two different events with the same ID, and a save would keep only one of them, so nothing was written; give each its own UID in the file";

/// The base of the link check of a calendar file: the vault root when the file lies in the vault (a
/// linked folder of the vault is refused too), else the file's folder. The path is compared as
/// written, never resolved: a resolved path would leave the vault through the very link to refuse.
fn link_base(file: &std::path::Path, vault: Option<&std::path::Path>) -> PathBuf {
    let dir = file.parent().unwrap_or(std::path::Path::new("")).to_path_buf();
    let Some(v) = vault else { return dir };
    let plain = crate::fsutil::plain_path(file.to_path_buf());
    // the vault's own spelling and its stored (resolved) one; the first components of `file` that make the root
    let canon = crate::known_vaults::canonical(v);
    let root = [v, canon.as_path()].into_iter().find(|r| plain.starts_with(r)).map(|r| file.components().take(r.components().count()).collect());
    root.unwrap_or(dir)
}

/// Write `events` (and `other`, the lines of the file that are no events, CAL-012, back as they are) into the calendar file, which was read as `read` (`None`: there was no
/// file): the file is replaced only if it still holds those bytes (`vault::write_file_bytes`, #1433). False: another program saved it meanwhile, its version stays and
/// nothing was written. A file that was there and is gone is an error (not made again).
fn local_write(file: &std::path::Path, vault: Option<&std::path::Path>, held: Option<&TreeGuard>, name: &str, events: &[Event], read: Option<&[u8]>, other: &[String]) -> Result<bool, String> {
    // a link at the file itself or in a folder of it below the base is refused, never written through (SEC-056)
    let root = link_base(file, vault);
    crate::fsutil::ensure_no_links(&root, file).map_err(|e| format!("could not save {}: {e}", file.display()))?;
    let dir = file.parent().unwrap_or(std::path::Path::new(""));
    // before a folder is made: not on the disk underneath a drive of the vault that is away (DATA-064)
    if vault.is_some() {
        crate::git::drives::refuse_write(&root, file).map_err(|e| format!("could not save {}: {e}", file.display()))?;
    }
    let made = match vault {
        Some(vault) => crate::fsutil::make_dirs_for(vault, dir),
        None => std::fs::create_dir_all(dir),
    };
    made.map_err(|e| e.to_string())?;
    let rel = file.strip_prefix(&root).map_err(|_| format!("could not save {}: it is not below its folder", file.display()))?;
    let text = ics::to_ics_with(name, events, other);
    let covered = held.map(|tree| tree.covers(&root).map(|()| tree));
    let written = match covered {
        Some(Ok(tree)) => crate::vault::write_file_bytes(tree, &root, rel, read, text.as_bytes()),
        // the folder of the vault is not there, or another one is at its place: nothing is written into that (CAL-062)
        Some(Err(e)) if crate::vault::place::is_gone(&e) => Err(e),
        // held, but the file is reached through a link outside the vault, so its folder is not the vault's: the lock is held all the same
        _ => crate::vault::write_unlocked_bytes(vault.filter(|_| held.is_none()), &root, rel, read, text.as_bytes()),
    };
    match written {
        Ok(crate::vault::BytesWrite::Written) => Ok(true),
        Ok(crate::vault::BytesWrite::Changed { copy }) => {
            if let Some(copy) = copy {
                tracing::warn!("the calendar file was changed by two programs at once; a version of one is kept as {}", root.join(copy).display());
            }
            Ok(false)
        }
        Err(e) if read.is_some() && e.kind() == std::io::ErrorKind::NotFound => Err(format!("the calendar file {} was deleted meanwhile; nothing was written. Refresh the calendar", file.display())),
        Err(e) => Err(format!("could not save {}: {e}", file.display())),
    }
}

/// [`local_update`] that writes these events, for the tests that need a calendar file in a state.
#[cfg(test)]
fn local_save(file: &std::path::Path, vault: Option<&std::path::Path>, name: &str, events: &[Event]) -> Result<(), String> {
    local_update(file, vault, &crate::git::TreeLock::default(), None, name, |_| Ok(Some(events.to_vec())))
}

/// Write an event into a calendar. `parts`: the event first, then the other parts of the same
/// series (changed single dates), which are always kept together. `in_place`: the event is
/// already in this calendar and is replaced; otherwise it is created.
/// For a server: returns the event's address and new version tag.
/// `before`: the event's parts as they were loaded (for the check against the server).
fn write_to(target: &Target, parts: &[Event], in_place: bool, before: &[Event]) -> Result<Option<(String, Option<String>)>, String> {
    target.write(parts, in_place, before)
}

/// Where the copy of a deleted event goes by default (`~/.local/share/shale/calendar-trash`).
pub fn default_trash_dir() -> PathBuf {
    crate::userdirs::data_dir().unwrap_or_else(crate::userdirs::no_home_dir).join("shale").join("calendar-trash")
}

/// Keep the full text of an event (every part of its series) in `<trash>/<date>/<uid>.ics` before
/// it is removed or changed. Never overwrites a copy: a taken name gets `-2`, `-3` …
/// Returns the file. The folder is never emptied by Shale (CAL-017).
fn keep_copy(trash: &std::path::Path, parts: &[Event]) -> Result<PathBuf, String> {
    let uid = parts.first().map(|e| e.uid.as_str()).unwrap_or("");
    let safe: String = uid.chars().take(80).map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
    let safe = if safe.trim_matches('_').is_empty() { "event".to_string() } else { safe };
    let dir = trash.join(crate::today::today_string());
    let fail = |e: std::io::Error| format!("a copy of the event could not be kept in {} ({e}), so nothing was deleted", dir.display());
    crate::fsutil::ensure_private_dir(trash).map_err(fail)?;
    crate::fsutil::ensure_private_dir(&dir).map_err(fail)?;
    let text = ics::to_ics("", parts);
    for n in 1.. {
        let file = dir.join(if n == 1 { format!("{safe}.ics") } else { format!("{safe}-{n}.ics") });
        match crate::fsutil::create_new(&file, text.as_bytes()) {
            Ok(()) => return Ok(file),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(fail(e)),
        }
    }
    unreachable!()
}

/// A delete must not bring back a local calendar file that vanished after loading (CAL-021):
/// nothing is kept and nothing is written. A save does create the file again.
fn ensure_not_gone(target: &Target) -> Result<(), String> {
    target.check_present()
}

/// The second half of a move, after `parts` were written to `target`: the event is removed from the old calendar only when the new one has it (CAL-062).
/// `names` are those of the new and of the old calendar.
fn finish_move(target: &Target, parts: &[Event], (new, old): (&str, &str), remove: impl FnOnce() -> Result<PathBuf, String>) -> Result<String, String> {
    target.holds(parts).map_err(|e| format!("The event was saved to “{new}” but could not be read back: {e}. It stays in “{old}”"))?;
    Ok(match remove() {
        Ok(_) => format!("Moved to “{new}”"),
        Err(e) => format!("⚠ Saved to “{new}”, but could not remove it from “{old}”: {e}. The event is now in both calendars."),
    })
}

/// The loaded parts of a series with the part the edit began with in place of the loaded one: a write may only replace what the person saw (CAL-063). A part the
/// series does not have (the copy made for one date) replaces nothing, and so does one that the series still holds as it was (another part may share its ID and date).
fn as_begun(mut series: Vec<Event>, original: Option<&Event>) -> Vec<Event> {
    if let Some(old) = original {
        let same_place = |p: &Event| p.uid == old.uid && p.recurrence_id == old.recurrence_id;
        let began = reschedule::content(std::slice::from_ref(old));
        if !series.iter().any(|p| same_place(p) && reschedule::content(std::slice::from_ref(p)) == began) {
            for part in series.iter_mut().filter(|p| same_place(p)) {
                *part = old.clone();
            }
        }
    }
    series
}

/// Whether `series` holds two different events for one date (`recurrence_id`, none: the event or series itself).
fn two_in_one_place(series: &[Event], recurrence_id: Option<i64>) -> bool {
    let mut keys = series.iter().filter(|p| p.recurrence_id == recurrence_id).map(|p| reschedule::content(std::slice::from_ref(p)));
    let first = keys.next();
    keys.any(|k| Some(&k) != first.as_ref())
}

/// Remove an event from a calendar after a copy of `series` was kept. Returns where the copy is.
/// `series`: every loaded part of the event; it is also what a server must still have when
/// there is no version tag.
fn remove_from(target: &Target, e: &Event, trash: &std::path::Path, series: &[Event]) -> Result<PathBuf, String> {
    let series: Vec<Event> = if series.is_empty() { vec![e.clone()] } else { series.to_vec() };
    ensure_not_gone(target)?;
    let copy = keep_copy(trash, &series)?;
    target.remove(e, &series).map(|()| copy)
}

impl CalendarSource {
    pub fn is_local(&self) -> bool {
        matches!(self.kind, SourceKind::Local { .. })
    }
}

pub const PALETTE: [&str; 8] = ["#5c9cff", "#e8590c", "#2f9e44", "#ae3ec9", "#f59f00", "#e03131", "#1098ad", "#868e96"];

/// One visible occurrence, pointing back at its event.
#[derive(Clone, Debug, PartialEq)]
pub struct Occ {
    pub source: usize,
    pub event: usize,
    pub start: i64,
    pub end: i64,
    pub all_day: bool,
}

impl Occ {
    pub fn start_day(&self) -> i64 {
        if self.all_day {
            self.start.div_euclid(86_400)
        } else {
            t::utc_to_local(self.start).0
        }
    }
    pub fn end_day(&self) -> i64 {
        if self.all_day {
            ((self.end - 1).div_euclid(86_400)).max(self.start_day())
        } else {
            t::utc_to_local((self.end - 1).max(self.start)).0
        }
    }
}

/// The add-on that the calendars of the old CalDAV settings move to (EXT-196).
const CALDAV_ADDON: &str = "caldav";

/// The task of a CalDAV calendar that loads (JOB-033): one per calendar, side by side.
pub const CAL_SYNC: Key = Key::new("calendar-sync");

pub struct CalendarStore {
    /// what runs in the background, shared with the window: each load of a calendar is a task (JOB-033)
    pub busy: Busy,
    pub sources: Vec<CalendarSource>,
    /// the way to the add-ons whose calendars are in `sources` (EXT-195); none: a calendar of an add-on says that it cannot be reached
    link: Option<Arc<dyn AddonLink>>,
    /// the server address and the user name of the login of each calendar of an add-on, by source id (EXT-194), which the shell keeps up to date: the
    /// own addresses of the person (CAL-047) are those of an account, whoever's calendar it is
    addon_logins: HashMap<String, (String, String)>,
    /// events per source id
    pub events: HashMap<String, Vec<Event>>,
    /// last error / info per source id
    pub status: HashMap<String, String>,
    /// the loads that run, per source id
    running: HashMap<String, BusyJob<Result<Loaded, String>>>,
    /// calendars to load once more when their running load is done (changed meanwhile)
    again: HashSet<String>,
    /// when each CalDAV calendar was last loaded (its own sync timer)
    last_sync: HashMap<String, Instant>,
    /// when each calendar was last loaded successfully, UTC seconds of `time::now` (TPL-084); a test sets it to any time it likes
    pub(crate) loaded: HashMap<String, i64>,
    /// tests: a load of a CalDAV calendar is only counted (and its time noted, so the timer does not start it again), no job starts (DEV-130)
    #[cfg(test)]
    pub(crate) fake_sync: bool,
    /// a test says that a load is running
    #[cfg(test)]
    pub(crate) fake_loading: bool,
    #[cfg(test)]
    pub(crate) sync_calls: usize,
    /// version tag of each CalDAV calendar at its last load, and the day the loaded range starts
    known: HashMap<String, (String, i64)>,
    /// CalDAV calendars the server says this account can't change
    pub read_only: HashSet<String>,
    /// addresses / version tags learned from writes, applied in `poll`
    fixes: Arc<Mutex<Vec<Fix>>>,
    /// bumped whenever events change
    pub generation: u64,
    /// where new local calendars are created
    pub local_dir: PathBuf,
    /// where a copy of every deleted event is kept (CAL-017); inside `local_dir` unless set (the app sets the data dir)
    pub trash_dir: PathBuf,
    /// the root of the open vault (set by the app): a local calendar file inside it is written with
    /// the vault as the base of the link check (SEC-056)
    pub vault_root: Option<PathBuf>,
    /// The vault's tree lock (SYNC-013), which a write to a calendar file in the vault holds; set by the app with `vault_root` (until a vault is open it
    /// belongs to none, and no file is in a vault then).
    pub tree: crate::git::TreeLock,
    /// For each file of a local calendar (by its path, so a calendar that is given another file starts anew), the count of moves of the lock at the time it was read and was there
    /// (SYNC-145): shared with the backends that read.
    seen: Arc<std::sync::Mutex<std::collections::HashMap<PathBuf, u64>>>,
    /// the ranges asked for since the last change of the events (PERF-005)
    ranges: Mutex<RangeCache>,
    /// the moves and resizes that can be undone, the last one at the end (CAL-040)
    undo: Vec<UndoStep>,
    /// moves and undos that are running
    pending: Vec<(Job, Pending)>,
    /// The extra own addresses of each CalDAV account (CAL-047), by [`account_key`]; set by the app from the settings.
    pub own_extra: HashMap<String, Vec<String>>,
    /// The notes made from an event (TPL-083, CAL-046): the event key (`uid`, or `uid#date` of a repeating one) and its note; set by the app.
    pub meeting_notes: HashMap<String, PathBuf>,
    /// the vault (its `uid` and index epoch) that `meeting_notes` was read from
    pub meeting_notes_key: (u64, u64),
    /// the vault (its `uid`) and `generation` whose events' replies were written into the meeting notes (TPL-097)
    pub replies_done: (u64, u64),
    /// how many meeting notes the replies looked into, for the tests that count work (DEV-130)
    #[cfg(test)]
    pub replies_read: usize,
}

/// The settings key of a CalDAV account: the user name and the host of its server, in lower case (CAL-047).
pub fn account_key(url: &str, username: &str) -> String {
    format!("{}@{}", username.trim().to_lowercase(), http_curl::host_of(url).to_lowercase())
}

/// The occurrences of the day ranges the views asked for, valid for one `generation`.
#[derive(Default)]
struct RangeCache {
    generation: u64,
    ranges: Vec<(DayRange, Arc<Vec<Occ>>)>,
}

/// The first and last local day of a range of occurrences.
type DayRange = (i64, i64);

/// More than a month view, a week and a day at a time are not kept.
const RANGES_KEPT: usize = 6;

/// The days before today that a server's calendar is loaded from (4 months, CAL-002): the add-on's window (`sync.rs` of `shale-addon-caldav`), which the
/// notice about the data a calendar holds names.
pub(crate) const SYNC_DAYS_BACK: i64 = 120;
/// The days after today that a server's calendar is loaded to (13 months, CAL-002).
pub(crate) const SYNC_DAYS_AHEAD: i64 = 400;

impl CalendarStore {
    pub fn new(sources: Vec<CalendarSource>, local_dir: PathBuf) -> Self {
        let mut s = CalendarStore {
            sources,
            link: None,
            addon_logins: HashMap::new(),
            events: HashMap::new(),
            status: HashMap::new(),
            busy: Busy::default(),
            running: HashMap::new(),
            again: HashSet::new(),
            last_sync: HashMap::new(),
            loaded: HashMap::new(),
            #[cfg(test)]
            fake_sync: false,
            #[cfg(test)]
            fake_loading: false,
            #[cfg(test)]
            sync_calls: 0,
            known: HashMap::new(),
            read_only: HashSet::new(),
            fixes: Default::default(),
            generation: 0,
            trash_dir: local_dir.join(".calendar-trash"),
            local_dir,
            vault_root: None,
            tree: crate::git::TreeLock::unbound(),
            seen: Default::default(),
            ranges: Default::default(),
            undo: vec![],
            pending: vec![],
            own_extra: HashMap::new(),
            meeting_notes: HashMap::new(),
            meeting_notes_key: (0, 0),
            replies_done: (0, 0),
            #[cfg(test)]
            replies_read: 0,
        };
        s.reload_local();
        s
    }

    /// Use a changed list of calendars. CalDAV calendars that are new, newly shown or point
    /// somewhere else are loaded; the others keep their events and sync timers.
    pub fn set_sources(&mut self, sources: Vec<CalendarSource>) {
        let fresh: Vec<String> =
            sources.iter().filter(|n| n.enabled && !n.is_local()).filter(|n| !self.sources.iter().any(|o| o.id == n.id && o.enabled && o.kind == n.kind) || !self.events.contains_key(&n.id)).map(|n| n.id.clone()).collect();
        self.sources = sources;
        self.events.retain(|id, _| self.sources.iter().any(|s| s.id == *id));
        self.last_sync.retain(|id, _| self.sources.iter().any(|s| s.id == *id));
        for id in &fresh {
            self.known.remove(id);
        }
        self.known.retain(|id, _| self.sources.iter().any(|s| s.id == *id));
        self.read_only.retain(|id| self.sources.iter().any(|s| s.id == *id));
        self.reload_local();
        for id in fresh {
            self.refresh_source(&id);
        }
    }

    pub fn reload_local(&mut self) {
        for s in &self.sources {
            if let SourceKind::Local { file } = &s.kind {
                match ics::read_file(file) {
                    Ok(text) => {
                        self.events.insert(s.id.clone(), ics::parse_ics(&text));
                        self.status.remove(&s.id);
                    }
                    Err(_) if !file.exists() => {
                        self.events.insert(s.id.clone(), vec![]);
                    }
                    Err(e) => {
                        self.status.insert(s.id.clone(), format!("could not read {}: {e}", file.display()));
                    }
                }
            }
        }
        self.generation += 1;
    }

    /// Fetch all enabled CalDAV calendars in the background.
    pub fn refresh_remote(&mut self) {
        let ids: Vec<String> = self.sources.iter().filter(|s| s.enabled && !s.is_local()).map(|s| s.id.clone()).collect();
        for id in ids {
            self.refresh_source(&id);
        }
    }

    /// Load one calendar again (CalDAV in the background, listed in the indicator at once;
    /// local files right away).
    pub fn refresh_source(&mut self, id: &str) {
        self.start_sync(id, false);
    }

    /// The load of a calendar as a task. `quiet`: the timer started it, so the indicator lists it
    /// only when it runs longer than [`LISTED_AFTER`] (JOB-022, JOB-033).
    fn start_sync(&mut self, id: &str, quiet: bool) {
        let Some(s) = self.sources.iter().find(|s| s.id == id && s.enabled).cloned() else { return };
        if s.is_local() {
            self.reload_local();
            return;
        }
        self.last_sync.insert(s.id.clone(), Instant::now());
        #[cfg(test)]
        {
            if self.fake_sync {
                self.sync_calls += 1;
                return;
            }
        }
        // (the way to the add-on is made here, on the window's thread; a calendar whose add-on is off or not installed says so and keeps its events, EXT-187)
        let backend = match self.backend_of(&s) {
            Ok(b) => b,
            Err(why) => {
                self.status.insert(s.id.clone(), why);
                return;
            }
        };
        let wait = if quiet { LISTED_AFTER } else { Duration::ZERO };
        let task = if self.running.contains_key(&s.id) { None } else { self.busy.begin_listed_after(CAL_SYNC.with(&s.id), format!("Syncing the calendar “{}”…", s.name), wait) };
        let Some(mut task) = task else {
            // a load is running that may have started before a change: load again after it
            self.again.insert(s.id.clone());
            return;
        };
        let cancel = task.cancellable();
        let today = t::today();
        // the loaded range moves with the days: a calendar loaded on another day is loaded fully
        let known = self.known.get(&s.id).filter(|(_, day)| *day == today).map(|(tag, _)| tag.clone());
        // (a backend that sends only what changed is given what there is; the others read the whole window)
        let current = if matches!(s.kind, SourceKind::Addon { .. }) { self.events.get(&s.id).cloned().unwrap_or_default() } else { Vec::new() };
        // the job records in the dispatcher of whoever started it (DEV-026, DEV-028)
        let dispatch = tracing::dispatcher::get_default(|d| d.clone());
        let job = task.run(move || tracing::dispatcher::with_default(&dispatch, || backend.load(known.as_deref(), &current, &cancel)), || {});
        self.running.insert(s.id.clone(), job);
    }

    /// Load a calendar again now, completely (also when the server says nothing changed).
    pub fn sync_now(&mut self, id: &str) {
        self.known.remove(id);
        self.refresh_source(id);
    }

    /// Apply the addresses / version tags learned from finished writes.
    fn apply_fixes(&mut self) -> bool {
        let fixes: Vec<Fix> = std::mem::take(&mut *self.fixes.lock().unwrap());
        let changed = !fixes.is_empty();
        for (source, uid, href, etag) in fixes {
            for e in self.events.get_mut(&source).into_iter().flatten().filter(|e| e.uid == uid) {
                e.href = Some(href.clone());
                e.etag = etag.clone();
            }
        }
        changed
    }

    /// CalDAV calendars whose own sync timer has run out (or that were never loaded).
    pub fn due_sources(&self, now: Instant) -> Vec<String> {
        self.sources
            .iter()
            .filter(|s| s.enabled && !s.is_local() && !self.running.contains_key(&s.id))
            .filter(|s| match self.last_sync.get(&s.id) {
                None => true,
                Some(_) if s.sync_minutes == 0 => false,
                Some(last) => now.saturating_duration_since(*last) >= Duration::from_secs(s.sync_minutes as u64 * 60),
            })
            .map(|s| s.id.clone())
            .collect()
    }

    /// Take finished downloads and start the syncs that are due. True if anything changed.
    pub fn poll(&mut self) -> bool {
        for id in self.due_sources(Instant::now()) {
            self.start_sync(&id, true);
        }
        let mut done = vec![];
        self.running.retain(|id, job| match job.try_recv() {
            Err(TryRecvError::Empty) => true,
            Ok(r) => {
                done.push((id.clone(), r.and_then(|r| r)));
                false
            }
            Err(TryRecvError::Disconnected) => {
                done.push((id.clone(), Err("the sync stopped unexpectedly".into())));
                false
            }
        });
        let changed = !done.is_empty() | self.apply_fixes();
        for (id, r) in done {
            match r {
                Ok(sync) => {
                    let (_, secs) = t::utc_to_local(t::now());
                    self.loaded.insert(id.clone(), t::now());
                    match sync.read_only {
                        Some(true) => {
                            self.read_only.insert(id.clone());
                        }
                        Some(false) => {
                            self.read_only.remove(&id);
                        }
                        None => {}
                    }
                    match sync.tag {
                        Some(tag) => {
                            self.known.insert(id.clone(), (tag, t::today()));
                        }
                        None => {
                            self.known.remove(&id);
                        }
                    }
                    if let Some(ev) = sync.events {
                        self.events.insert(id.clone(), ev);
                    }
                    let n = self.events.get(&id).map(|v| v.len()).unwrap_or(0);
                    let ro = if self.read_only.contains(&id) { " · read-only" } else { "" };
                    self.status.insert(id.clone(), format!("{n} events{ro} · synced {}", t::hhmm(secs)));
                }
                Err(e) if e == STOPPED => {
                    // the person stopped it: a start that was queued behind it is dropped too
                    self.again.remove(&id);
                    self.status.insert(id, "sync stopped".into());
                }
                Err(e) => {
                    self.status.insert(id, e);
                }
            }
        }
        let again: Vec<String> = self.again.iter().filter(|id| !self.running.contains_key(*id)).cloned().collect();
        for id in again {
            self.again.remove(&id);
            self.refresh_source(&id);
        }
        if changed {
            self.generation += 1;
        }
        changed
    }

    /// The occurrence of the event `uid` of a shown calendar on the local day `day`, or without a day the event itself (CAL-056).
    pub fn occurrence_of(&self, uid: &str, day: Option<i64>) -> Option<Occ> {
        let is_it = |o: &Occ| self.event(o).is_some_and(|e| e.uid == uid);
        if let Some(day) = day {
            return self.occurrences(day, day).into_iter().find(|o| o.start_day() == day && is_it(o));
        }
        self.sources.iter().enumerate().filter(|(_, s)| s.enabled).find_map(|(source, s)| {
            let events = self.events.get(&s.id)?;
            let event = events.iter().position(|e| e.uid == uid && e.recurrence_id.is_none())?;
            let e = &events[event];
            Some(Occ { source, event, start: e.start, end: e.end, all_day: e.all_day })
        })
    }

    pub fn is_loading(&self) -> bool {
        #[cfg(test)]
        if self.fake_loading {
            return true;
        }
        !self.running.is_empty()
    }

    /// Occurrences touching the local days [from_day, to_day], all-day first, then by start. Made
    /// once for a range until the events change (PERF-005), not for every frame of a view.
    pub fn occurrences(&self, from_day: i64, to_day: i64) -> Vec<Occ> {
        let mut cache = self.ranges.lock().unwrap_or_else(|e| e.into_inner());
        if cache.generation != self.generation {
            cache.ranges.clear();
            cache.generation = self.generation;
        }
        if let Some((_, found)) = cache.ranges.iter().find(|(r, _)| *r == (from_day, to_day)) {
            return found.as_ref().clone();
        }
        let made = Arc::new(self.compute_occurrences(from_day, to_day));
        if cache.ranges.len() >= RANGES_KEPT {
            cache.ranges.remove(0);
        }
        cache.ranges.push(((from_day, to_day), made.clone()));
        made.as_ref().clone()
    }

    fn compute_occurrences(&self, from_day: i64, to_day: i64) -> Vec<Occ> {
        let mut out = Vec::new();
        for (si, s) in self.sources.iter().enumerate().filter(|(_, s)| s.enabled) {
            let Some(evs) = self.events.get(&s.id) else { continue };
            // occurrences that replace one occurrence of a repeating event
            let overrides: HashSet<(String, i64)> = evs.iter().filter_map(|e| e.recurrence_id.map(|r| (e.uid.clone(), r))).collect();
            for (ei, e) in evs.iter().enumerate() {
                let (from, to) = if e.all_day { (from_day * 86_400, (to_day + 1) * 86_400) } else { (t::local_to_utc(from_day, 0), t::local_to_utc(to_day + 1, 0)) };
                for o in ics::occurrences(e, from, to) {
                    if e.recurrence_id.is_none() && e.rrule.is_some() && overrides.contains(&(e.uid.clone(), o.start)) {
                        continue;
                    }
                    out.push(Occ { source: si, event: ei, start: o.start, end: o.end, all_day: e.all_day });
                }
            }
        }
        // all-day first, then by day and start; the day (a time-zone lookup) is worked out once per occurrence
        out.sort_by_cached_key(|o| (!o.all_day, o.start_day(), o.start));
        out
    }

    pub fn event(&self, o: &Occ) -> Option<&Event> {
        self.sources.get(o.source).and_then(|s| self.events.get(&s.id)).and_then(|v| v.get(o.event))
    }

    /// A new, empty local calendar (file created in `local_dir`).
    pub fn new_local_source(&self, name: &str, existing: &[CalendarSource]) -> CalendarSource {
        let id = format!("local-{}", t::now() * 1000 + existing.len() as i64);
        let color = PALETTE[existing.len() % PALETTE.len()].to_string();
        let file = self.local_dir.join(format!("{id}.ics"));
        CalendarSource { id, name: if name.trim().is_empty() { "My calendar".into() } else { name.trim().into() }, color, enabled: true, sync_minutes: DEFAULT_SYNC_MINUTES, kind: SourceKind::Local { file } }
    }

    /// Every loaded part (master and changed dates) of the event with this uid.
    fn series(&self, source_id: &str, uid: &str) -> Vec<Event> {
        self.events.get(source_id).into_iter().flatten().filter(|x| x.uid == uid).cloned().collect()
    }

    /// The count of moves of the vault's lock at the last time the calendar file `file` was read and was there (SYNC-145); kept while the store lives, and not
    /// cleared by a later read that finds no file.
    fn seen_at(&self, file: &std::path::Path) -> Option<u64> {
        self.seen.lock().unwrap_or_else(|e| e.into_inner()).get(file).copied()
    }

    /// The backend of a calendar (EXT-195): made on the window's thread, used on a job's. An error says in words why the calendar cannot be reached now.
    fn backend_of(&self, s: &CalendarSource) -> Result<Target, String> {
        Ok(match &s.kind {
            SourceKind::Local { file } => Arc::new(backend::Local { file: file.clone(), name: s.name.clone(), vault: self.vault_root.clone(), tree: self.tree.clone(), seen: Arc::clone(&self.seen), noted: self.seen_at(file) }),
            SourceKind::Caldav { .. } => return Err(self.unavailable(&s.id).map_or_else(|| tr("calendar-caldav-not-moved"), |u| u.note)),
            SourceKind::Addon { addon, account, collection } => backend::of_addon(self.link.as_ref(), addon, account, collection)?,
        })
    }

    fn target(&self, id: &str) -> Result<(Target, String), String> {
        let s = self.sources.iter().find(|s| s.id == id).ok_or("that calendar is no longer configured")?;
        Ok((self.backend_of(s)?, s.name.clone()))
    }

    /// The way to the add-ons whose calendars the store holds (EXT-195); the shell sets it once, and a calendar of an add-on loads when the
    /// next timer or `Sync now` asks.
    pub fn set_link(&mut self, link: Arc<dyn AddonLink>) {
        self.link = Some(link);
    }

    /// Tells the store the server and the user name of the login of each calendar of an add-on (EXT-194, CAL-047), by source id.
    pub fn set_addon_logins(&mut self, logins: HashMap<String, (String, String)>) {
        if self.addon_logins != logins {
            self.addon_logins = logins;
        }
    }

    /// The server address and the user name that a calendar is reached with: those of a CalDAV calendar, and the login's for a calendar of an add-on.
    pub fn server_login(&self, s: &CalendarSource) -> Option<(String, String)> {
        match &s.kind {
            SourceKind::Caldav { url, username, .. } => Some((url.clone(), username.clone())),
            SourceKind::Addon { .. } => self.addon_logins.get(&s.id).cloned(),
            SourceKind::Local { .. } => None,
        }
    }

    /// Why the calendar `id` cannot be used now, for the note under it: its add-on is not installed or is switched off (EXT-187), or a calendar of the old
    /// CalDAV settings has not moved to the add-on yet (EXT-196); none for a calendar of a file, and for one whose add-on is there.
    pub fn unavailable(&self, id: &str) -> Option<Unavailable> {
        let source = self.sources.iter().find(|s| s.id == id)?;
        let addon = match &source.kind {
            SourceKind::Addon { addon, .. } => addon,
            // a calendar of the settings from before the add-on is the add-on's once the move has run (EXT-196): until then it waits for it
            SourceKind::Caldav { .. } => {
                let waiting = || Unavailable { note: tr("calendar-caldav-not-moved"), addon: CALDAV_ADDON.to_string(), button: String::new() };
                return Some(self.link.as_ref().and_then(|l| l.unavailable(CALDAV_ADDON)).unwrap_or_else(waiting));
            }
            SourceKind::Local { .. } => return None,
        };
        match &self.link {
            Some(link) => link.unavailable(addon),
            None => Some(Unavailable { note: format!("The add-on {addon} is not available."), addon: addon.clone(), button: String::new() }),
        }
    }

    /// The accounts of the add-ons that offer calendars, installed and on (the list of "Add calendars" in the settings of the calendars, EXT-199).
    pub fn calendar_accounts(&self) -> Vec<CalendarAccount> {
        self.link.as_ref().map(|l| l.accounts()).unwrap_or_default()
    }

    /// Asks the add-on of an account which calendars it offers, as a task of the busy list under `key` (JOB-034): the job's answer, or why it cannot be asked
    /// (EXT-187). None: a look for calendars is running already.
    pub fn find_calendars(&self, key: Key, addon: &str, account: &str, label: String) -> Result<Option<FindJob>, String> {
        let link = self.link.as_ref().ok_or_else(|| format!("the add-on {addon} is not available in this window"))?;
        let mut call = link.call(addon, account)?;
        Ok(self.busy.spawn_cancellable(key, label, move |cancel| backend::offered(&mut *call, cancel), || {}))
    }

    /// The parts a save of `event` writes: the event first, then the rest of its series (CAL-038). `original`: the calendar and the event as it was before, when it is an
    /// edit; `in_place`: it stays in its calendar (a moved or new event is written without the address and version of the old place).
    pub(super) fn parts_to_write(&self, event: &Event, original: Option<&(String, Event)>, in_place: bool) -> Vec<Event> {
        // the rest of a repeating event's series travels with it
        let mut parts = vec![event.clone()];
        if let Some((sid, _)) = original {
            parts.extend(self.events.get(sid).into_iter().flatten().filter(|x| x.uid == event.uid && x.recurrence_id != event.recurrence_id).cloned());
        }
        // the series starts at another time now: its changed single dates stay with the dates they replace
        if let (None, Some((_, old))) = (event.recurrence_id, original) {
            let delta = old.wall_delta(event);
            if old.rrule.is_some() && delta != 0 {
                for p in parts.iter_mut().skip(1) {
                    p.recurrence_id = p.recurrence_id.map(|r| old.shift(r, delta));
                }
            }
        }
        if !in_place {
            for p in &mut parts {
                p.href = None;
                p.etag = None;
            }
        }
        parts
    }

    /// Save an event in the background.
    /// - new event (`original` None): created in `target_id`;
    /// - edited in the same calendar: replaced there;
    /// - moved to another calendar: written to the new calendar FIRST, and only when that
    ///   worked removed from the old one — so a failure never loses the event.
    pub fn save_event(&self, target_id: &str, event: Event, original: Option<(String, Event)>, ctx: Option<eframe::egui::Context>) -> Result<Job, String> {
        self.save_noting(target_id, event, original, ctx, Arc::default())
    }

    /// [`Self::save_event`] that also puts the version tag a server answers the write with into `version`.
    fn save_noting(&self, target_id: &str, event: Event, original: Option<(String, Event)>, ctx: Option<eframe::egui::Context>, version: Arc<OnceLock<String>>) -> Result<Job, String> {
        let (target, target_name) = self.target(target_id)?;
        if self.read_only.contains(target_id) {
            return Err(format!("“{target_name}” is read-only; choose another calendar"));
        }
        let moved_from = match &original {
            Some((sid, old)) if sid != target_id => {
                if self.read_only.contains(sid) {
                    return Err("the event's calendar is read-only, so it can't be moved out of it".into());
                }
                Some((self.target(sid)?, old.clone()))
            }
            _ => None,
        };
        if let Some((sid, old)) = &original {
            self.refuse_two_of_one_id(sid, &old.uid, &[old.recurrence_id])?;
        }
        let in_place = original.is_some() && moved_from.is_none();
        let parts = self.parts_to_write(&event, original.as_ref(), in_place);
        let (fixes, fix_source, uid) = (self.fixes.clone(), target_id.to_string(), event.uid.clone());
        let old_series = original.as_ref().map(|(sid, old)| as_begun(self.series(sid, &old.uid), Some(old))).unwrap_or_default();
        // a move writes the new calendar before it looks at the old one: a change that is loaded already stops it here
        if let (Some((sid, old)), true) = (&original, moved_from.is_some()) {
            if reschedule::content(&old_series) != reschedule::content(&self.series(sid, &old.uid)) {
                return Err(CHANGED_IN_FILE.to_string());
            }
        }
        let begun_with = original.as_ref().filter(|_| in_place).map(|(_, old)| old);
        let before = as_begun(self.series(target_id, &event.uid), begun_with);
        let trash = self.trash_dir.clone();
        Ok(run_job(
            move || {
                // only a move is a flow of its own here; saving in place is `caldav_put` (DEV-028)
                let _flow = moved_from.is_some().then(|| tracing::info_span!("flow.caldav_move", peer = "calendar").entered());
                let write = tracing::info_span!("flow.caldav_move.write_new", peer = target.peer());
                let written = write.in_scope(|| write_to(&target, &parts, in_place, &before)).map_err(|e| format!("Could not save to “{target_name}”: {e}"))?;
                if let Some((href, etag)) = written {
                    if let Some(made) = &etag {
                        // the cell is this job's own, so it is empty
                        let _ = version.set(made.clone());
                    }
                    fixes.lock().unwrap().push((fix_source, uid, href, etag));
                }
                if let Some(((old_target, old_name), old)) = moved_from {
                    let remove = tracing::info_span!("flow.caldav_move.remove_old", peer = old_target.peer());
                    return finish_move(&target, &parts, (target_name.as_str(), old_name.as_str()), || remove.in_scope(|| remove_from(&old_target, &old, &trash, &old_series)));
                }
                Ok(format!("Saved to “{target_name}”"))
            },
            ctx,
        ))
    }

    /// A write to a calendar file keeps one event for each ID and date: when the file holds two different ones at one of `dates` of `uid`, nothing may be
    /// written (CAL-063). On a server each event is a file of its own, with its own address.
    fn refuse_two_of_one_id(&self, source_id: &str, uid: &str, dates: &[Option<i64>]) -> Result<(), String> {
        if !self.sources.iter().any(|s| s.id == source_id && s.is_local()) {
            return Ok(());
        }
        let series = self.series(source_id, uid);
        if dates.iter().any(|d| two_in_one_place(&series, *d)) {
            return Err(TWO_WITH_ONE_ID.to_string());
        }
        Ok(())
    }

    /// Remove an event in the background (local or CalDAV).
    pub fn delete_event(&self, source_id: &str, event: Event, ctx: Option<eframe::egui::Context>) -> Result<Job, String> {
        let (target, name) = self.target(source_id)?;
        if self.read_only.contains(source_id) {
            return Err(format!("“{name}” is read-only"));
        }
        self.refuse_two_of_one_id(source_id, &event.uid, &[None, event.recurrence_id])?;
        let series = self.series(source_id, &event.uid);
        let trash = self.trash_dir.clone();
        Ok(run_job(move || remove_from(&target, &event, &trash, &series).map(|copy| format!("Event deleted. A copy is kept in {}", copy.display())).map_err(|e| format!("Could not delete the event from “{name}”: {e}")), ctx))
    }

    /// Remove one date of a repeating event in the background (CAL-007): the series gets an
    /// excluded date, and a changed copy of that date (an override) goes. `event` is what was
    /// clicked (the series, or the changed copy), `start` the date's start as the series has it.
    /// The rest of the series is written back as it is.
    pub fn delete_occurrence(&self, source_id: &str, event: &Event, start: i64, ctx: Option<eframe::egui::Context>) -> Result<Job, String> {
        let (target, name) = self.target(source_id)?;
        if self.read_only.contains(source_id) {
            return Err(format!("“{name}” is read-only"));
        }
        let date = event.recurrence_id.unwrap_or(start);
        self.refuse_two_of_one_id(source_id, &event.uid, &[None, Some(date)])?;
        let series = self.series(source_id, &event.uid);
        let mut parts: Vec<Event> = Vec::new();
        if let Some(master) = series.iter().find(|x| x.recurrence_id.is_none()) {
            let mut m = master.clone();
            if !m.exdates.contains(&date) {
                m.exdates.push(date);
            }
            parts.push(m);
        }
        parts.extend(series.iter().filter(|x| x.recurrence_id.is_some() && x.recurrence_id != Some(date)).cloned());
        let event = event.clone();
        let trash = self.trash_dir.clone();
        Ok(run_job(
            move || {
                let r = if parts.is_empty() {
                    remove_from(&target, &event, &trash, &series)
                } else {
                    // the whole series as it was is kept before one date of it goes
                    ensure_not_gone(&target).and_then(|_| keep_copy(&trash, &series)).and_then(|copy| write_to(&target, &parts, true, &series).map(|_| copy))
                };
                r.map(|copy| format!("This date was removed. A copy of the event is kept in {}", copy.display())).map_err(|e| format!("Could not remove the date from “{name}”: {e}"))
            },
            ctx,
        ))
    }

    /// After a save / delete: load the touched calendars again.
    pub fn after_write(&mut self, ids: &[String]) {
        if self.apply_fixes() {
            self.generation += 1;
        }
        self.reload_local();
        for id in ids {
            if self.sources.iter().any(|s| s.id == *id && !s.is_local()) {
                self.sync_now(id);
            }
        }
    }

    /// The stored event with this uid in a calendar.
    #[cfg(test)]
    pub fn find(&self, source_id: &str, uid: &str) -> Option<Event> {
        self.events.get(source_id).and_then(|v| v.iter().find(|e| e.uid == uid && e.recurrence_id.is_none()).or_else(|| v.iter().find(|e| e.uid == uid))).cloned()
    }

    /// Fill a local calendar with sample events around today. The file is read again first: when it is not what was loaded (another program changed
    /// it), nothing is written (CAL-053).
    pub fn fill_sample(&mut self, id: &str) -> Result<usize, String> {
        let Some(s) = self.sources.iter().find(|s| s.id == id) else { return Err("no such calendar".into()) };
        let SourceKind::Local { file } = &s.kind else { return Err("only local calendars can be edited here".into()) };
        let loaded = reschedule::content(self.events.get(id).map(Vec::as_slice).unwrap_or_default());
        let sample = sample_events(t::today());
        let n = sample.len();
        let tree = self.tree.clone();
        local_update(file, self.vault_root.as_deref(), &tree, self.seen_at(file), &s.name, |mut now| {
            if reschedule::content(&now) != loaded {
                return Err(CHANGED_IN_FILE.to_string());
            }
            now.extend(sample.iter().cloned());
            Ok(Some(now))
        })?;
        self.reload_local();
        Ok(n)
    }
}

/// Where local calendar files go (`~/.config/shale/calendars`).
pub fn default_local_dir() -> PathBuf {
    crate::userdirs::config_dir().unwrap_or_else(crate::userdirs::no_home_dir).join("shale").join("calendars")
}

fn timed(uid: &str, day: i64, h: i64, m: i64, mins: i64, summary: &str) -> Event {
    let start = t::local_to_utc(day, h * 3600 + m * 60);
    Event { uid: uid.into(), summary: summary.into(), start, end: start + mins * 60, ..Default::default() }
}

fn all_day(uid: &str, day: i64, days: i64, summary: &str) -> Event {
    Event { uid: uid.into(), summary: summary.into(), start: day * 86_400, end: (day + days) * 86_400, all_day: true, ..Default::default() }
}

/// Sample events around `today`: a normal day, a very busy day, overlapping meetings, all-day
/// and multi-day events, and repeating events.
pub fn sample_events(today: i64) -> Vec<Event> {
    let stamp = t::now();
    let id = |n: &str| format!("sample-{n}-{stamp}");
    let monday = today - t::weekday(today) as i64;
    let mut v = vec![
        Event { rrule: Some("FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR;COUNT=60".into()), description: "Quick round: yesterday, today, blockers.".into(), location: "Video call".into(), ..timed(&id("standup"), monday, 9, 0, 15, "Team standup") },
        Event {
            location: "Room 2.14".into(),
            description: "Walk through the new layout.\nBring the printed mock-ups.".into(),
            organizer: "Ada Lovelace <ada@example.com>".into(),
            attendees: vec!["Grace Hopper <grace@example.com>".into(), "Alan Turing <alan@example.com>".into()],
            ..timed(&id("review"), today, 10, 0, 90, "Design review")
        },
        Event { location: "Café Lindgren".into(), ..timed(&id("lunch"), today, 12, 30, 60, "Lunch with Sam") },
        Event { description: "No meetings — deep work.".into(), ..timed(&id("focus"), today, 14, 0, 120, "Focus time") },
        timed(&id("supplier"), today, 15, 0, 30, "Call with supplier"),
        timed(&id("gym"), today, 18, 0, 60, "Gym"),
        Event {
            url: "https://example.com/webinar".into(),
            organizer: "Events team <events@example.com>".into(),
            description: "Join with the link below.".into(),
            ..timed(&id("webinar"), today + 3, 16, 0, 60, "Webinar: Writing better notes")
        },
        Event { location: "Messe Berlin".into(), ..all_day(&id("conf"), today + 7, 3, "Conference") },
        all_day(&id("holiday"), today + 14, 1, "Public holiday"),
        Event { rrule: Some("FREQ=WEEKLY".into()), location: "Library".into(), ..timed(&id("book"), monday + 3, 19, 0, 90, "Book club") },
        Event {
            rrule: Some("FREQ=MONTHLY".into()),
            ..all_day(
                &id("rent"),
                {
                    let (y, m, _) = t::civil_from_days(today);
                    days_from_civil(y, m, 1)
                },
                1,
                "Pay rent",
            )
        },
        all_day(&id("deadline"), today + 1, 1, "Report deadline"),
    ];
    // a busy day with many short meetings
    let busy = today + 2;
    for (i, name) in ["Inbox zero", "1:1 with Grace", "Budget sync", "Interview", "Vendor demo", "Roadmap", "Customer call", "Retro", "Wrap-up"].iter().enumerate() {
        v.push(timed(&id(&format!("busy{i}")), busy, 8 + i as i64, if i % 2 == 0 { 0 } else { 15 }, 45, name));
    }
    v.push(timed(&id("overlap"), busy, 11, 30, 60, "Overlapping workshop"));
    v
}

#[cfg(test)]
pub fn file_of(s: &CalendarSource) -> Option<&std::path::Path> {
    match &s.kind {
        SourceKind::Local { file } => Some(file),
        _ => None,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn tmp(tag: &str) -> test_dir::TestDir {
        test_dir::TestDir::new(&format!("cal-{tag}"))
    }

    // spec: PERF-005
    #[test]
    fn perf_005_a_range_is_made_once_until_the_events_change_and_few_ranges_are_kept() {
        let dir = tmp("ranges");
        let mut store = CalendarStore::new(vec![], dir.to_path_buf());
        let src = store.new_local_source("Test", &[]);
        store.set_sources(vec![src.clone()]);
        store.fill_sample(&src.id).unwrap();
        let today = t::today();
        let first = store.occurrences(today, today + 6);
        assert!(!first.is_empty());
        let key = |c: &CalendarStore| c.ranges.lock().unwrap().ranges.iter().map(|(_, a)| Arc::as_ptr(a) as usize).collect::<Vec<_>>();
        let kept = key(&store);
        assert_eq!(store.occurrences(today, today + 6), first, "the same answer");
        assert_eq!(key(&store), kept, "from the cache: nothing was made again");
        // sorted: all-day first, then by day and start
        let order: Vec<(bool, i64, i64)> = first.iter().map(|o| (!o.all_day, o.start_day(), o.start)).collect();
        assert!(order.windows(2).all(|w| w[0] <= w[1]));
        // a change of the events is seen
        let e = Event { uid: "new".into(), summary: "Extra".into(), start: t::local_to_utc(today, 3 * 3600), end: t::local_to_utc(today, 4 * 3600), ..Default::default() };
        wait(&store.save_event(&src.id, e, None, None).unwrap()).unwrap();
        store.after_write(std::slice::from_ref(&src.id));
        let second = store.occurrences(today, today + 6);
        assert_eq!(second.len(), first.len() + 1);
        // hiding the calendar is seen
        let mut off = src.clone();
        off.enabled = false;
        store.set_sources(vec![off]);
        assert!(store.occurrences(today, today + 6).is_empty());
        // the number of ranges kept is bounded
        for d in 0..20 {
            store.occurrences(today + d, today + d);
        }
        assert_eq!(store.ranges.lock().unwrap().ranges.len(), RANGES_KEPT);
    }

    // spec: CAL-001
    #[test]
    fn local_calendars_are_files_in_the_shale_folder_of_the_config_directory() {
        let dir = default_local_dir();
        assert!(dir.ends_with(std::path::Path::new("shale").join("calendars")), "{}", dir.display());
        assert_eq!(dir.parent().and_then(|p| p.parent()), crate::userdirs::config_dir().as_deref().or(Some(&std::env::temp_dir())));
        let store = CalendarStore::new(vec![], dir.to_path_buf());
        // a new local calendar is one .ics file of that folder
        let src = store.new_local_source("Home", &[]);
        let SourceKind::Local { file } = &src.kind else { panic!("{src:?}") };
        assert!(file.starts_with(&dir) && file.extension().is_some_and(|e| e == "ics"), "{}", file.display());
        assert!(!file.exists(), "nothing is written until there is something to keep");
    }

    // spec: CAL-001
    #[test]
    fn local_calendar_sample_add_delete() {
        let dir = tmp("local");
        let mut store = CalendarStore::new(vec![], dir.to_path_buf());
        let src = store.new_local_source("Test", &[]);
        store.set_sources(vec![src.clone()]);
        let n = store.fill_sample(&src.id).unwrap();
        assert!(n > 10);
        assert!(file_of(&src).unwrap().exists(), "saved as an .ics file");
        let today = t::today();
        let occ = store.occurrences(today, today);
        // 5 one-off events today, plus the standup on weekdays (Monday = 0 … Friday = 4)
        assert!(occ.len() >= 5, "today has several events, got {}", occ.len());
        let standup = occ.iter().any(|o| store.events[&src.id][o.event].summary == "Team standup");
        assert_eq!(standup, t::weekday(today) < 5, "the standup repeats on weekdays only");
        let busy = store.occurrences(today + 2, today + 2);
        assert!(busy.len() >= 10, "the busy day is busy");
        // a reload from the file gives the same events
        let mut again = CalendarStore::new(vec![src.clone()], dir.to_path_buf());
        again.reload_local();
        assert_eq!(again.events[&src.id].len(), store.events[&src.id].len());
        // add and delete
        let e = Event { uid: "mine".into(), summary: "Dentist".into(), start: t::local_to_utc(today + 5, 8 * 3600), end: t::local_to_utc(today + 5, 9 * 3600), ..Default::default() };
        wait(&store.save_event(&src.id, e.clone(), None, None).unwrap()).unwrap();
        store.after_write(std::slice::from_ref(&src.id));
        assert!(store.occurrences(today + 5, today + 5).iter().any(|o| store.event(o).unwrap().summary == "Dentist"));
        wait(&store.delete_event(&src.id, e, None).unwrap()).unwrap();
        store.after_write(std::slice::from_ref(&src.id));
        assert!(!store.occurrences(today + 5, today + 5).iter().any(|o| store.event(o).unwrap().summary == "Dentist"));
        // disabled calendars are hidden
        let mut off = src.clone();
        off.enabled = false;
        store.set_sources(vec![off]);
        assert!(store.occurrences(today, today).is_empty());
    }

    pub(crate) fn wait(j: &Job) -> Result<String, String> {
        let end = std::time::Instant::now() + test_dir::HANG_GUARD;
        while std::time::Instant::now() < end {
            if let Some(r) = job_result(j) {
                return r;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("job did not finish")
    }

    // spec: JOB-002
    #[test]
    fn a_panicking_save_job_ends_with_an_error() {
        let job = run_job(|| panic!("server sent rubbish"), None);
        let e = wait(&job).unwrap_err();
        assert!(e.contains("server sent rubbish"), "{e}");
    }

    // spec: SEC-007
    #[test]
    fn passwords_stay_out_of_debug_output() {
        let s = format!("{:?}", SourceKind::Caldav { url: "https://x/".into(), username: "ada".into(), password: "x".into() });
        assert!(!s.contains("\"x\"") && s.contains("***"), "{s}");
    }

    // spec: CAL-001, CFG-001
    #[test]
    fn config_round_trip() {
        let s = vec![
            CalendarSource { id: "a".into(), name: "Home".into(), color: "#ff0000".into(), enabled: true, sync_minutes: 15, kind: SourceKind::Local { file: "/x/a.ics".into() } },
            CalendarSource { id: "b".into(), name: "Work".into(), color: "#00ff00".into(), enabled: false, sync_minutes: 5, kind: SourceKind::Caldav { url: "https://dav".into(), username: "u".into(), password: "p".into() } },
        ];
        let j = serde_json::to_string(&s).unwrap();
        assert!(j.contains("\"type\":\"local\"") && j.contains("\"type\":\"caldav\""));
        let back: Vec<CalendarSource> = serde_json::from_str(&j).unwrap();
        assert_eq!(back, s);
    }

    // spec: CAL-007, CAL-012
    #[test]
    fn one_date_is_removed_and_the_rest_of_the_file_stays_as_it_was() {
        if !t::zone_known("Europe/Berlin") {
            return; // no zoneinfo on this system
        }
        let _dir = tmp("one-date");
        let mut store = CalendarStore::new(vec![], _dir.to_path_buf());
        let src = store.new_local_source("Home", &[]);
        let file = file_of(&src).unwrap().to_path_buf();
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        crate::fsutil::write_atomic(&file, ics::tests::RICH.as_bytes()).unwrap();
        store.set_sources(vec![src.clone()]);
        let series = store.events[&src.id].iter().find(|e| e.rrule.is_some()).unwrap().clone();
        let changed = store.events[&src.id].iter().find(|e| e.recurrence_id.is_some()).unwrap().clone();
        let at = |d: u32, h: i64| series.at_wall(days_from_civil(2026, 1, d), h * 3600);
        // a plain date of the series: it gets an excluded date
        wait(&store.delete_occurrence(&src.id, &series, at(19, 9), None).unwrap()).unwrap();
        let text = crate::fsutil::read_to_string(&file).unwrap();
        assert!(text.contains("EXDATE;TZID=Europe/Berlin:20260107T090000\r\n") && text.contains("EXDATE;TZID=Europe/Berlin:20260119T090000\r\n"), "{text}");
        // everything else of the file is there as it was: the task, the people, the reminders, the unknown lines, the changed date
        for keep in [
            "BEGIN:VTODO",
            "SUMMARY:Buy milk",
            "CALSCALE:GREGORIAN",
            "PARTSTAT=ACCEPTED",
            "ACTION:EMAIL",
            "X-APPLE-TRAVEL-ADVISORY-BEHAVIOR:AUTOMATIC",
            "CLASS:PRIVATE",
            "X-LIC-LOCATION:Europe/Berlin",
            "SUMMARY:Standup (late)",
            "RDATE;TZID=Europe/Berlin:20260110T090000",
            "RRULE:FREQ=WEEKLY;BYDAY=MO,WE;WKST=MO",
        ] {
            assert!(text.contains(keep), "{keep} in {text}");
        }
        store.reload_local();
        // the date that was changed on its own: its copy goes, and the series leaves the date out
        wait(&store.delete_occurrence(&src.id, &changed, changed.start, None).unwrap()).unwrap();
        store.reload_local();
        let evs = &store.events[&src.id];
        assert_eq!(evs.len(), 1, "only the series is left");
        assert!(evs[0].exdates.contains(&at(12, 9)) && evs[0].exdates.contains(&at(19, 9)) && evs[0].exdates.len() == 3);
        let days: Vec<i64> = store.occurrences(days_from_civil(2026, 1, 5) - 1, days_from_civil(2026, 1, 22)).iter().map(|o| evs[0].wall(o.start).0 - days_from_civil(2026, 1, 5)).collect();
        assert_eq!(days, vec![0, 5, 9, 16], "5 Jan, the extra 10 Jan, 14 Jan, 21 Jan; 7, 12 and 19 Jan are left out");
        assert!(crate::fsutil::read_to_string(&file).unwrap().contains("BEGIN:VTODO"));
    }

    fn trash_files(dir: &std::path::Path) -> Vec<PathBuf> {
        let mut v = vec![];
        for day in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            for f in std::fs::read_dir(day.path()).into_iter().flatten().flatten() {
                v.push(f.path());
            }
        }
        v.sort();
        v
    }

    // spec: CAL-011, CAL-017
    #[test]
    fn a_deleted_event_is_kept_in_the_calendar_trash() {
        let _dir = tmp("trash");
        let mut store = CalendarStore::new(vec![], _dir.to_path_buf());
        let src = store.new_local_source("Home", &[]);
        store.set_sources(vec![src.clone()]);
        let e = Event { uid: "a/b".into(), summary: "Dentist".into(), start: 1_800_000_000, end: 1_800_003_600, ..Default::default() };
        wait(&store.save_event(&src.id, e.clone(), None, None).unwrap()).unwrap();
        store.reload_local();
        let msg = wait(&store.delete_event(&src.id, e.clone(), None).unwrap()).unwrap();
        let files = trash_files(&store.trash_dir);
        assert_eq!(files.len(), 1, "{files:?}");
        assert!(msg.contains(&files[0].display().to_string()), "the message says where the copy is: {msg}");
        assert!(files[0].file_name().unwrap().to_string_lossy().starts_with("a_b"), "a safe name from the uid");
        assert!(std::fs::read_to_string(&files[0]).unwrap().contains("SUMMARY:Dentist"));
        // owner-only: the folders that hold the copy are closed to everyone else
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for dir in [store.trash_dir.clone(), files[0].parent().unwrap().to_path_buf()] {
                assert_eq!(std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700, "{}", dir.display());
            }
        }
        // the same event deleted again never overwrites the first copy
        wait(&store.save_event(&src.id, e.clone(), None, None).unwrap()).unwrap();
        store.reload_local();
        wait(&store.delete_event(&src.id, e.clone(), None).unwrap()).unwrap();
        let files = trash_files(&store.trash_dir);
        assert_eq!(files.len(), 2, "{files:?}");
        assert!(files.iter().any(|f| f.to_string_lossy().ends_with("a_b-2.ics")));
        // a copy that cannot be written stops the delete
        wait(&store.save_event(&src.id, e.clone(), None, None).unwrap()).unwrap();
        store.reload_local();
        let blocked_dir = tmp("trash-blocked");
        let blocked = blocked_dir.join("trash");
        std::fs::write(&blocked, b"a file, not a folder").unwrap();
        store.trash_dir = blocked;
        let err = wait(&store.delete_event(&src.id, e, None).unwrap()).unwrap_err();
        assert!(err.contains("nothing was deleted"), "{err}");
        store.reload_local();
        assert!(store.events[&src.id].iter().any(|x| x.uid == "a/b"), "the event is still there");
    }

    // spec: CAL-011, CAL-017
    #[test]
    fn deleting_one_date_keeps_the_whole_series_as_it_was() {
        if !t::zone_known("Europe/Berlin") {
            return;
        }
        let _dir = tmp("trash-one");
        let mut store = CalendarStore::new(vec![], _dir.to_path_buf());
        let src = store.new_local_source("Home", &[]);
        let file = file_of(&src).unwrap().to_path_buf();
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        crate::fsutil::write_atomic(&file, ics::tests::RICH.as_bytes()).unwrap();
        store.set_sources(vec![src.clone()]);
        let series = store.events[&src.id].iter().find(|e| e.rrule.is_some()).unwrap().clone();
        wait(&store.delete_occurrence(&src.id, &series, series.at_wall(days_from_civil(2026, 1, 19), 9 * 3600), None).unwrap()).unwrap();
        let files = trash_files(&store.trash_dir);
        assert_eq!(files.len(), 1);
        let kept = std::fs::read_to_string(&files[0]).unwrap();
        assert!(kept.contains("SUMMARY:Standup (late)") && !kept.contains("20260119T090000"), "the series with its changed date, before the change: {kept}");
    }

    // spec: SEC-059
    #[test]
    fn sec_059_a_local_calendar_file_over_the_cap_is_an_error_and_is_not_overwritten() {
        let dir = tmp("sec059");
        let file = dir.join("big.ics");
        std::fs::File::create(&file).unwrap().set_len(crate::limits::MAX_ICS_FILE_BYTES as u64 + 1).unwrap();
        assert!(local_read(&file).unwrap_err().contains("could not read"));
        assert!(local_save(&file, None, "x", &[]).is_err(), "what cannot be read is not written over");
        assert_eq!(std::fs::metadata(&file).unwrap().len(), crate::limits::MAX_ICS_FILE_BYTES as u64 + 1);
    }

    // spec: SEC-056
    #[cfg(unix)]
    #[test]
    fn sec_056_a_local_calendar_saves_normally_and_never_through_a_link() {
        let dir = tmp("sec056");
        let outside = tmp("sec056-outside");
        let plain = dir.join("plain.ics");
        local_save(&plain, None, "Home", &[]).unwrap();
        local_save(&plain, None, "Home", &[]).unwrap();
        assert!(std::fs::read_to_string(&plain).unwrap().contains("BEGIN:VCALENDAR"));
        std::fs::write(outside.join("target.ics"), "outside").unwrap();
        let linked = dir.join("linked.ics");
        std::os::unix::fs::symlink(outside.join("target.ics"), &linked).unwrap();
        let err = local_save(&linked, None, "Home", &[]).unwrap_err();
        assert!(err.contains("could not save"), "{err}");
        assert_eq!(std::fs::read_to_string(outside.join("target.ics")).unwrap(), "outside", "the target of the link is untouched");
    }
    // spec: SEC-056
    #[cfg(unix)]
    #[test]
    fn sec_056_a_calendar_in_a_linked_vault_folder_is_refused_and_one_in_a_plain_folder_or_outside_the_vault_saves() {
        let vault = tmp("sec056-vault");
        let outside = tmp("sec056-elsewhere");
        let data = tmp("sec056-data");
        // a folder of the vault that is a link to a folder outside it
        std::os::unix::fs::symlink(&*outside, vault.join("Calendars")).unwrap();
        let err = local_save(&vault.join("Calendars").join("a.ics"), Some(&vault), "Home", &[]).unwrap_err();
        assert!(err.contains("could not save"), "{err}");
        assert_eq!(std::fs::read_dir(&*outside).unwrap().count(), 0, "nothing was written behind the link");
        // a normal folder of the vault saves, also a folder that is new
        let plain = vault.join("Plain").join("sub").join("a.ics");
        local_save(&plain, Some(&vault), "Home", &[]).unwrap();
        assert!(std::fs::read_to_string(&plain).unwrap().contains("BEGIN:VCALENDAR"));
        // a calendar outside the vault: the folder is the base, a link at the file itself is still refused
        let apart = data.join("a.ics");
        local_save(&apart, Some(&vault), "Home", &[]).unwrap();
        assert!(apart.exists());
        std::fs::write(outside.join("t.ics"), "outside").unwrap();
        let linked = data.join("l.ics");
        std::os::unix::fs::symlink(outside.join("t.ics"), &linked).unwrap();
        assert!(local_save(&linked, Some(&vault), "Home", &[]).is_err());
        assert_eq!(std::fs::read_to_string(outside.join("t.ics")).unwrap(), "outside");
    }

    /// A store with one local calendar "Home" that holds the events `uids` (one hour each, from `start`), loaded.
    fn home_with(tag: &str, uids: &[&str]) -> (CalendarStore, CalendarSource, PathBuf, test_dir::TestDir) {
        let dir = tmp(tag);
        let mut store = CalendarStore::new(vec![], dir.to_path_buf());
        let src = store.new_local_source("Home", &[]);
        let file = file_of(&src).unwrap().to_path_buf();
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let events: Vec<Event> = uids.iter().enumerate().map(|(i, u)| Event { uid: (*u).into(), summary: format!("Event {u}"), start: 1_800_000_000 + i as i64 * 7200, end: 1_800_003_600 + i as i64 * 7200, ..Default::default() }).collect();
        crate::fsutil::write_atomic(&file, ics::to_ics("Home", &events).as_bytes()).unwrap();
        store.set_sources(vec![src.clone()]);
        (store, src, file, dir)
    }

    // spec: CAL-053
    #[test]
    fn cal_053_an_event_that_another_program_changed_since_it_was_loaded_is_not_replaced_by_a_save_or_a_delete() {
        let (store, src, file, _dir) = home_with("c53-changed", &["a", "b"]);
        let loaded = store.find(&src.id, "a").unwrap();
        // another program changes it after the window loaded the calendar
        let text = std::fs::read_to_string(&file).unwrap().replace("SUMMARY:Event a", "SUMMARY:Theirs");
        crate::fsutil::write_atomic(&file, text.as_bytes()).unwrap();
        let theirs = std::fs::read(&file).unwrap();
        // the line that undoes the fix: let `Local::write` replace the events of the UID without comparing them with `before`
        let edited = Event { summary: "Mine".into(), ..loaded.clone() };
        let err = wait(&store.save_event(&src.id, edited, Some((src.id.clone(), loaded.clone())), None).unwrap()).unwrap_err();
        assert!(err.contains("changed in the calendar file meanwhile"), "{err}");
        assert_eq!(std::fs::read(&file).unwrap(), theirs, "their change is still in the file");
        let err = wait(&store.delete_event(&src.id, loaded, None).unwrap()).unwrap_err();
        assert!(err.contains("changed in the calendar file meanwhile"), "{err}");
        assert_eq!(std::fs::read(&file).unwrap(), theirs);
    }

    // spec: CAL-053
    #[test]
    fn cal_053_an_event_moved_into_a_calendar_that_has_its_uid_is_refused_and_both_stay() {
        let (mut store, home, home_file, dir) = home_with("c53-taken", &["x"]);
        let mut work = store.new_local_source("Work", std::slice::from_ref(&home));
        work.id = "work".into();
        let work_file = dir.join("work.ics");
        work.kind = SourceKind::Local { file: work_file.clone() };
        let theirs = Event { uid: "x".into(), summary: "Already here".into(), start: 1_800_100_000, end: 1_800_103_600, ..Default::default() };
        crate::fsutil::write_atomic(&work_file, ics::to_ics("Work", &[theirs]).as_bytes()).unwrap();
        store.set_sources(vec![home.clone(), work.clone()]);
        let (home_before, work_before) = (std::fs::read(&home_file).unwrap(), std::fs::read(&work_file).unwrap());
        let moving = store.find(&home.id, "x").unwrap();
        let err = wait(&store.save_event(&work.id, moving.clone(), Some((home.id.clone(), moving)), None).unwrap()).unwrap_err();
        assert!(err.contains("same ID already exists"), "{err}");
        assert_eq!((std::fs::read(&home_file).unwrap(), std::fs::read(&work_file).unwrap()), (home_before, work_before), "nothing was replaced or removed");
    }

    // spec: CAL-053
    #[test]
    fn cal_053_edits_that_run_at_the_same_time_on_one_file_all_stay() {
        let (store, src, file, _dir) = home_with("c53-lock", &["seed"]);
        let backend = |n: usize| {
            let (target, _) = store.target(&src.id).unwrap();
            let e = Event { uid: format!("new-{n}"), summary: format!("New {n}"), start: 1_800_200_000 + n as i64 * 3600, end: 1_800_203_600 + n as i64 * 3600, ..Default::default() };
            std::thread::spawn(move || target.write(&[e], false, &[]))
        };
        let threads: Vec<_> = (0..16).map(backend).collect();
        for t in threads {
            t.join().unwrap().unwrap();
        }
        let uids: HashSet<String> = ics::parse_ics(&std::fs::read_to_string(&file).unwrap()).into_iter().map(|e| e.uid).collect();
        assert_eq!(uids.len(), 17, "{uids:?}");
    }

    // spec: CAL-053
    #[test]
    fn cal_053_a_file_in_the_vault_is_written_under_the_vaults_tree_lock_and_one_outside_is_not() {
        let vault = tmp("c53-vault");
        let inside = vault.join("cal").join("a.ics");
        let elsewhere = tmp("c53-outside");
        let outside = elsewhere.join("b.ics");
        assert!(in_vault(&inside, Some(&*vault)));
        assert!(!in_vault(&outside, Some(&*vault)));
        assert!(!in_vault(&inside, None));
        // a write waits for the lock and goes on when the sync lets go
        let tree = crate::git::TreeLock::default();
        let held = tree.try_hold().unwrap();
        let (file, root, t2) = (inside.clone(), vault.to_path_buf(), tree.clone());
        let writer = std::thread::spawn(move || local_update(&file, Some(&root), &t2, None, "A", |_| Ok(Some(vec![]))));
        drop(held);
        writer.join().unwrap().unwrap();
        assert!(inside.exists());
        assert!(tree.try_hold().is_some(), "the lock is given back");
    }

    // spec: CAL-062, DATA-050
    // the break: leave out the look at the vault in `local_update` (the folder is made again through the other spelling, and written without the lock)
    #[cfg(unix)]
    #[test]
    fn cal_062_a_calendar_reached_by_another_spelling_of_the_path_does_not_make_the_vault_again() {
        let base = tmp("c62-spelling");
        let vault = crate::known_vaults::canonical(&base).join("vault");
        std::fs::create_dir(&vault).unwrap();
        let elsewhere = tmp("c62-spelling-link");
        std::os::unix::fs::symlink(&*base, elsewhere.join("link")).unwrap();
        let file = elsewhere.join("link").join("vault").join("a.ics");
        let tree = crate::git::TreeLock::for_vault(&vault);
        local_update(&file, Some(&vault), &tree, None, "A", |_| Ok(Some(vec![]))).unwrap();
        assert!(vault.join("a.ics").exists());
        std::fs::remove_dir_all(&vault).unwrap();
        assert!(local_update(&file, Some(&vault), &tree, None, "A", |_| Ok(Some(vec![]))).is_err());
        assert!(!vault.exists(), "the folder is not made again");
    }

    // spec: CAL-062
    // the break: leave out `target.holds` in `finish_move`: the event is removed from the old calendar though the new one does not have it
    #[test]
    fn cal_062_a_move_removes_the_event_from_the_old_calendar_only_after_the_file_was_read_back() {
        let vault = tmp("c62-vault");
        let file = vault.join("a.ics");
        let local = backend::Local { file: file.clone(), name: "Home".into(), vault: Some(vault.to_path_buf()), tree: crate::git::TreeLock::for_vault(&vault), seen: Default::default(), noted: None };
        let target: Target = Arc::new(local);
        // a series with a changed date, and texts that the file writes in another form
        let master = Event { uid: "m".into(), summary: "Plan; a, b".into(), description: "one\ntwo".into(), start: 1_800_000_000, end: 1_800_003_600, attendees: vec!["Ada <ada@example.org>".into()], ..Default::default() };
        let parts = [Event { rrule: Some("FREQ=DAILY;COUNT=3".into()), ..master.clone() }, Event { recurrence_id: Some(1_800_086_400), summary: "Later".into(), start: 1_800_090_000, end: 1_800_093_600, ..master }];
        write_to(&target, &parts, false, &[]).unwrap();
        let removed = std::cell::Cell::new(0);
        let finish = || {
            finish_move(&target, &parts, ("Home", "Work"), || {
                removed.set(removed.get() + 1);
                Ok(PathBuf::new())
            })
        };
        assert_eq!((finish().unwrap().as_str(), removed.get()), ("Moved to “Home”", 1));
        // the file does not have it: another program put its own version there, or it went
        std::fs::write(&file, ics::to_ics("", &[])).unwrap();
        let why = finish().unwrap_err();
        assert!(why.contains("could not be read back") && why.contains("It stays in “Work”"), "{why}");
        std::fs::remove_file(&file).unwrap();
        assert!(finish().is_err());
        assert_eq!(removed.get(), 1, "nothing more was removed");
    }

    // spec: SYNC-145, CAL-053, CAL-021
    #[test]
    fn sync_145_a_calendar_file_in_the_vault_that_was_seen_there_and_whose_folder_was_moved_before_the_click_is_not_made_again_at_the_old_place() {
        let vault = tmp("s145-vault");
        let (dir, tree) = (vault.join("cal"), crate::git::TreeLock::for_vault(&vault));
        let file = dir.join("a.ics");
        local_update(&file, Some(&*vault), &tree, None, "A", |_| Ok(Some(vec![]))).unwrap();
        assert!(file.exists());
        // the store read the file and it was there: it remembers the count of moves of that time
        let seen = Some(tree.moves());
        // the folder of the calendar is renamed, before the person clicks Save
        std::fs::rename(&dir, vault.join("moved")).unwrap();
        tree.hold().moved();
        // the break: leave out the check of `seen` in `local_update` (the folder and an almost empty calendar are made at the old place)
        let err = local_update(&file, Some(&*vault), &tree, seen, "A", |_| Ok(Some(vec![]))).unwrap_err();
        assert_eq!(err, FILE_MOVED);
        assert!(!dir.exists(), "no folder was made at the old place");
        // a calendar that never was seen there is made, and so is its folder (CAL-021)
        let fresh = vault.join("new").join("b.ics");
        local_update(&fresh, Some(&*vault), &tree, None, "B", |_| Ok(Some(vec![]))).unwrap();
        assert!(fresh.exists());
        // a file that was deleted by hand, with its folder there and no move since, is made again as before
        let seen = Some(tree.moves());
        std::fs::remove_file(&fresh).unwrap();
        local_update(&fresh, Some(&*vault), &tree, seen, "B", |_| Ok(Some(vec![]))).unwrap();
        assert!(fresh.exists());
        // a file outside the vault is as before: no lock, no check
        let elsewhere = tmp("s145-outside");
        let outside = elsewhere.join("deep").join("c.ics");
        local_update(&outside, Some(&*vault), &tree, Some(0), "C", |_| Ok(Some(vec![]))).unwrap();
        assert!(outside.exists());
    }

    // spec: CAL-053
    #[test]
    fn cal_053_a_file_with_more_events_than_shale_reads_is_not_saved_over() {
        let dir = tmp("c53-limit");
        let file = dir.join("big.ics");
        let mut text = String::from("BEGIN:VCALENDAR\r\nVERSION:2.0\r\n");
        for n in 0..ics::MAX_ICS_EVENTS + 3 {
            text.push_str(&format!("BEGIN:VEVENT\r\nUID:u{n}\r\nDTSTART:20261110T090000Z\r\nDTEND:20261110T100000Z\r\nSUMMARY:E\r\nEND:VEVENT\r\n"));
        }
        text.push_str("END:VCALENDAR\r\n");
        crate::fsutil::write_atomic(&file, text.as_bytes()).unwrap();
        let err = local_update(&file, None, &crate::git::TreeLock::default(), None, "Big", |mut evs| {
            evs.push(Event { uid: "more".into(), ..Default::default() });
            Ok(Some(evs))
        })
        .unwrap_err();
        assert!(err.contains("more events than Shale reads"), "{err}");
        assert_eq!(std::fs::read(&file).unwrap(), text.as_bytes(), "the events above the limit are still in the file");
    }

    // spec: CAL-053
    #[test]
    fn cal_053_the_sample_events_are_not_written_over_a_file_that_another_program_changed() {
        let (mut store, src, file, _dir) = home_with("c53-sample", &["a"]);
        let text = std::fs::read_to_string(&file).unwrap().replace("SUMMARY:Event a", "SUMMARY:Theirs");
        crate::fsutil::write_atomic(&file, text.as_bytes()).unwrap();
        let theirs = std::fs::read(&file).unwrap();
        let err = store.fill_sample(&src.id).unwrap_err();
        assert!(err.contains("changed in the calendar file meanwhile"), "{err}");
        assert_eq!(std::fs::read(&file).unwrap(), theirs);
        // loaded again, the samples are added to what the file holds
        store.reload_local();
        assert!(store.fill_sample(&src.id).unwrap() > 10);
        assert!(std::fs::read_to_string(&file).unwrap().contains("SUMMARY:Theirs"));
    }
    // ----- another program saves the calendar file between the read and the replace (DATA-032, CAL-053, #1433) -----

    /// The text of a calendar file with these events.
    fn calendar_text(uids: &[&str]) -> String {
        ics::to_ics("Home", &uids.iter().map(|u| timed(u, 20_000, 9, 0, 30, &format!("Event {u}"))).collect::<Vec<_>>())
    }

    fn uids_in(file: &std::path::Path) -> Vec<String> {
        local_read(file).unwrap().into_iter().map(|e| e.uid).collect()
    }

    // spec: DATA-032, CAL-053
    #[test]
    fn data_032_a_calendar_file_that_another_program_saves_meanwhile_keeps_its_events_and_the_change_runs_on_them() {
        use crate::vault::race_tests::{hidden_in, their_moments};
        for plain in [false, true] {
            let dir = tmp(&format!("d32-cal-{plain}"));
            let file = dir.join("home.ics");
            if !plain && !shale_fsio::exchange_supported(&dir) {
                continue;
            }
            std::fs::write(&file, calendar_text(&["a"])).unwrap();
            // the break: in `local_write` replace the `write_file_bytes(...)` call by `crate::fsutil::write_atomic_in(&root, file, ...)` (answer `Ok(true)`, the unchecked write): "t" is gone and `runs` is 1
            let armed = their_moments(&file, &[Some(calendar_text(&["a", "t"]).into_bytes())], plain, 0);
            let mut runs = 0;
            local_update(&file, None, &crate::git::TreeLock::default(), None, "Home", |mut evs| {
                runs += 1;
                evs.push(timed("b", 20_000, 11, 0, 30, "Event b"));
                Ok(Some(evs))
            })
            .unwrap();
            drop(armed);
            assert_eq!(runs, 2, "the change runs again on the new events");
            assert_eq!(uids_in(&file), ["a", "t", "b"], "plain {plain}");
            assert!(hidden_in(&dir).is_empty());
        }
    }

    // spec: DATA-032, CAL-053
    #[test]
    fn data_032_a_change_that_refuses_the_new_version_writes_nothing_and_a_file_saved_at_every_try_is_an_error() {
        use crate::vault::race_tests::{their_moments, Theirs};
        let dir = tmp("d32-cal-refuse");
        let file = dir.join("home.ics");
        if !shale_fsio::exchange_supported(&dir) {
            return;
        }
        std::fs::write(&file, calendar_text(&["a"])).unwrap();
        // the event is not what was loaded any more: the second run refuses, as the backends do
        // (made once: a `DTSTAMP` of another second is another text)
        let changed = calendar_text(&["a", "t"]);
        let armed = their_moments(&file, &[Some(changed.clone().into_bytes())], false, 0);
        let err = local_update(&file, None, &crate::git::TreeLock::default(), None, "Home", |evs| if evs.iter().any(|e| e.uid == "t") { Err(CHANGED_IN_FILE.to_string()) } else { Ok(Some(evs)) }).unwrap_err();
        drop(armed);
        assert_eq!(err, CHANGED_IN_FILE);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), changed, "their version is whole");
        // saved at every try
        let theirs: Vec<Theirs> = (0..crate::vault::NOTE_TRIES).map(|i| Some(calendar_text(&["a", &format!("s{i}")]).into_bytes())).collect();
        // the break: in `local_update` read `for _ in 0..1`, or end the function with `Ok(())` after the loop
        let armed = their_moments(&file, &theirs, false, 0);
        let mut runs = 0;
        let err = local_update(&file, None, &crate::git::TreeLock::default(), None, "Home", |evs| {
            runs += 1;
            Ok(Some(evs))
        })
        .unwrap_err();
        drop(armed);
        assert!(err.contains("again and again") && err.contains("nothing was written"), "{err}");
        assert_eq!(runs, crate::vault::NOTE_TRIES);
        assert_eq!(uids_in(&file), ["a".to_string(), format!("s{}", crate::vault::NOTE_TRIES - 1)]);
    }

    // spec: DATA-032, CAL-021, CAL-053
    #[test]
    fn data_032_a_calendar_file_that_is_deleted_between_the_read_and_the_replace_is_not_made_again() {
        use crate::vault::race_tests::their_moments;
        let dir = tmp("d32-cal-gone");
        let file = dir.join("home.ics");
        if !shale_fsio::exchange_supported(&dir) {
            return;
        }
        std::fs::write(&file, calendar_text(&["a"])).unwrap();
        // the break: in `local_write` answer the `NotFound` of the replace with `Ok(false)` (the next try reads no file and makes it)
        let armed = their_moments(&file, &[None], false, 0);
        let err = local_update(&file, None, &crate::git::TreeLock::default(), None, "Home", |evs| Ok(Some(evs))).unwrap_err();
        drop(armed);
        assert!(err.contains("deleted meanwhile"), "{err}");
        assert!(!file.exists());
        // not there at the read: a save makes it (CAL-021)
        local_update(&file, None, &crate::git::TreeLock::default(), None, "Home", |evs| Ok(Some(evs))).unwrap();
        assert!(file.exists());
    }
}
