//! The host's side of `diagram/index` (EXT-363, #1439): the texts and links of many diagrams, asked of the add-on's helper in small batches in the background. **View only: a file of the
//! vault is read (never more than the limit of its format) and copied into a fresh folder of the run's own input folder; the helper never sees the vault, and nothing writes, moves or removes
//! a file of the vault.**
//!
//! * [`Diagrams::index`] hands the worker of an add-on a run: the files of one format, **in the order the caller wants them** (the diagrams that are open come first). It returns an
//!   [`IndexJob`]: the window polls its [`IndexEvent`]s once per frame, the worker wakes the window once for each finished batch, and dropping the job (the vault is left, Shale ends)
//!   cancels the run.
//! * The worker (`worker/index.rs`) takes **one batch at a time** between the commands of the open diagrams, so a page call waits for at most one small batch. A batch has at most
//!   [`BATCH_FILES`] files and [`BATCH_BYTES`] bytes (the answer may be 1 MiB). A batch that fails (a call that times out, a helper that ends, an answer that is refused) is split and each
//!   file is tried **alone once**, one file for each step of the worker; a file that got no answer in time alone is remembered for the session (by its digest and the add-on's version) and
//!   asked last in later runs, so that the other files are indexed first; a file that fails alone by its own doing is [`IndexOutcome::Failed`] (the caller keeps that until the file or the add-on's version
//!   changes), one that fails for any other reason is [`IndexOutcome::Unavailable`] (never kept). A helper that cannot be started or lacks the feature ends the run at once. The others go on.
//! * The helper is ended when the last run and the last session of the worker are over.

use super::formats::Format;
use super::service::{Command, Diagrams, Source};
use crate::busy::Cancel;
use crate::chat::Waker;
use shale_source_protocol::IndexedFile;
use std::collections::{HashSet, VecDeque};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard};

/// The most files of one batch.
pub const BATCH_FILES: usize = 16;
/// The most bytes of the files of one batch (a file of its own that is larger makes a batch of its own).
pub const BATCH_BYTES: u64 = 8 << 20;

/// One file to index: the key the caller knows it by, where its bytes come from, its suffix (the helper reads the copy by its name), its size and the SHA-256 (lower case hex) of the bytes
/// the caller made its key of: a file that is not those bytes when the worker reads it (it changed meanwhile) is failed, and no index is made under the digest of other bytes.
#[derive(Clone, Debug)]
pub struct IndexFile {
    pub key: String,
    pub source: Source,
    pub suffix: String,
    pub len: u64,
    pub digest: String,
}

/// What came of one file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IndexOutcome {
    /// The pages with their texts and links, as the helper answered and the checks of the protocol passed (the text is still the add-on's: [`crate::diagram_links`] makes lines of it).
    Indexed(IndexedFile),
    /// The file could not be indexed **and that is the file's doing**: the helper answered an error for it, its answer for this file alone was refused, or the helper ended on this file alone.
    /// The caller may keep this until the file or the add-on's version changes.
    Failed(String),
    /// The file could not be indexed **for a reason that is not the file's**: the helper could not be started or lacks the feature, it did not answer in time, the file could not be read
    /// or changed while it was read, the worker went. Known for this session only: the caller never keeps it, and the next plan or start asks again.
    Unavailable(String),
}

/// What a run tells the window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IndexEvent {
    /// A batch finished: the outcome of each of its files by the key the caller gave.
    Files(Vec<(String, IndexOutcome)>),
    /// Every file of the run has been dealt with.
    Done,
}

/// A run, as the worker of the add-on holds it.
pub(super) struct IndexRun {
    pub(super) format: Format,
    pub(super) files: VecDeque<IndexFile>,
    /// Files of a batch that failed as a whole, to be tried one at a time, one for each step of the worker (so that the commands of the open diagrams and Cancel are looked at between them).
    pub(super) singles: VecDeque<IndexFile>,
    /// Files that got no answer in time before: asked after all others, one at a time.
    pub(super) last: VecDeque<IndexFile>,
    pub(super) tx: Sender<IndexEvent>,
    pub(super) waker: Waker,
    pub(super) cancel: Cancel,
}

impl IndexRun {
    /// The next step's files and whether they are a file on its own (after a batch failed): the first of `singles`, else a batch.
    pub(super) fn take_step(&mut self) -> (Vec<IndexFile>, bool) {
        if let Some(one) = self.singles.pop_front() {
            return (vec![one], true);
        }
        if self.files.is_empty() {
            if let Some(slow) = self.last.pop_front() {
                return (vec![slow], true);
            }
        }
        (self.take_batch(), false)
    }

    /// The next batch: files from the front while there are at most [`BATCH_FILES`] of them and their bytes are at most [`BATCH_BYTES`] (the first file is always taken).
    pub(super) fn take_batch(&mut self) -> Vec<IndexFile> {
        let mut batch = Vec::new();
        let mut bytes = 0u64;
        while let Some(next) = self.files.front() {
            if !batch.is_empty() && (batch.len() >= BATCH_FILES || bytes.saturating_add(next.len) > BATCH_BYTES) {
                break;
            }
            bytes = bytes.saturating_add(next.len);
            batch.extend(self.files.pop_front());
        }
        batch
    }

    /// Tells the window `event` and wakes it.
    pub(super) fn tell(&self, event: IndexEvent) {
        let _ = self.tx.send(event);
        (self.waker)();
    }
}

/// The files of this session that got no answer in time when they were asked alone, by add-on, version and digest.
#[derive(Default)]
pub(super) struct Slow(Mutex<HashSet<(String, String, String)>>);

impl Slow {
    pub(super) fn add(&self, format: &Format, digest: &str) {
        lock(&self.0).insert((format.addon.clone(), format.version.clone(), digest.to_string()));
    }

    fn has(&self, format: &Format, digest: &str) -> bool {
        lock(&self.0).contains(&(format.addon.clone(), format.version.clone(), digest.to_string()))
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// A run that is under way. Dropping it cancels it.
pub struct IndexJob {
    events: Receiver<IndexEvent>,
    cancel: Cancel,
    /// [`IndexEvent::Done`] was said: nothing comes after it.
    over: bool,
}

impl IndexJob {
    /// The next event, when there is one. The window calls this once per frame until it is none. A run that is over, or whose worker has gone (it ended, or the run was cancelled), says
    /// [`IndexEvent::Done`] **once** and then nothing more: a window that waits for the end of it is never left waiting, and one that polls until there is nothing always ends.
    pub fn poll(&mut self) -> Option<IndexEvent> {
        if self.over {
            return None;
        }
        let got = match self.events.try_recv() {
            Ok(event) => event,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => IndexEvent::Done,
        };
        self.over = matches!(got, IndexEvent::Done);
        Some(got)
    }
}

impl Drop for IndexJob {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

impl Diagrams {
    /// Asks the add-on of `format` for the index of `files` (all of this format), in this order, in the background (see the top of this file). Nothing is read or started until the worker
    /// of the add-on gets to it, and it gets to the run between the calls of the diagrams that are open.
    pub fn index(&self, format: &Format, files: Vec<IndexFile>) -> IndexJob {
        let (tx, events) = channel();
        let cancel = Cancel::default();
        let (last, files): (VecDeque<IndexFile>, VecDeque<IndexFile>) = files.into_iter().partition(|f| self.shared.slow.has(format, &f.digest));
        let run = IndexRun { format: format.clone(), files, singles: VecDeque::new(), last, tx, waker: Arc::clone(&self.shared.waker), cancel: cancel.clone() };
        self.send_to_worker(&format.addon, Command::Index(Box::new(run)));
        IndexJob { events, cancel, over: false }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: EXT-363
    #[test]
    fn ext_363_a_run_that_is_over_says_done_once_and_then_nothing() {
        for said in [true, false] {
            let (tx, events) = channel();
            let mut job = IndexJob { events, cancel: Cancel::default(), over: false };
            assert!(job.poll().is_none(), "at work");
            if said {
                tx.send(IndexEvent::Done).unwrap();
            } else {
                // a worker that ended without saying so
                drop(tx);
            }
            assert!(matches!(job.poll(), Some(IndexEvent::Done)), "said: {said}");
            assert!(job.poll().is_none() && job.poll().is_none(), "said: {said}");
        }
    }
}
