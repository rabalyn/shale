//! When the vault is scanned (NET-020, NET-021, VAULT-005, #926): the system's file watching says
//! "something changed" and the scan starts after a short quiet time; a slow poll stays behind it,
//! and the poll of 3 s remains where no watcher can run (a network share, a watcher that cannot
//! start or that fails). The scan itself is the one of NET-013.

use crate::git::detect;
use crate::jobs;
use crate::vault_watch::{self, Signal, Sink, StartError};
use eframe::egui;
use std::any::Any;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The wait between scans while a watcher runs (NET-021).
pub const RESCAN_SLOW: Duration = Duration::from_secs(30);

/// A scan starts when no event has come for this long (NET-020) ...
pub const QUIET: Duration = Duration::from_millis(250);

/// ... or when this long has passed since the first event of a burst.
pub const QUIET_MAX: Duration = Duration::from_secs(2);

/// An event that names more paths than this is not checked path by path: it is scanned (NET-023).
pub(super) const MAX_CHECKED_PATHS: usize = 8;

/// No more paths than this are checked in one frame (`Watch::tick`): a burst of events (a git
/// checkout, an unpacked archive) must not stall the frame with stats. What is beyond counts as a change (NET-023).
pub(super) const MAX_CHECKED_PER_TICK: usize = 64;

/// Whether an event is nothing but the echo of what the index already holds: it names at least one
/// path, not more than [`MAX_CHECKED_PATHS`] and not more than `budget` is left, and every one of
/// them passes `is_own` (NET-023). Every call of `is_own` takes one from `budget`.
pub(super) fn echo_of_the_index(paths: &[PathBuf], budget: &mut usize, is_own: &impl Fn(&Path) -> bool) -> bool {
    if paths.is_empty() || paths.len() > MAX_CHECKED_PATHS || paths.len() > *budget {
        return false;
    }
    paths.iter().all(|p| {
        *budget -= 1;
        is_own(p)
    })
}

/// What keeps a watcher alive.
type Guard = Box<dyn Any + Send>;

/// Why a folder cannot be watched (it is on a network share), or None.
type NetworkCheck = Arc<dyn Fn(&Path) -> Option<String> + Send + Sync>;

/// How a watcher is started on a folder, given where its signals go.
type Starter = Arc<dyn Fn(&Path, Sink) -> Result<Guard, StartError> + Send + Sync>;

/// Where the vault is watched from: whether the folder is on a network share, and how a watcher is
/// started. Tests replace both.
#[derive(Clone)]
pub(super) struct Source {
    /// Why the folder cannot be watched (a network share), or None
    network: NetworkCheck,
    start: Starter,
}

impl Source {
    /// The system's file watching, on a folder that is not on a network file system (SYNC-059; a
    /// plain `fuse` counts as one, the safe side).
    pub(super) fn system() -> Source {
        Source {
            network: Arc::new(|root| detect::detect_real(root).into_iter().find(|f| f.is_network()).map(|f| format!("the vault is on {}", f.what()))),
            start: Arc::new(|root, sink| vault_watch::start(root, sink).map(|w| Box::new(w) as Guard)),
        }
    }

    /// No watching: the 3 s poll only. What the headless tests use unless they test the watching.
    #[cfg(test)]
    pub(super) fn off() -> Source {
        Source { network: Arc::new(|_| Some("watching is off".into())), start: Arc::new(|_, _| Err(StartError::plain("watching is off"))) }
    }

    #[cfg(test)]
    pub(super) fn with(network: impl Fn(&Path) -> Option<String> + Send + Sync + 'static, start: impl Fn(&Path, Sink) -> Result<Guard, StartError> + Send + Sync + 'static) -> Source {
        Source { network: Arc::new(network), start: Arc::new(start) }
    }
}

/// A watcher that has started and the signals it sends.
type Armed = Result<(Guard, Receiver<Signal>), StartError>;

enum Mode {
    /// Nothing is known of the vault yet
    Unarmed,
    /// The check and the start run on a worker (never the frame)
    Arming {
        uid: u64,
        rx: Receiver<Result<Armed, String>>,
    },
    Watching {
        uid: u64,
        _guard: Guard,
        rx: Receiver<Signal>,
    },
    /// No watcher: a network share, one that did not start, one that failed (NET-021)
    Polling {
        uid: u64,
        why: StartError,
    },
}

/// Whether the open vault is watched by the system or polled, and why (NET-022).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WatchState {
    /// No vault, or the check of the folder is still running
    Checking,
    /// The system tells Shale about changes; the poll behind it is 30 s (NET-021)
    Watched,
    /// The vault is polled every 3 s: `reason`, and a `hint` when the owner can do something
    Polled { reason: String, hint: Option<String> },
}

/// The watcher of the open vault and what it has said since the last scan started.
pub(super) struct Watch {
    source: Source,
    mode: Mode,
    /// First and last event of the burst that has not been scanned yet
    pending: Option<(Instant, Instant)>,
    /// A scan is wanted now (an overflow, a watcher that has just started)
    urgent: bool,
    /// The window was woken for the changes the frame has not looked at yet: the events that follow
    /// wake it no more, so a job that writes thousands of files does not draw a picture for each
    /// (PERF-096). The frame that looks, and a scan that starts, take it back.
    woken: Arc<AtomicBool>,
}

impl Watch {
    pub(super) fn new() -> Self {
        Self { source: Source::system(), mode: Mode::Unarmed, pending: None, urgent: false, woken: Arc::default() }
    }

    /// The vault was closed or another one opened: the watcher goes (VAULT-037).
    pub(super) fn reset(&mut self) {
        self.mode = Mode::Unarmed;
        self.pending = None;
        self.urgent = false;
    }

    /// A watcher runs: the scans wait 30 s, not 3 s (NET-021).
    pub(super) fn watching(&self) -> bool {
        matches!(self.mode, Mode::Watching { .. })
    }

    /// Whether the vault is watched or polled, and why (NET-022).
    pub(super) fn state(&self) -> WatchState {
        match &self.mode {
            Mode::Unarmed | Mode::Arming { .. } => WatchState::Checking,
            Mode::Watching { .. } => WatchState::Watched,
            Mode::Polling { why, .. } => WatchState::Polled { reason: why.reason.clone(), hint: why.hint.clone() },
        }
    }

    /// Take in what the watcher said, start it for a vault that has none yet, and ask for a
    /// repaint when the quiet time of a burst is still running.
    ///
    /// `is_own` says whether a path the watcher named is a note that lies on disk exactly as the
    /// index holds it (NET-023): an event that names only such paths is the echo of Shale's own
    /// save, or of a change a scan has taken in, and needs no scan.
    pub(super) fn tick(&mut self, uid: u64, root: &Path, ctx: &egui::Context, is_own: impl Fn(&Path) -> bool) {
        let current = match &self.mode {
            Mode::Unarmed => None,
            Mode::Arming { uid, .. } | Mode::Watching { uid, .. } | Mode::Polling { uid, .. } => Some(*uid),
        };
        if current != Some(uid) {
            self.reset();
            self.arm(uid, root, ctx);
        }
        if let Mode::Arming { rx, uid } = &self.mode {
            let uid = *uid;
            match rx.try_recv() {
                Ok(Ok(Ok((guard, rx)))) => {
                    self.mode = Mode::Watching { uid, _guard: guard, rx };
                    // what changed between the opening and the start was not seen
                    self.urgent = true;
                }
                Ok(Ok(Err(why))) => self.mode = Mode::Polling { uid, why },
                Ok(Err(e)) => self.mode = Mode::Polling { uid, why: StartError::plain(format!("the check of the folder failed: {e}")) },
                Err(TryRecvError::Disconnected) => self.mode = Mode::Polling { uid, why: StartError::plain("the check of the folder did not finish") },
                Err(TryRecvError::Empty) => {}
            }
        }
        // taken back before the events are read, so that one that comes while they are read wakes again. While a
        // burst waits for its scan the window asks for its frames itself (below), and the events wake nothing.
        if self.pending.is_none() && !self.urgent {
            self.woken.store(false, Ordering::Release);
        }
        let mut failed = None;
        let mut budget = MAX_CHECKED_PER_TICK;
        if let Mode::Watching { rx, .. } = &self.mode {
            loop {
                match rx.try_recv() {
                    Ok(Signal::Changed(paths)) => {
                        // whatever is not proven to be what the index holds is scanned (NET-023); no stat
                        // when a scan is due anyway
                        let due = self.pending.is_some() || self.urgent;
                        if due || !echo_of_the_index(&paths, &mut budget, &is_own) {
                            let now = Instant::now();
                            let first = self.pending.map_or(now, |(first, _)| first);
                            self.pending = Some((first, now));
                        }
                    }
                    Ok(Signal::Rescan) => self.urgent = true,
                    Ok(Signal::Failed(e)) => failed = Some(e),
                    Err(_) => break,
                }
            }
        }
        if let Some(e) = failed {
            // the poll of 3 s takes over (NET-021); what was seen so far is scanned
            self.mode = Mode::Polling { uid, why: StartError::plain(format!("the watcher reported an error: {e}")) };
            self.urgent = true;
        }
        if self.pending.is_some() && !self.is_due() {
            ctx.request_repaint_after(QUIET);
        }
    }

    fn arm(&mut self, uid: u64, root: &Path, ctx: &egui::Context) {
        let (source, root, ctx) = (self.source.clone(), root.to_path_buf(), ctx.clone());
        let repaint = ctx.clone();
        self.woken = Arc::default();
        let woken = self.woken.clone();
        let rx = jobs::spawn(
            move || -> Armed {
                if let Some(why) = (source.network)(&root) {
                    return Err(StartError::plain(why));
                }
                let (tx, rx) = channel();
                let sink: Sink = Arc::new(move |s| {
                    let change = matches!(s, Signal::Changed(_));
                    let _ = tx.send(s);
                    if !change || !woken.swap(true, Ordering::AcqRel) {
                        ctx.request_repaint();
                    }
                });
                (source.start)(&root, sink).map(|guard| (guard, rx))
            },
            move || repaint.request_repaint(),
        );
        self.mode = Mode::Arming { uid, rx };
    }

    /// A scan is wanted now because of what the watcher said (NET-020, NET-021).
    pub(super) fn is_due(&self) -> bool {
        self.is_due_at(Instant::now())
    }

    /// [`Watch::is_due`] at the time `now`.
    pub(super) fn is_due_at(&self, now: Instant) -> bool {
        let since = |t: Instant| now.saturating_duration_since(t);
        self.urgent || self.pending.is_some_and(|(first, last)| since(last) >= QUIET || since(first) >= QUIET_MAX)
    }

    /// A scan has started: it covers everything said so far.
    pub(super) fn scan_started(&mut self) {
        self.pending = None;
        self.urgent = false;
        // (before the scan reads the files: an event from here on wakes the window)
        self.woken.store(false, Ordering::Release);
    }

    #[cfg(test)]
    pub(super) fn with_source(&mut self, source: Source) {
        self.source = source;
    }

    /// First and last event of the burst that waits for its scan.
    #[cfg(test)]
    pub(super) fn burst(&self) -> Option<(Instant, Instant)> {
        self.pending
    }

    #[cfg(test)]
    pub(super) fn set_burst(&mut self, first: Instant, last: Instant) {
        self.pending = Some((first, last));
    }

    #[cfg(test)]
    pub(super) fn is_pending(&self) -> bool {
        self.pending.is_some() || self.urgent
    }

    /// The quiet time of the events so far is over.
    #[cfg(test)]
    pub(super) fn settle(&mut self) {
        if let Some((first, last)) = self.pending.as_mut() {
            *first -= QUIET;
            *last -= QUIET;
        }
    }

    #[cfg(test)]
    pub(super) fn mode_name(&self) -> &'static str {
        match self.mode {
            Mode::Unarmed => "unarmed",
            Mode::Arming { .. } => "arming",
            Mode::Watching { .. } => "watching",
            Mode::Polling { .. } => "polling",
        }
    }
}

#[cfg(test)]
impl super::ShaleApp {
    /// Tests: the vault is watched by the system, as a window's is, so its poll of 3 s (NET-021) does not run: the poll's due time is on the
    /// real clock, which a test that moves the clock of the scheduler (`Headless::run_asked`) leaves behind, so it would be past for ever.
    /// Call it before the first frame: the watch is armed from its start, so a window that has run frames already polls.
    pub(crate) fn watch_vault_by_system(&mut self) {
        self.rescan.watch.with_source(Source::system());
    }

    /// Tests: the system's watch of the vault is armed (a few frames after the start).
    pub(crate) fn vault_watched(&self) -> bool {
        self.rescan.watch.watching()
    }
}
