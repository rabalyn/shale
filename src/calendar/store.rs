//! Calendar sources (local .ics files and CalDAV calendars), their loaded events, background
//! refresh of remote calendars, and sample events for trying the views out.

use crate::busy::{Busy, Cancel, Job as BusyJob, Key, LISTED_AFTER};
use crate::calendar::dav;
use crate::calendar::ics::{self, Event};
use crate::http_curl::{self, Account};
use crate::time::{self as t, days_from_civil};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::TryRecvError;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Serialize, Deserialize, Clone, PartialEq)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum SourceKind {
    /// an .ics file on this computer
    Local { file: PathBuf },
    /// a calendar on a CalDAV server
    /// (the password is kept in the system keyring when there is one; see `secrets`)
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
mod reschedule;
#[cfg(test)]
mod reschedule_tests;
pub use backend::{AddonCall, AddonLink, Synced, Unavailable};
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

/// Where a calendar's events are loaded from and written to (EXT-195): one backend for each kind of source.
type Target = Arc<dyn backend::CalendarBackend>;

fn local_read(file: &std::path::Path) -> Result<Vec<Event>, String> {
    match ics::read_file(file) {
        Ok(t) => Ok(ics::parse_ics(&t)),
        Err(_) if !file.exists() => Ok(vec![]),
        Err(e) => Err(format!("could not read {}: {e}", file.display())),
    }
}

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

fn local_write(file: &std::path::Path, vault: Option<&std::path::Path>, name: &str, events: &[Event]) -> Result<(), String> {
    // a link at the file itself or in a folder of it below the base is refused, never written through (SEC-056)
    let root = link_base(file, vault);
    crate::fsutil::ensure_no_links(&root, file).map_err(|e| format!("could not save {}: {e}", file.display()))?;
    std::fs::create_dir_all(file.parent().unwrap_or(std::path::Path::new(""))).map_err(|e| e.to_string())?;
    // what else the file holds (tasks, properties of another program) is written back as it is (CAL-012)
    let other = match ics::read_file(file) {
        Ok(t) => ics::parse_calendar(&t).other,
        Err(_) if !file.exists() => vec![],
        Err(e) => return Err(format!("could not read {}: {e}", file.display())),
    };
    crate::fsutil::write_atomic_in(&root, file, ics::to_ics_with(name, events, &other).as_bytes()).map_err(|e| format!("could not save {}: {e}", file.display()))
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

/// The days before today that a CalDAV calendar is loaded from (4 months, CAL-002).
pub(crate) const SYNC_DAYS_BACK: i64 = 120;
/// The days after today that a CalDAV calendar is loaded to (13 months, CAL-002).
pub(crate) const SYNC_DAYS_AHEAD: i64 = 400;

/// The time a CalDAV calendar is loaded for on `today` (a day number): 120 days (4 months) back
/// to 400 days (13 months) ahead, as UTC seconds (CAL-002).
fn sync_window(today: i64) -> (i64, i64) {
    ((today - SYNC_DAYS_BACK) * 86_400, (today + SYNC_DAYS_AHEAD) * 86_400)
}

/// The job of a calendar's sync: the state request, then the events when the version tag changed.
/// Cancel is looked at between the requests and the answer of one that ran is dropped; nothing is
/// written here, the events are taken in by `poll` as a whole, so a stop leaves the calendar as it
/// was (JOB-033).
pub(crate) fn load_calendar(url: &str, acct: &Account, known: Option<&str>, (from, to): (i64, i64), cancel: &Cancel) -> Result<Loaded, String> {
    let stopped = || cancel.is_cancelled().then(|| Err::<Loaded, String>(dav::STOPPED.into()));
    if let Some(r) = stopped() {
        return r;
    }
    let _flow = tracing::info_span!("flow.caldav_load", peer = "calendar").entered();
    // a failing state request (old servers) just means: load everything
    let st = tracing::info_span!("flow.caldav_load.calendar_state", peer = "caldav").in_scope(|| dav::calendar_state(url, acct)).unwrap_or_default();
    let loaded = if st.tag.is_some() && st.tag.as_deref() == known {
        Ok(Loaded { events: None, tag: st.tag, read_only: st.read_only })
    } else if let Some(r) = stopped() {
        r
    } else {
        tracing::info_span!("flow.caldav_load.fetch_events", peer = "caldav").in_scope(|| dav::fetch_events(url, acct, from, to)).map(|ev| Loaded { events: Some(ev), tag: st.tag, read_only: st.read_only })
    };
    // a stop that came while a request ran drops its answer
    stopped().unwrap_or(loaded)
}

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
            sync_calls: 0,
            known: HashMap::new(),
            read_only: HashSet::new(),
            fixes: Default::default(),
            generation: 0,
            trash_dir: local_dir.join(".calendar-trash"),
            local_dir,
            vault_root: None,
            ranges: Default::default(),
            undo: vec![],
            pending: vec![],
            own_extra: HashMap::new(),
            meeting_notes: HashMap::new(),
            meeting_notes_key: (0, 0),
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
        let window = sync_window(today);
        // the loaded range moves with the days: a calendar loaded on another day is loaded fully
        let known = self.known.get(&s.id).filter(|(_, day)| *day == today).map(|(tag, _)| tag.clone());
        // (a backend that sends only what changed is given what there is; the others read the whole window)
        let current = if matches!(s.kind, SourceKind::Addon { .. }) { self.events.get(&s.id).cloned().unwrap_or_default() } else { Vec::new() };
        // the job records in the dispatcher of whoever started it (DEV-026, DEV-028)
        let dispatch = tracing::dispatcher::get_default(|d| d.clone());
        let job = task.run(move || tracing::dispatcher::with_default(&dispatch, || backend.load(known.as_deref(), &current, window, &cancel)), || {});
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
                Err(e) if e == dav::STOPPED => {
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

    pub fn is_loading(&self) -> bool {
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

    fn write_local(&mut self, id: &str, events: Vec<Event>) -> Result<(), String> {
        let Some(s) = self.sources.iter().find(|s| s.id == id) else { return Err("no such calendar".into()) };
        let SourceKind::Local { file } = &s.kind else { return Err("only local calendars can be edited here".into()) };
        local_write(file, self.vault_root.as_deref(), &s.name, &events)?;
        self.events.insert(id.to_string(), events);
        self.generation += 1;
        Ok(())
    }

    /// Every loaded part (master and changed dates) of the event with this uid.
    fn series(&self, source_id: &str, uid: &str) -> Vec<Event> {
        self.events.get(source_id).into_iter().flatten().filter(|x| x.uid == uid).cloned().collect()
    }

    /// The backend of a calendar (EXT-195): made on the window's thread, used on a job's. An error says in words why the calendar cannot be reached now.
    fn backend_of(&self, s: &CalendarSource) -> Result<Target, String> {
        Ok(match &s.kind {
            SourceKind::Local { file } => Arc::new(backend::Local { file: file.clone(), name: s.name.clone(), vault: self.vault_root.clone() }),
            SourceKind::Caldav { url, username, password } => Arc::new(backend::Dav { url: url.clone(), acct: Account { url: url.clone(), username: username.clone(), password: password.clone() } }),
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

    /// Why the calendar `id` cannot be used now, for the note under it: its add-on is not installed or is switched off (EXT-187); none for a calendar
    /// of a file or a server, and for one whose add-on is there.
    pub fn unavailable(&self, id: &str) -> Option<Unavailable> {
        let SourceKind::Addon { addon, .. } = &self.sources.iter().find(|s| s.id == id)?.kind else { return None };
        match &self.link {
            Some(link) => link.unavailable(addon),
            None => Some(Unavailable { note: format!("The add-on {addon} is not available."), addon: addon.clone(), button: String::new() }),
        }
    }

    /// Save an event in the background.
    /// - new event (`original` None): created in `target_id`;
    /// - edited in the same calendar: replaced there;
    /// - moved to another calendar: written to the new calendar FIRST, and only when that
    ///   worked removed from the old one — so a failure never loses the event.
    pub fn save_event(&self, target_id: &str, event: Event, original: Option<(String, Event)>, ctx: Option<eframe::egui::Context>) -> Result<Job, String> {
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
        let in_place = original.is_some() && moved_from.is_none();
        // the rest of a repeating event's series travels with it
        let mut parts = vec![event.clone()];
        if let Some((sid, _)) = &original {
            parts.extend(self.events.get(sid).into_iter().flatten().filter(|x| x.uid == event.uid && x.recurrence_id != event.recurrence_id).cloned());
        }
        // the series starts at another time now: its changed single dates stay with the dates they replace
        if let (None, Some((_, old))) = (event.recurrence_id, &original) {
            let delta = old.wall_delta(&event);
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
        let (fixes, fix_source, uid) = (self.fixes.clone(), target_id.to_string(), event.uid.clone());
        let before = self.series(target_id, &event.uid);
        let old_series = original.as_ref().map(|(sid, old)| self.series(sid, &old.uid)).unwrap_or_default();
        let trash = self.trash_dir.clone();
        Ok(run_job(
            move || {
                // only a move is a flow of its own here; saving in place is `caldav_put` (DEV-028)
                let _flow = moved_from.is_some().then(|| tracing::info_span!("flow.caldav_move", peer = "calendar").entered());
                let write = tracing::info_span!("flow.caldav_move.write_new", peer = target.peer());
                let written = write.in_scope(|| write_to(&target, &parts, in_place, &before)).map_err(|e| format!("Could not save to “{target_name}”: {e}"))?;
                if let Some((href, etag)) = written {
                    fixes.lock().unwrap().push((fix_source, uid, href, etag));
                }
                if let Some(((old_target, old_name), old)) = moved_from {
                    // the event is safe in the new calendar either way
                    let remove = tracing::info_span!("flow.caldav_move.remove_old", peer = old_target.peer());
                    return Ok(match remove.in_scope(|| remove_from(&old_target, &old, &trash, &old_series)) {
                        Ok(_) => format!("Moved to “{target_name}”"),
                        Err(e) => format!("⚠ Saved to “{target_name}”, but could not remove it from “{old_name}”: {e}. The event is now in both calendars."),
                    });
                }
                Ok(format!("Saved to “{target_name}”"))
            },
            ctx,
        ))
    }

    /// Remove an event in the background (local or CalDAV).
    pub fn delete_event(&self, source_id: &str, event: Event, ctx: Option<eframe::egui::Context>) -> Result<Job, String> {
        let (target, name) = self.target(source_id)?;
        if self.read_only.contains(source_id) {
            return Err(format!("“{name}” is read-only"));
        }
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

    /// Fill a local calendar with sample events around today.
    pub fn fill_sample(&mut self, id: &str) -> Result<usize, String> {
        let mut evs = self.events.get(id).cloned().unwrap_or_default();
        let sample = sample_events(t::today());
        let n = sample.len();
        evs.extend(sample);
        self.write_local(id, evs)?;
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
        for _ in 0..500 {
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

    fn dav_source(id: &str, url: String) -> CalendarSource {
        CalendarSource { id: id.into(), name: id.into(), color: "#1971c2".into(), enabled: true, sync_minutes: DEFAULT_SYNC_MINUTES, kind: SourceKind::Caldav { url, username: "ada".into(), password: "x".into() } }
    }

    // spec: CAL-002
    #[test]
    fn a_calendar_is_loaded_from_4_months_back_to_13_months_ahead() {
        if std::process::Command::new("curl").arg("--version").output().is_err() {
            return;
        }
        let today = days_from_civil(2026, 11, 24);
        let (from, to) = sync_window(today);
        assert_eq!((t::civil_from_days(from / 86_400), t::civil_from_days(to / 86_400)), ((2026, 7, 27), (2027, 12, 29)));
        // the request that load_calendar sends names exactly that time
        let asked = Arc::new(Mutex::new(String::new()));
        let a2 = asked.clone();
        let (base, handle) = crate::http_curl::tests::mock_http(2, move |m, _, _, body| match m {
            "PROPFIND" => (207, r#"<d:multistatus xmlns:d="DAV:"/>"#.into()),
            _ => {
                *a2.lock().unwrap() = body.to_string();
                (207, r#"<d:multistatus xmlns:d="DAV:"/>"#.into())
            }
        });
        let acct = Account { url: format!("{base}/w/"), username: "ada".into(), password: "x".into() };
        load_calendar(&format!("{base}/w/"), &acct, None, (from, to), &Cancel::default()).unwrap();
        handle.join().unwrap();
        assert!(asked.lock().unwrap().contains(r#"<c:time-range start="20260727T000000Z" end="20271229T000000Z"/>"#), "{}", asked.lock().unwrap());
    }

    // spec: CAL-002
    #[test]
    fn each_calendar_has_its_own_sync_timer() {
        let mut a = dav_source("a", "http://127.0.0.1:1/a/".into());
        a.sync_minutes = 5;
        let mut b = dav_source("b", "http://127.0.0.1:1/b/".into());
        b.sync_minutes = 30;
        let mut off = dav_source("off", "http://127.0.0.1:1/c/".into());
        off.sync_minutes = 0;
        let _dir = tmp("timers");
        let mut store = CalendarStore::new(vec![a, b, off], _dir.to_path_buf());
        let now = Instant::now();
        assert_eq!(store.due_sources(now).len(), 3, "never loaded: all are due");
        store.last_sync.insert("a".into(), now);
        store.last_sync.insert("b".into(), now);
        store.last_sync.insert("off".into(), now);
        assert!(store.due_sources(now + Duration::from_secs(4 * 60)).is_empty());
        assert_eq!(store.due_sources(now + Duration::from_secs(6 * 60)), vec!["a".to_string()], "only the 5-minute calendar");
        assert_eq!(store.due_sources(now + Duration::from_secs(31 * 60)), vec!["a".to_string(), "b".to_string()], "0 = no automatic sync");
        // old settings files without the field get the default
        let s: CalendarSource = serde_json::from_str(r##"{"id":"x","name":"X","color":"#fff","enabled":true,"type":"caldav","url":"u","username":"","password":""}"##).unwrap();
        assert_eq!(s.sync_minutes, 15);
    }

    // spec: CAL-003
    #[test]
    fn moving_an_event_writes_first_and_removes_after() {
        if std::process::Command::new("curl").arg("--version").output().is_err() {
            return;
        }
        // calendar "rw" accepts writes and removals; "ro" refuses writes
        let log = Arc::new(Mutex::new(Vec::<String>::new()));
        let l2 = log.clone();
        let (base, _h) = crate::http_curl::tests::mock_http(40, move |method, path, _, _| {
            l2.lock().unwrap().push(format!("{method} {path}"));
            match (method, path) {
                ("PUT", p) if p.starts_with("/ro/") => (403, String::new()),
                ("PUT", _) => (201, String::new()),
                ("DELETE", _) => (204, String::new()),
                _ => (404, String::new()),
            }
        });
        let local_dir = tmp("move");
        let mut store = CalendarStore::new(vec![], local_dir.to_path_buf());
        let local = store.new_local_source("Home", &[]);
        store.set_sources(vec![local.clone(), dav_source("rw", format!("{base}/rw/")), dav_source("ro", format!("{base}/ro/"))]);
        // a local event
        let e = Event { uid: "u1".into(), summary: "Plan".into(), start: 1_800_000_000, end: 1_800_001_800, ..Default::default() };
        wait(&store.save_event(&local.id, e.clone(), None, None).unwrap()).unwrap();
        store.after_write(std::slice::from_ref(&local.id));
        // move it to the read-only calendar: refused, and it is still in the local calendar
        let err = wait(&store.save_event("ro", e.clone(), Some((local.id.clone(), e.clone())), None).unwrap()).unwrap_err();
        assert!(err.contains("permission"), "{err}");
        store.reload_local();
        assert!(store.find(&local.id, "u1").is_some(), "nothing lost when the new calendar refuses");
        // move it to the writable calendar: written there, then removed locally
        let ok = wait(&store.save_event("rw", e.clone(), Some((local.id.clone(), e.clone())), None).unwrap()).unwrap();
        assert!(ok.starts_with("Moved"), "{ok}");
        store.reload_local();
        assert!(store.find(&local.id, "u1").is_none());
        // and from the server calendar back to the local one: local write first, then DELETE
        let on_server = Event { href: Some(format!("{base}/rw/u1.ics")), etag: Some("\"e\"".into()), ..e.clone() };
        wait(&store.save_event(&local.id, on_server.clone(), Some(("rw".into(), on_server)), None).unwrap()).unwrap();
        store.reload_local();
        assert!(store.find(&local.id, "u1").is_some());
        // (the PROPFINDs / REPORTs in between are the calendars syncing)
        let calls: Vec<String> = log.lock().unwrap().iter().filter(|c| !c.starts_with("REPORT") && !c.starts_with("PROPFIND")).cloned().collect();
        assert_eq!(calls, vec!["PUT /ro/u1.ics".to_string(), "PUT /rw/u1.ics".into(), "DELETE /rw/u1.ics".into()]);
    }

    // spec: CAL-002
    #[test]
    fn a_change_during_a_sync_loads_again() {
        if std::process::Command::new("curl").arg("--version").output().is_err() {
            return;
        }
        let count = Arc::new(Mutex::new(0usize));
        let c2 = count.clone();
        let (base, _h) = crate::http_curl::tests::mock_http(10, move |m, _, _, _| {
            if m == "REPORT" {
                *c2.lock().unwrap() += 1;
                std::thread::sleep(Duration::from_millis(150));
            }
            (207, r#"<d:multistatus xmlns:d="DAV:"/>"#.to_string())
        });
        let _dir = tmp("again");
        let mut store = CalendarStore::new(vec![], _dir.to_path_buf());
        store.set_sources(vec![dav_source("a", format!("{base}/a/"))]);
        // saved while the first load is still running
        store.after_write(&["a".to_string()]);
        for _ in 0..300 {
            store.poll();
            if *count.lock().unwrap() >= 2 && !store.is_loading() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(*count.lock().unwrap(), 2, "loaded once more after the running load");
        // changing only the colour doesn't load it again
        let mut s = store.sources.clone();
        s[0].color = "#000000".into();
        store.set_sources(s);
        assert!(!store.is_loading());
    }

    // spec: JOB-001, CAL-002
    #[test]
    fn caldav_source_loads_in_the_background() {
        if std::process::Command::new("curl").arg("--version").output().is_err() {
            return;
        }
        let today = t::today();
        let (y, m, d) = t::civil_from_days(today);
        let ics = format!("BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:r1\r\nDTSTART;VALUE=DATE:{y:04}{m:02}{d:02}\r\nSUMMARY:Remote day\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n");
        let (base, _h) = crate::calendar::dav::tests::mock_server(ics);
        let src = CalendarSource {
            id: "dav1".into(),
            name: "Work".into(),
            color: "#1971c2".into(),
            enabled: true,
            sync_minutes: DEFAULT_SYNC_MINUTES,
            kind: SourceKind::Caldav { url: format!("{base}/calendars/ada/work/"), username: "ada".into(), password: "x".into() },
        };
        let _dir = tmp("dav");
        let mut store = CalendarStore::new(vec![src], _dir.to_path_buf());
        store.refresh_remote();
        for _ in 0..200 {
            if store.poll() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let occ = store.occurrences(today, today);
        assert_eq!(occ.len(), 1, "status: {:?}", store.status);
        assert_eq!(store.event(&occ[0]).unwrap().summary, "Remote day");
    }

    // spec: CAL-002
    #[test]
    fn unchanged_calendars_are_not_downloaded_again_and_read_only_ones_refuse_writes() {
        if std::process::Command::new("curl").arg("--version").output().is_err() {
            return;
        }
        let reports = Arc::new(Mutex::new(0usize));
        let r2 = reports.clone();
        let (base, _h) = crate::http_curl::tests::mock_http(10, move |m, _, _, _| {
            match m {
            "PROPFIND" => (207, r#"<d:multistatus xmlns:d="DAV:" xmlns:cs="http://calendarserver.org/ns/"><d:response><d:href>/ro/</d:href><d:propstat><d:prop><cs:getctag>7</cs:getctag><d:current-user-privilege-set><d:privilege><d:read/></d:privilege></d:current-user-privilege-set></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>"#.into()),
            _ => {
                *r2.lock().unwrap() += 1;
                (207, r#"<d:multistatus xmlns:d="DAV:"/>"#.into())
            }
        }
        });
        let _dir = tmp("ctag");
        let mut store = CalendarStore::new(vec![], _dir.to_path_buf());
        store.set_sources(vec![dav_source("ro", format!("{base}/ro/"))]);
        let settle = |store: &mut CalendarStore| {
            for _ in 0..300 {
                store.poll();
                if !store.is_loading() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        settle(&mut store);
        assert_eq!(*reports.lock().unwrap(), 1);
        assert!(store.read_only.contains("ro"));
        assert!(store.status["ro"].contains("read-only"), "{:?}", store.status);
        store.refresh_source("ro");
        settle(&mut store);
        assert_eq!(*reports.lock().unwrap(), 1, "same ctag: not downloaded again");
        store.sync_now("ro");
        settle(&mut store);
        assert_eq!(*reports.lock().unwrap(), 2, "Sync now always downloads");
        let e = Event { uid: "x".into(), summary: "X".into(), start: 1_800_000_000, end: 1_800_001_800, ..Default::default() };
        let err = store.save_event("ro", e, None, None).unwrap_err();
        assert!(err.contains("read-only"), "{err}");
    }

    // spec: CAL-032
    #[test]
    fn a_calendar_with_changed_credentials_is_downloaded_again_although_its_version_tag_is_the_same() {
        if std::process::Command::new("curl").arg("--version").output().is_err() {
            return;
        }
        let reports = Arc::new(Mutex::new(0usize));
        let r2 = reports.clone();
        let (base, _h) = crate::http_curl::tests::mock_http(10, move |m, _, _, _| {
            match m {
            "PROPFIND" => (207, r#"<d:multistatus xmlns:d="DAV:" xmlns:cs="http://calendarserver.org/ns/"><d:response><d:href>/w/</d:href><d:propstat><d:prop><cs:getctag>7</cs:getctag></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>"#.into()),
            _ => {
                *r2.lock().unwrap() += 1;
                (207, r#"<d:multistatus xmlns:d="DAV:"/>"#.into())
            }
        }
        });
        let _dir = tmp("edit-resync");
        let mut store = CalendarStore::new(vec![], _dir.to_path_buf());
        let src = dav_source("w", format!("{base}/w/"));
        store.set_sources(vec![src.clone()]);
        let settle = |store: &mut CalendarStore| {
            for _ in 0..300 {
                store.poll();
                if !store.is_loading() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        settle(&mut store);
        assert_eq!(*reports.lock().unwrap(), 1);
        // the same list again (Done without a change): the version tag is the same, nothing is downloaded
        store.set_sources(vec![src.clone()]);
        store.refresh_source("w");
        settle(&mut store);
        assert_eq!(*reports.lock().unwrap(), 1);
        // a new password (an edit saved with Done): it is loaded again with it
        let mut edited = src;
        edited.kind = SourceKind::Caldav { url: format!("{base}/w/"), username: "ada".into(), password: "new".into() };
        store.set_sources(vec![edited]);
        settle(&mut store);
        assert_eq!(*reports.lock().unwrap(), 2, "downloaded again, the old version tag is forgotten");
    }

    // spec: CAL-004
    #[test]
    fn a_write_keeps_the_new_version_tag() {
        if std::process::Command::new("curl").arg("--version").output().is_err() {
            return;
        }
        let (base, _h) = crate::http_curl::tests::mock_http_with(3, |m, _, _, _| match m {
            "PUT" => (204, "ETag: \"v2\"\r\n".into(), String::new()),
            _ => (404, String::new(), String::new()),
        });
        let _dir = tmp("etag");
        let mut store = CalendarStore::new(vec![], _dir.to_path_buf());
        store.sources = vec![dav_source("a", format!("{base}/a/"))];
        let e = Event { uid: "u".into(), summary: "U".into(), start: 1_800_000_000, end: 1_800_001_800, href: Some(format!("{base}/a/u.ics")), etag: Some("\"v1\"".into()), ..Default::default() };
        store.events.insert("a".into(), vec![e.clone()]);
        wait(&store.save_event("a", e.clone(), Some(("a".into(), e)), None).unwrap()).unwrap();
        assert!(store.apply_fixes());
        assert_eq!(store.events["a"][0].etag.as_deref(), Some("\"v2\""));
    }

    // spec: SEC-007
    #[test]
    fn passwords_stay_out_of_debug_output() {
        let s = format!("{:?}", dav_source("a", "https://x/".into()).kind);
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

    // spec: CAL-012, CAL-007, CAL-004
    #[test]
    fn a_caldav_save_sends_back_everything_that_was_read() {
        if std::process::Command::new("curl").arg("--version").output().is_err() || !t::zone_known("Europe/Berlin") {
            return;
        }
        let bodies = Arc::new(Mutex::new(Vec::<(String, String)>::new()));
        let b2 = bodies.clone();
        let (base, _h) = crate::http_curl::tests::mock_http(40, move |method, _, headers, body| {
            if method == "PUT" {
                b2.lock().unwrap().push((headers.to_string(), body.to_string()));
                return (204, String::new());
            }
            (404, String::new())
        });
        let _dir = tmp("dav-lossless");
        let mut store = CalendarStore::new(vec![], _dir.to_path_buf());
        store.set_sources(vec![dav_source("work", format!("{base}/work/"))]);
        let mut evs = ics::parse_ics(ics::tests::RICH);
        for e in &mut evs {
            e.href = Some(format!("{base}/work/rich-1.ics"));
            e.etag = Some("\"v1\"".into());
        }
        store.events.insert("work".into(), evs.clone());
        // the title of the series changes
        let edited = Event { summary: "Daily".into(), ..evs[0].clone() };
        wait(&store.save_event("work", edited, Some(("work".into(), evs[0].clone())), None).unwrap()).unwrap();
        // one date of the series is changed on its own
        let one = Event { summary: "Standup, long".into(), ..evs[0].override_at(evs[0].at_wall(days_from_civil(2026, 1, 21), 9 * 3600), evs[0].at_wall(days_from_civil(2026, 1, 21), 11 * 3600)) };
        wait(&store.save_event("work", one.clone(), Some(("work".into(), one)), None).unwrap()).unwrap();
        // and one date is removed
        wait(&store.delete_occurrence("work", &evs[0], evs[0].at_wall(days_from_civil(2026, 1, 26), 9 * 3600), None).unwrap()).unwrap();
        let sent = bodies.lock().unwrap().clone();
        assert_eq!(sent.len(), 3);
        for (headers, body) in &sent {
            assert!(headers.to_ascii_lowercase().contains("if-match: \"v1\""), "only if nobody changed it meanwhile: {headers}");
            for keep in [
                "BEGIN:VTIMEZONE",
                "X-LIC-LOCATION:Europe/Berlin",
                "DTSTART;TZID=Europe/Berlin:20260105T090000",
                "RRULE:FREQ=WEEKLY;BYDAY=MO,WE;WKST=MO",
                "RDATE;TZID=Europe/Berlin:20260110T090000",
                "ATTENDEE;CN=Bob;PARTSTAT=ACCEPTED;ROLE=REQ-PARTICIPANT:mailto:bob@example.com",
                "ACTION:EMAIL",
                "TRIGGER;VALUE=DATE-TIME:20260105T080000Z",
                "X-APPLE-TRAVEL-ADVISORY-BEHAVIOR:AUTOMATIC",
                "CLASS:PRIVATE",
                "STATUS:TENTATIVE",
                "TRANSP:TRANSPARENT",
                "CATEGORIES:Work,Team",
                "RECURRENCE-ID;TZID=Europe/Berlin:20260112T090000",
                "SUMMARY:Standup (late)",
            ] {
                assert!(body.replace("\r\n ", "").contains(keep), "{keep} in {body}");
            }
        }
        assert!(sent[0].1.contains("SUMMARY:Daily\r\n") && !sent[0].1.contains("SUMMARY;LANGUAGE=de:Standup"));
        let second = sent[1].1.replace("\r\n ", "");
        assert!(second.contains("RECURRENCE-ID;TZID=Europe/Berlin:20260121T090000") && second.contains("DTEND;TZID=Europe/Berlin:20260121T110000") && second.contains("SUMMARY:Standup\\, long"), "{second}");
        assert_eq!(second.matches("BEGIN:VEVENT").count(), 3, "the series, the date changed before and the new one");
        assert!(sent[2].1.contains("EXDATE;TZID=Europe/Berlin:20260126T090000\r\n") && sent[2].1.contains("EXDATE;TZID=Europe/Berlin:20260107T090000\r\n"), "{}", sent[2].1);
        // a series that moves an hour takes its changed dates along
        let later = Event { start: evs[0].start + 3600, end: evs[0].end + 3600, ..evs[0].clone() };
        wait(&store.save_event("work", later, Some(("work".into(), evs[0].clone())), None).unwrap()).unwrap();
        let last = bodies.lock().unwrap().last().unwrap().1.clone();
        assert!(last.contains("DTSTART;TZID=Europe/Berlin:20260105T100000\r\n") && last.contains("RECURRENCE-ID;TZID=Europe/Berlin:20260112T100000\r\n"), "{last}");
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

    /// A pretend CalDAV server whose first PROPFIND (of `held`, or of any path when `held` is
    /// `None`) waits for the test: it says it is there (`entered`), and answers when `release` is
    /// used or dropped. Every answer is an empty list. The server answers one request at a time,
    /// so while that one waits, no other request of any calendar is answered either.
    fn held_server(held: Option<&'static str>) -> (String, std::sync::mpsc::Receiver<()>, std::sync::mpsc::Sender<()>) {
        let (entered_tx, entered) = std::sync::mpsc::channel::<()>();
        let (release, gate) = std::sync::mpsc::channel::<()>();
        let first = std::sync::atomic::AtomicBool::new(true);
        let (base, _h) = crate::http_curl::tests::mock_http(60, move |m, path, _, _| {
            if m == "PROPFIND" && held.is_none_or(|h| h == path) && first.swap(false, std::sync::atomic::Ordering::SeqCst) {
                let _ = entered_tx.send(());
                let _ = gate.recv_timeout(Duration::from_secs(20));
            }
            (207, r#"<d:multistatus xmlns:d="DAV:"/>"#.to_string())
        });
        (base, entered, release)
    }

    fn poll_until_idle(store: &mut CalendarStore) {
        let start = Instant::now();
        while store.is_loading() {
            store.poll();
            assert!(start.elapsed() < Duration::from_secs(20), "the sync ends");
            std::thread::sleep(Duration::from_millis(5));
        }
        store.poll();
    }

    // spec: JOB-033
    #[test]
    fn job_033_each_calendar_syncs_as_its_own_task_that_cancel_stops_before_the_events_are_taken_in_and_the_next_run_completes() {
        if std::process::Command::new("curl").arg("--version").output().is_err() {
            return;
        }
        // whichever calendar asks first is held, and the one-at-a-time server answers the other
        // only after it, so both tasks certainly run when the list is read
        let (base, entered, release) = held_server(None);
        let _dir = tmp("job033");
        let mut store = CalendarStore::new(vec![], _dir.to_path_buf());
        let busy = store.busy.clone();
        store.set_sources(vec![dav_source("a", format!("{base}/a/")), dav_source("b", format!("{base}/b/"))]);
        entered.recv_timeout(Duration::from_secs(20)).expect("the first request of a calendar is on its way");
        // both run as tasks of their own, listed at once, with the calendar's name
        let labels: Vec<String> = busy.list().into_iter().map(|t| t.label).collect();
        assert_eq!(labels, ["Syncing the calendar “a”…", "Syncing the calendar “b”…"]);
        // a second start of the same calendar is refused, and the task is not made twice
        assert!(busy.begin(CAL_SYNC.with("a"), "again").is_none());
        store.refresh_source("a");
        assert_eq!(busy.list().len(), 2);
        // Cancel of one stops only that calendar
        let a = busy.info(&CAL_SYNC.with("a")).unwrap();
        assert!(a.cancellable && busy.cancel(a.id));
        assert!(busy.info(&CAL_SYNC.with("a")).is_some_and(|t| t.cancelling) && !busy.info(&CAL_SYNC.with("b")).is_some_and(|t| t.cancelling));
        release.send(()).unwrap();
        poll_until_idle(&mut store);
        assert!(busy.list().is_empty(), "every task has ended");
        assert_eq!(store.status.get("a").map(String::as_str), Some("sync stopped"));
        assert!(!store.events.contains_key("a"), "a stopped load takes nothing in: the calendar is as it was");
        assert!(store.status["b"].contains("0 events"), "{:?}", store.status);
        // the next run of the stopped calendar completes
        store.sync_now("a");
        poll_until_idle(&mut store);
        assert!(store.status["a"].contains("0 events") && store.events.contains_key("a"), "{:?}", store.status);
    }

    // spec: JOB-033
    #[test]
    fn job_033_the_timer_starts_a_quiet_sync_that_the_indicator_lists_only_after_two_seconds() {
        if std::process::Command::new("curl").arg("--version").output().is_err() {
            return;
        }
        let (base, entered, release) = held_server(Some("/a/"));
        let _dir = tmp("job033-quiet");
        let mut store = CalendarStore::new(vec![dav_source("a", format!("{base}/a/"))], _dir.to_path_buf());
        let busy = store.busy.clone();
        // a calendar that was never loaded is due: `poll` starts it, as the timer does
        store.poll();
        entered.recv_timeout(Duration::from_secs(20)).expect("the request is on its way");
        assert!(busy.info(&CAL_SYNC.with("a")).is_some(), "it runs, the views and the second-start check see it");
        assert!(busy.list().is_empty(), "but the indicator does not list it yet");
        assert_eq!(busy.list_at(Instant::now() + LISTED_AFTER).len(), 1, "after two seconds it does");
        release.send(()).unwrap();
        poll_until_idle(&mut store);
        assert!(busy.list().is_empty() && store.status["a"].contains("0 events"), "{:?}", store.status);
    }

    // spec: SEC-059
    #[test]
    fn sec_059_a_local_calendar_file_over_the_cap_is_an_error_and_is_not_overwritten() {
        let dir = tmp("sec059");
        let file = dir.join("big.ics");
        std::fs::File::create(&file).unwrap().set_len(crate::limits::MAX_ICS_FILE_BYTES as u64 + 1).unwrap();
        assert!(local_read(&file).unwrap_err().contains("could not read"));
        assert!(local_write(&file, None, "x", &[]).is_err(), "what cannot be read is not written over");
        assert_eq!(std::fs::metadata(&file).unwrap().len(), crate::limits::MAX_ICS_FILE_BYTES as u64 + 1);
    }

    // spec: SEC-056
    #[cfg(unix)]
    #[test]
    fn sec_056_a_local_calendar_saves_normally_and_never_through_a_link() {
        let dir = tmp("sec056");
        let outside = tmp("sec056-outside");
        let plain = dir.join("plain.ics");
        local_write(&plain, None, "Home", &[]).unwrap();
        local_write(&plain, None, "Home", &[]).unwrap();
        assert!(std::fs::read_to_string(&plain).unwrap().contains("BEGIN:VCALENDAR"));
        std::fs::write(outside.join("target.ics"), "outside").unwrap();
        let linked = dir.join("linked.ics");
        std::os::unix::fs::symlink(outside.join("target.ics"), &linked).unwrap();
        let err = local_write(&linked, None, "Home", &[]).unwrap_err();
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
        let err = local_write(&vault.join("Calendars").join("a.ics"), Some(&vault), "Home", &[]).unwrap_err();
        assert!(err.contains("could not save"), "{err}");
        assert_eq!(std::fs::read_dir(&*outside).unwrap().count(), 0, "nothing was written behind the link");
        // a normal folder of the vault saves, also a folder that is new
        let plain = vault.join("Plain").join("sub").join("a.ics");
        local_write(&plain, Some(&vault), "Home", &[]).unwrap();
        assert!(std::fs::read_to_string(&plain).unwrap().contains("BEGIN:VCALENDAR"));
        // a calendar outside the vault: the folder is the base, a link at the file itself is still refused
        let apart = data.join("a.ics");
        local_write(&apart, Some(&vault), "Home", &[]).unwrap();
        assert!(apart.exists());
        std::fs::write(outside.join("t.ics"), "outside").unwrap();
        let linked = data.join("l.ics");
        std::os::unix::fs::symlink(outside.join("t.ics"), &linked).unwrap();
        assert!(local_write(&linked, Some(&vault), "Home", &[]).is_err());
        assert_eq!(std::fs::read_to_string(outside.join("t.ics")).unwrap(), "outside");
    }
}
