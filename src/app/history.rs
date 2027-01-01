//! File history in the app: when snapshots run, what happens to open buffers when a version is
//! restored, and the actions the history panel calls (SYNC-032…SYNC-046, ADR-0028).
//!
//! Public actions (functions of [`ShaleApp`], for the history panel of #472 and the wizard #469):
//!
//! - `history_show(&Path)`: show the panel of a note (the ⋯ menu); `open_history_changes(&Path, &Version)`:
//!   open the comparison view; `open_history_deleted()`: the list of the deleted notes.
//! - `history_restore_version(&Path, &Version)`, `history_copy_version(&Version)`,
//!   `history_view_version(&Version)`, `history_restore_deleted(&Deleted)`.
//! - `history_active() -> bool`, `history_off_reason() -> Option<String>`.
//!
//! Every git call runs in a background job: snapshots one at a time and never while the sync runs
//! (SYNC-035), reads (versions, text at a version, deleted notes) beside them.

use super::{unix_now, ShaleApp};
use crate::busy::{self, Key};
use crate::git::history::thin;
use crate::git::history::{self, Deleted, HistoryConfig, Outcome, Reason, Repo, Request, Schedule, Version};
use crate::git::seen::OpenNotes;
use crate::git::TreeGuard;
use crate::git::{Git, Options};
use crate::history::compare::Loaded;
use crate::history::state::{Changes, Data, DeletedList, Panel};
use crate::vault::rel_to_string;
use eframe::egui;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::mpsc::TryRecvError;
use std::time::Duration;

/// How long a snapshot waits for the tree lock before it is asked for again later (SYNC-035).
const TREE_WAIT: Duration = Duration::from_secs(2);
/// How long the window waits for the last snapshots when it closes or the vault is switched (SYNC-033).
const EXIT_WAIT: Duration = Duration::from_secs(3);
/// Seconds before a snapshot that was busy or failed is tried again.
const RETRY_SECS: u64 = 5;
/// Seconds after a vault opened before the first thinning of its local history (SYNC-070).
const THIN_DELAY: u64 = 60;
/// Seconds before a thinning that found the vault busy is tried again.
const THIN_RETRY: u64 = 30;
/// How many versions and deleted notes the list asks for.
const LIST_LIMIT: usize = 300;

/// The snapshots of the file history as tasks (JOB-025): housekeeping that is over in a moment, so
/// the indicator lists one only after 2 seconds. They cannot be stopped: a snapshot waits for the
/// tree lock and then commits.
pub(crate) const HISTORY_SNAPSHOT: Key = Key::new("history-snapshot");
/// The thinning of a local-only history (SYNC-070), likewise.
pub(crate) const HISTORY_THIN: Key = Key::new("history-thin");
/// A read of the history (versions, a text at a version, deleted notes, a comparison), likewise.
pub(crate) const HISTORY_QUERY: Key = Key::new("history-query");

/// A snapshot to make and what happens after it.
struct Queued {
    req: Request,
    then: Option<Then>,
    /// It came from the schedule: when it is busy, the paths go back there.
    scheduled: bool,
}

/// What follows a snapshot.
#[derive(Clone)]
enum Then {
    /// The pre-restore snapshot is made: read the version and put it in the note (SYNC-038).
    Restore { rel: PathBuf, commit: String, path: PathBuf },
}

struct SnapJob {
    vault: PathBuf,
    queued: Queued,
    job: busy::Job<Result<Outcome, String>>,
}

/// The thinning of a local-only history (SYNC-067…SYNC-070).
struct ThinJob {
    vault: PathBuf,
    job: busy::Job<Result<thin::Outcome, String>>,
}

/// A read of the history.
#[derive(Clone)]
enum Query {
    Versions(PathBuf),
    Deleted,
    Content {
        commit: String,
        path: PathBuf,
        then: Use,
    },
    DeletedContent(Deleted),
    /// The two ends of a comparison (HIST-008): the older version, the newer one or the note as it is
    /// now (`live`: the text on the screen, or None to read the file), and the names of the sides in a patch.
    Compare(Box<Compared>),
}

/// The ends of a comparison, for a read.
#[derive(Clone)]
struct Compared {
    rel: PathBuf,
    from: Version,
    to: Option<Version>,
    live: Option<String>,
    labels: (String, String),
}

/// What is done with a text read from the history.
#[derive(Clone)]
enum Use {
    Copy,
    View(String),
    Restore { rel: PathBuf, commit: String },
    RestoreDeleted(Deleted),
}

enum Answer {
    Versions(Vec<Version>),
    Deleted(Vec<Deleted>),
    Text(Vec<u8>),
    Compare(Box<Loaded>),
}

struct QueryJob {
    vault: PathBuf,
    query: Query,
    job: busy::Job<Result<Answer, String>>,
}

/// The history's state in the app.
#[derive(Default)]
pub struct HistoryState {
    /// What is saved and not yet snapshotted (SYNC-033).
    pub sched: Schedule,
    queue: VecDeque<Queued>,
    job: Option<SnapJob>,
    /// The thinning job; no snapshot and no read runs beside it (SYNC-070).
    thin: Option<ThinJob>,
    /// No thinning before this time (unix seconds).
    thin_next: u64,
    /// The last try of the thinning found the vault's files in use: the next one waits until they are free (SYNC-070).
    thin_busy: bool,
    queries: VecDeque<Query>,
    query: Option<QueryJob>,
    /// The vault the first snapshot was asked for.
    started_for: Option<PathBuf>,
    /// No snapshot job before this time (unix seconds).
    not_before: u64,
    /// The last error that was shown, so it is shown once.
    last_error: Option<String>,
    /// The list of the versions of the focused note, in the panel (HIST-004).
    pub panel: Panel,
    /// The comparison view (HIST-008).
    pub changes: Changes,
    /// The list of the deleted notes (SYNC-040).
    pub deleted: DeletedList,
    /// The update of the group blocks after a save of a person or a group (PPL-044 to PPL-046): it follows saves like the history does and is
    /// dropped with the vault.
    pub(crate) groups: super::group_update::GroupWatch,
    /// the values that wait for an answer (#1499), ticked beside the group lists
    pub(crate) waiting: super::approve::Waiting,
    /// A screenshot run with a made-up history keeps it (HIST-018).
    pub(crate) demo: bool,
    /// Tests: the clock.
    #[cfg(test)]
    pub(crate) fake_now: Option<u64>,
    /// Tests: history runs in a window built without persistence.
    #[cfg(test)]
    pub(crate) on: bool,
    /// Tests: how many reads of a note's versions were started (HIST-007).
    #[cfg(test)]
    pub(crate) version_reads: usize,
    /// Tests: each file whose first version was kept, and whether the tree lock was held by the caller at that moment (SYNC-013, EDIT-315).
    #[cfg(test)]
    pub(crate) kept_under_lock: Vec<(PathBuf, bool)>,
}

impl HistoryState {
    /// How many snapshots wait (a test's look).
    #[cfg(test)]
    pub(super) fn queued(&self) -> usize {
        self.queue.len()
    }

    pub fn now(&self) -> u64 {
        #[cfg(test)]
        if let Some(t) = self.fake_now {
            return t;
        }
        unix_now()
    }

    /// The vault is left (VAULT-037): its snapshots, queue, panel and lists are dropped. What is
    /// kept is what belongs to the window (a screenshot's made-up history, the test clock).
    pub(crate) fn drop_vault(&mut self) {
        let kept = HistoryState {
            demo: self.demo,
            #[cfg(test)]
            fake_now: self.fake_now,
            #[cfg(test)]
            on: self.on,
            ..Default::default()
        };
        *self = kept;
    }

    /// A snapshot job is running. The panel's read is not counted: sync and the wizard gate on this
    /// and do not wait for a read (`read_running` names it for `busy_jobs`, DEV-055).
    pub fn busy(&self) -> bool {
        self.job.is_some() || self.thin.is_some()
    }

    /// The panel's read of the history runs or waits to be collected (DEV-055).
    #[cfg(test)]
    pub fn read_running(&self) -> bool {
        self.query.is_some()
    }

    /// A note or drawing was saved (SYNC-033).
    pub fn note_saved(&mut self, rel: &Path) {
        let now = self.now();
        self.sched.saved(rel, now);
    }

    #[cfg(test)]
    fn quiet(&self) -> bool {
        self.job.is_none() && self.thin.is_none() && self.queue.is_empty()
    }
}

/// "2026-11-21 15:04" in local time, for a unix time.
pub(super) fn when(ts: i64) -> String {
    let (days, sod) = crate::time::utc_to_local(ts);
    let (y, m, d) = crate::time::civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02} {}", crate::time::hhmm(sod))
}

/// Whether the file on disk is in the history (`history_keep_original`, #1403).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Original {
    /// The history holds these bytes (or is off by the person's choice).
    Kept,
    /// The history works but does not hold these bytes: the path is left out of it, or the bytes differ from `HEAD`.
    NotHeld,
    /// The history could not take the file now (busy, an error).
    Failed,
}

/// Are the bytes of the file `abs` (the vault's `rel`) what `HEAD` holds for it? A missing file, a missing path in `HEAD` and an error are no.
fn history_holds_disk(repo: &Repo, abs: &Path, rel: &Path) -> bool {
    let Ok(disk) = crate::fsutil::read(abs) else { return false };
    history::content_at(repo, "HEAD", rel).is_ok_and(|head| head == disk) || history::held::holds(repo, rel, &disk)
}

/// The snapshot before a file goes to the trash, to be made under the lock of the files.
pub(crate) type BeforeTrash = Box<dyn FnOnce(&TreeGuard) -> Option<String> + Send>;

/// Records a deletion on the thread that holds the files; false: it is not in the history yet.
pub(crate) type RecordDelete = Box<dyn FnOnce(&TreeGuard) -> bool + Send>;

impl ShaleApp {
    /// Does history run now (SYNC-032): it is on, a vault is open, there is a git and, as with the
    /// automatic sync, the window keeps its settings (a window built for a test does not).
    pub fn history_active(&mut self) -> bool {
        let persist = self.persist_config || self.history.demo;
        #[cfg(test)]
        let persist = persist || self.history.on;
        persist && self.cfg.history.enabled && self.vault.is_some() && self.git_version().is_some()
    }

    /// Why history is off, for the settings (SYNC-032); None: it is on.
    pub fn history_off_reason(&mut self) -> Option<String> {
        if !self.cfg.history.enabled {
            Some("The history is switched off. Versions already kept stay.".into())
        } else if self.git_version().is_none() {
            Some("The history is off because git is not installed. Install git, or let Shale install it, above.".into())
        } else if self.vault.is_none() {
            Some("Open a vault to keep its history.".into())
        } else {
            None
        }
    }

    /// The things a job needs: git, the vault, where the histories live and the commit options.
    pub(crate) fn history_job_data(&self) -> Option<(Git, PathBuf, PathBuf, Options)> {
        let root = self.vault.as_ref()?.root.clone();
        Some((self.sync.git.clone(), root, self.usage.places.history.clone(), self.sync_options()))
    }

    /// The notes of the open vault, for the personal-data check of a snapshot (SYNC-246): the index entries are shared, nothing is read. Only a vault with its own `.git`
    /// asks the check.
    pub(crate) fn history_open_notes(&self) -> Option<OpenNotes> {
        self.vault.as_ref().filter(|v| crate::git::is_repo(&v.root)).map(|v| OpenNotes::of(v, &self.vdata.settings))
    }

    /// A tab closed: when no other tab shows the note, its saved changes are due (SYNC-033).
    pub(crate) fn history_tab_closed(&mut self, rel: &Path) {
        self.history.sched.closed(rel);
    }

    /// Every frame: collect finished jobs, start the next snapshot or read.
    pub(crate) fn history_tick(&mut self, ctx: &egui::Context) {
        // the group blocks follow the saves of the vault, as the history does: ticked here so that `run_frame`, a long function, stays as it is
        self.groups_tick(ctx);
        self.waiting_tick(ctx);
        let now = self.history.now();
        self.history_collect(ctx);
        if !self.history_active() {
            self.history.sched.take_all();
            self.history.queue.clear();
            return;
        }
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) else { return };
        if self.history.started_for.as_deref() != Some(root.as_path()) {
            self.history.started_for = Some(root.clone());
            self.history.sched = Schedule::default();
            self.history.queue.clear();
            self.history.queries.clear();
            self.history.thin_next = now + THIN_DELAY;
            self.history.thin_busy = false;
            // a new local history starts with the vault as it is (SYNC-044)
            self.history.queue.push_back(Queued { req: Request::new(Reason::Initial, vec![]), then: None, scheduled: false });
        }
        self.history_panel_tick();
        self.history_start_query(ctx);
        // a connection may move the local history into the vault's `.git`: nothing starts beside it (SYNC-072)
        let sync_busy = self.sync.running() || self.sync.lfs_job_running() || self.sync.setup.joining.active();
        if self.history.job.is_none() && self.history.thin.is_none() && !sync_busy && now >= self.history.not_before {
            let cfg: HistoryConfig = self.cfg.history.clone();
            let dirty: std::collections::HashSet<PathBuf> = self.dirty_buffers().into_iter().collect();
            let editing = |p: &Path| dirty.contains(p);
            let mut due: Vec<(Reason, Vec<PathBuf>)> = vec![];
            for (path, reason) in self.history.sched.due(now, &cfg, editing) {
                match due.iter_mut().find(|(r, _)| *r == reason) {
                    Some((_, paths)) => paths.push(path),
                    None => due.push((reason, vec![path])),
                }
            }
            for (reason, paths) in due {
                self.history.queue.push_back(Queued { req: Request::new(reason, paths), then: None, scheduled: true });
            }
            if let Some(q) = self.history.queue.pop_front() {
                self.history_start_snapshot(ctx, root.clone(), q);
            }
        }
        // a try waits for the tree and wakes the window at its end: not again and again for as long as something holds the tree (PERF-027)
        let tree_busy = self.history.thin_busy && self.sync.tree.is_held();
        if self.history.job.is_none() && self.history.thin.is_none() && self.history.queue.is_empty() && self.history.query.is_none() && !sync_busy && !tree_busy && now >= self.history.thin_next {
            self.history_start_thin(ctx, root, now);
        }
        if let Some(secs) = self.history.sched.next_in(now, &self.cfg.history) {
            ctx.request_repaint_after(Duration::from_secs(secs.clamp(1, 30)));
        }
    }

    fn history_start_snapshot(&mut self, ctx: &egui::Context, vault: PathBuf, queued: Queued) {
        let Some((git, root, hist, opts)) = self.history_job_data() else { return };
        let (tree, req, repaint) = (self.sync.tree.clone(), queued.req.clone().judged_by(self.history_open_notes()), ctx.clone());
        let job = self.busy.spawn_quiet(
            HISTORY_SNAPSHOT,
            "Saving a version of the changed notes…",
            move || {
                let repo = history::locate(&git, &root, &hist)?;
                history::snapshot(&repo, &opts, &req, &tree, TREE_WAIT)
            },
            move || repaint.request_repaint(),
        );
        match job {
            Some(job) => self.history.job = Some(SnapJob { vault, queued, job }),
            None => self.history.queue.push_front(queued), // the task is still listed: the next frame tries again
        }
    }

    /// Thin the local history when a day has passed since the last time (SYNC-070). A vault with its
    /// own `.git` is skipped by the job (SYNC-069).
    fn history_start_thin(&mut self, ctx: &egui::Context, vault: PathBuf, now: u64) {
        let Some((git, root, hist, _)) = self.history_job_data() else { return };
        let (tree, repaint) = (self.sync.tree.clone(), ctx.clone());
        let job = self.busy.spawn_quiet(
            HISTORY_THIN,
            "Thinning out the old versions…",
            move || {
                let repo = history::locate(&git, &root, &hist)?;
                thin::run_if_due(&repo, &tree, TREE_WAIT, now)
            },
            move || repaint.request_repaint(),
        );
        self.history.thin = job.map(|job| ThinJob { vault, job });
    }

    fn history_start_query(&mut self, ctx: &egui::Context) {
        if self.history.query.is_some() || self.history.thin.is_some() || self.sync.setup.joining.active() {
            return;
        }
        let Some(query) = self.history.queries.pop_front() else { return };
        let Some((git, root, hist, _)) = self.history_job_data() else { return };
        let (job_query, repaint, job_root) = (query.clone(), ctx.clone(), root.clone());
        let job = self.busy.spawn_quiet(
            HISTORY_QUERY,
            "Reading the history…",
            move || {
                let repo = history::locate(&git, &job_root, &hist)?;
                run_query(&repo, &job_query)
            },
            move || repaint.request_repaint(),
        );
        match job {
            Some(job) => {
                #[cfg(test)]
                {
                    self.history.version_reads += usize::from(matches!(query, Query::Versions(_)));
                }
                self.history.query = Some(QueryJob { vault: root, query, job });
            }
            None => self.history.queries.push_front(query), // the task is still listed: the next frame tries again
        }
    }

    /// Take what the jobs finished.
    fn history_collect(&mut self, ctx: &egui::Context) {
        let now = self.history.now();
        if let Some(job) = &self.history.job {
            let r = match job.job.try_recv() {
                Ok(r) => Some(r.unwrap_or_else(Err)),
                Err(TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(200));
                    None
                }
                Err(TryRecvError::Disconnected) => Some(Err("the snapshot stopped unexpectedly".into())),
            };
            if let Some(r) = r {
                if let Some(job) = self.history.job.take() {
                    self.history_snapshot_done(ctx, job, r, now);
                }
            }
        }
        if let Some(job) = &self.history.thin {
            let r = match job.job.try_recv() {
                Ok(r) => Some(r.unwrap_or_else(Err)),
                Err(TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(200));
                    None
                }
                Err(TryRecvError::Disconnected) => Some(Err("the thinning stopped unexpectedly".into())),
            };
            if let Some(r) = r {
                if let Some(job) = self.history.thin.take() {
                    self.history_thin_done(job, r, now);
                }
            }
        }
        if let Some(job) = &self.history.query {
            let r = match job.job.try_recv() {
                Ok(r) => Some(r.unwrap_or_else(Err)),
                Err(TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(200));
                    None
                }
                Err(TryRecvError::Disconnected) => Some(Err("the history could not be read".into())),
            };
            if let Some(r) = r {
                if let Some(job) = self.history.query.take() {
                    if self.vault.as_ref().map(|v| v.root.as_path()) == Some(job.vault.as_path()) {
                        self.history_query_done(job.query, r);
                    }
                    ctx.request_repaint();
                }
            }
        }
    }

    /// A thinning ended (SYNC-070): the next one is a day away, a busy one is tried again soon after the tree is free; the
    /// versions the panel shows may have other commit ids now.
    fn history_thin_done(&mut self, job: ThinJob, r: Result<thin::Outcome, String>, now: u64) {
        let same_vault = self.vault.as_ref().map(|v| v.root.as_path()) == Some(job.vault.as_path());
        if !same_vault {
            return;
        }
        self.history.thin_next = now + thin::INTERVAL_SECS;
        self.history.thin_busy = matches!(r, Ok(thin::Outcome::Busy(_)));
        match r {
            Ok(thin::Outcome::Busy(why)) => {
                tracing::info!("thinning later: {why}");
                self.history.thin_next = now + THIN_RETRY;
            }
            Ok(thin::Outcome::Thinned { kept, dropped }) => {
                tracing::info!("the history was thinned: {kept} versions kept, {dropped} dropped");
                self.history_refresh();
            }
            Ok(_) => {}
            Err(e) => self.toast(format!("Could not thin the history: {e}")),
        }
    }

    fn history_snapshot_done(&mut self, ctx: &egui::Context, job: SnapJob, r: Result<Outcome, String>, now: u64) {
        let SnapJob { vault, queued, .. } = job;
        let same_vault = self.vault.as_ref().map(|v| v.root.as_path()) == Some(vault.as_path());
        match r {
            Ok(Outcome::Busy(why)) => {
                tracing::info!("snapshot later: {why}");
                // SYNC-124: a history that is blocked by something the person has to settle (a merge or a lock of git left over) is said, once
                if let Some(notice) = waiting_notice(&why, self.history.last_error.as_deref()) {
                    self.history.last_error = Some(why.clone());
                    self.toast(notice);
                }
                self.history.not_before = now + RETRY_SECS;
                if queued.scheduled {
                    self.history.sched.again(&queued.req.paths, now);
                } else {
                    self.history.queue.push_front(queued);
                }
            }
            Ok(outcome) => {
                self.history.last_error = None;
                if let (Some(Then::Restore { rel, commit, path }), true) = (queued.then, same_vault) {
                    self.history.queries.push_back(Query::Content { commit: commit.clone(), path, then: Use::Restore { rel, commit } });
                    self.history_start_query(ctx);
                }
                if matches!(outcome, Outcome::Committed(_)) {
                    self.history_refresh();
                }
            }
            Err(e) => {
                self.history.not_before = now + 30;
                if self.history.last_error.as_deref() != Some(e.as_str()) {
                    self.history.last_error = Some(e.clone());
                    self.toast(format!("Could not keep the history: {e}"));
                }
            }
        }
    }

    /// The versions may have changed (a snapshot was made, a sync ended): the panel reads its list
    /// again when it is shown, and the lists that are open now.
    pub(crate) fn history_refresh(&mut self) {
        self.history.panel.stale = true;
        if matches!(self.modal, Some(super::Modal::History)) {
            self.history.deleted.loading = true;
            self.history.queries.push_back(Query::Deleted);
        }
    }

    /// Every frame, in `history_tick`: the panel asks for the list of the note it shows, when it has
    /// none or an old one (HIST-007). A read that failed counts as the list of its note: it is asked for again only when
    /// something changed (the note, the history), the person asks, or the panel is opened again (#1928).
    fn history_panel_tick(&mut self) {
        let panel = &mut self.history.panel;
        let Some(want) = panel.want.take() else {
            // not drawn in the last frame: a list that could not be read is tried again when the panel is back
            panel.stale |= panel.error.is_some();
            return;
        };
        if panel.loading || (panel.note.as_ref() == Some(&want) && !panel.stale) {
            return;
        }
        panel.loading = true;
        panel.stale = false;
        panel.error = None;
        self.history.queries.push_back(Query::Versions(want));
    }

    fn history_query_done(&mut self, query: Query, r: Result<Answer, String>) {
        let answer = match r {
            Ok(a) => a,
            Err(e) => {
                match query {
                    // said once, in the panel: no message beside it
                    Query::Versions(rel) => {
                        self.history.panel.failed(rel, format!("Could not read the history: {e}"));
                        return;
                    }
                    Query::Deleted => {
                        self.history.deleted.loading = false;
                        self.history.deleted.error = Some(e.clone());
                    }
                    Query::Compare(_) => {
                        self.history.changes.loading = false;
                        self.history.changes.error = Some(e.clone());
                    }
                    _ => {}
                }
                self.toast(format!("Could not read the history: {e}"));
                return;
            }
        };
        match (query, answer) {
            (Query::Versions(rel), Answer::Versions(list)) => {
                let panel = &mut self.history.panel;
                panel.note = Some(rel);
                panel.versions = list;
                panel.loading = false;
                panel.error = None;
            }
            (Query::Deleted, Answer::Deleted(list)) => {
                self.history.deleted.list = list;
                self.history.deleted.loading = false;
                self.history.deleted.error = None;
            }
            (Query::Compare(c), Answer::Compare(loaded)) => {
                let Compared { rel, from, to, .. } = *c;
                let ch = &mut self.history.changes;
                // an answer for ends the view has moved away from is dropped
                if ch.rel == rel && ch.from == from.commit && ch.to == to.map(|t| t.commit) {
                    ch.data = Some(Data::of(&rel, *loaded));
                    ch.loading = false;
                    ch.error = None;
                    ch.current = 0;
                    ch.jump = true;
                    ch.open_folds.clear();
                }
            }
            (Query::Content { then, path, .. }, Answer::Text(bytes)) => self.history_use_text(then, bytes, &path),
            (Query::DeletedContent(d), Answer::Text(bytes)) => {
                let path = d.path.clone();
                self.history_use_text(Use::RestoreDeleted(d), bytes, &path)
            }
            _ => {}
        }
    }

    /// [`ShaleApp::history_use_text`] for the tests.
    #[cfg(test)]
    fn history_use_text_for_test(&mut self, what: Use, bytes: Vec<u8>, path: &Path) {
        self.history_use_text(what, bytes, path);
    }

    /// A text read from the history arrived: copy it, show it or put it back.
    fn history_use_text(&mut self, what: Use, bytes: Vec<u8>, path: &Path) {
        // a version is decoded as the vault reads the file: a note by `decode_note` (a version in Windows-1252 is text, damaged UTF-8 and NUL bytes are
        // not, DATA-008), a text file as its tab reads it, in its encoding (EDIT-315)
        let text = match crate::vault::decode_file_text(path, bytes.clone()) {
            Ok(text) => text,
            Err(why) => {
                self.toast(format!("This version cannot be read ({why}), so it can't be shown or restored"));
                return;
            }
        };
        match what {
            Use::Copy => match self.ctx.clone() {
                Some(ctx) => {
                    ctx.copy_text(text);
                    self.toast("Copied the text of that version");
                }
                None => self.toast("Could not copy: there is no window"),
            },
            Use::View(title) => self.history.changes.alone = Some((title, text)),
            // a text file is put back as the bytes of the version: its encoding, line ends and mark stay (EDIT-315)
            Use::Restore { rel, commit } if crate::vault::kind_of(&rel) == crate::vault::FileKind::Text => self.history_apply_restore_text(&rel, &commit, &bytes),
            Use::Restore { rel, commit } => self.history_apply_restore(&rel, &commit, text),
            Use::RestoreDeleted(d) => self.history_apply_restore_deleted(&d, &bytes),
        }
    }

    /// Why nothing can be read: history is off, or this window keeps none.
    pub(crate) fn history_unavailable(&mut self) -> Option<String> {
        if self.history_active() {
            None
        } else {
            Some(self.history_off_reason().unwrap_or_else(|| "The history is not kept in this window.".into()))
        }
    }

    /// Show the history of a note (HIST-003): the column in the margin when the window has room for
    /// it, else the panel of the right sidebar.
    pub fn history_show(&mut self, _rel: &Path) {
        self.cfg.history.show_panel = true;
        self.save_config();
        if self.history.panel.place != Some(crate::history::place::Place::Margin) {
            self.show_history_in_sidebar();
        }
    }

    /// Open the comparison of a version with the note as it is now (HIST-008).
    pub fn open_history_changes(&mut self, rel: &Path, v: &Version) {
        if self.refuse_for_dialog() {
            return;
        }
        self.history.changes = Changes { rel: rel.to_path_buf(), from: v.commit.clone(), ..Default::default() };
        self.open_modal(super::Modal::Changes);
        self.history_compare();
    }

    /// Read the two ends of the comparison again, after they changed (HIST-014).
    pub(crate) fn history_compare(&mut self) {
        let ch = &self.history.changes;
        let versions = &self.history.panel.versions;
        let Some(from) = versions.iter().find(|v| v.commit == ch.from).cloned() else { return };
        let to = ch.to.as_ref().and_then(|c| versions.iter().find(|v| &v.commit == c).cloned());
        let now = crate::time::now();
        let rel = ch.rel.clone();
        let name = rel_to_string(&rel);
        let labels = (format!("{name} ({})", crate::history::labels::day_time(from.time, now)), format!("{name} ({})", to.as_ref().map_or("now".to_string(), |t| crate::history::labels::day_time(t.time, now))));
        // the open buffer lacks the `created:` and `modified:` lines a save adds (VAULT-045), so "now" is the buffer as a save would write it
        let on_disk = self.vault.as_ref().and_then(|v| v.notes.get(&rel)).map(|n| n.text.as_str());
        let live = if to.is_none() { self.notes.get(&rel).filter(|d| d.unreadable.is_none()).map(|d| crate::note_props::stamp(&rel, &d.text, on_disk, now).unwrap_or_else(|| d.text.clone())) } else { None };
        self.history.changes.loading = true;
        self.history.changes.data = None;
        self.history.queries.push_back(Query::Compare(Box::new(Compared { rel, from, to, live, labels })));
    }

    /// Open the list of the deleted notes (SYNC-040).
    pub fn open_history_deleted(&mut self) {
        if self.refuse_for_dialog() {
            return;
        }
        self.history.deleted = DeletedList::default();
        match self.history_unavailable() {
            Some(why) => self.history.deleted.error = Some(why),
            None => {
                self.history.deleted.loading = true;
                self.history.queries.push_back(Query::Deleted);
            }
        }
        self.open_modal(super::Modal::History);
    }

    /// "Restore this version" (SYNC-038): the saved text is snapshotted first, then the old text becomes
    /// the note's content as one new change (see [`ShaleApp::history_apply_restore`]).
    pub fn history_restore_version(&mut self, rel: &Path, v: &Version) {
        if !self.history_active() {
            self.toast("The history is off, so a version can't be restored");
            return;
        }
        // what is on the screen is saved first, so the pre-restore snapshot holds it
        // (only the note to restore matters: the old version must not take the place of text that is not saved)
        if let Err(unsaved) = self.flush_all() {
            if self.is_dirty_at(rel) {
                return self.toast(unsaved.message());
            }
        }
        let then = Then::Restore { rel: rel.to_path_buf(), commit: v.commit.clone(), path: v.path.clone() };
        self.history.queue.push_front(Queued { req: Request::new(Reason::Save, vec![rel.to_path_buf()]), then: Some(then), scheduled: false });
        self.history.not_before = 0;
    }

    /// "Copy text from this version" (SYNC-039).
    pub fn history_copy_version(&mut self, v: &Version) {
        self.history.queries.push_back(Query::Content { commit: v.commit.clone(), path: v.path.clone(), then: Use::Copy });
    }

    /// "Open this version read-only" (SYNC-039).
    pub fn history_view_version(&mut self, v: &Version) {
        let title = format!("{} as of {}", rel_to_string(&v.path), when(v.time));
        self.history.queries.push_back(Query::Content { commit: v.commit.clone(), path: v.path.clone(), then: Use::View(title) });
    }

    /// "Restore" a deleted note (SYNC-040).
    pub fn history_restore_deleted(&mut self, d: &Deleted) {
        if !self.history_active() {
            self.toast("The history is off, so a note can't be restored");
            return;
        }
        self.history.queries.push_back(Query::DeletedContent(d.clone()));
    }

    /// Put the text of an old version in the note as a new change (SYNC-038): in the open buffer as
    /// one undo step (EDIT-021), which is saved at once, or written like any save (DATA-003) when the
    /// note is not open; then a snapshot with reason `restore` names the version.
    fn history_apply_restore(&mut self, rel: &Path, commit: &str, text: String) {
        let Some(tree) = self.hold_sync_tree() else { return };
        let name = rel_to_string(rel);
        // typed since the flush before the restore, or not saved by it: the buffer is newer than the file and is kept as it is, as for a text file (#1372, DATA-009)
        self.hold_on_to_only_copy(rel);
        if self.is_dirty_at(rel) {
            return self.toast_note(format!("“{name}” has changes that are not saved, so it is not restored to the version"), rel.to_path_buf());
        }
        let saved = if self.notes.contains_key(rel) {
            if let Some(doc) = self.notes.get_mut(rel) {
                if doc.unreadable.is_some() {
                    self.toast_note(format!("“{name}” could not be read, so it is not changed"), rel.to_path_buf());
                    return;
                }
                self.undo.of(rel).checkpoint(&doc.text);
                doc.text = (text).into();
                self.undo.of(rel).checkpoint(&doc.text);
                doc.dirty = true;
                doc.last_edit = crate::scheduler::now();
            }
            self.save_note(&tree, rel);
            self.notes.get(rel).is_some_and(|d| !d.dirty)
        } else if self.drawings.contains_key(rel) {
            let Some(old) = self.drawings.get(rel) else { return };
            let mut doc = crate::drawing::DrawingDoc::new(rel.to_path_buf(), &text);
            doc.base = old.base;
            doc.dirty = true;
            self.scenes.put(rel, doc.scene.clone());
            self.drawings.insert(rel.to_path_buf(), doc);
            self.save_drawing(&tree, rel);
            self.drawings.get(rel).is_some_and(|d| !d.dirty)
        } else {
            if self.restore_target_gone(rel) {
                return;
            }
            // what is on disk now stays in the history first (or goes to the trash: a program may have written it after the last snapshot, or the history
            // leaves the path out); when it cannot be kept, nothing is replaced (#1372)
            if let Err(why) = self.keep_original(&tree, rel, false) {
                return self.toast_note(format!("{why}, so it is not restored to the version"), rel.to_path_buf());
            }
            self.keep_outside_in_history(&tree, rel);
            let Some(v) = self.vault.as_mut() else { return };
            // the stamp of a note is over its text, in whatever encoding the file is
            let base = if crate::vault::kind_of(rel) == crate::vault::FileKind::Note {
                crate::vault::read_note_file(&v.abs(rel)).map(|(t, _)| crate::vault::Stamp::of(&t)).unwrap_or_default()
            } else {
                crate::fsutil::read(v.abs(rel)).map(|b| crate::vault::Stamp::of_bytes(&b)).unwrap_or_default()
            };
            match v.save_checked(&tree, rel, &text, base) {
                Ok(crate::vault::Saved::Written(_)) => true,
                Ok(crate::vault::Saved::Conflict { .. }) => false,
                Err(e) => {
                    self.toast_note(format!("Could not restore “{name}”: {e}"), rel.to_path_buf());
                    return;
                }
            }
        };
        if !saved {
            self.toast_note(format!("“{name}” could not be saved yet; the old text stays in it until it is"), rel.to_path_buf());
            return;
        }
        let at = self.history.panel.versions.iter().find(|v| v.commit == commit).map(|v| format!(" of {}", when(v.time))).unwrap_or_default();
        self.say(crate::messages::Message::new(format!("Restored “{name}” to the version{at}")).open(crate::messages::Target::Note(rel.to_path_buf())));
        self.history.sched.forget(rel);
        let mut req = Request::new(Reason::Restore, vec![rel.to_path_buf()]);
        req.restored = Some(commit.to_string());
        self.history.queue.push_back(Queued { req, then: None, scheduled: false });
    }

    /// Is there no file at `rel` any more, so that a restore would make it again? The restore was read in a job and is applied a frame later, and the file
    /// may have been moved in between (the move of the source folders, followed by a frame); the caller holds the tree lock. Says so and writes
    /// nothing (#1372, SYNC-038, DATA-003).
    fn restore_target_gone(&mut self, rel: &Path) -> bool {
        let gone = self.vault.as_ref().is_some_and(|v| v.abs(rel).symlink_metadata().is_err());
        if gone {
            self.toast(format!("“{}” is not at this place any more, so it is not restored to the version", rel_to_string(rel)));
        }
        gone
    }

    /// Put the bytes of an old version over the text file `rel` (SYNC-038, EDIT-315): written through the vault's safe write as they are, then the
    /// open tab reads the file again; a snapshot with reason `restore` names the version. What was on the screen was saved before (`flush_all`).
    fn history_apply_restore_text(&mut self, rel: &Path, commit: &str, bytes: &[u8]) {
        let Some(tree) = self.hold_sync_tree() else { return };
        let name = rel_to_string(rel);
        // typed since the flush before the restore, or not saved by it: the buffer is newer than the file and is kept as it is (DATA-009)
        self.hold_on_to_only_copy(rel);
        if self.is_dirty_at(rel) {
            return self.toast_note(format!("“{name}” has changes that are not saved, so it is not restored to the version"), rel.to_path_buf());
        }
        if !self.text_tabs.contains_key(rel) && self.restore_target_gone(rel) {
            return;
        }
        // what is on disk now stays in the history first, or goes to the trash when the history leaves the file out, so that the restore loses nothing
        // (SYNC-038, #1403); when it cannot be kept, nothing is replaced
        if let Err(why) = self.keep_original(&tree, rel, false) {
            return self.toast_note(format!("{why}, so it is not restored to the version"), rel.to_path_buf());
        }
        // (a version of another program that the history has now needs no second copy in the trash, DATA-047)
        self.mark_outside_text(rel);
        self.keep_outside_in_history(&tree, rel);
        let Some(v) = self.vault.as_mut() else { return };
        let abs = v.abs(rel);
        let base = crate::fsutil::read(&abs).map(|b| crate::vault::Stamp::of_bytes(&b)).unwrap_or_default();
        match v.save_bytes_checked(&tree, rel, bytes, base) {
            Ok(crate::vault::Saved::Written(_)) => {}
            Ok(crate::vault::Saved::Conflict { .. }) => return self.toast_note(format!("“{name}” could not be saved yet; the old text stays in it until it is"), rel.to_path_buf()),
            Err(e) => return self.toast_note(format!("Could not restore “{name}”: {e}"), rel.to_path_buf()),
        }
        if let Some(tab) = self.text_tabs.get_mut(rel) {
            tab.take_own_write(&abs);
        }
        let at = self.history.panel.versions.iter().find(|v| v.commit == commit).map(|v| format!(" of {}", when(v.time))).unwrap_or_default();
        self.say(crate::messages::Message::new(format!("Restored “{name}” to the version{at}")).open(crate::messages::Target::Note(rel.to_path_buf())));
        self.history.sched.forget(rel);
        let mut req = Request::new(Reason::Restore, vec![rel.to_path_buf()]);
        req.restored = Some(commit.to_string());
        self.history.queue.push_back(Queued { req, then: None, scheduled: false });
    }

    /// The first save of a text file that Shale edits (EDIT-315), the caller holding the tree lock: the file as it is on disk, before this save writes
    /// it, becomes its first version when the history does not hold it, so the first edit has something to go back to. It is made now, not
    /// queued (a queued one could run after the write and keep the edited text), as the one before a trash is (SYNC-046). Viewing a file makes none.
    /// The answer says whether the bytes on disk are in the history: [`Original::Kept`] when they were committed now or are what `HEAD` holds, or when the
    /// history is off (the person's choice); [`Original::NotHeld`] when the snapshot found nothing to take but `HEAD` does not hold these bytes either (a file
    /// in a hidden folder, a skipped name, a held-back chat file, #1403); [`Original::Failed`] when the history could not take it now (busy, an error). The caller
    /// keeps the bytes some other way in the last two ([`ShaleApp::keep_original`]).
    pub(crate) fn history_keep_original(&mut self, tree: &TreeGuard, rel: &Path) -> Original {
        if !self.history_active() {
            return Original::Kept;
        }
        // the end of a session runs no git (it may be gone, and it may take longer than the time there is): the caller keeps the bytes in the trash (DATA-028)
        if self.program_end.runs_no_git() {
            return Original::Failed;
        }
        #[cfg(test)]
        {
            let held_by_the_caller = self.sync.tree.try_hold().is_none();
            self.history.kept_under_lock.push((rel.to_path_buf(), held_by_the_caller));
        }
        let Some((git, root, hist, opts)) = self.history_job_data() else { return Original::Failed };
        let repo = match history::locate_held(tree, &git, &root, &hist) {
            Ok(repo) => repo,
            Err(e) => {
                self.toast(format!("Could not keep the history: {e}"));
                return Original::Failed;
            }
        };
        let request = Request::new(Reason::Save, vec![rel.to_path_buf()]).judged_by(self.history_open_notes());
        match history::snapshot_held(tree, &repo, &opts, &request) {
            Ok(Outcome::Committed(_)) => Original::Kept,
            // "unchanged" also answers for a path the history leaves out: only the very bytes in `HEAD` count as kept
            Ok(Outcome::Unchanged) if history_holds_disk(&repo, &root.join(rel), rel) => Original::Kept,
            Ok(Outcome::Unchanged) => Original::NotHeld,
            Ok(Outcome::Busy(_)) => Original::Failed,
            Err(e) => {
                self.toast(format!("Could not keep the history: {e}"));
                Original::Failed
            }
        }
    }

    /// Keep the version of `rel` that another program wrote in the file history, before a save replaces it (DATA-047). The mark goes only
    /// when the history then holds the very bytes of the file (a repository that converts line ends commits other ones); in every other
    /// case it stays, and the save of the vault puts the bytes in the trash. True: the file was marked.
    pub(crate) fn keep_outside_in_history(&mut self, tree: &TreeGuard, rel: &Path) -> bool {
        // (not `as_mut`: a mutable borrow of the vault counts as a change of the index)
        if !self.vault.as_ref().is_some_and(|v| v.outside.is_marked(rel)) {
            return false;
        }
        if !self.history_active() || self.program_end.runs_no_git() {
            return true;
        }
        let Some((git, root, hist, _)) = self.history_job_data() else { return true };
        let Ok(repo) = history::locate_held(tree, &git, &root, &hist) else { return true };
        let abs = root.join(rel);
        let held = history_holds_disk(&repo, &abs, rel) || (matches!(self.history_keep_original(tree, rel), Original::Kept) && history_holds_disk(&repo, &abs, rel));
        if let Some(v) = self.vault.as_ref().filter(|_| held) {
            v.outside.kept(rel);
        }
        true
    }

    /// Before the buffer of the note `rel` is saved: a file that is not the text its undo history ended with when it was read was changed
    /// while Shale was closed, one whose history does not say that its version is kept may hold another program's, and a marked file is
    /// kept in the history (DATA-047). True: the file was marked.
    pub(crate) fn keep_outside_of_note(&mut self, tree: &TreeGuard, rel: &Path) -> bool {
        let Some(base) = self.notes.get(rel).filter(|d| d.dirty && d.unreadable.is_none()).map(|d| d.base) else { return false };
        if let Some((start, unkept)) = self.undo.of(rel).take_start() {
            if let Some(v) = self.vault.as_ref() {
                if unkept {
                    v.outside.mark(rel);
                }
                v.outside.taken(rel, start, base);
            }
        }
        self.keep_outside_in_history(tree, rel)
    }

    /// What the buffer of the text file `rel` took from disk becomes a mark of the vault.
    fn mark_outside_text(&mut self, rel: &Path) {
        if let (Some(doc), Some(v)) = (self.text_tabs.get_mut(rel).and_then(|t| t.doc.as_mut()), self.vault.as_ref()) {
            if std::mem::take(&mut doc.outside) {
                v.outside.mark(rel);
            }
        }
    }

    /// [`Self::keep_outside_in_history`] before a save of the text file `rel`. True: the file is marked, so the version on disk is kept as
    /// one of another program and not a second time as the original (EDIT-315).
    pub(crate) fn keep_outside_of_text(&mut self, tree: &TreeGuard, rel: &Path) -> bool {
        if !self.text_tabs.get(rel).and_then(|t| t.doc.as_ref()).is_some_and(|d| d.dirty) {
            return false;
        }
        self.mark_outside_text(rel);
        if !self.vault.as_ref().is_some_and(|v| v.outside.is_marked(rel)) {
            return false;
        }
        if let Some(doc) = self.text_tabs.get_mut(rel).and_then(|t| t.doc.as_mut()) {
            doc.original_kept = true;
        }
        self.keep_outside_in_history(tree, rel);
        true
    }

    /// Say where the versions of other programs went that neither the history nor the trash took (DATA-047).
    pub(crate) fn tell_outside_copies(&mut self) {
        for (rel, copy) in self.vault.as_ref().map(|v| v.outside.take_copies()).unwrap_or_default() {
            let (name, copy) = (rel_to_string(&rel), rel_to_string(&copy));
            let text = format!("“{name}”: the version another program wrote could not be put in the history or the trash, so it is kept as “{copy}”.");
            self.say(crate::messages::Message::new(text).link(&copy, crate::messages::Target::Note((&copy).into())));
        }
    }

    /// Write a deleted note back (SYNC-040): at its path, or at a free name when that is taken.
    fn history_apply_restore_deleted(&mut self, d: &Deleted, original: &[u8]) {
        let Some(tree) = self.hold_sync_tree() else { return };
        let Some(v) = self.vault.as_mut() else { return };
        let target = if v.abs(&d.path).symlink_metadata().is_ok() { history::restored_name(&d.path, |p| v.abs(p).symlink_metadata().is_ok()) } else { d.path.clone() };
        let abs = v.abs(&target);
        let written =
            tree.covers(&v.root).and_then(|()| crate::vault::write_path(&v.root, &abs)).and_then(|_| abs.parent().map_or(Ok(()), |d| crate::fsutil::make_dirs_in(&v.root, d))).and_then(|()| crate::fsutil::create_new(&abs, original));
        if let Err(e) = written {
            self.toast(format!("Could not restore “{}”: {e}", rel_to_string(&d.path)));
            return;
        }
        v.rescan();
        self.say(crate::messages::Message::new(format!("Restored “{}”", rel_to_string(&target))).open(crate::messages::Target::Note(target.clone())));
        let mut req = Request::new(Reason::Restore, vec![target.clone()]);
        req.restored = Some(d.commit.clone());
        self.history.queue.push_back(Queued { req, then: None, scheduled: false });
        self.open(&target, true);
        self.history_refresh();
    }

    /// A note or folder was renamed or moved (SYNC-041): one snapshot of the old and the new path and
    /// of the notes whose links were rewritten.
    pub(crate) fn history_renamed(&mut self, from: &Path, to: &Path, changed: &[PathBuf]) {
        self.history.sched.take_under(from);
        let mut paths = vec![from.to_path_buf(), to.to_path_buf()];
        paths.extend(changed.iter().cloned());
        self.history.queue.push_back(Queued { req: Request::new(Reason::Rename, paths), then: None, scheduled: false });
    }

    /// An import wrote notes and rewrote the `previous` / `next` line of neighbours in a thread: one
    /// snapshot of all of them (IMP-072, ADR-0028).
    pub(crate) fn history_imported(&mut self, made: &[PathBuf], touched: &[PathBuf]) {
        let paths: Vec<PathBuf> = made.iter().chain(touched).cloned().collect();
        if !paths.is_empty() {
            self.history.queue.push_back(Queued { req: Request::new(Reason::Import, paths), then: None, scheduled: false });
        }
    }

    /// Before a note or folder goes to the trash, the caller holding the tree lock (SYNC-046): the saved
    /// text that no snapshot has yet is snapshotted, now.
    pub(crate) fn history_before_trash(&mut self, tree: &TreeGuard, rel: &Path) {
        let Some((taken, keep)) = self.history_before_trash_later(rel) else { return };
        if let Some(why) = keep(tree) {
            // (no snapshot was made: they wait for one as before, DATA-043)
            self.history_ask_again(&taken);
            self.toast(why);
        }
    }

    /// [`ShaleApp::history_before_trash`] for the thread that holds the files: what is to be snapshotted is taken now, the snapshot is made
    /// when the answer is called, which says why when it could not be kept. With it the paths that were taken: a caller that cannot call
    /// the answer gives them back ([`ShaleApp::history_ask_again`]). None: there is nothing to keep.
    pub(crate) fn history_before_trash_later(&mut self, rel: &Path) -> Option<(Vec<PathBuf>, BeforeTrash)> {
        let pending = self.history.sched.take_under(rel);
        if pending.is_empty() || !self.history_active() {
            return None;
        }
        let (git, root, hist, opts) = self.history_job_data()?;
        let request = Request::new(Reason::Save, pending.clone()).judged_by(self.history_open_notes());
        let keep: BeforeTrash = Box::new(move |tree: &TreeGuard| {
            let result = history::locate_held(tree, &git, &root, &hist).and_then(|repo| history::snapshot_held(tree, &repo, &opts, &request));
            // busy is no snapshot either
            let why = match result {
                Ok(Outcome::Busy(why)) | Err(why) => why,
                Ok(_) => return None,
            };
            Some(format!("Could not keep the history: {why}"))
        });
        Some((pending, keep))
    }

    /// The snapshot of `paths` was not made: they wait for one as before.
    pub(crate) fn history_ask_again(&mut self, paths: &[PathBuf]) {
        let now = self.history.now();
        self.history.sched.again(paths, now);
    }

    /// Before an import replaces a note (ADDON-012), the caller holding the tree lock: the saved text
    /// that no snapshot has yet is snapshotted, now, so the replaced text stays in the history.
    pub(crate) fn history_before_overwrite(&mut self, tree: &TreeGuard, rel: &Path) {
        self.history_before_trash(tree, rel);
    }

    /// [`ShaleApp::history_trashed`] for the job of the trash, which makes the snapshot itself (SYNC-046): the end of the program does
    /// not wait for the window. None: no history.
    pub(crate) fn history_delete_later(&mut self, rel: &Path) -> Option<RecordDelete> {
        if !self.history_active() {
            return None;
        }
        let (git, root, hist, opts) = self.history_job_data()?;
        let request = Request::new(Reason::Delete, vec![rel.to_path_buf()]).judged_by(self.history_open_notes());
        Some(Box::new(move |tree: &TreeGuard| {
            let result = history::locate_held(tree, &git, &root, &hist).and_then(|repo| history::snapshot_held(tree, &repo, &opts, &request));
            matches!(result, Ok(Outcome::Committed(_) | Outcome::Unchanged))
        }))
    }

    /// A note or folder went to the trash: record the deletion (SYNC-046).
    pub(crate) fn history_trashed(&mut self, rel: &Path) {
        self.history.queue.push_back(Queued { req: Request::new(Reason::Delete, vec![rel.to_path_buf()]), then: None, scheduled: false });
    }

    /// At window close and before another vault opens (SYNC-033): wait a moment for the running
    /// snapshot, then snapshot what is still waiting. Best effort: a busy repository is left to the
    /// next start.
    pub(crate) fn history_flush_now(&mut self) {
        if !self.history_active() {
            return;
        }
        if let Some(job) = self.history.job.take() {
            let _ = job.job.recv_timeout(EXIT_WAIT);
        }
        if let Some(job) = self.history.thin.take() {
            let _ = job.job.recv_timeout(EXIT_WAIT);
        }
        let mut reqs: Vec<Request> = self.history.queue.drain(..).filter(|q| q.then.is_none() && q.req.reason != Reason::Initial).map(|q| q.req).collect();
        let paths = self.history.sched.take_all();
        if !paths.is_empty() {
            reqs.push(Request::new(Reason::Close, paths));
        }
        if reqs.is_empty() {
            return;
        }
        let Some((git, root, hist, opts)) = self.history_job_data() else { return };
        let Ok(repo) = history::locate(&git, &root, &hist) else { return };
        let open = self.history_open_notes();
        for req in reqs {
            let req = req.judged_by(open.clone());
            match history::snapshot(&repo, &opts, &req, &self.sync.tree, EXIT_WAIT) {
                Ok(Outcome::Busy(_)) => return,
                Ok(_) => {}
                Err(e) => eprintln!("could not keep the history: {e}"),
            }
        }
    }

    /// Nothing is waiting or running (tests).
    #[cfg(test)]
    pub(crate) fn history_quiet(&self) -> bool {
        self.history.quiet() && self.history.query.is_none() && self.history.queries.is_empty()
    }
}

/// Run a read of the history (in a job).
fn run_query(repo: &Repo, q: &Query) -> Result<Answer, String> {
    Ok(match q {
        Query::Versions(rel) => Answer::Versions(history::versions(repo, rel, LIST_LIMIT)?),
        Query::Deleted => Answer::Deleted(history::deleted(repo, LIST_LIMIT)?),
        Query::Content { commit, path, .. } => Answer::Text(history::content_at(repo, commit, path)?),
        Query::DeletedContent(d) => Answer::Text(history::deleted_content(repo, d)?),
        Query::Compare(c) => {
            let Compared { rel, from, to, live, labels } = &**c;
            let old = history::content_at(repo, &from.commit, &from.path)?;
            let (new, binary) = match (to, live) {
                (Some(t), _) => (history::content_at(repo, &t.commit, &t.path)?, from.binary || t.binary),
                (None, Some(text)) => (text.clone().into_bytes(), from.binary),
                (None, None) => (crate::fsutil::read(repo.vault.join(rel)).map_err(|e| e.to_string())?, from.binary),
            };
            Answer::Compare(Box::new(Loaded::of(rel, binary, old, new, (&labels.0, &labels.1))))
        }
    })
}

#[cfg(all(test, target_os = "linux"))]
mod history_non_utf8_tests;
#[cfg(test)]
mod history_tests;
#[cfg(test)]
mod history_ui_tests;
#[cfg(test)]
mod outside_tests;
#[cfg(test)]
mod restore_failure_tests;

/// The message when a snapshot waits for something the person has to settle (git is in the middle of an operation, an old lock file): said once
/// for each reason, never for the passing "the vault's files are in use" (SYNC-124).
pub(crate) fn waiting_notice(why: &str, already_said: Option<&str>) -> Option<String> {
    (why.contains("sync paused") && already_said != Some(why)).then(|| format!("The file history waits: {why}"))
}
