//! Data usage and caches (USE, raba/shale#51): what Shale keeps on disk ("Saved", read-only)
//! and the caches it may throw away, each with one clear and one prune routine, retention
//! settings and a daily cleanup.
//!
//! - [`caches`]: the registry of caches (EXT-045): each cache with how it is measured, cleared and pruned.
//! - [`scan`]: counts the vault and the person's data outside it (background job).
//! - [`files`]: helpers for caches that are plain files.
//! - [`cleanup`]: when each cache was last cleared or pruned, and when the next cleanup is due.
//! - [`dialog`]: the Data usage dialog and the retention fields of Settings.
//!
//! The clear and prune routines of a cache live in the module that owns it (`image_cache`,
//! `social::post_index`, `mail_store`, `tagwords`); [`clear`] and [`prune`] only pick the one.

pub mod caches;
pub mod cleanup;
pub mod dialog;
pub mod files;
pub mod scan;
#[cfg(test)]
mod sources;

use crate::busy::{Busy, Cancel, Key, Task};
use crate::config::CacheRetention;
use crate::mail::store::MailStore;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub use caches::CacheId;

/// Size, number of entries and the oldest entry of a cache.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CacheStats {
    pub bytes: u64,
    pub entries: u64,
    /// seconds since 1970
    pub oldest: Option<i64>,
    /// entries that the retention would touch now (the Zammad tickets, USE-029); 0 for the others
    pub due: u64,
}

/// What a clear or prune took away. For the mail index rebuild `entries` is the number of
/// messages indexed again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Freed {
    pub bytes: u64,
    pub entries: u64,
}

/// Where the caches and the saved data are. The real app uses the user's folders; an app built
/// for tests gets temporary ones, so a test never clears a real cache.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Places {
    pub pictures: PathBuf,
    /// `<cache folder>/web-pictures`: the images of notes that were fetched from the web (EDIT-176, USE-027)
    pub web_pictures: PathBuf,
    /// None: the post index lives in memory (tests)
    pub post_index: Option<PathBuf>,
    pub mail_root: PathBuf,
    pub debug_log: PathBuf,
    pub calendars: PathBuf,
    pub calendar_trash: PathBuf,
    pub recovery: PathBuf,
    /// `<data folder>/shale/post-draft`: the post that is being written (SOC-085)
    pub post_draft: PathBuf,
    /// `<data folder>/shale/history`: the file histories of the vaults without `.git` (USE-025)
    pub history: PathBuf,
    /// `<data folder>/shale/cache-cleanup.json` (USE-024)
    pub cleanup_file: PathBuf,
    /// `<data folder>/shale/typst-packages`: the packages of the Typst templates that were installed on request (USE-028, TYP-010)
    pub typst_packages: PathBuf,
    /// `<data folder>/shale/crashes`: the reports of crashes of the window (CRASH-003)
    pub crashes: PathBuf,
    /// `<cache folder>/shale/mermaid`: the cache home of the Mermaid layout helper, whose `mmdr/font-cache` holds the fonts it measured text with (USE-035)
    pub mermaid: PathBuf,
    /// the open vault
    pub vault: Option<PathBuf>,
    /// the source folders of the open vault, vault-relative ([`crate::source_folders::source_folders`], ADDON-019): "Saved" lists each by its folder; set by the window
    pub addons: Vec<String>,
    /// the outside links of the open vault, for the count of the media they name (USE-026)
    pub linked: crate::media::linked::Links,
    /// `<data folder>/shale/addons/matrix`: the accounts of the Matrix add-on and their stores (CHAT-427)
    pub matrix_root: PathBuf,
    /// `<data folder>/shale/chat-undelivered.json`: the plain owner-only file of chat messages that could not leave (CHAT-565, SEC-102)
    pub chat_held: PathBuf,
    /// `<data folder>/shale/addon-host`: the core's place for each add-on, where the kept shared lists are (EXT-567)
    pub addon_host: PathBuf,
}

impl Places {
    /// The places in one folder (tests, screenshots).
    pub fn in_folder(root: &std::path::Path) -> Places {
        Places {
            pictures: root.join("social"),
            web_pictures: root.join("web-pictures"),
            post_index: Some(root.join("social-posts.db")),
            mail_root: root.join("mail"),
            debug_log: root.join("input-events.jsonl"),
            calendars: root.join("calendars"),
            calendar_trash: root.join("calendar-trash"),
            recovery: root.join("recovery"),
            post_draft: root.join("post-draft"),
            history: root.join("history"),
            cleanup_file: root.join("cache-cleanup.json"),
            typst_packages: root.join("typst-packages"),
            crashes: root.join("crashes"),
            mermaid: root.join("mermaid"),
            vault: None,
            addons: vec![],
            linked: Default::default(),
            matrix_root: root.join("matrix"),
            chat_held: root.join(crate::chat::undelivered::FILE_NAME),
            addon_host: root.join("addon-host"),
        }
    }

    /// Where the cache lives, for the dialog.
    pub fn location(&self, id: CacheId) -> String {
        (id.descriptor().location)(self).display().to_string()
    }
}

fn file_entry(path: &std::path::Path) -> Vec<files::FileEntry> {
    let (Some(dir), Some(name)) = (path.parent(), path.file_name().and_then(|n| n.to_str())) else { return vec![] };
    files::entries(dir, |n| n == name)
}

/// Size, entries and age of a cache (a background job).
/// What the job of the dialog does on its worker: the size of every cache, one after the other (DEV-031).
pub(crate) fn measure_all(places: &Places) -> Vec<(CacheId, Result<CacheStats, String>)> {
    let _flow = tracing::info_span!("flow.data_usage_stats", peer = "app").entered();
    CacheId::all().iter().map(|id| (*id, tracing::info_span!("flow.data_usage_stats.measure", peer = "disk").in_scope(|| stats(*id, places)))).collect()
}

pub fn stats(id: CacheId, places: &Places) -> Result<CacheStats, String> {
    let d = id.descriptor();
    match d.addon {
        Some(addon) => addon.stats(),
        None => (d.stats)(places),
    }
}

/// Empty a cache (USE-010…USE-017). The mail index needs its open store (it is rebuilt by
/// the store's writer); the window resets what it holds in memory when the result arrives.
pub fn clear(id: CacheId, places: &Places, mail: caches::MailCtx) -> Result<Freed, String> {
    let _flow = tracing::info_span!("flow.data_usage_clear", peer = "app").entered();
    let _step = tracing::info_span!("flow.data_usage_clear.remove_files", peer = "disk").entered();
    let d = id.descriptor();
    match d.addon {
        Some(addon) => addon.clear(),
        None => (d.clear)(places, mail),
    }
}

/// What a rebuild of the mail index that Cancel stopped reports (USE-012).
pub const REBUILD_CANCELLED: &str = "the rebuild was stopped; the folders it had not reached keep their messages as they were, and another rebuild goes on with them";

/// Empty the debug log in place: a recording that is on goes on appending to it (USE-016).
fn empty_log(path: &std::path::Path) -> Result<Freed, String> {
    let Some(f) = file_entry(path).into_iter().next().filter(|f| f.bytes > 0) else { return Ok(Freed::default()) };
    crate::fsutil::open_private_log(path, false).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(Freed { bytes: f.bytes, entries: 1 })
}

fn mb(n: Option<u32>) -> Option<u64> {
    n.map(|n| u64::from(n) * 1024 * 1024)
}

/// Remove what the retention settings no longer allow (USE-022).
pub fn prune(id: CacheId, places: &Places, r: &CacheRetention, now: i64) -> Result<Freed, String> {
    let _flow = tracing::info_span!("flow.data_usage_prune", peer = "app").entered();
    let _step = tracing::info_span!("flow.data_usage_prune.remove_files", peer = "disk").entered();
    (id.descriptor().prune)(places, r, now)
}

/// Made-up cache files for `--screenshot … --view data-usage` (the places are temporary there).
pub fn seed_demo(p: &Places) -> std::io::Result<()> {
    std::fs::create_dir_all(&p.pictures)?;
    for i in 0..24u64 {
        crate::fsutil::write_atomic(&p.pictures.join(format!("{:016x}.png", i * 7919 + 1)), &vec![0; 40_000 + (i as usize) * 3_000])?;
    }
    std::fs::create_dir_all(&p.mail_root)?;
    for d in ["2026-11-13", "2026-11-14", "2026-11-15"] {
        crate::fsutil::write_atomic(&p.mail_root.join(format!("index.backup-{d}.sqlite")), &vec![0; 900_000])?;
    }
    if let Some(d) = p.debug_log.parent() {
        std::fs::create_dir_all(d)?;
    }
    crate::fsutil::write_atomic(&p.debug_log, &vec![b'k'; 120_000])?;
    Ok(())
}

/// A clear or a prune.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Clear,
    Prune,
}

/// What the rebuild of the mail index needs besides the store (USE-012, JOB-016): the token that
/// Cancel sets, and the task of the window's registry that is listed while the job runs.
pub struct Rebuild {
    pub store: Arc<MailStore>,
    pub cancel: Cancel,
    pub task: crate::busy::Task,
}

/// A clear or prune that ended; the window applies what it means for what it holds in memory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finished {
    pub id: CacheId,
    pub kind: Kind,
    pub result: Result<Freed, String>,
}

/// "1.4 MB"
pub fn human_bytes(n: u64) -> String {
    const UNITS: [&str; 5] = ["bytes", "KB", "MB", "GB", "TB"];
    let mut v = n as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 {
        format!("{n} bytes")
    } else {
        format!("{v:.1} {}", UNITS[u])
    }
}

/// "3 days", "5 hours", "just now"
pub fn human_age(secs: i64) -> String {
    let (n, unit) = match secs.max(0) {
        s if s < 60 => return "just now".into(),
        s if s < 3_600 => (s / 60, "minute"),
        s if s < 86_400 => (s / 3_600, "hour"),
        s => (s / 86_400, "day"),
    };
    format!("{n} {unit}{}", if n == 1 { "" } else { "s" })
}

/// The cleanup waits this long after the start (USE-023).
pub const START_DELAY: Duration = Duration::from_secs(60);
/// ... and runs this often.
pub const EVERY: Duration = Duration::from_secs(24 * 3_600);
/// A changed retention setting prunes its cache this long after the last change.
pub const SETTLE: Duration = Duration::from_secs(2);

/// What a cache-statistics job sends back: every cache's numbers, or why the job died.
type StatsResult = Result<Vec<(CacheId, Result<CacheStats, String>)>, String>;
/// A running clear or prune: what it does, where its result arrives, and the task that lists it.
struct ClearJob {
    kind: Kind,
    rx: Receiver<Result<Result<Freed, String>, String>>,
    _task: Option<Task>,
}

/// A clear or prune that add-ons carry out for the window (USE-029, EXT-102): the retention of a cache of an add-on is one `usage/prune` for
/// each account, answered later, so the job is listed until the last answer is in and what the accounts retired adds up.
struct ExternalJob {
    tx: std::sync::mpsc::Sender<Result<Result<Freed, String>, String>>,
    /// the accounts that have not answered yet
    waiting: usize,
    retired: u64,
    /// the first reason an account did not run or stopped
    failed: Option<String>,
}

/// The task of counting the files that Shale keeps (USE-005).
fn count_files() -> Key {
    Key::new("data-usage-count").with("files")
}
/// The task of measuring the caches (USE-005).
fn count_caches() -> Key {
    Key::new("data-usage-count").with("caches")
}
/// The counting and the scheduled prune are listed in the busy indicator only when they take this
/// long: they happen on their own and are usually over in a moment (JOB-023).
pub const LISTED_AFTER: Duration = Duration::from_secs(2);

/// The sub-state of the window: the dialog's numbers, the running jobs, the schedule.
pub struct DataUsage {
    pub places: Places,
    /// what the last count found (None: still counting)
    pub saved: Option<Result<scan::Saved, String>>,
    saved_job: Option<(Receiver<Result<scan::Saved, String>>, Task)>,
    pub stats: HashMap<CacheId, Result<CacheStats, String>>,
    stats_job: Option<(Receiver<StatsResult>, Task)>,
    jobs: HashMap<CacheId, ClearJob>,
    /// the jobs of `jobs` that add-ons carry out (the retention of a cache of an add-on)
    external: HashMap<CacheId, ExternalJob>,
    pub record: cleanup::Record,
    /// a cache asked about before it is cleared (USE-008)
    pub confirm: Option<CacheId>,
    /// changed retention settings: prune that cache after [`SETTLE`]
    changed: HashMap<CacheId, Instant>,
    started: Instant,
    /// when the scheduled cleanup ran in this run of Shale
    last_cleanup: Option<Instant>,
    /// a problem loading the record file, to tell once
    pub problem: Option<String>,
    /// the registry that lists the jobs (the window's, set by `ShaleApp`)
    pub busy: Busy,
    /// the Matrix accounts whose media cache is being emptied (CHAT-426): the task is listed until the client answers
    matrix_clearing: HashMap<String, Task>,
}

impl DataUsage {
    pub fn new(places: Places) -> DataUsage {
        let loaded = cleanup::load(&places.cleanup_file);
        DataUsage {
            places,
            saved: None,
            saved_job: None,
            stats: HashMap::new(),
            stats_job: None,
            jobs: HashMap::new(),
            external: HashMap::new(),
            record: loaded.value,
            confirm: None,
            changed: HashMap::new(),
            started: Instant::now(),
            last_cleanup: None,
            problem: loaded.problem,
            busy: Busy::default(),
            matrix_clearing: HashMap::new(),
        }
    }

    /// The task of emptying the media cache of a Matrix account: one at a time per account (CHAT-426).
    pub fn matrix_key(account: &str) -> Key {
        Key::new("data-usage-clear").with("matrix-media").with(account)
    }

    /// Begin emptying the media cache of an account: false when that is under way already. The caller sends the
    /// client its command; [`matrix_cleared`](Self::matrix_cleared) takes the answer.
    pub fn matrix_clear_start(&mut self, account: &str) -> bool {
        match self.busy.begin(Self::matrix_key(account), "Clearing the Matrix media cache…") {
            Some(task) => {
                self.matrix_clearing.insert(account.to_string(), task);
                true
            }
            None => false,
        }
    }

    /// The client answered: the task ends, the numbers are counted again and the message says what happened.
    pub fn matrix_cleared(&mut self, account: &str, result: Result<u64, String>, notify: impl Fn() + Send + Clone + 'static) -> String {
        self.matrix_clearing.remove(account);
        let who = self.saved.as_ref().and_then(|s| s.as_ref().ok()).and_then(|s| s.matrix.iter().find(|m| m.account == account)).map_or_else(|| account.to_string(), |m| m.user_id.clone());
        self.refresh(notify);
        match result {
            Ok(freed) => format!("Matrix media cache of {who} cleared: {} freed.", human_bytes(freed)),
            Err(e) => format!("Matrix media cache of {who}: could not clear it: {e}"),
        }
    }

    /// Count again: the vault and the data outside it, and the caches (USE-005).
    pub fn refresh(&mut self, notify: impl Fn() + Send + Clone + 'static) {
        let places = self.places.clone();
        self.saved = None;
        // the count that is superseded ends its task before the new one begins
        self.saved_job = None;
        self.saved_job = self.busy.begin_listed_after(count_files(), "Counting what Shale keeps on this computer…", LISTED_AFTER).map(|task| (crate::jobs::spawn(move || scan::saved(&places), notify.clone()), task));
        self.refresh_stats(notify);
    }

    fn refresh_stats(&mut self, notify: impl Fn() + Send + 'static) {
        let places = self.places.clone();
        self.stats_job = None;
        self.stats_job = self.busy.begin_listed_after(count_caches(), "Measuring the caches…", LISTED_AFTER).map(|task| (crate::jobs::spawn(move || measure_all(&places), notify), task));
    }

    /// Whether a clear or prune of this cache runs (its button is disabled, USE-007).
    pub fn running(&self, id: CacheId) -> bool {
        self.jobs.contains_key(&id)
    }

    pub fn any_running(&self) -> bool {
        !self.jobs.is_empty() || self.saved_job.is_some() || self.stats_job.is_some()
    }

    /// Start a clear or prune of one cache in the background; false if one already runs.
    pub fn start(&mut self, id: CacheId, kind: Kind, retention: &CacheRetention, mail: Option<Rebuild>, notify: impl FnOnce() + Send + 'static) -> bool {
        if self.running(id) {
            return false;
        }
        // a clear was asked for by the person and is listed at once; a prune is the cleanup that
        // runs on its own, and is listed when it takes long
        let listed_after = if kind == Kind::Clear { Duration::ZERO } else { LISTED_AFTER };
        // (a rebuild of the mail index brings its own task, which the job holds)
        let task = if mail.is_some() {
            None
        } else {
            match self.busy.begin_listed_after(id.key(), id.working_text(kind), listed_after) {
                Some(t) => Some(t),
                None => return false,
            }
        };
        let places = self.places.clone();
        let r = retention.clone();
        let now = crate::time::now();
        let rx = crate::jobs::spawn(
            move || {
                // the registry's task (JOB-016) is listed until the job has ended, before its result can be taken in
                let held = mail.map(|Rebuild { store, cancel, task }| (store, cancel, task));
                match kind {
                    Kind::Clear if id.clear_is_prune() => prune(id, &places, &r, now),
                    Kind::Clear => clear(id, &places, held.as_ref().map(|(store, cancel, _)| (&**store, cancel))),
                    Kind::Prune => prune(id, &places, &r, now),
                }
            },
            notify,
        );
        self.jobs.insert(id, ClearJob { kind, rx, _task: task });
        true
    }

    /// Begins a clear or prune that add-ons carry out (the retention of a cache of an add-on, USE-029): `accounts` answers are awaited, each
    /// reported with [`DataUsage::external_answer`]. False if one already runs for this cache.
    pub fn start_external(&mut self, id: CacheId, kind: Kind, accounts: usize) -> bool {
        if self.running(id) || accounts == 0 {
            return false;
        }
        let listed_after = if kind == Kind::Clear { Duration::ZERO } else { LISTED_AFTER };
        let Some(task) = self.busy.begin_listed_after(id.key(), id.working_text(kind), listed_after) else { return false };
        let (tx, rx) = std::sync::mpsc::channel();
        self.jobs.insert(id, ClearJob { kind, rx, _task: Some(task) });
        self.external.insert(id, ExternalJob { tx, waiting: accounts, retired: 0, failed: None });
        true
    }

    /// One account answered the retention of `id`: how many notes it retired, or why it did not run. The job ends with the last answer;
    /// notes retired count even when another account failed, and a job that retired nothing and failed says why.
    pub fn external_answer(&mut self, id: CacheId, answer: Result<u64, String>) {
        let Some(job) = self.external.get_mut(&id) else { return };
        match answer {
            Ok(n) => job.retired += n,
            Err(why) => {
                job.failed.get_or_insert(why);
            }
        }
        job.waiting = job.waiting.saturating_sub(1);
        if job.waiting > 0 {
            return;
        }
        if let Some(job) = self.external.remove(&id) {
            let result = match job.failed {
                Some(why) if job.retired == 0 => Err(why),
                _ => Ok(Freed { bytes: 0, entries: job.retired }),
            };
            let _ = job.tx.send(Ok(result));
        }
    }

    /// A retention setting of this cache changed: prune it once the typing settles (USE-023).
    pub fn setting_changed(&mut self, id: CacheId) {
        self.changed.insert(id, Instant::now());
    }

    /// The caches whose scheduled cleanup or settled setting change is due now.
    pub fn due(&mut self, now: Instant, wall: i64) -> Vec<CacheId> {
        let mut out: Vec<CacheId> = self.changed.iter().filter(|(_, t)| now.duration_since(**t) >= SETTLE).map(|(id, _)| *id).collect();
        self.changed.retain(|id, _| !out.contains(id));
        let scheduled = match self.last_cleanup {
            Some(t) => now.duration_since(t) >= EVERY,
            None => now.duration_since(self.started) >= START_DELAY && self.record.due(wall),
        };
        if scheduled {
            self.last_cleanup = Some(now);
            self.record.last_run = Some(wall);
            out.extend(CacheId::all().iter().filter(|id| !id.kept_current()));
        }
        out.sort();
        out.dedup();
        out
    }

    /// Collect what ended: the counts, and the clears and prunes (recorded, USE-024). A clear
    /// or prune that ended counts the caches again.
    pub fn poll(&mut self, notify: impl Fn() + Send + 'static) -> Vec<Finished> {
        if let Some((rx, _)) = &self.saved_job {
            if let Ok(r) = rx.try_recv() {
                self.saved = Some(r);
                self.saved_job = None;
            }
        }
        if let Some((rx, _)) = &self.stats_job {
            if let Ok(r) = rx.try_recv() {
                match r {
                    Ok(v) => self.stats.extend(v),
                    Err(e) => self.stats = CacheId::all().iter().map(|id| (*id, Err(e.clone()))).collect(),
                }
                self.stats_job = None;
            }
        }
        let mut done = vec![];
        self.jobs.retain(|id, job| match job.rx.try_recv() {
            Ok(r) => {
                done.push(Finished { id: *id, kind: job.kind, result: r.and_then(|r| r) });
                false
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => true,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => false,
        });
        if !done.is_empty() {
            let wall = crate::time::now();
            for f in &done {
                self.record.note(f, wall);
            }
            if let Err(e) = self.record.save(&self.places.cleanup_file) {
                self.problem = Some(format!("Could not save when the caches were cleaned ({}): {e}", self.places.cleanup_file.display()));
            }
            self.refresh_stats(notify);
        }
        done
    }

    /// The total size of the caches counted last (for the Settings section).
    pub fn total(&self) -> Option<u64> {
        if self.stats.is_empty() {
            return None;
        }
        Some(self.stats.values().filter_map(|s| s.as_ref().ok()).map(|s| s.bytes).sum())
    }
}

/// The message for a clear or prune that ended (shown once, JOB-002).
pub fn finished_text(f: &Finished) -> String {
    let name = f.id.name();
    match (&f.result, f.kind, f.id) {
        (Err(e), Kind::Clear, CacheId::MAIL_INDEX) if e == REBUILD_CANCELLED => format!("Mail index: {e}."),
        (Err(e), Kind::Clear, id) if id.has_retention() => format!("{name}: the retention failed: {e}"),
        (Err(e), Kind::Clear, _) => format!("{name}: could not {}: {e}", f.id.clear_label().to_lowercase()),
        (Err(e), Kind::Prune, _) => format!("{name}: the cleanup failed: {e}"),
        (Ok(fr), Kind::Clear, CacheId::MAIL_INDEX) => format!("Mail index rebuilt from the message files: {} message(s).", fr.entries),
        (Ok(fr), _, id) if id.has_retention() => format!("{name}: the retention handled {} item{} ({}).", fr.entries, if fr.entries == 1 { "" } else { "s" }, human_bytes(fr.bytes)),
        (Ok(fr), Kind::Clear, _) => format!("{name} cleared: {} freed.", human_bytes(fr.bytes)),
        (Ok(fr), Kind::Prune, _) => format!("{name}: cleanup removed {} entr{} ({}).", fr.entries, if fr.entries == 1 { "y" } else { "ies" }, human_bytes(fr.bytes)),
    }
}

#[cfg(test)]
mod caches_tests;
#[cfg(test)]
mod usage_gap_tests;
#[cfg(test)]
mod usage_tests;
