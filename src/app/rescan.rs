//! The rescan of the vault folder (DATA-002) on a worker thread (NET-013): the walk, the stats and
//! the reads of changed files happen there, the result is applied on the UI thread.

use super::rescan_watch::{Watch, RESCAN_SLOW};
use super::{DrawingDoc, ShaleApp, View};
use crate::busy::{Key, Task};
use crate::jobs;
use crate::scheduler;
use crate::vault::{rescan_interval, Scan, ScanInput, Stamp};
use eframe::egui;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The task of a scan of the vault folder (NET-013, JOB-022).
pub const VAULT_RESCAN: Key = Key::new("vault-rescan");

/// A scan is listed in the busy indicator only when it takes this long (a slow network share): a
/// scan that is over in a moment is nothing to show (JOB-022).
pub const LISTED_AFTER: Duration = Duration::from_secs(2);

/// Size and modification time of a drawing file (what `DrawingDoc::seen` holds).
type Meta = Option<(Option<std::time::SystemTime>, u64)>;

/// An open drawing without unsaved edits, as the scan has to know it.
pub(super) struct DrawingProbe {
    rel: PathBuf,
    seen: Meta,
    base: Stamp,
    failed: bool,
}

/// What the scan found of an open drawing whose file changed.
struct DrawingRead {
    probe: DrawingProbe,
    meta: Meta,
    text: Result<String, String>,
}

/// What one scan brings back: the vault walk and the open drawings that changed on disk.
pub(super) struct Outcome {
    scan: Scan,
    drawings: Vec<DrawingRead>,
    /// The folder of the vault was not there: nothing of this scan is taken in (DATA-050)
    gone: bool,
    /// The folder went away or came back since the look before: the window has to say it or stop saying it
    told_changed: bool,
}

impl Outcome {
    /// Whether the window has anything to take in: the scan found something new, or an open drawing has another file or can be read again.
    fn is_news(&self) -> bool {
        self.told_changed || (!self.gone && (self.scan.is_news() || self.drawings.iter().any(|d| d.text.is_ok() || d.meta != d.probe.seen)))
    }
}

/// How a scan is made; a test replaces it with a slow or gated one.
type Runner = Arc<dyn Fn(ScanInput, Vec<DrawingProbe>) -> Outcome + Send + Sync>;

/// The scan that is running: for the vault with this `uid`.
struct Flight {
    uid: u64,
    // held while the scan runs: the task is gone when the flight is, also when the vault changes (VAULT-037)
    _task: Task,
    /// A frame had the next scan to start and found this one running, so the end of this one wakes the window also when it brings nothing.
    /// The frame sets it before it looks for the result, and the job reads it after it sent the result, both by a `fetch_or`: one of them sees the other.
    awaited: Arc<AtomicBool>,
    rx: Receiver<Result<Outcome, String>>,
}

/// When the vault is scanned next, and the scan that is running.
pub struct RescanState {
    /// When the last scan started, on the clock of the due times (`scheduler::now`), the one `next_due` is compared with: on another
    /// clock a test that moves the due times would see a scan due that never runs, and the window would ask for a frame every 100 ms (#1364)
    last: Instant,
    /// How long the last scan took (NET-013)
    took: Duration,
    /// The last scan failed: the next one waits a minute
    failed: bool,
    /// The system's file watching and what it has said (NET-020, NET-021)
    pub(super) watch: Watch,
    flight: Option<Flight>,
    runner: Runner,
    /// [`LISTED_AFTER`], which a test changes so that no real time decides it (DEV-130)
    listed_after: Duration,
}

impl RescanState {
    pub fn new() -> Self {
        Self { last: scheduler::now(), took: Duration::ZERO, failed: false, watch: Watch::new(), flight: None, runner: Arc::new(scan), listed_after: LISTED_AFTER }
    }

    /// The running scan is of no use: its result is never applied.
    pub(super) fn drop_flight(&mut self) {
        self.flight = None;
    }

    /// The vault changed (VAULT-037): the scan of the old one is dropped (its result is never
    /// applied) and the timer starts again. The way a scan is made stays.
    pub(super) fn reset(&mut self) {
        self.last = scheduler::now();
        self.took = Duration::ZERO;
        self.failed = false;
        self.watch.reset();
        self.flight = None;
    }

    /// How long to wait after `last` for the next scan when the watcher says nothing: the 3 s of
    /// DATA-002 or 30 s while a watcher runs (NET-021), and ten times the last scan if that is
    /// longer (NET-013); a minute after a scan that failed.
    pub(super) fn interval(&self) -> Duration {
        let base = rescan_interval(self.took);
        match (self.failed, self.watch.watching()) {
            (true, _) => Duration::from_secs(60),
            (false, true) => base.max(RESCAN_SLOW),
            (false, false) => base,
        }
    }

    /// When the window must wake for the next scan (PERF-023): only where the poll is the one way
    /// to see a change (no watcher: every 3 s, NET-021). Under a running watcher the scan is a net
    /// that rides the safety frame (PERF-024). While a scan runs the next one has its time as well (a scan that finds
    /// nothing does not wake the window), until a frame came at that time and waits for the end of the running one, which then wakes it.
    pub(crate) fn next_due(&self) -> Option<Instant> {
        let waits = self.flight.as_ref().is_some_and(|f| f.awaited.load(Ordering::Acquire));
        (!waits && !self.watch.watching()).then(|| self.last + self.interval())
    }

    /// The time of the next scan has come, or the watcher has something to look at.
    fn is_due(&self) -> bool {
        scheduler::now().saturating_duration_since(self.last) >= self.interval() || self.watch.is_due()
    }

    /// A scan is running.
    #[cfg(test)]
    pub(super) fn in_flight(&self) -> bool {
        self.flight.is_some()
    }

    /// The job of the running scan is over, its wake included (it let go of what it shares with the flight).
    #[cfg(test)]
    pub(super) fn job_over(&self) -> bool {
        self.flight.as_ref().is_some_and(|f| Arc::strong_count(&f.awaited) == 1)
    }

    /// Make the next frame start a scan (the add-ons' writer ended a batch of notes, EXT-118; the tests).
    pub(super) fn due_now(&mut self) {
        self.last = scheduler::now() - self.interval() - Duration::from_millis(1);
    }

    /// The last scan began `ago` ago.
    #[cfg(test)]
    pub(super) fn age(&mut self, ago: Duration) {
        self.last = scheduler::now() - ago;
    }

    /// Make the next scan wait for its time again.
    #[cfg(test)]
    pub(super) fn postpone(&mut self) {
        self.last = scheduler::now();
    }

    /// List a scan in the busy indicator after this time.
    #[cfg(test)]
    pub(super) fn list_after(&mut self, time: Duration) {
        self.listed_after = time;
    }

    #[cfg(test)]
    pub(super) fn with_runner(&mut self, runner: impl Fn(ScanInput, Vec<DrawingProbe>) -> Outcome + Send + Sync + 'static) {
        self.runner = Arc::new(runner);
    }
}

/// The scan itself: the file system work of a rescan, nothing of the app's state.
pub(super) fn scan(input: ScanInput, probes: Vec<DrawingProbe>) -> Outcome {
    let root = input.root().to_path_buf();
    // (looked at before and after the walk: a folder that goes while it runs reads as empty)
    let before = (crate::vault::place::was_refused(&root), crate::vault::place::replaced(&root));
    let there = crate::vault::place::check_again(&root).is_ok();
    let scan = input.run();
    let gone = !there || crate::vault::place::check(&root).is_err();
    if !gone {
        crate::vault::place::seen(&root);
    }
    let drawings = probes
        .into_iter()
        .filter_map(|probe| {
            let abs = root.join(&probe.rel);
            let meta = std::fs::metadata(&abs).ok().map(|m| (m.modified().ok(), m.len()));
            if meta == probe.seen && !probe.failed {
                return None;
            }
            let text = crate::fsutil::read_to_string(&abs).map_err(|e| e.to_string());
            Some(DrawingRead { probe, meta, text })
        })
        .collect();
    Outcome { scan, drawings, gone, told_changed: before != (gone, crate::vault::place::replaced(&root)) }
}

/// Run a scan on a thread of its own. Its end wakes the window when it brings something, failed, or is `awaited`; a scan that takes so
/// long that the busy indicator lists it (JOB-022) wakes the window at that time, so that it is drawn.
fn start_scan(ctx: &egui::Context, awaited: Arc<AtomicBool>, listed_after: Duration, work: impl FnOnce() -> Outcome + Send + 'static) -> Receiver<Result<Outcome, String>> {
    let (tx, rx) = channel();
    let (running, over) = channel::<()>();
    let (listed, ended) = (ctx.clone(), ctx.clone());
    jobs::run(work, move |result| {
        drop(running);
        let news = !result.as_ref().is_ok_and(|o| !o.is_news());
        let _ = tx.send(result);
        // (the flag is read, not changed, by a write of its own value: that puts this look and the frame's in one order)
        if awaited.fetch_or(false, Ordering::AcqRel) || news {
            ended.request_repaint();
        }
    });
    // nothing is ever sent: the wait ends with the scan, or with the time
    jobs::run(
        move || {
            if over.recv_timeout(listed_after) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
                listed.request_repaint();
            }
        },
        |_| {},
    );
    rx
}

impl ShaleApp {
    /// Whether the open vault is watched by the system or polled, and why (NET-022).
    pub fn vault_watch_state(&self) -> super::rescan_watch::WatchState {
        self.rescan.watch.state()
    }

    /// Each frame: take in the result of a running scan, and start the next one when its time has
    /// come. Only one runs at a time, and the wait grows with the time a scan took (NET-013). A scan wakes the window only
    /// when it brings something or when a frame waits for its end; a result that brings nothing is taken in by the next frame (PERF-024).
    pub(super) fn rescan_tick(&mut self, ctx: &egui::Context) {
        self.tell_unread_notes();
        // while a move holds the files the index is the one from before it: a scan would take its files for gone and new ones (VAULT-072)
        if self.move_job.holds_tree() {
            return;
        }
        if let Some(v) = self.vault.as_ref() {
            self.rescan.watch.tick(v.uid, &v.root, ctx, |p| v.note_is_as_indexed(p));
        }
        if let Some(f) = &self.rescan.flight {
            if self.rescan.is_due() {
                f.awaited.fetch_or(true, Ordering::AcqRel);
            }
            match f.rx.try_recv() {
                Ok(result) => {
                    let uid = f.uid;
                    self.rescan.flight = None;
                    self.scan_arrived(uid, result);
                }
                Err(TryRecvError::Empty) if self.vault.as_ref().is_some_and(|v| v.uid == f.uid) => return,
                // the vault was closed or another one opened: its result is of no use
                Err(_) => self.rescan.flight = None,
            }
        }
        if self.rescan.flight.is_some() || !self.rescan.is_due() {
            return;
        }
        let Some(v) = self.vault.as_ref() else { return };
        let (uid, input, probes) = (v.uid, v.scan_input(), self.drawing_probes());
        let Some(task) = self.busy.begin_listed_after(VAULT_RESCAN, "Reading the vault folder…", self.rescan.listed_after) else { return };
        task.wakes_when_listed();
        let runner = self.rescan.runner.clone();
        self.rescan.last = scheduler::now();
        self.rescan.watch.scan_started();
        let awaited = Arc::new(AtomicBool::new(false));
        let rx = start_scan(ctx, awaited.clone(), self.rescan.listed_after, move || runner(input, probes));
        self.rescan.flight = Some(Flight { uid, _task: task, awaited, rx });
    }

    fn scan_arrived(&mut self, uid: u64, result: Result<Outcome, String>) {
        match result {
            Ok(outcome) => {
                self.rescan.took = outcome.scan.took;
                self.rescan.failed = false;
                // (a result with nothing new may have waited for this frame: there is nothing in it to apply)
                if outcome.is_news() && self.vault.as_ref().is_some_and(|v| v.uid == uid) {
                    self.apply_outcome(outcome);
                }
            }
            Err(e) => {
                self.rescan.failed = true;
                self.toast(format!("Could not look for changes in the vault folder: {e}"));
            }
        }
    }

    /// Scan the vault folder here and now, and apply the result. For the places that have just
    /// changed files themselves; the frame uses [`ShaleApp::rescan_tick`].
    pub(crate) fn rescan(&mut self) {
        let Some(v) = self.vault.as_ref() else { return };
        let outcome = scan(v.scan_input(), self.drawing_probes());
        self.apply_outcome(outcome);
    }

    fn drawing_probes(&self) -> Vec<DrawingProbe> {
        let clean = self.drawings.iter().filter(|(_, d)| !d.dirty);
        clean.map(|(rel, d)| DrawingProbe { rel: rel.clone(), seen: d.seen, base: d.base, failed: d.error.is_some() }).collect()
    }

    /// Pick up changes made by other programs: notes and drawings without unsaved edits are
    /// reloaded (DATA-002); one with unsaved edits keeps them and becomes a conflict copy when
    /// it is saved (DATA-003). Everything is compared with the state of now: a result of a scan
    /// that started before a save or before the vault changed does not overwrite either.
    fn apply_outcome(&mut self, outcome: Outcome) {
        // the index, the open tabs and their undo histories stay as they are: a folder that is gone is no vault with everything deleted (DATA-050)
        if outcome.gone {
            return;
        }
        self.release_unplaced();
        let Some(v) = self.vault.as_mut() else { return };
        let Some(changed) = v.apply_scan(outcome.scan) else { return };
        // the files the scan lists: the hash index drops what is gone and notes what other programs added or changed (IMP-100)
        super::media_index::observe(v);
        for rel in changed {
            if let Some(doc) = self.notes.get_mut(&rel) {
                if !doc.dirty {
                    // (not for a buffer that holds the very text Shale's reading failed on: the entry has none, DATA-034)
                    if let Some(n) = v.notes.get(&rel).filter(|n| !doc.holds_failed_text(n)) {
                        let was = doc.base;
                        doc.reload_dropping_edits(n.text.clone(), n.unreadable.clone());
                        v.outside.taken(&rel, was, doc.base);
                    }
                }
            }
        }
        for read in outcome.drawings {
            let Some(d) = self.drawings.get_mut(&read.probe.rel) else { continue };
            // saved, reloaded or edited since the scan began: the buffer is newer than what was read
            if d.dirty || d.base != read.probe.base || d.seen != read.probe.seen {
                continue;
            }
            d.seen = read.meta;
            if let Ok(text) = read.text {
                if Stamp::of(&text) != d.base || d.error.is_some() {
                    let fresh = DrawingDoc::new(read.probe.rel.clone(), &text);
                    self.scenes.put(&read.probe.rel, fresh.scene.clone());
                    v.outside.taken(&read.probe.rel, d.base, fresh.base);
                    *d = fresh;
                }
            }
        }
        self.empty_vanished_tabs();
    }

    /// The mark that keeps a save from making a file (VAULT-072) goes once it protects nothing: no buffer has the path, or a file is
    /// there again and the buffer holds nothing unsaved, so it is a note like any other from here on. Left set, it would refuse every
    /// later save of a note that was deleted elsewhere.
    fn release_unplaced(&mut self) {
        self.hold_on_to_only_copies();
        let Some(v) = self.vault.as_ref().filter(|v| !v.unplaced.is_empty()) else { return };
        let buffers: HashSet<PathBuf> = self.buffer_paths().into_iter().collect();
        let settled = |p: &&PathBuf| !buffers.contains(*p) || (!self.is_dirty_at(p) && v.abs(p).symlink_metadata().is_ok());
        let free: Vec<PathBuf> = v.unplaced.iter().filter(settled).cloned().collect();
        if let Some(v) = self.vault.as_mut().filter(|_| !free.is_empty()) {
            v.unplaced.retain(|p| !free.contains(p));
        }
    }

    /// The index was swapped or read during a move, so the next scan finds nothing new: every open buffer without unsaved edits takes
    /// what the disk holds now (DATA-002), and a tab of a file that is gone is emptied.
    pub(super) fn settle_after_swap(&mut self) {
        self.hold_on_to_only_copies();
        let Some(v) = self.vault.as_ref() else { return };
        let differs = |rel: &PathBuf, d: &crate::app::NoteDoc| v.notes.get(rel).is_some_and(|n| !d.holds_failed_text(n) && (d.text.as_str() != n.text.as_str() || d.unreadable != n.unreadable));
        let notes: Vec<PathBuf> = self.notes.iter().filter(|(rel, d)| !d.dirty && differs(rel, d)).map(|(rel, _)| rel.clone()).collect();
        let changed_drawing = |rel: &PathBuf, d: &DrawingDoc| crate::fsutil::read_to_string(v.abs(rel)).is_ok_and(|t| Stamp::of(&t) != d.base);
        let drawings: Vec<PathBuf> = self.drawings.iter().filter(|(rel, d)| !d.dirty && changed_drawing(rel, d)).map(|(rel, _)| rel.clone()).collect();
        // another version than a buffer had is not Shale's writing: a move rewrites the links of open notes in their buffers, after this
        // (DATA-047)
        let other_version = |rel: &&PathBuf| v.notes.get(*rel).zip(self.notes.get(*rel)).is_some_and(|(n, d)| Stamp::of(&n.text) != d.base);
        notes.iter().filter(other_version).chain(&drawings).for_each(|rel| v.outside.mark(rel));
        // (a text tab marks its file itself, when what it reads is another version)
        for (rel, tab) in &mut self.text_tabs {
            tab.take_disk(&v.abs(rel));
        }
        for rel in notes.iter().chain(&drawings) {
            self.reload_buffer(rel);
        }
        self.empty_vanished_tabs();
    }

    fn empty_vanished_tabs(&mut self) {
        let Some(v) = self.vault.as_ref() else { return };
        // (a buffer whose file nobody can place keeps its tab, and one with unsaved edits too, whose file a drive that went takes out of the scan
        // (DATA-064): the text in it has to stay in sight)
        let files: HashSet<PathBuf> = v.files.iter().map(|f| f.rel.clone()).chain(v.unplaced.iter().cloned()).chain(self.dirty_buffers()).collect();
        for t in self.all_tabs_mut() {
            if let Some(p) = t.view.path() {
                if !files.contains(p) {
                    t.view = View::Empty;
                }
            }
        }
    }
}
