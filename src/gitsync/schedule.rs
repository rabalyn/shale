//! When the git sync add-on's sync runs and what happens after it (SYNC-002, SYNC-013, SYNC-014, EXT-071): the timer, the job
//! on a thread (the lock of the vault, the diagnosis of a failed sign-in), and the buffers brought in line with what
//! the sync changed. The window's own sync state and its settings page stay in `app::sync`; this is the part
//! that schedules and runs the add-on's cycle (`gitsync::sync`).

use crate::app::ShaleApp;
use crate::busy::Key;
use crate::git::host::diagnose;
use crate::git::host::test_sync::Problem;
use crate::git::{self, lfs, Git};
use crate::gitsync::{self, Files, Report, SyncFailure};
use crate::vault::rel_to_string;
use eframe::egui;
use std::path::{Path, PathBuf};
use std::sync::mpsc::TryRecvError;
use std::time::{Duration, Instant};

/// The git sync as a task (JOB-003): it cannot be stopped, because a sync that ends between its
/// commit and its merge or push would leave the repository half way (JOB-011).
pub(crate) const GIT_SYNC: Key = Key::new("git-sync");

impl ShaleApp {
    /// Every frame, after the other sync-page jobs: collect a finished sync, start one when it is due (SYNC-002).
    pub(crate) fn git_sync_tick(&mut self, ctx: &egui::Context) {
        if let Some((root, rx)) = &self.sync.job {
            let r = match rx.try_recv() {
                Ok(r) => r.unwrap_or_else(|_| Err(SyncFailure::from("the sync stopped with an internal error"))),
                Err(TryRecvError::Empty) => {
                    // the job wakes the window when it ends (PERF-085); this is only for a job started before there was a window
                    ctx.request_repaint_after(Duration::from_secs(1));
                    return;
                }
                Err(TryRecvError::Disconnected) => Err(SyncFailure::from("the sync stopped unexpectedly")),
            };
            let root = root.clone();
            self.sync.job = None;
            self.remote_sync_done(&r);
            self.after_sync(&root, r);
            return;
        }
        if !self.runs_git_sync() || !self.vdata.settings.sync.enabled || self.sync.repo_ask.is_some() {
            return;
        }
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) else { return };
        let interval = self.vdata.settings.sync.interval();
        if self.sync.last_start.is_some_and(|t| t.elapsed() < interval) {
            ctx.request_repaint_after(interval.saturating_sub(self.sync.last_start.map(|t| t.elapsed()).unwrap_or_default()).max(Duration::from_secs(1)));
            return;
        }
        // a repository whose risky settings changed since it was trusted is not known any more: ask again (SEC-084)
        if git::is_repo(&root) && git::known::answer_is_stale(&root) {
            self.ask_about_repo(root);
            return;
        }
        if !git::uses_repo(&root) || self.git_version().is_none() {
            self.sync.last_start = Some(Instant::now());
            return;
        }
        self.start_sync();
    }

    /// What a failed sync says in plain words (SYNC-077…SYNC-081); None when git's own message is all there is.
    pub(crate) fn sync_problem(&self, error: &str) -> Option<Problem> {
        let facts = self.sync.facts.lock().map(|f| *f).unwrap_or_default();
        Some(diagnose::diagnose(error, &facts)).filter(|p| !matches!(p, Problem::Other(_)))
    }

    /// Save everything, then sync in the background.
    pub(crate) fn start_sync(&mut self) {
        let git = self.sync.git.clone();
        self.start_sync_with(git);
    }

    /// Like [`start_sync`](Self::start_sync) with this git (the wizard's test sync trusts a new SSH
    /// host once, SYNC-058). False: nothing started (another job runs, or there is no vault).
    pub(crate) fn start_sync_with(&mut self, git: Git) -> bool {
        // the syncs of a vault wait for the move of its source folders, an interrupted one included (ADDON-023)
        if self.addons_move.running() || self.vault.as_ref().is_some_and(|v| crate::addons::migrate::journal::interrupted(&v.root)) {
            return false;
        }
        // a snapshot and the sync never run on the repository at once (SYNC-035)
        if self.sync.running() || self.sync.lfs_job.is_some() || self.history.busy() || self.sync.repo_ask.is_some() || self.sync.purge.running() {
            return false;
        }
        // `import files` or `vault check` from the command line holds the vault lock exclusive: the timer and the
        // wizard try again on the next frame, the button says why nothing started (CLI-035)
        if self.remote_changes_vault() {
            return false;
        }
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) else { return false };
        self.sync.last_start = Some(Instant::now());
        // the sync changes files: not while text is only in memory because the files are busy (DATA-039). A save that failed does not stop it: that text is
        // kept in its buffer and saved as a conflict copy next to what the sync brought (SYNC-013), and one such file must not stop every sync
        if let Err(unsaved) = self.flush_all() {
            if unsaved.busy {
                self.toast(unsaved.message());
                return false;
            }
        }
        self.remember_open_files();
        self.save_config();
        let opts = self.sync_options();
        let tree = self.sync.tree.clone();
        let ctx = self.ctx.clone();
        let job_root = root.clone();
        let (facts, home) = (self.sync.facts.clone(), self.sync.setup.home().unwrap_or_default());
        // the window's own lock on the vault, converted for the sync and back (CLI-013)
        let vault_lock = self.vault_lock.as_ref().and_then(|l| l.handle().ok());
        let job = self.busy.spawn(
            GIT_SYNC,
            "Syncing with git…",
            move || {
                let exclusive = match vault_lock.as_ref().map(|l| l.convert(false)) {
                    Some(Ok(false)) => return Err(SyncFailure::from("Another Shale command holds this vault; try again in a moment.")),
                    Some(Err(e)) => return Err(SyncFailure::from(format!("The lock of the vault could not be taken: {e}"))),
                    held => held.is_some(),
                };
                // a failed sign-in with an SSH key is looked at here, off the frame (SYNC-077)
                let r = gitsync::sync_report(&git, &job_root, &opts, &tree);
                if let Some(l) = vault_lock.as_ref().filter(|_| exclusive) {
                    // (a failure to take the shared lock back is not the sync's)
                    let _ = l.convert(true);
                }
                let found = match &r {
                    Err(f) => diagnose::gather(&git, &job_root, &home, &f.error),
                    Ok(_) => Default::default(),
                };
                if let Ok(mut f) = facts.lock() {
                    *f = found;
                }
                r
            },
            move || {
                if let Some(c) = ctx {
                    c.request_repaint();
                }
            },
        );
        self.sync.job = job.map(|j| (root, j));
        self.sync.job.is_some()
    }

    /// Bring buffers in line with what the sync changed (SYNC-013) and tell the user (SYNC-014).
    pub(crate) fn after_sync(&mut self, root: &Path, r: Result<Report, SyncFailure>) {
        let when = {
            let (_, sod) = crate::time::utc_to_local(crate::time::now());
            crate::time::hhmm(sod)
        };
        let report = match r {
            Ok(rep) => rep,
            Err(SyncFailure { error: e, report }) => {
                self.sync.away = report.away.clone();
                let repeated = matches!(&self.sync.last, Some((_, Err(old))) if *old == e);
                if !repeated {
                    self.toast(format!("Git sync failed: {}", self.sync_problem(&e).map_or_else(|| super::names::said(&e), |p| p.words())));
                }
                self.sync.last = Some((when, Err(e)));
                // PERF-086: after a failure nothing is known about the files: the next sync that works scans
                self.sync.scanned = None;
                // SYNC-123: what the sync did before it failed is real: the buffers, the settings and the conflict copies follow it
                if !report.changed.is_empty() || !report.conflicts.is_empty() {
                    self.take_in(root, &report);
                }
                return;
            }
        };
        self.sync.last = Some((when, Ok(report.summary())));
        self.sync.away.clear();
        if let Some(warning) = super::names::warning(&report.unportable).filter(|_| self.sync.last_report.as_ref().is_none_or(|r| r.unportable != report.unportable)) {
            self.toast(warning);
        }
        self.sync.last_report = Some(report.clone());
        self.sync.trail.forget();
        self.sync.report_root = Some(root.to_path_buf());
        self.refresh_lfs();
        if lfs::pull_after_sync(&self.vdata.settings.sync.lfs_download, root) && self.vault.as_ref().map(|v| v.root.as_path()) == Some(root) {
            self.sync.pulls.push_back(None);
        }
        self.take_in(root, &report);
        // after the files of the sync are in the window: the links are looked up in the vault as it is now
        self.tell_held(root, &report);
    }

    /// The files a sync changed, in the window: buffers reloaded, edits made meanwhile kept as copies, the settings read
    /// again, the notes rescanned, and one message for what came in and for the copies (SYNC-013, SYNC-014).
    fn take_in(&mut self, root: &Path, report: &Report) {
        if self.vault.as_ref().map(|v| v.root.as_path()) != Some(root) {
            return; // another vault was opened meanwhile
        }
        self.sync.remote = self.vault.as_ref().and_then(|v| git::remote_url(&self.sync.git, &v.root)).map(|u| git::hide_passwords(&u));
        let mut copies: Vec<PathBuf> = vec![];
        let mut failures: Vec<String> = vec![];
        // the conflict copies are written under the lock on the vault's files, tried once for the whole loop and never waited for (SYNC-146): while another job
        // has it, a buffer with unsaved edits is left as it is, and its next save finds the other version and makes the copy (DATA-003)
        let tree = self.try_hold_sync_tree_or_wake(self.ctx.clone());
        for rel in &report.changed {
            if rel == Path::new(".shale").join(crate::vault_state::SETTINGS_FILE).as_path() {
                if let Some(p) = self.vdata.reload_settings() {
                    failures.push(p);
                }
                continue;
            }
            self.sync_buffer(tree.as_ref(), root, rel, &mut copies, &mut failures);
        }
        drop(tree);
        // the changes of the person and group notes are marked with the day their commit records (PPL-051)
        self.history.groups.seen.incoming(&report.days);
        self.scan_after_sync(root, report);
        self.waiting_after_sync(report.waiting.len());
        let incoming = report.changed.len().saturating_sub(report.conflicts.len());
        let mut msg = vec![];
        if incoming > 0 {
            msg.push(format!("{incoming} file(s) updated from the remote"));
        }
        let all_copies: Vec<String> = report.conflicts.iter().map(|(_, c)| c).chain(copies.iter()).map(|c| rel_to_string(c)).collect();
        if !all_copies.is_empty() {
            msg.push(format!("both versions kept, see {}", all_copies.join(", ")));
        }
        msg.extend(report.differing_notes());
        if !msg.is_empty() {
            let mut message = crate::messages::Message::new(format!("Git sync: {}", msg.join("; ")));
            for copy in all_copies {
                message = message.link(copy.clone(), crate::messages::Target::Note(copy.into()));
            }
            self.say(message);
        }
        for f in failures {
            self.toast(f);
        }
    }

    /// PERF-086: the vault is scanned after a sync, except when the report proves that this sync wrote no file and `HEAD` had not moved since the last one.
    fn scan_after_sync(&mut self, root: &Path, report: &Report) {
        let untouched = report.files == Files::Untouched;
        let scanned = self.sync.scanned.take();
        if !(untouched && scanned.is_some_and(|(vault, head)| vault == root && head == report.head_before)) {
            if let Some(v) = self.vault.as_mut() {
                v.rescan();
            }
            self.rescan();
        }
        self.sync.scanned = (report.files != Files::Unknown).then(|| (root.to_path_buf(), report.head_after.clone()));
    }

    /// One file the sync changed: an open note or drawing with unsaved edits goes to a conflict copy first, then the buffer takes the file (SYNC-013).
    /// A buffer whose edits could not be put in a copy stays as it is, and the failure is told. Without the lock on the vault's files (`tree`: another job has
    /// it) nothing is written: a buffer with unsaved edits is left exactly as it is, still unsaved, and its next save finds the other version (DATA-003, a note's and
    /// a drawing's save both compare with the stamp they were read with) and makes the one copy then (SYNC-146). A buffer that is the only copy of its text is held by
    /// [`ShaleApp::hold_on_to_only_copy`] and goes the same way (DATA-044).
    fn sync_buffer(&mut self, tree: Option<&git::TreeGuard>, root: &Path, rel: &Path, copies: &mut Vec<PathBuf>, failures: &mut Vec<String>) {
        self.hold_on_to_only_copy(rel);
        let unsaved = self.notes.get(rel).is_some_and(|d| d.dirty) || self.drawings.get(rel).is_some_and(|d| d.dirty);
        if unsaved && tree.is_none() {
            return;
        }
        let abs = root.join(rel);
        // edited while the sync ran: the buffer goes to a conflict copy, never over the file
        let note_copy = match self.notes.get(rel) {
            Some(doc) if doc.dirty => Some(doc.text.clone().into_bytes()),
            _ => None,
        };
        // a drawing that gives no bytes stays in its buffer, and the person is told (#1372)
        let mut keep_buffer = false;
        let drawing_copy = match self.drawings.get_mut(rel) {
            Some(d) if d.dirty => match d.text_to_save() {
                Ok(text) => Some(text.into_bytes()),
                Err(e) => {
                    failures.push(format!("Could not save your edits of “{}” as a copy ({e}), so they stay in the open drawing", rel_to_string(rel)));
                    keep_buffer = true;
                    None
                }
            },
            _ => None,
        };
        if let Some(bytes) = note_copy.or(drawing_copy) {
            // (`unsaved` without the lock returned above)
            let Some(tree) = tree else { return };
            match crate::vault::write_conflict_copy(tree, root, rel, &bytes) {
                Ok(copy) => copies.push(copy),
                Err(e) => {
                    failures.push(format!("Could not save your edits of “{}” as a copy: {e}", rel_to_string(rel)));
                    keep_buffer = true;
                }
            }
        }
        if keep_buffer {
            return;
        }
        // a note is read as the vault reads it, in its own encoding (DATA-008): a Windows-1252 note shows its text, not an empty read-only buffer (#1372)
        let read = if self.notes.contains_key(rel) { crate::vault::scan_note_file(&abs).map(|(text, _)| text) } else { crate::fsutil::read_to_string(&abs).map_err(|e| e.to_string()) };
        let text = match read {
            Ok(t) => t,
            Err(e) => {
                // read-only with the reason, never an empty buffer (DATA-008)
                if let Some(doc) = self.notes.get_mut(rel) {
                    doc.reload_dropping_edits(String::new(), Some(e));
                }
                return;
            }
        };
        // the edits were written to a copy above, so the buffer takes the file
        if let Some(doc) = self.notes.get_mut(rel) {
            let was = doc.base;
            doc.reload_dropping_edits(text, None);
            if let Some(v) = self.vault.as_ref() {
                v.outside.taken(rel, was, doc.base);
            }
        } else if self.drawings.contains_key(rel) {
            self.reload_drawing_from_outside(rel);
        }
    }
}

#[cfg(test)]
mod busy_tests;
