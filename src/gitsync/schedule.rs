//! When the git sync add-on's sync runs and what happens after it (SYNC-002, SYNC-013, SYNC-014, EXT-071): the timer, the job
//! on a thread (the lock of the vault, the diagnosis of a failed sign-in), and the buffers brought in line with what
//! the sync changed. The window's own sync state and its settings page stay in `app::sync`; this is the part
//! that schedules and runs the add-on's cycle (`gitsync::sync`).

use crate::app::ShaleApp;
use crate::busy::Key;
use crate::drawing::DrawingDoc;
use crate::git::host::diagnose;
use crate::git::host::test_sync::Problem;
use crate::git::{self, lfs, Git};
use crate::gitsync::{self, Report, SyncFailure};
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
                    ctx.request_repaint_after(Duration::from_millis(200));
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
        self.flush_all();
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
                let repeated = matches!(&self.sync.last, Some((_, Err(old))) if *old == e);
                if !repeated {
                    self.toast(format!("Git sync failed: {}", self.sync_problem(&e).map_or(e.clone(), |p| p.words())));
                }
                self.sync.last = Some((when, Err(e)));
                // SYNC-123: what the sync did before it failed is real: the buffers, the settings and the conflict copies follow it
                if !report.changed.is_empty() || !report.conflicts.is_empty() {
                    self.take_in(root, &report);
                }
                return;
            }
        };
        self.sync.last = Some((when, Ok(report.summary())));
        let newly_blocked = !report.blocked.is_empty() && self.sync.last_report.as_ref().is_none_or(|r| r.blocked != report.blocked);
        self.sync.last_report = Some(report.clone());
        if newly_blocked {
            self.toast(format!("Git sync: {} file(s) may hold personal data and wait for your check before the push (Settings → Sync)", report.blocked.len()));
        }
        self.refresh_lfs();
        if lfs::pull_after_sync(&self.vdata.settings.sync.lfs_download, root) && self.vault.as_ref().map(|v| v.root.as_path()) == Some(root) {
            self.sync.pulls.push_back(None);
        }
        self.take_in(root, &report);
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
        for rel in &report.changed {
            if rel == Path::new(".shale").join(crate::vault_state::SETTINGS_FILE).as_path() {
                if let Some(p) = self.vdata.reload_settings() {
                    failures.push(p);
                }
                continue;
            }
            let abs = root.join(rel);
            // edited while the sync ran: the buffer goes to a conflict copy, never over the file
            let note_copy = match self.notes.get(rel) {
                Some(doc) if doc.dirty => Some(doc.text.clone().into_bytes()),
                _ => None,
            };
            let drawing_copy = match self.drawings.get(rel) {
                Some(d) if d.dirty => d.file_text().ok().map(String::into_bytes),
                _ => None,
            };
            let mut keep_buffer = false;
            if let Some(bytes) = note_copy.or(drawing_copy) {
                match crate::vault::write_conflict_copy(root, rel, &bytes) {
                    Ok(copy) => copies.push(copy),
                    Err(e) => {
                        failures.push(format!("Could not save your edits of “{}” as a copy: {e}", rel_to_string(rel)));
                        keep_buffer = true;
                    }
                }
            }
            if keep_buffer {
                continue;
            }
            let text = match crate::fsutil::read_to_string(&abs) {
                Ok(t) => t,
                Err(e) => {
                    // read-only with the reason, never an empty buffer (DATA-008)
                    if let Some(doc) = self.notes.get_mut(rel) {
                        doc.reload(String::new(), Some(e.to_string()));
                    }
                    continue;
                }
            };
            if let Some(doc) = self.notes.get_mut(rel) {
                doc.reload(text, None);
            } else if self.drawings.contains_key(rel) {
                let d = DrawingDoc::new(rel.clone(), &text);
                self.scenes.put(rel, d.scene.clone());
                self.drawings.insert(rel.clone(), d);
            }
        }
        if let Some(v) = self.vault.as_mut() {
            v.rescan();
        }
        self.rescan();
        let incoming = report.changed.len().saturating_sub(report.conflicts.len());
        let mut msg = vec![];
        if incoming > 0 {
            msg.push(format!("{incoming} file(s) updated from the remote"));
        }
        let all_copies: Vec<String> = report.conflicts.iter().map(|(_, c)| c).chain(copies.iter()).map(|c| rel_to_string(c)).collect();
        if !all_copies.is_empty() {
            msg.push(format!("both versions kept, see {}", all_copies.join(", ")));
        }
        if !msg.is_empty() {
            self.toast(format!("Git sync: {}", msg.join("; ")));
        }
        for f in failures {
            self.toast(f);
        }
    }
}
