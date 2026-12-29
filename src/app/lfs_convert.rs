//! "Move pictures and PDFs to Git LFS" in the window (SYNC-100, #936, ADR-0059). The button in Settings → Add-ons → Sync counts the
//! pictures and PDFs that the repository holds as plain files (a job: it asks git), the person is asked with the count
//! and the size, and one commit stores them in Git LFS (a second job, in the busy registry). History is never rewritten.

use super::ShaleApp;
use crate::busy::{self, Key};
use crate::git::lfs::{self, Plain};
use eframe::egui;
use std::path::PathBuf;
use std::sync::mpsc::TryRecvError;
use std::time::Duration;

/// The count and the move as a task; like the sync, not stopped half way.
pub(crate) const LFS_CONVERT: Key = Key::new("git-lfs-convert");

/// What a job of this module brings back.
pub(crate) enum Converted {
    /// The pictures and PDFs that are plain files, counted.
    Counted(Plain),
    /// The files that one commit moved to LFS.
    Done(usize),
}

/// What the window keeps of the move.
#[derive(Default)]
pub struct ConvertState {
    pub(super) job: Option<(PathBuf, busy::Job<Result<Converted, String>>)>,
    /// The count is in and the person is asked (SYNC-100).
    pub(crate) ask: Option<Plain>,
}

impl ConvertState {
    pub fn running(&self) -> bool {
        self.job.is_some()
    }
}

/// The question: "Move 3 pictures and PDFs (12 MB) to Git LFS?".
fn title(found: &Plain) -> String {
    format!("Move {} to Git LFS?", words(found))
}

/// "1 picture or PDF (4 kB)", "124 pictures and PDFs (312 MB)".
fn words(found: &Plain) -> String {
    let n = found.files.len();
    format!("{n} {} ({})", if n == 1 { "picture or PDF" } else { "pictures and PDFs" }, crate::media::download::size_text(found.bytes))
}

impl ShaleApp {
    /// The button: count the plain pictures and PDFs in the background; the answer opens the question (SYNC-100).
    pub(crate) fn start_lfs_convert_count(&mut self) {
        if self.sync.running() || self.sync.lfs_job_running() || self.history.busy() {
            return;
        }
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) else { return };
        // (only counts the pictures and PDFs; the move itself stops when text is unsaved)
        let _ = self.flush_all();
        let (git, ctx, job_root) = (self.sync.git.clone(), self.ctx.clone(), root.clone());
        let job = self.busy.spawn(
            LFS_CONVERT,
            "Counting the pictures and PDFs stored as plain files…",
            move || lfs::plain_documents(&git, &job_root).map(Converted::Counted),
            move || {
                if let Some(c) = ctx {
                    c.request_repaint();
                }
            },
        );
        self.sync.convert.job = job.map(|j| (root, j));
    }

    /// The answer was yes: one commit moves them (a job).
    pub(crate) fn start_lfs_convert(&mut self) {
        if self.sync.running() || self.sync.lfs_job_running() || self.history.busy() {
            return;
        }
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) else { return };
        if let Err(unsaved) = self.flush_all() {
            return self.toast(unsaved.message());
        }
        let (git, tree, opts, ctx, job_root) = (self.sync.git.clone(), self.sync.tree.clone(), self.sync_options(), self.ctx.clone(), root.clone());
        let job = self.busy.spawn(
            LFS_CONVERT,
            "Moving pictures and PDFs to Git LFS…",
            move || lfs::convert_documents(&git, &job_root, &opts, &tree).map(Converted::Done),
            move || {
                if let Some(c) = ctx {
                    c.request_repaint();
                }
            },
        );
        self.sync.convert.job = job.map(|j| (root, j));
    }

    /// Every frame: collect a finished job, ask the question while it is open. True while a job runs (no sync starts then).
    pub(crate) fn lfs_convert_tick(&mut self, ctx: &egui::Context) -> bool {
        if self.lfs_convert_collect(ctx) {
            return true;
        }
        if self.sync.convert.ask.is_some() {
            self.lfs_convert_dialog(ctx);
        }
        false
    }

    /// Collect a finished job: the count opens the question, the move syncs. True while a job runs.
    pub(crate) fn lfs_convert_collect(&mut self, ctx: &egui::Context) -> bool {
        if let Some((root, rx)) = &self.sync.convert.job {
            let r = match rx.try_recv() {
                Ok(r) => r.unwrap_or_else(|_| Err("moving the pictures and PDFs stopped with an internal error".into())),
                Err(TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(200));
                    return true;
                }
                Err(TryRecvError::Disconnected) => Err("moving the pictures and PDFs stopped unexpectedly".into()),
            };
            let root = root.clone();
            self.sync.convert.job = None;
            if self.vault.as_ref().map(|v| v.root.as_path()) != Some(root.as_path()) {
                return false; // another vault was opened meanwhile
            }
            match r {
                Ok(Converted::Counted(found)) if found.files.is_empty() => self.toast("No picture or PDF is stored as a plain file: nothing to move to Git LFS"),
                Ok(Converted::Counted(found)) => self.sync.convert.ask = Some(found),
                Ok(Converted::Done(n)) => {
                    self.refresh_lfs();
                    self.toast(if n > 0 { format!("{n} picture(s) and PDF(s) are stored with Git LFS now; syncing now") } else { "Nothing was left to move to Git LFS".to_string() });
                    self.sync.last_start = None;
                    self.start_sync();
                }
                Err(e) => self.toast(format!("Could not move the pictures and PDFs to Git LFS: {e}")),
            }
            return false;
        }
        false
    }

    /// The question before the commit: how many files and how much, what stays as it was (SYNC-100).
    fn lfs_convert_dialog(&mut self, ctx: &egui::Context) {
        let Some(found) = self.sync.convert.ask.clone() else { return };
        let mut yes = false;
        let resp = crate::dialog::Dialog::new("lfs-convert", title(&found)).width(520.0).show(ctx, |ui| {
            crate::theme::paragraph(ui, format!("The repository holds {} as plain files. One commit stores them in Git LFS instead: the history keeps a small pointer for each and the file itself goes to the LFS store of the remote with the next sync.", words(&found)));
            crate::theme::paragraph(ui, "The history is not rewritten. The old versions stay in it as plain files, so the repository does not get smaller; and every other computer gets pointers for these files and downloads them when it opens them (or after every sync, if you chose that). Git LFS must be installed on every computer that syncs this vault.");
            ui.horizontal(|ui| {
                if ui.button(egui::RichText::new("Move to Git LFS").strong()).clicked() {
                    yes = true;
                }
                if ui.button("Not now").clicked() {
                    self.sync.convert.ask = None;
                }
            });
        });
        if yes {
            self.sync.convert.ask = None;
            self.start_lfs_convert();
        } else if resp.should_close() {
            self.sync.convert.ask = None;
        }
        ctx.request_repaint();
    }
}
