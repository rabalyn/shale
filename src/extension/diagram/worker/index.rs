//! The batches of `diagram/index` of a worker (EXT-363, #1439; see [`super::super::index_run`] for the whole). The worker makes **one batch at a time**, between the commands of the open
//! diagrams (`Worker::next_command`), so a page call waits for one small batch at most.
//!
//! **A batch.** Each file is read by the worker (never more than the limit of its format, `read_source`) and **copied** into a fresh folder of the run's own input folder
//! (`in/ix<n>/f<i><suffix>`, owner-only); the helper is told that folder and the names and never sees the vault. The folder is removed when the call is over, whatever came of it.
//! A file that cannot be read is failed at once. The call has the time of one call (EXT-360) for each file of the batch. The answer is checked by `DiagramIndexed::validate_for`
//! (only files asked for, each once, bounded texts and ids); one that is refused fails the batch.
//!
//! **A failure.** A batch that fails (the helper did not answer in time, ended, or gave an answer that is refused) is split: its files go to the front of the run and are tried **alone once,
//! one file for each step**, so the commands of the open diagrams and Cancel are looked at between them. A file that fails alone by its own doing (the helper's error, a refused answer, a helper
//! that ended on it) is `Failed`; one that fails for any other reason (no answer in time, it could not be read, it changed meanwhile) is `Unavailable`. A helper that cannot be started or lacks
//! the feature ends the run at once: every file left is `Unavailable` and no start is tried again. Cancel (the vault is left, Shale ends) ends the run at its next step.

use super::{inert, read_source, rejected_answer, Cancel, DiagramError, Format, Live, Worker};
use crate::extension::diagram::index_run::{IndexEvent, IndexFile, IndexOutcome};
use serde_json::json;
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{DiagramIndex, DiagramIndexed, DIAGRAM_INDEX};
use std::path::Path;

/// What came of each file of a batch, by the key the caller gave.
type Outcomes = Vec<(String, IndexOutcome)>;

/// A file of a batch as it is sent: the name of its copy, the file and its bytes.
type Sent<'a> = (String, &'a IndexFile, Vec<u8>);

impl Worker {
    /// One step of the run in front: a batch, or one file on its own after a batch failed (so the commands of the open diagrams and Cancel are looked at between files), or the end of the run
    /// (a run that was cancelled just goes). The helper ends with the last run when no session is open.
    pub(super) fn index_step(&mut self) {
        let Some(mut run) = self.indexes.pop_front() else { return };
        if run.cancel.is_cancelled() {
            self.index_over();
            return;
        }
        let (step, alone) = run.take_step();
        if step.is_empty() {
            run.tell(IndexEvent::Done);
            self.index_over();
            return;
        }
        match self.index_batch(&run.format, &step, &run.cancel) {
            Ok(done) => run.tell(IndexEvent::Files(done)),
            Err(DiagramError::Cancelled) => {}
            // a helper that cannot be started or lacks the feature fails every file the same way: the run ends here, its files are unavailable, and no more starts are tried
            Err(e @ (DiagramError::Start(_) | DiagramError::Feature(_))) => {
                let rest: Vec<IndexFile> = step.into_iter().chain(run.singles.drain(..)).chain(run.files.drain(..)).chain(run.last.drain(..)).collect();
                run.tell(IndexEvent::Files(rest.into_iter().map(|f| (f.key, IndexOutcome::Unavailable(e.to_string()))).collect()));
                run.tell(IndexEvent::Done);
                self.index_over();
                return;
            }
            // a batch that failed as a whole: each file is tried alone, once, one at a time
            Err(_) if step.len() > 1 && !alone => {
                for file in step.into_iter().rev() {
                    run.singles.push_front(file);
                }
            }
            Err(e) => {
                if matches!(e, DiagramError::Timeout(_)) {
                    step.iter().for_each(|f| self.shared.slow.add(&run.format, &f.digest));
                }
                run.tell(IndexEvent::Files(step.into_iter().map(|f| (f.key, alone_outcome(&e))).collect()));
            }
        }
        self.indexes.push_front(run);
    }

    /// No run is left: with no session open either the helper and the folders go (EXT-359).
    fn index_over(&mut self) {
        if self.indexes.is_empty() && self.sessions.is_empty() {
            self.live = None;
            self.space = None;
        }
    }

    /// One call of `diagram/index`: the files are read and copied, the helper is asked, and its answer is checked. An error is a failure of the whole call; a file that could not be read or
    /// that the helper could not index is an outcome of its own.
    fn index_batch(&mut self, format: &Format, batch: &[IndexFile], cancel: &Cancel) -> Result<Outcomes, DiagramError> {
        let mut out = Vec::new();
        let mut sent: Vec<Sent> = Vec::new();
        for (i, file) in batch.iter().enumerate() {
            if cancel.is_cancelled() {
                return Err(DiagramError::Cancelled);
            }
            match read_source(file.source.clone(), format.decl.limits.max_bytes) {
                Ok(bytes) if crate::digest::sha256_hex(&bytes) != file.digest => out.push((file.key.clone(), IndexOutcome::Unavailable("The file changed while it was read.".to_string()))),
                Ok(bytes) => sent.push((format!("f{i}{}", file.suffix), file, bytes)),
                // (a file over the limit of its format is the file's doing; one that cannot be read now is not)
                Err(e) if file.len > format.decl.limits.max_bytes => out.push((file.key.clone(), IndexOutcome::Failed(e.to_string()))),
                Err(e) => out.push((file.key.clone(), IndexOutcome::Unavailable(e.to_string()))),
            }
        }
        if !sent.is_empty() {
            out.extend(self.ask_index(format, &sent, cancel)?);
        }
        Ok(out)
    }

    /// The helper is asked for the files `sent`, copied into a folder of its own that is removed afterwards.
    fn ask_index(&mut self, format: &Format, sent: &[Sent], cancel: &Cancel) -> Result<Outcomes, DiagramError> {
        if !self.live.as_ref().is_some_and(Live::healthy) {
            self.live = None;
            self.start_helper(format, cancel)?;
        }
        self.batches += 1;
        let folder = format!("ix{}", self.batches);
        let prepared = match self.space.as_ref() {
            Some(space) => {
                let dir = space.session_in(&folder);
                put_copies(&dir, sent).map(|()| dir).map_err(|e| DiagramError::File(format!("The files could not be prepared for the add-on ({e})")))
            }
            None => Err(DiagramError::Closed),
        };
        let dir = match prepared {
            Ok(dir) => dir,
            Err(e) => {
                self.drop_batch(&folder);
                return Err(e);
            }
        };
        let params = DiagramIndex { format: format.decl.id.clone(), in_dir: dir.to_string_lossy().into_owned(), files: sent.iter().map(|s| s.0.clone()).collect() };
        if let Err(e) = params.validate() {
            self.drop_batch(&folder);
            return Err(DiagramError::Rejected(format!("The files cannot be asked for: {e}")));
        }
        let wall = self.shared.rules.call.saturating_mul(u32::try_from(sent.len()).unwrap_or(u32::MAX));
        let result = self.request_within(DIAGRAM_INDEX, json!(params), cancel, wall);
        self.drop_batch(&folder);
        let indexed: DiagramIndexed = serde_json::from_value(result?).map_err(|e| rejected_answer(&e.to_string()))?;
        indexed.validate_for(&params).map_err(|e| rejected_answer(&e.to_string()))?;
        Ok(sent.iter().map(|(name, file, _)| (file.key.clone(), outcome_of(&indexed, name))).collect())
    }

    /// Removes the copies of a batch (the folder of the helper's input folder that is the host's own).
    fn drop_batch(&self, folder: &str) {
        if let Some(space) = &self.space {
            space.drop_session(folder);
        }
    }
}

/// The folder `dir` with the copy of each file `sent`, owner-only.
fn put_copies(dir: &Path, sent: &[Sent]) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    for (name, _, bytes) in sent {
        crate::fsutil::create_new_private(&dir.join(name), bytes)?;
    }
    Ok(())
}

/// What a failure of a file that was asked for on its own is: the helper's error, an answer for it that is refused, and a helper that ended on it are the file's doing; no answer in time, a
/// helper that cannot be used and every other cause are not.
fn alone_outcome(e: &DiagramError) -> IndexOutcome {
    match e {
        DiagramError::Helper(_) | DiagramError::Rejected(_) | DiagramError::Died(_) => IndexOutcome::Failed(e.to_string()),
        _ => IndexOutcome::Unavailable(e.to_string()),
    }
}

/// What the answer says of the file named `name`: its pages, the sentence why it could not be indexed, or that it gave nothing.
fn outcome_of(indexed: &DiagramIndexed, name: &str) -> IndexOutcome {
    match indexed.files.iter().find(|f| f.file == name) {
        Some(f) => match f.error.as_deref() {
            Some(why) => IndexOutcome::Failed(inert(why)),
            None => IndexOutcome::Indexed(f.clone()),
        },
        None => IndexOutcome::Failed("The add-on gave no index for this file.".to_string()),
    }
}
