//! The hash index of the vault's media as a busy task (IMP-100, ADR-0063 §2): when the index was never built, or the
//! scan of the vault saw media files that other programs added, changed or renamed, `media-hash-index` ("Reading
//! the media of the vault…", with progress and Cancel) reads them on a worker thread. An import does not wait for it.

use super::ShaleApp;
use crate::busy::{Job, Key};
use crate::media::dedup;
use crate::vault::{FileKind, Vault};
use eframe::egui;
use std::sync::mpsc::TryRecvError;

/// The task of reading the media of the vault into the hash index (IMP-100, JOB-003).
pub const MEDIA_HASH_INDEX: Key = Key::new("media-hash-index");

/// The read that runs, and the vault whose Cancel the person pressed (no new read starts for it until it is reopened).
#[derive(Default)]
pub struct MediaIndex {
    job: Option<Job<dedup::Built>>,
    declined: Option<u64>,
}

impl MediaIndex {
    /// A read is running (DEV-055).
    #[cfg(test)]
    pub(crate) fn running(&self) -> bool {
        self.job.is_some()
    }

    /// The vault was closed: its read is stopped and nothing is kept.
    pub(crate) fn stop(&mut self) {
        if let Some(job) = self.job.take() {
            job.cancel();
        }
        self.declined = None;
    }
}

/// The scan of the vault listed its files: the index drops what is gone and notes what is new (IMP-100).
pub(super) fn observe(v: &Vault) {
    dedup::observe(&v.root, v.files.iter().filter(|f| matches!(f.kind, FileKind::Text | FileKind::Other)).map(|f| (f.rel.as_path(), f.modified)));
}

impl ShaleApp {
    /// Each frame: take in a finished read, and start one when the index wants it.
    pub(super) fn media_index_tick(&mut self, ctx: &egui::Context) {
        if let Some(job) = &self.media_index.job {
            match job.try_recv() {
                Ok(done) => {
                    self.media_index.job = None;
                    match done {
                        Ok(built) => {
                            tracing::debug!(files = built.files, hashed = built.hashed, cancelled = built.cancelled, "media hash index read");
                            if built.cancelled {
                                self.media_index.declined = self.vault.as_ref().map(|v| v.uid);
                            }
                        }
                        // a read that failed is not started again at once
                        Err(_) => self.media_index.declined = self.vault.as_ref().map(|v| v.uid),
                    }
                }
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => self.media_index.job = None,
            }
        }
        let Some(v) = self.vault.as_ref() else { return };
        if self.media_index.declined == Some(v.uid) || !dedup::wants_build(&v.root) {
            return;
        }
        let root = v.root.clone();
        let label = "Reading the media of the vault…";
        // the first read is listed at once; an update after a few changes only when it takes long
        let task = if dedup::is_complete(&root) { self.busy.begin_listed_after(MEDIA_HASH_INDEX, label, super::rescan::LISTED_AFTER) } else { self.busy.begin(MEDIA_HASH_INDEX, label) };
        let Some(mut task) = task else { return };
        let cancel = task.cancellable();
        let labels = task.labeller();
        let ctx = ctx.clone();
        self.media_index.job = Some(task.run(move || dedup::build(&root, &cancel, &|n| labels.step(&format!("{n} files"))), move || ctx.request_repaint()));
    }
}
