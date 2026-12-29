//! The watcher of the folder of an add-on with `[storage]` (EXT-493, ADR-0087): the second line behind the sandbox. It
//! looks at the start, after a change (when it has been quiet for a moment) and at the end; while nothing changes it
//! does nothing. It never deletes or moves anything.

mod judge;
mod scan;
mod space;
#[cfg(test)]
#[path = "watch_tests.rs"]
mod tests;

pub(crate) use judge::Verdict;

use crate::chat::Waker;
use judge::{Judge, GRACE};
use notify::Watcher as _;
use shale_source_protocol::v1::StorageDecl;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

/// A change is looked at when the folder was quiet this long...
const QUIET: Duration = Duration::from_millis(500);
/// ...or after this many changes in a row without such a pause (a database that is written all the time).
const MOST_CHANGES: usize = 500;

enum Msg {
    Changed,
    End,
}

/// What one look at `dir` finds to say against it: the harm, and the files nobody declared.
#[cfg(all(test, target_os = "linux"))]
pub(crate) fn findings(dir: &std::path::Path, decl: &StorageDecl) -> (Option<String>, Vec<String>) {
    let seen = scan::scan(dir, &decl.files);
    (seen.harm, seen.unknown.into_iter().collect())
}

/// The watcher of one add-on; dropping it looks once more and ends it.
pub(crate) struct Guard {
    tx: Sender<Msg>,
    verdicts: Receiver<Verdict>,
    _watcher: Option<notify::RecommendedWatcher>,
}

struct Watch {
    dir: PathBuf,
    decl: StorageDecl,
    judge: Judge,
    since: Instant,
}

impl Watch {
    fn look(&mut self) -> Vec<Verdict> {
        let seen = scan::scan(&self.dir, &self.decl.files);
        self.judge.judge(&seen, space::free(&self.dir), self.since.elapsed())
    }

    /// Waits for changes, or for a file's grace time, until the guard is dropped.
    fn run(mut self, rx: Receiver<Msg>, tx: Sender<Verdict>, waker: Waker) {
        loop {
            let first = if self.judge.waits() { rx.recv_timeout(self.judge.grace) } else { rx.recv().map_err(|_| RecvTimeoutError::Disconnected) };
            let mut end = matches!(first, Ok(Msg::End) | Err(RecvTimeoutError::Disconnected));
            if matches!(first, Ok(Msg::Changed)) {
                for _ in 0..MOST_CHANGES {
                    match rx.recv_timeout(QUIET) {
                        Ok(Msg::Changed) => {}
                        Ok(Msg::End) | Err(RecvTimeoutError::Disconnected) => {
                            end = true;
                            break;
                        }
                        Err(RecvTimeoutError::Timeout) => break,
                    }
                }
            }
            let verdicts = self.look();
            if end {
                for v in verdicts {
                    tracing::warn!("at the end of an add-on: {v:?}");
                }
                return;
            }
            let any = !verdicts.is_empty();
            for v in verdicts {
                if tx.send(v).is_err() {
                    return;
                }
            }
            if any {
                waker();
            }
        }
    }
}

impl Guard {
    /// Looks at `dir` and then watches it for add-on `name`, whose manifest declares `decl`. An error is why the add-on
    /// must not be started, in words for the person.
    pub(crate) fn start(dir: PathBuf, name: &str, decl: StorageDecl, waker: Waker) -> Result<Guard, String> {
        Guard::with_grace(dir, name, decl, waker, GRACE)
    }

    fn with_grace(dir: PathBuf, name: &str, decl: StorageDecl, waker: Waker, grace: Duration) -> Result<Guard, String> {
        let (tx, rx) = channel();
        let (verdicts_tx, verdicts) = channel();
        // the watcher first, so that nothing that changes during the first look is missed
        let watcher = watcher(&dir, tx.clone()).inspect_err(|e| tracing::warn!(extension = name, "its folder is checked at its start only, the system cannot watch it: {e}")).ok();
        let mut judge = Judge::new(name, decl.max_size);
        judge.grace = grace;
        let mut watch = Watch { judge, dir, decl, since: Instant::now() };
        for verdict in watch.look() {
            match verdict {
                Verdict::Stop(why) => return Err(why),
                tell => drop(verdicts_tx.send(tell)),
            }
        }
        if watch.judge.waits() {
            drop(tx.send(Msg::Changed));
        }
        std::thread::Builder::new().name("extension-watch".into()).spawn(move || watch.run(rx, verdicts_tx, waker)).map_err(|e| format!("its folder cannot be watched: {e}"))?;
        Ok(Guard { tx, verdicts, _watcher: watcher })
    }

    /// What was found since the last call; it does not wait.
    pub(crate) fn take(&self) -> Vec<Verdict> {
        self.verdicts.try_iter().collect()
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        let _ = self.tx.send(Msg::End);
    }
}

fn watcher(dir: &std::path::Path, tx: Sender<Msg>) -> notify::Result<notify::RecommendedWatcher> {
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        // the look reads files itself: a read is no change
        if !matches!(&event, Ok(e) if matches!(e.kind, notify::EventKind::Access(_))) {
            let _ = tx.send(Msg::Changed);
        }
    })?;
    watcher.watch(dir, notify::RecursiveMode::Recursive)?;
    Ok(watcher)
}
