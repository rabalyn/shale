//! Git sync in the app: when it runs, what happens to open buffers, and its settings
//! (ADR-0008, ADR-0015; SYNC-002, SYNC-013…SYNC-017).

use super::lfs_convert::LFS_CONVERT;
use super::{muted, ShaleApp};
use crate::busy::{self, Key};
use crate::git::host::test_sync;
use crate::git::{self, lfs, Git, TreeGuard, TreeLock};
use crate::gitsync::{self, Report, SyncFailure};
use crate::theme;
use crate::vault_state::LfsDownload;
use eframe::egui::{self, Ui};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::mpsc::TryRecvError;
use std::time::{Duration, Instant};

pub(crate) use crate::gitsync::schedule::GIT_SYNC;

/// "Store pictures, PDFs and media with Git LFS" as a task; like the sync, it is not stopped half way.
pub(crate) const LFS_SETUP: Key = Key::new("git-lfs-setup");

/// The LFS download queue as a task (JOB-026): one download runs at a time, the others wait in
/// `pulls`. It cannot be stopped: the download takes no stop request.
pub(crate) const LFS_DOWNLOAD: Key = Key::new("git-lfs-download");

/// A running LFS download: for one file a player asked for, or for the whole vault (`always`).
struct PullJob {
    vault: PathBuf,
    /// The file (absolute); None: the whole repository.
    file: Option<PathBuf>,
    job: busy::Job<Result<(), String>>,
}

/// How long the window waits for a running sync's merge step before it saves (SYNC-013).
pub(crate) const TREE_WAIT: Duration = Duration::from_secs(30);

/// The lock of the open vault's files in the window: [`TreeLock::unbound`] until a vault is open, and again when it is left (SYNC-145). What
/// a job of the vault that was left holds stays that vault's lock; the vault opened again gets the same lock as that job.
pub struct VaultTree(TreeLock);

impl Default for VaultTree {
    fn default() -> Self {
        VaultTree(TreeLock::unbound())
    }
}

impl std::ops::Deref for VaultTree {
    type Target = TreeLock;
    fn deref(&self) -> &TreeLock {
        &self.0
    }
}

impl VaultTree {
    /// The lock of the vault that was just opened, or the one of none when it is left.
    pub(crate) fn set(&mut self, lock: TreeLock) {
        self.0 = lock;
    }
}

/// The sync's state in the app.
#[derive(Default)]
pub struct SyncState {
    pub git: Git,
    /// What is needed to tell what of the session state is private (SYNC-231).
    pub(crate) privacy: super::state_privacy::StatePrivacy,
    /// The managed git and the choice of git (SYNC-023…SYNC-029).
    pub managed: crate::git::install_ui::ManagedState,
    /// A running sync: its vault and where its result arrives.
    pub(crate) job: Option<(PathBuf, busy::Job<Result<Report, SyncFailure>>)>,
    /// Held by the job while it changes files in the vault, and by the window while it writes
    /// notes (SYNC-013).
    pub tree: VaultTree,
    /// Held from the end of `on_exit` until the process ends: a sync job that is about to merge waits on it and never starts a
    /// merge that the exit would cut off (SYNC-124).
    pub(crate) exit_hold: Option<crate::git::TreeGuard>,
    /// The "could not wait for the sync" message was shown and nothing was saved since.
    pub(crate) tree_told: bool,
    /// How long the window waits for the tree lock; none: [`TREE_WAIT`] (the window's `tree_wait`). A test sets it short, so that the wait is not a test's time (DEV-130).
    pub(crate) tree_wait: Option<Duration>,
    /// When the last sync started (None = sync as soon as possible).
    pub(crate) last_start: Option<Instant>,
    /// The last result: (local time, summary or error).
    pub last: Option<(String, Result<String, String>)>,
    /// Is git-lfs installed, does this vault store media with it (SYNC-016).
    pub lfs: lfs::Status,
    /// A running "Store pictures, PDFs and media with Git LFS": its vault and where its result arrives (SYNC-017).
    pub(crate) lfs_job: Option<(PathBuf, busy::Job<Result<usize, String>>)>,
    /// The running LFS download (SYNC-020); one at a time, the others wait in `pulls`.
    pull: Option<PullJob>,
    /// Files asked for while a download runs (absolute paths); None: the whole vault.
    pub(crate) pulls: VecDeque<Option<PathBuf>>,
    /// The failure of the last download of the whole vault that was told: the same one is not told again (SYNC-250).
    pull_told: Option<String>,
    /// `git --version`, looked up once (None inside = git is missing).
    pub(crate) git_version: Option<Option<String>>,
    /// What the cheap checks found when the last sync failed for an SSH key (SYNC-077): written by the
    /// sync job, read where the error is shown.
    pub(crate) facts: std::sync::Arc<std::sync::Mutex<crate::git::host::diagnose::Facts>>,
    /// The drives inside the vault that were away at the last sync, which did nothing, or at the last look of the settings of a vault that does not sync (SYNC-264).
    pub(crate) away: Vec<PathBuf>,
    /// The report of the last sync that worked (the wizard's test sync tells it in words, SYNC-058).
    pub last_report: Option<Report>,
    /// The vault that report belongs to, and (held file, note that links to it) of it (NOTIF-184).
    pub(crate) report_root: Option<PathBuf>,
    pub(crate) held_links: Vec<(PathBuf, PathBuf)>,
    /// The vault and the commit its files were last scanned for after a sync that left them alone; None: the next sync scans (PERF-086).
    pub(crate) scanned: Option<(PathBuf, Option<String>)>,
    /// The "Turn on sync" wizard, the detection of shared folders and the move out (SYNC-047…SYNC-063).
    pub setup: crate::gitsync::wizard::Setup,
    /// The URL field in the settings.
    pub url: String,
    /// `origin` of the open vault.
    pub remote: Option<String>,
    /// How many media files the open vault links from outside it, counted from the index once for
    /// each state of it, with that state (its number and generation): the note in the settings (MEDIA-023).
    pub(crate) outside_media: Option<((u64, u64), usize)>,
    /// The open vault has a repository of its own that nobody was asked about: no sync before the
    /// answer (SYNC-076).
    pub(crate) repo_ask: Option<super::git_ask::RepoAsk>,
    /// The purge of deleted chat messages from the history (CHAT-446…CHAT-449).
    pub(crate) purge: super::purge::PurgeState,
    /// "Move pictures and PDFs to Git LFS": the count, the question and the commit (SYNC-100).
    pub(crate) convert: super::lfs_convert::ConvertState,
    /// The editor of `.gitignore` and the push check (SYNC-088…SYNC-096).
    pub(crate) ignore: super::ignore_ui::IgnoreState,
    /// The list of changes to private notes (SYNC-215).
    pub(crate) trail: super::trail_ui::TrailState,
    /// Where the settings controls were drawn (for UI tests).
    pub(crate) rects: Vec<(&'static str, egui::Rect)>,
}

/// What taking the lock of the vault's files found.
pub(super) enum TreeHold {
    Held(TreeGuard),
    /// A sync or a move still has it after the wait.
    Busy,
    /// A move had ended and was followed: the lock is not held.
    Followed,
}

impl SyncState {
    /// A state with this managed git (the window's, SYNC-023).
    pub fn with_managed(managed: crate::git::install_ui::ManagedState) -> SyncState {
        SyncState { managed, ..Default::default() }
    }

    pub fn running(&self) -> bool {
        self.job.is_some()
    }

    /// A Git LFS setup job, or the count or the move of the pictures and PDFs, is running.
    pub fn lfs_job_running(&self) -> bool {
        self.lfs_job.is_some() || self.convert.running()
    }

    /// Everything of the vault being left (VAULT-037): its jobs, the last result, the remote and
    /// the question about its repository. The git, the managed git, the lock of the files and the
    /// controls' places belong to the window and stay.
    pub(crate) fn drop_vault(&mut self) {
        self.job = None;
        self.lfs_job = None;
        self.pull = None;
        self.pulls.clear();
        self.pull_told = None;
        self.last_start = None;
        self.last = None;
        self.away.clear();
        self.last_report = None;
        self.report_root = None;
        self.held_links.clear();
        self.facts = Default::default();
        self.lfs = lfs::Status::default();
        self.setup.forget_vault();
        self.url.clear();
        self.remote = None;
        self.outside_media = None;
        self.repo_ask = None;
        self.purge = Default::default();
        self.convert = Default::default();
        self.ignore.forget();
        self.tree_told = false;
        self.tree.set(TreeLock::unbound());
    }

    /// The git changed (SYNC-024): `git --version` is looked up again.
    pub(crate) fn forget_git_version(&mut self) {
        self.git_version = None;
    }
}

/// The lock of the vault's files that the program keeps from the end of `on_exit` until the process is gone (SYNC-124): a merge that runs
/// ends first, for at most `wait`; a sync job that is about to merge finds the lock taken and waits for ever, so no merge is started that the
/// exit would cut off. None: a merge was still running after `wait` (the exit goes on, and the next start undoes what is left).
pub(crate) fn hold_tree_at_exit(tree: &crate::git::TreeLock, wait: Duration) -> Option<crate::git::TreeGuard> {
    tree.hold_for(wait)
}

impl ShaleApp {
    /// A vault was opened: sync it soon, show its remote.
    pub(crate) fn sync_vault_opened(&mut self) {
        self.sync.last_start = None;
        self.sync.last = None;
        self.sync.setup.forget_vault();
        self.sync.remote = self.vault.as_ref().and_then(|v| git::remote_url(&self.sync.git, &v.root)).map(|u| git::hide_passwords(&u));
        self.sync.url = self.sync.remote.clone().unwrap_or_default();
        self.refresh_lfs();
    }

    /// Look up again whether git-lfs is installed and whether this vault uses it (SYNC-016).
    pub(crate) fn refresh_lfs(&mut self) {
        let root = self.vault.as_ref().map(|v| v.root.clone());
        self.sync.lfs = match root {
            Some(root) if self.git_version().is_some() => lfs::status(&self.sync.git, &root),
            _ => lfs::Status::default(),
        };
    }

    pub(crate) fn sync_options(&self) -> git::Options {
        let s = &self.vdata.settings.sync;
        // the young chat notes wait before they are committed (CHAT-443); a folder that is no folder of the vault holds nothing
        let holding = git::holding::Holding::of_config(&self.vdata, &self.cfg);
        git::Options {
            commit_prefix: s.commit_prefix.clone(),
            commit_suffix: s.commit_suffix.clone(),
            host: git::host_name(),
            stamp: git::stamp_now(),
            holding,
            private_folders: self.ignore_sources().folders(),
            failed: self.vault.as_ref().map(|v| v.failed_texts()).unwrap_or_default(),
        }
    }

    /// "Store pictures, PDFs and media with Git LFS": set the repository up in the background, then sync (SYNC-017).
    pub(crate) fn start_lfs_setup(&mut self) {
        if self.sync.running() || self.sync.lfs_job.is_some() || self.history.busy() {
            return;
        }
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) else { return };
        if let Err(unsaved) = self.flush_all() {
            return self.toast(unsaved.message());
        }
        let (git, tree, opts, ctx, job_root) = (self.sync.git.clone(), self.sync.tree.clone(), self.sync_options(), self.ctx.clone(), root.clone());
        let job = self.busy.spawn(
            LFS_SETUP,
            "Setting up Git LFS…",
            move || lfs::setup(&git, &job_root, &opts, &tree),
            move || {
                if let Some(c) = ctx {
                    c.request_repaint();
                }
            },
        );
        self.sync.lfs_job = job.map(|j| (root, j));
    }

    /// Collect a finished LFS setup: say what happened and sync, which uploads the files.
    fn lfs_job_done(&mut self, ctx: &egui::Context) -> bool {
        let Some((root, rx)) = &self.sync.lfs_job else { return false };
        let r = match rx.try_recv() {
            Ok(r) => r.unwrap_or_else(|_| Err("Git LFS setup stopped with an internal error".into())),
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(200));
                return true;
            }
            Err(TryRecvError::Disconnected) => Err("Git LFS setup stopped unexpectedly".into()),
        };
        let root = root.clone();
        self.sync.lfs_job = None;
        if self.vault.as_ref().map(|v| v.root.as_path()) != Some(root.as_path()) {
            return true; // another vault was opened meanwhile
        }
        self.refresh_lfs();
        match r {
            Ok(n) => {
                self.toast(if n > 0 { format!("Media files are stored with Git LFS from now on ({n} file(s) converted); syncing now") } else { "Media files are stored with Git LFS from now on".to_string() });
                self.sync.last_start = None;
                self.start_sync();
            }
            Err(e) => self.toast(format!("Could not set up Git LFS: {e}")),
        }
        true
    }

    /// Every frame: take the downloads the players and pictures asked for, run them one at a time
    /// in the background, and hand each result back (SYNC-020).
    fn lfs_pull_tick(&mut self, ctx: &egui::Context) {
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) else { return };
        for abs in self.media.take_download_requests() {
            self.sync.pulls.push_back(Some(abs));
        }
        if let Some(job) = &self.sync.pull {
            let r = match job.job.try_recv() {
                Ok(r) => r.unwrap_or_else(|e| Err(format!("the download stopped with an internal error: {e}"))),
                Err(TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(200));
                    return;
                }
                Err(TryRecvError::Disconnected) => Err("the download stopped unexpectedly".into()),
            };
            let (file, same_vault) = (job.file.clone(), job.vault == root);
            self.sync.pull = None;
            match (file, same_vault, r) {
                (Some(abs), _, r) => self.media.download_done(ctx, &abs, r),
                (None, true, r) => self.whole_pull_ended(r),
                _ => {}
            }
            ctx.request_repaint();
        }
        if self.sync.pull.is_none() {
            if let Some(next) = self.sync.pulls.pop_front() {
                if !self.start_pull(ctx, root, next.clone()) {
                    self.sync.pulls.push_front(next); // the action still runs elsewhere: try again next frame
                }
            }
        }
    }

    /// A download of the whole vault ended. It follows every sync, so a failure that did not change is not told again.
    fn whole_pull_ended(&mut self, r: Result<(), String>) {
        match r {
            Ok(()) => self.sync.pull_told = None,
            Err(e) if self.sync.pull_told.as_ref() != Some(&e) => {
                self.toast(format!("Downloading the LFS files failed: {e}"));
                self.sync.pull_told = Some(e);
            }
            Err(_) => {}
        }
    }

    /// An LFS download in the background, the tree lock held while files are written: for one file (SYNC-020, VAULT-018
    /// checks its path) or for the whole vault.
    /// False: a download task is still listed, nothing was started.
    fn start_pull(&mut self, ctx: &egui::Context, root: PathBuf, file: Option<PathBuf>) -> bool {
        let (git, tree, ctx2, job_root) = (self.sync.git.clone(), self.sync.tree.clone(), ctx.clone(), root.clone());
        let rel = file.as_ref().map(|abs| abs.strip_prefix(&root).map(Path::to_path_buf).map_err(|_| "the file is not in the vault".to_string()));
        let label = match &file {
            Some(abs) => format!("Downloading {} from Git LFS…", abs.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()),
            None => "Downloading the LFS files of the vault…".to_string(),
        };
        let job = self.busy.spawn(
            LFS_DOWNLOAD,
            label,
            move || match rel {
                None => lfs::pull_all(&git, &job_root, &tree),
                Some(Ok(rel)) => lfs::download(&git, &job_root, &rel, &tree),
                Some(Err(e)) => Err(e),
            },
            move || ctx2.request_repaint(),
        );
        let started = job.is_some();
        self.sync.pull = job.map(|job| PullJob { vault: root, file, job });
        started
    }

    pub(crate) fn git_version(&mut self) -> Option<String> {
        if self.sync.git_version.is_none() {
            self.sync.git_version = Some(self.sync.git.version());
        }
        self.sync.git_version.clone().flatten()
    }

    /// The lock of [`Self::hold_sync_tree`] and what to do about a move of the source folders that ended while it waited (#1372).
    pub(super) fn hold_or_follow(&mut self) -> TreeHold {
        // the move of the window has the lock: waiting for it on the window's thread would be waiting for the window's own next frame (VAULT-072)
        if self.move_job.holds_tree() {
            return TreeHold::Busy;
        }
        // a wait for the lock ends when the system asks the program to end (DATA-038), unless it is the work of the end itself that waits
        let give_up = self.program_end.give_up_waiting();
        let Some(g) = self.sync.tree.hold_for_until(self.sync.tree_wait.unwrap_or(self.tree_wait), give_up) else {
            if !std::mem::replace(&mut self.sync.tree_told, true) {
                self.toast("The sync is still changing files in the vault, so nothing was saved yet. Your edits are kept and are saved when it is done".to_string());
            }
            return TreeHold::Busy;
        };
        if !self.addons_move.ended_unfollowed() {
            self.sync.tree_told = false;
            return TreeHold::Held(g);
        }
        // the files are at their new paths and the buffers at the old ones: the lock is let go (following takes it) and the move is followed
        drop(g);
        self.addons_move_follow();
        TreeHold::Followed
    }

    /// Take the lock on the vault's files before the window writes to them, waiting (a local
    /// merge is quick) up to 30 seconds for a running sync or move. None: the sync is still changing
    /// files; the caller writes nothing and the buffers stay dirty (SYNC-013). None also when a move of the
    /// source folders had ended and was followed just now: the caller has a path from before the move, so it writes
    /// nothing and the person is told to try again (#1372, ADDON-023). It never gives the lock after following a move.
    pub(crate) fn hold_sync_tree(&mut self) -> Option<TreeGuard> {
        // VAULT-071: the job of the move took the lock and somebody holds it. This call could only wait and then be refused (a job that has
        // taken the lock is never followed by a `Held`), so it is refused at once, also at the end of the program.
        if self.move_job.holds_tree() {
            self.toast(self.move_busy_message());
            return None;
        }
        if self.addons_move.ended_unfollowed() && self.sync.tree.is_held() && !self.program_end.ending() {
            self.toast(crate::i18n::tr("files-being-moved"));
            return None;
        }
        match self.hold_or_follow() {
            TreeHold::Held(g) => Some(g),
            TreeHold::Busy => None,
            TreeHold::Followed => {
                self.toast("The source folders were just moved into the addons folder, so this was not done. Please try again.".to_string());
                None
            }
        }
    }

    /// [`Self::hold_sync_tree`] for `flush_all`, which reads its paths from the buffers after it has the lock: a move that ended is followed, and the
    /// lock is taken again, so the buffers (now at the new paths) are saved there (#1372).
    pub(crate) fn hold_sync_tree_following(&mut self) -> Option<TreeGuard> {
        match self.hold_or_follow() {
            TreeHold::Held(g) => Some(g),
            TreeHold::Busy => None,
            TreeHold::Followed => match self.hold_or_follow() {
                TreeHold::Held(g) => Some(g),
                TreeHold::Busy | TreeHold::Followed => None,
            },
        }
    }

    /// The lock if it is free right now, for what never blocks (the autosave, Save as UTF-8): None while a sync or a move has it and while a move
    /// has ended and is not followed, which is then taken in without waiting, so the next frame saves at the new paths (#1372).
    pub(crate) fn try_hold_sync_tree(&mut self) -> Option<TreeGuard> {
        self.try_hold_sync_tree_or_wake(None)
    }

    /// [`Self::try_hold_sync_tree`] that, when the lock is taken and `wake` is given, wakes the window once the lock is let go (PERF-027), so a held-back save is made at once.
    /// After a move that ended the next frame, soon, finds it followed and the lock free.
    pub(crate) fn try_hold_sync_tree_or_wake(&mut self, wake: Option<egui::Context>) -> Option<TreeGuard> {
        // the job that the end of the program left running: its lock is let go before the process ends, and the buffers name the old paths
        if self.move_job.holds_tree() {
            return None;
        }
        let window = wake.clone();
        let g = match wake {
            Some(ctx) => self.sync.tree.try_hold_or_wake(move || ctx.request_repaint())?,
            None => self.sync.tree.try_hold()?,
        };
        if !self.addons_move.ended_unfollowed() {
            return Some(g);
        }
        drop(g);
        self.addons_move_poll();
        if let Some(ctx) = window {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        None
    }

    /// A sync that runs until `gate` gets a message (or its sender is dropped) and then reports `ok` (a panic
    /// when not), for the tests of the waits for a sync: it ends when the test says so, not after a time (DEV-130).
    #[cfg(test)]
    pub(crate) fn sync_test_job(&mut self, gate: std::sync::mpsc::Receiver<()>, ok: bool) {
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) else { return };
        let job = self.busy.spawn(
            GIT_SYNC,
            "Syncing with git…",
            move || {
                let _ = gate.recv();
                assert!(ok, "the sync of the test dies");
                Ok(Report::default())
            },
            || {},
        );
        self.sync.job = job.map(|j| (root, j));
    }

    /// Every frame: collect a finished sync, start one when it is due (SYNC-002).
    pub(crate) fn sync_tick(&mut self, ctx: &egui::Context) {
        self.wizard_tick(ctx);
        self.repo_ask_tick(ctx);
        self.redirect_ask_tick(ctx);
        self.purge_tick(ctx);
        self.ignore_tick(ctx);
        self.trail_tick(ctx);
        self.lfs_pull_tick(ctx);
        if self.lfs_job_done(ctx) || self.lfs_convert_tick(ctx) {
            return;
        }
        // no new sync while the folder of the vault is gone (DATA-050); a running one is still collected
        if self.sync.running() || !self.vault.as_ref().is_some_and(|v| crate::vault::place::was_refused(&v.root)) {
            self.git_sync_tick(ctx);
        }
    }

    /// How many media files the notes of the open vault link from outside the vault (each link
    /// target once): they are not synced and not in the file history (MEDIA-023). Counted from
    /// the index, no file system access.
    pub(crate) fn outside_media_count(&mut self) -> usize {
        let Some(v) = self.vault.as_ref() else { return 0 };
        let key = (v.uid, v.generation);
        match self.sync.outside_media {
            Some((k, n)) if k == key => n,
            _ => {
                let n = v.outside_links().links.iter().map(|(_, t)| t.as_str()).collect::<std::collections::HashSet<_>>().len();
                self.sync.outside_media = Some((key, n));
                n
            }
        }
    }

    /// The note in Settings → Add-ons → Sync for a vault with links to media outside it (MEDIA-023).
    pub(crate) fn outside_media_note(&mut self, ui: &mut Ui) {
        let n = self.outside_media_count();
        if n == 0 {
            return;
        }
        ui.add_space(8.0);
        crate::theme::hint(
            ui,
            format!(
                "{n} media {} linked from outside the vault and {} not synced or kept in the file history. A library link finds its file on another device when that device has the library folder set up (Settings → Import).",
                if n == 1 { "file is" } else { "files are" },
                if n == 1 { "is" } else { "are" }
            ),
        );
    }

    /// "Connect" or "Change remote" of the Advanced part.
    fn set_remote(&mut self, root: &Path, url: String) {
        if crate::gitsync::movein::local_history_of(root, &self.usage.places.history).is_some() {
            // the versions kept on this computer move into the vault first: a job (SYNC-072)
            self.start_join(root.to_path_buf(), url);
            return;
        }
        // tried once: busy, nothing is connected and the typed address stays in its field (SYNC-160)
        let connected = match self.try_hold_sync_tree() {
            Some(tree) => gitsync::connect(&tree, &self.sync.git, root, &url),
            None => Err(crate::i18n::tr("templates-tree-busy")),
        };
        match connected {
            Ok(()) => {
                self.sync.remote = Some(url);
                self.sync.last_start = None;
                self.apply_default_ignore_rules();
                self.toast("Remote set; syncing now");
                self.start_sync();
            }
            Err(e) => self.toast(format!("Could not set the remote: {e}")),
        }
    }

    /// Where a vault that syncs (`repo`) syncs to, and the drives inside the vault that are away, each with the button that says it is meant to go (SYNC-264). A vault that does not
    /// sync has the button too: its site waits for the drive. The last sync says which are away; without one they are looked up here.
    fn remote_and_drives_ui(&mut self, ui: &mut Ui, root: &Path, repo: bool) {
        if repo {
            match &self.sync.remote {
                Some(u) => crate::theme::hint(ui, format!("Remote: {u}")),
                None => crate::theme::hint(ui, "No remote: changes are committed in the vault's own history only."),
            };
        } else {
            self.sync.away = git::drives::away(root).unwrap_or_default();
        }
        let mut gone = None;
        for folder in &self.sync.away {
            let name = git::names::show(folder);
            let (state, until) = if git::drives::connected_but_empty(root, folder) { ("is connected but empty", "its files are there again") } else { ("is away", "you connect it again") };
            let (waits, goes, hover) = if repo {
                ("synced", "are deleted on the remote too at the next sync", "Sync now. Files that are not in this folder then are taken for deleted, on the remote too. Their versions stay in the history.")
            } else {
                ("published", "count as deleted from now on", "Files that are not in this folder count as deleted. Their versions stay in the history.")
            };
            crate::theme::paragraph(ui, format!("The folder \"{name}\" is a drive or share of its own and {state}. Nothing is {waits} until {until}. If it is meant to go, or is a plain folder now, say so: the files that are not in it then {goes}; their versions stay in the history."));
            let b = ui.button("It is meant to go").on_hover_text(hover);
            self.sync.rects.push(("drive-goes", b.rect));
            if b.clicked() {
                gone = Some(folder.clone());
            }
        }
        let Some(folder) = gone else { return };
        match git::drives::drop_folder(root, &folder) {
            Ok(()) => {
                self.sync.away.retain(|f| *f != folder);
                if repo {
                    self.start_sync();
                }
            }
            Err(e) => self.toast(e),
        }
    }

    /// The "Git sync" part of the settings. Returns whether a setting changed.
    pub(crate) fn sync_settings_ui(&mut self, ui: &mut Ui) -> bool {
        self.sync.rects.clear();
        ui.label(egui::RichText::new("Git sync").color(theme::palette().muted));
        let mut changed = self.git_settings_ui(ui);
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) else { return changed };
        if self.git_version().is_none() {
            crate::theme::paragraph(ui, "git is not installed. Install git to keep a history of this vault or to sync it with a git repository.");
            // the wizard's first step is the install (SYNC-048)
            let b = crate::settings::anchor::anchor(ui, "sync.turn_on", |ui| ui.button("Turn on sync…"));
            self.sync.rects.push(("turn-on", b.rect));
            if b.clicked() {
                self.open_sync_wizard();
            }
            return changed;
        }
        let repo = git::uses_repo(&root);
        if !repo && git::is_repo(&root) {
            self.remote_and_drives_ui(ui, &root, repo);
            crate::theme::paragraph(ui, "This folder has a git repository of its own that Shale does not use: nothing is synced, and the versions of your notes are kept outside the vault.");
            let b = ui.button("Review and use it…");
            self.sync.rects.push(("trust-repo", b.rect));
            if b.clicked() {
                self.ask_about_repo(root.clone());
            }
            return changed;
        }
        let ctx = ui.ctx().clone();
        // where the vault is, looked up once in a background job (SYNC-061)
        self.sync.setup.detect_for(&root, &ctx, &self.busy);
        self.remote_and_drives_ui(ui, &root, repo);
        let findings = self.sync.setup.findings(&root).to_vec();
        let moved = self.sync.setup.moveout.result.clone();
        if crate::gitsync::wizard::warnings_ui(ui, &findings, repo, self.sync.remote.is_some(), &self.busy, moved.as_ref()) {
            self.start_moveout();
        }
        if self.sync.remote.is_none() {
            crate::theme::hint(ui, "Keep your notes safe with a history on this device, or sync them with a server (Forgejo, Gitea, GitHub, GitLab or any git address). Shale asks what you need and does the rest.");
            let b = crate::settings::anchor::anchor(ui, "sync.turn_on", |ui| ui.button("Turn on sync…"));
            self.sync.rects.push(("turn-on", b.rect));
            if b.clicked() {
                self.open_sync_wizard();
            }
        }
        let advanced = self.sync.setup.advanced;
        let b = ui.button(if advanced { "Advanced ▾" } else { "Advanced ▸" });
        self.sync.rects.push(("advanced", b.rect));
        if b.clicked() {
            self.sync.setup.advanced = !advanced;
        }
        if advanced {
            let remote = ui.horizontal(|ui| {
                let r = ui.add(egui::TextEdit::singleline(&mut self.sync.url).hint_text("https://… or git@host:notes.git").desired_width(300.0));
                self.sync.rects.push(("url", r.rect));
                let label = if self.sync.remote.is_some() { "Change remote" } else { "Connect" };
                let b = busy::ui::button(ui, &self.busy, &[&crate::gitsync::wizard::CONNECT], egui::Button::new(label));
                self.sync.rects.push(("connect", b.rect));
                if b.clicked() {
                    let url = self.sync.url.trim().to_string();
                    self.set_remote(&root, url);
                }
                busy::ui::status(ui, &self.busy, &crate::gitsync::wizard::CONNECT);
            });
            crate::settings::anchor::mark(ui, "sync.remote", remote.response.rect);
        }
        if !repo {
            return changed;
        }
        crate::settings::anchor::anchor(ui, "sync.lfs", |ui| self.lfs_settings_ui(ui));
        self.private_settings_ui(ui);
        let writable = self.vdata.settings_writable();
        let lfs_installed = self.sync.lfs.version.is_some();
        let rects = ui.add_enabled_ui(writable, |ui| {
            let s = &mut self.vdata.settings.sync;
            let r = crate::clickable::pointer(ui.checkbox(&mut s.enabled, "Sync this vault automatically"));
            changed |= r.changed();
            let enabled_rect = r.rect;
            let mut prefix_rect = egui::Rect::NOTHING;
            let every = ui.horizontal(|ui| {
                ui.label("Every");
                changed |= ui.add(egui::DragValue::new(&mut s.interval_minutes).range(1..=1440)).changed();
                ui.label("minutes");
            });
            crate::settings::anchor::mark(ui, "sync.automatic", enabled_rect.union(every.response.rect));
            let commit = ui.horizontal(|ui| {
                ui.label("Commit message prefix");
                let r = ui.add(egui::TextEdit::singleline(&mut s.commit_prefix).desired_width(120.0));
                changed |= r.changed();
                prefix_rect = r.rect;
                ui.label("suffix");
                changed |= ui.add(egui::TextEdit::singleline(&mut s.commit_suffix).desired_width(120.0)).changed();
            });
            crate::settings::anchor::mark(ui, "sync.commit_message", commit.response.rect);
            crate::theme::hint(ui, format!("Commits look like: {}Sync from {}: 3 file(s){}", s.commit_prefix, git::host_name(), s.commit_suffix));
            let mut rects = vec![("enabled", enabled_rect), ("prefix", prefix_rect)];
            if lfs_installed {
                // SYNC-020: `sync.lfs_download`
                let mut always = s.lfs_download == LfsDownload::Always;
                let r = crate::clickable::pointer(ui.checkbox(&mut always, "Download Git LFS files after every sync (otherwise when you play or open them)"));
                if r.changed() {
                    s.lfs_download = if always { LfsDownload::Always } else { LfsDownload::OnDemand };
                    changed = true;
                }
                crate::settings::anchor::mark(ui, "sync.lfs_download", r.rect);
                rects.push(("lfs-always", r.rect));
            }
            rects
        });
        self.sync.rects.extend(rects.inner);
        let now = ui.horizontal(|ui| {
            let b = busy::ui::button(ui, &self.busy, &[&GIT_SYNC, &LFS_SETUP, &LFS_CONVERT], egui::Button::new("Sync now"));
            self.sync.rects.push(("sync-now", b.rect));
            if b.clicked() {
                if self.remote_changes_vault() {
                    self.toast("A command from the command line is changing the vault: sync when it is done.");
                } else {
                    self.start_sync();
                }
            }
            if !busy::ui::status(ui, &self.busy, &GIT_SYNC) {
                let problem = match &self.sync.last {
                    Some((_, Err(e))) => self.sync_problem(e),
                    _ => None,
                };
                let status = match &self.sync.last {
                    Some((t, Ok(s))) => muted(format!("Last sync {t}: {s}")),
                    Some((t, Err(e))) => {
                        let what = problem.as_ref().map_or_else(|| gitsync::names::said(e), |p| p.words());
                        egui::RichText::new(format!("Last sync {t} failed: {what}")).color(theme::palette().link_missing)
                    }
                    None => muted("Not synced yet in this session"),
                };
                ui.label(status);
                if let Some(heading) = problem.and_then(|p| p.guide()) {
                    if ui.link("How to fix this").clicked() {
                        self.open_user_guide_at(test_sync::GUIDE_NOTE, heading);
                    }
                }
            }
        });
        crate::settings::anchor::mark(ui, "sync.now", now.response.rect);
        changed
    }

    /// Git LFS: installed or not, and the button that stores media with it (SYNC-016, SYNC-017).
    fn lfs_settings_ui(&mut self, ui: &mut Ui) {
        busy::ui::status(ui, &self.busy, &LFS_DOWNLOAD);
        let Some(version) = self.sync.lfs.version.clone() else {
            crate::theme::hint(ui, format!("Git LFS is not installed, so pictures, PDFs, sounds and videos are stored like any other file. {}", lfs::INSTALL_HINT));
            return;
        };
        if self.sync.lfs.stores_media {
            crate::theme::hint(ui, format!("Pictures, PDFs, sounds and videos of this repository are stored with Git LFS ({version})."));
            ui.horizontal(|ui| {
                let b = busy::ui::button(ui, &self.busy, &[&GIT_SYNC, &LFS_SETUP, &LFS_CONVERT], egui::Button::new("Move existing pictures and PDFs to Git LFS…"));
                self.sync.rects.push(("lfs-convert", b.rect));
                if b.clicked() {
                    self.start_lfs_convert_count();
                }
                if !busy::ui::status(ui, &self.busy, &LFS_CONVERT) {
                    crate::theme::hint(ui, "Those committed before as plain files, in one commit; the history is not rewritten.");
                }
            });
            return;
        }
        ui.horizontal(|ui| {
            let b = busy::ui::button(ui, &self.busy, &[&GIT_SYNC, &LFS_SETUP, &LFS_CONVERT], egui::Button::new("Store pictures, PDFs and media with Git LFS"));
            self.sync.rects.push(("lfs-setup", b.rect));
            if b.clicked() {
                self.start_lfs_setup();
            }
            if !busy::ui::status(ui, &self.busy, &LFS_SETUP) {
                crate::theme::hint(ui, format!("Pictures, PDFs, sounds and videos go to the LFS store of the remote instead of the history ({version})."));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{Options, View};
    use std::ffi::OsString;

    /// A hermetic git that finds no git-lfs (`hide_lfs`), so these tests are the same with and
    /// without git-lfs on the machine.
    fn hermetic() -> Git {
        let mut git = hermetic_with_lfs();
        crate::git::hide_lfs(&mut git);
        git
    }

    /// The same with the real git-lfs: None (and a printed note) when it is not installed.
    fn hermetic_lfs() -> Option<Git> {
        if Git::default().lfs_version().is_none() {
            eprintln!("skipping: git-lfs is not installed here (CI installs it)");
            return None;
        }
        Some(hermetic_with_lfs())
    }

    fn hermetic_with_lfs() -> Git {
        let env = [("GIT_CONFIG_GLOBAL", "/dev/null"), ("GIT_CONFIG_NOSYSTEM", "1"), ("GIT_CONFIG_COUNT", "1"), ("GIT_CONFIG_KEY_0", "init.defaultBranch"), ("GIT_CONFIG_VALUE_0", "main")];
        Git { program: "git".into(), env: env.iter().map(|(k, v)| (OsString::from(k), OsString::from(v))).collect() }
    }

    fn app_on(vault: &Path) -> ShaleApp {
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(vault.to_path_buf()), view: None, keys: None }, false);
        app.sync.git = hermetic();
        // the vault was opened with the computer's git: look again with the test's (SYNC-016)
        app.refresh_lfs();
        app
    }

    fn wait(app: &mut ShaleApp) {
        let ctx = egui::Context::default();
        crate::ui_test_support::poll_until("the sync finished", || {
            if !(app.sync.running() || app.sync.lfs_job_running()) {
                return true;
            }
            app.sync_tick(&ctx);
            false
        });
    }

    // spec: SYNC-161, SYNC-004
    #[test]
    fn sync_161_a_remote_is_not_set_while_the_files_are_busy() {
        let root = test_dir::TestDir::new("app-connect-busy");
        let v = root.join("vault");
        std::fs::create_dir_all(&v).unwrap();
        let mut app = app_on(&v);
        let v = app.vault.as_ref().unwrap().root.clone();
        let lock = app.sync.tree.try_hold().expect("the files are free");
        app.set_remote(&v, "git@example.test:notes.git".to_string());
        assert!(!v.join(".git").exists() && !v.join(".gitattributes").exists(), "nothing was written");
        assert!(app.toasts.iter().any(|(m, _)| m.contains(&crate::i18n::tr("templates-tree-busy"))), "{:?}", app.toasts);
        drop(lock);
    }

    // spec: SYNC-002
    #[test]
    fn sync_002_a_sync_starts_when_the_vault_opens_and_every_interval_but_only_while_enabled() {
        // this test saves the settings (`persist_config`): into a file of its own, never the real one (#685)
        let _cfg = crate::config::testing::TestConfig::new("sync-timer");
        let root = test_dir::TestDir::new("app-sync-timer");
        let git = hermetic();
        let remote = root.join("remote.git");
        std::fs::create_dir_all(&remote).unwrap();
        assert!(std::process::Command::new("git").args(["init", "--quiet", "--bare"]).arg(&remote).envs(git.env.iter().cloned()).status().unwrap().success());
        let v = root.join("vault");
        std::fs::create_dir_all(&v).unwrap();
        gitsync::connect(crate::git::TreeGuard::shared_test(), &git, &v, remote.to_str().unwrap()).unwrap();
        let mut app = app_on(&v);
        app.persist_config = true;
        let ctx = egui::Context::default();
        assert_eq!((app.vdata.settings.sync.enabled, app.vdata.settings.sync.interval()), (true, Duration::from_secs(300)), "on, every 5 minutes by default");
        app.vdata.settings.sync.interval_minutes = 0;
        assert_eq!(app.vdata.settings.sync.interval(), Duration::from_secs(60), "at least 1 minute");
        app.vdata.settings.sync.interval_minutes = 5;

        // off: the open vault is not synced
        app.vdata.settings.sync.enabled = false;
        app.sync_tick(&ctx);
        assert!(!app.sync.running() && app.sync.last_start.is_none());
        // on: the first tick of an opened vault starts a sync
        app.vdata.settings.sync.enabled = true;
        app.sync_tick(&ctx);
        assert!(app.sync.running(), "a sync starts when the vault is open");
        wait(&mut app);
        // inside the interval nothing starts, after it the next sync does
        app.sync.last_start = Some(Instant::now() - Duration::from_secs(290));
        app.sync_tick(&ctx);
        assert!(!app.sync.running(), "not before the interval has passed");
        app.sync.last_start = Some(Instant::now() - Duration::from_secs(301));
        app.sync_tick(&ctx);
        assert!(app.sync.running(), "the next sync starts after the interval");
        wait(&mut app);
        // the interval setting is the one that counts; a switched-off sync stays off
        app.vdata.settings.sync.interval_minutes = 1;
        app.sync.last_start = Some(Instant::now() - Duration::from_secs(61));
        app.vdata.settings.sync.enabled = false;
        app.sync_tick(&ctx);
        assert!(!app.sync.running());
        app.vdata.settings.sync.enabled = true;
        app.sync_tick(&ctx);
        assert!(app.sync.running());
        wait(&mut app);
    }

    // spec: DEV-122
    #[test]
    fn dev_122_auto_sync_runs_in_a_script_run_that_keeps_its_settings_file_and_in_no_other_window_that_saves_nothing() {
        let _cfg = crate::config::testing::TestConfig::new("sync-kept-config");
        let root = test_dir::TestDir::new("app-sync-kept");
        let git = hermetic();
        let remote = root.join("remote.git");
        std::fs::create_dir_all(&remote).unwrap();
        assert!(std::process::Command::new("git").args(["init", "--quiet", "--bare"]).arg(&remote).envs(git.env.iter().cloned()).status().unwrap().success());
        let v = root.join("vault");
        std::fs::create_dir_all(&v).unwrap();
        gitsync::connect(crate::git::TreeGuard::shared_test(), &git, &v, remote.to_str().unwrap()).unwrap();
        let ctx = egui::Context::default();
        // a test window, a script run without a kept file and a screenshot run: nothing syncs
        let mut app = app_on(&v);
        assert!(!app.persist_config && !app.config_kept && !app.runs_git_sync());
        assert!(app.vdata.settings.sync.enabled);
        app.sync_tick(&ctx);
        assert!(!app.sync.running() && app.sync.last_start.is_none(), "no sync without a kept settings file");
        // a script run that keeps its file syncs, though it saves nothing else
        app.config_kept = true;
        assert!(app.runs_git_sync() && !app.persist_config);
        app.sync_tick(&ctx);
        assert!(app.sync.running(), "a kept settings file runs auto-sync");
        wait(&mut app);
    }

    // spec: SYNC-013, SYNC-014
    #[test]
    fn buffers_follow_the_sync_and_edits_made_meanwhile_become_copies() {
        let root = test_dir::TestDir::new("app-sync");
        let git = hermetic();
        let remote = root.join("remote.git");
        std::fs::create_dir_all(&remote).unwrap();
        assert!(std::process::Command::new("git").args(["init", "--quiet", "--bare"]).arg(&remote).envs(git.env.iter().cloned()).status().unwrap().success());
        let a = root.join("a");
        let b = root.join("b");
        for v in [&a, &b] {
            std::fs::create_dir_all(v).unwrap();
            gitsync::connect(crate::git::TreeGuard::shared_test(), &git, v, remote.to_str().unwrap()).unwrap();
        }
        crate::fsutil::write_atomic(&a.join("Clean.md"), b"base\n").unwrap();
        crate::fsutil::write_atomic(&a.join("Busy.md"), b"base\n").unwrap();
        let busy = TreeLock::default();
        let opts = git::Options { host: "a".into(), stamp: "2026-11-14 1200".into(), ..Default::default() };
        gitsync::sync(&git, &a, &opts, &busy).unwrap();

        let mut app = app_on(&b);
        app.start_sync();
        wait(&mut app);
        assert!(matches!(&app.sync.last, Some((_, Ok(_)))), "{:?}", app.sync.last);
        app.open(Path::new("Clean.md"), false);
        app.open(Path::new("Busy.md"), true);
        assert_eq!(app.notes[Path::new("Clean.md")].text, "base\n");

        // the other machine changes both notes
        crate::fsutil::write_atomic(&a.join("Clean.md"), b"remote clean\n").unwrap();
        crate::fsutil::write_atomic(&a.join("Busy.md"), b"remote busy\n").unwrap();
        gitsync::sync(&git, &a, &opts, &busy).unwrap();

        // a sync whose result arrives while "Busy.md" has unsaved edits
        let rep = gitsync::sync(&git, &b, &opts, &busy).unwrap();
        let doc = app.notes.get_mut(Path::new("Busy.md")).unwrap();
        doc.text = "typed during the sync\n".into();
        doc.dirty = true;
        app.after_sync(&b, Ok(rep));

        assert_eq!(app.notes[Path::new("Clean.md")].text, "remote clean\n");
        assert_eq!(app.notes[Path::new("Busy.md")].text, "remote busy\n");
        assert!(!app.notes[Path::new("Busy.md")].dirty);
        assert_eq!(crate::fsutil::read_to_string(b.join("Busy.md")).unwrap(), "remote busy\n");
        let copies: Vec<_> = std::fs::read_dir(&b).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with("Busy (conflict ")).collect();
        assert_eq!(copies.len(), 1, "{copies:?}");
        assert_eq!(crate::fsutil::read_to_string(b.join(&copies[0])).unwrap(), "typed during the sync\n");
        assert!(app.toasts.iter().any(|(t, _)| t.contains("both versions kept")), "{:?}", app.toasts);
        assert!(matches!(app.tabbar.tabs[app.tabbar.active].view, View::Note(_)));

        // the copy reaches the other machine with the next sync
        app.start_sync();
        wait(&mut app);
        gitsync::sync(&git, &a, &opts, &busy).unwrap();
        assert_eq!(crate::fsutil::read_to_string(a.join(&copies[0])).unwrap(), "typed during the sync\n");
    }

    // spec: SYNC-124, SYNC-128
    #[test]
    fn the_exit_takes_the_lock_of_the_files_so_that_no_merge_starts_and_gives_up_on_one_that_still_runs() {
        let tree = TreeLock::default();
        // nothing runs: the lock is taken at once and kept (the guard of `exit_hold`)
        let held = hold_tree_at_exit(&tree, Duration::ZERO).expect("a free lock is taken");
        assert!(tree.try_hold().is_none(), "the lock is held");
        // a sync job that is about to merge finds it taken (it waits, `TreeLock::hold`, for as long as the process lives)
        assert!(tree.hold_for(Duration::ZERO).is_none(), "no merge can start");
        drop(held);
        // a merge that still runs when the wait is over: the exit goes on without the lock (the next start undoes what is left)
        let running = tree.hold();
        assert!(hold_tree_at_exit(&tree, Duration::ZERO).is_none());
        drop(running);
        assert!(hold_tree_at_exit(&tree, Duration::ZERO).is_some(), "and once the merge is done the lock is free again");
    }

    // spec: SYNC-123, SYNC-014
    #[test]
    fn a_sync_that_fails_after_the_merge_still_brings_the_buffers_in_line_and_says_what_came_in() {
        let root = test_dir::TestDir::new("app-sync-failed");
        let git = hermetic();
        let remote = root.join("remote.git");
        std::fs::create_dir_all(&remote).unwrap();
        assert!(std::process::Command::new("git").args(["init", "--quiet", "--bare"]).arg(&remote).envs(git.env.iter().cloned()).status().unwrap().success());
        let (a, b) = (root.join("a"), root.join("b"));
        for v in [&a, &b] {
            std::fs::create_dir_all(v).unwrap();
            gitsync::connect(crate::git::TreeGuard::shared_test(), &git, v, remote.to_str().unwrap()).unwrap();
        }
        crate::fsutil::write_atomic(&a.join("Clean.md"), b"base\n").unwrap();
        let busy = TreeLock::default();
        let opts = git::Options { host: "a".into(), stamp: "2026-11-14 1200".into(), ..Default::default() };
        gitsync::sync(&git, &a, &opts, &busy).unwrap();
        let mut app = app_on(&b);
        app.start_sync();
        wait(&mut app);
        app.open(Path::new("Clean.md"), false);
        crate::fsutil::write_atomic(&a.join("Clean.md"), b"remote clean\n").unwrap();
        gitsync::sync(&git, &a, &opts, &busy).unwrap();
        let rep = gitsync::sync(&git, &b, &opts, &busy).unwrap();
        // the push after the merge failed: the report comes back with the error
        // (the line to undo: the `take_in` call in the error branch of `after_sync`)
        app.after_sync(&b, Err(gitsync::SyncFailure { error: "git push: the remote said no".into(), report: Box::new(rep) }));
        assert_eq!(app.notes[Path::new("Clean.md")].text, "remote clean\n", "the buffer follows the file the merge changed");
        assert!(matches!(&app.sync.last, Some((_, Err(e))) if e.contains("the remote said no")), "{:?}", app.sync.last);
        assert!(app.toasts.iter().any(|(t, _)| t.contains("1 file(s) updated from the remote")), "{:?}", app.toasts);
    }

    // spec: DATA-003, SYNC-013
    #[test]
    fn a_pull_under_unsaved_edits_gives_a_conflict_copy_even_if_autosave_comes_first() {
        let root = test_dir::TestDir::new("app-sync-pull");
        let git = hermetic();
        let remote = root.join("remote.git");
        std::fs::create_dir_all(&remote).unwrap();
        assert!(std::process::Command::new("git").args(["init", "--quiet", "--bare"]).arg(&remote).envs(git.env.iter().cloned()).status().unwrap().success());
        let (a, b) = (root.join("a"), root.join("b"));
        for v in [&a, &b] {
            std::fs::create_dir_all(v).unwrap();
            gitsync::connect(crate::git::TreeGuard::shared_test(), &git, v, remote.to_str().unwrap()).unwrap();
        }
        crate::fsutil::write_atomic(&a.join("N.md"), b"base\n").unwrap();
        let busy = TreeLock::default();
        let opts = git::Options { host: "a".into(), stamp: "2026-11-14 1200".into(), ..Default::default() };
        gitsync::sync(&git, &a, &opts, &busy).unwrap();
        let mut app = app_on(&b);
        app.start_sync();
        wait(&mut app);
        app.open(Path::new("N.md"), false);
        crate::fsutil::write_atomic(&a.join("N.md"), b"remote edit\n").unwrap();
        gitsync::sync(&git, &a, &opts, &busy).unwrap();

        // typing, then the pull lands in the folder (the sync result is not collected yet) and
        // the autosave of the buffer runs first
        let doc = app.notes.get_mut(Path::new("N.md")).unwrap();
        doc.text = "typed edit\n".into();
        doc.dirty = true;
        doc.last_edit = Instant::now() - Duration::from_secs(5);
        let rep = gitsync::sync(&git, &b, &opts, &busy).unwrap();
        app.autosave();
        assert_eq!(crate::fsutil::read_to_string(b.join("N.md")).unwrap(), "remote edit\n", "the pulled file is not overwritten");
        let copies: Vec<_> = std::fs::read_dir(&b).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with("N (conflict ")).collect();
        assert_eq!(copies.len(), 1, "{copies:?}");
        assert_eq!(crate::fsutil::read_to_string(b.join(&copies[0])).unwrap(), "typed edit\n");
        // the result is collected afterwards: no second copy, the buffer shows the pulled text
        app.after_sync(&b, Ok(rep));
        assert_eq!(app.notes[Path::new("N.md")].text, "remote edit\n");
        let copies: Vec<_> = std::fs::read_dir(&b).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with("N (conflict ")).collect();
        assert_eq!(copies.len(), 1, "{copies:?}");
    }

    /// The vault `a` with a note that was synced, and the window on the vault `b` of the same remote.
    fn two_devices(root: &Path) -> (Git, PathBuf, PathBuf, ShaleApp) {
        let git = hermetic();
        let remote = root.join("remote.git");
        std::fs::create_dir_all(&remote).unwrap();
        assert!(std::process::Command::new("git").args(["init", "--quiet", "--bare"]).arg(&remote).envs(git.env.iter().cloned()).status().unwrap().success());
        let (a, b) = (root.join("a"), root.join("b"));
        for v in [&a, &b] {
            std::fs::create_dir_all(v).unwrap();
            gitsync::connect(crate::git::TreeGuard::shared_test(), &git, v, remote.to_str().unwrap()).unwrap();
        }
        crate::fsutil::write_atomic(&a.join("N.md"), b"base\n").unwrap();
        sync_other(&git, &a);
        let app = app_on(&b);
        (git, a, b, app)
    }

    fn sync_other(git: &Git, vault: &Path) {
        let opts = git::Options { host: "a".into(), stamp: "2026-11-14 1200".into(), ..Default::default() };
        gitsync::sync(git, vault, &opts, &TreeLock::default()).unwrap();
    }

    /// How often the window's sync scans the vault.
    fn scans_of_a_sync(app: &mut ShaleApp) -> usize {
        let before = crate::vault::RESCANS.with(std::cell::Cell::get);
        app.start_sync();
        wait(app);
        crate::vault::RESCANS.with(std::cell::Cell::get) - before
    }

    // spec: PERF-086
    #[test]
    fn perf_086_a_sync_that_brings_nothing_scans_nothing_and_one_that_changes_a_file_scans() {
        let root = test_dir::TestDir::new("sync-scan");
        let (git, a, b, mut app) = two_devices(&root);
        assert!(scans_of_a_sync(&mut app) > 0, "a note came in");
        assert_eq!(scans_of_a_sync(&mut app), 0, "nothing came in");
        crate::fsutil::write_atomic(&b.join("Own.md"), b"b\n").unwrap();
        assert_eq!(scans_of_a_sync(&mut app), 0, "its own note only goes out");
        sync_other(&git, &a);
        crate::fsutil::write_atomic(&a.join("N.md"), b"remote edit\n").unwrap();
        sync_other(&git, &a);
        assert!(scans_of_a_sync(&mut app) > 0, "a changed note");
        std::fs::remove_file(a.join("N.md")).unwrap();
        sync_other(&git, &a);
        assert!(scans_of_a_sync(&mut app) > 0, "a deleted note");
        assert!(!b.join("N.md").exists());
        crate::fsutil::write_atomic(&a.join("A.md"), b"a\n").unwrap();
        sync_other(&git, &a);
        crate::fsutil::write_atomic(&b.join("B.md"), b"b\n").unwrap();
        assert!(scans_of_a_sync(&mut app) > 0, "a merge");
        assert!(b.join("A.md").exists());
        assert_eq!(scans_of_a_sync(&mut app), 0);
    }

    // spec: PERF-086
    #[test]
    fn perf_086_after_a_failed_sync_or_a_commit_from_elsewhere_the_next_one_scans() {
        let root = test_dir::TestDir::new("sync-scan-doubt");
        let (git, _, b, mut app) = two_devices(&root);
        scans_of_a_sync(&mut app);
        assert_eq!(scans_of_a_sync(&mut app), 0);
        app.after_sync(&b, Err(SyncFailure::from("broken")));
        assert!(scans_of_a_sync(&mut app) > 0, "after a failure");
        assert_eq!(scans_of_a_sync(&mut app), 0);
        // another computer on a shared folder, or a command, synced or committed in between
        let commit = ["-c", "user.name=t", "-c", "user.email=t@example.org", "commit", "--allow-empty", "--quiet", "-m", "elsewhere"];
        assert!(std::process::Command::new("git").args(commit).current_dir(&b).envs(git.env.iter().cloned()).status().unwrap().success());
        assert!(scans_of_a_sync(&mut app) > 0, "HEAD moved");
    }

    /// Headless frames of the settings section (like the calendar dialog tests).
    struct H {
        ctx: egui::Context,
        t: f64,
    }

    impl H {
        fn frame(&mut self, app: &mut ShaleApp, events: Vec<egui::Event>) -> bool {
            self.t += 0.05;
            let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 900.0))), time: Some(self.t), events, ..Default::default() };
            let mut changed = false;
            let mut out = self.ctx.run_ui(raw, |ui| {
                egui::CentralPanel::default().show(ui, |ui| changed = app.sync_settings_ui(ui));
            });
            out.textures_delta.clear();
            changed
        }

        /// Every text a frame of the page paints.
        fn texts(&mut self, app: &mut ShaleApp) -> Vec<String> {
            fn collect(shape: &egui::Shape, out: &mut Vec<String>) {
                match shape {
                    egui::Shape::Text(t) => out.push(t.galley.text().to_string()),
                    egui::Shape::Vec(v) => v.iter().for_each(|s| collect(s, out)),
                    _ => {}
                }
            }
            self.frame(app, vec![]);
            self.t += 0.05;
            let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 900.0))), time: Some(self.t), ..Default::default() };
            let out = self.ctx.run_ui(raw, |ui| {
                egui::CentralPanel::default().show(ui, |ui| app.sync_settings_ui(ui));
            });
            let mut texts = vec![];
            out.shapes.iter().for_each(|c| collect(&c.shape, &mut texts));
            texts
        }

        /// Frames until the page has its final layout (#659). The first frame starts the look for
        /// git and for where the vault is; when they end, the lines above the buttons change
        /// (the spinner row becomes the detection lines), so a click at a rect of an earlier frame
        /// misses the button, and only on a loaded machine. A job's task ends before its result is
        /// sent: once no job is left, one frame takes the results and the next lays them out.
        fn settle(&mut self, app: &mut ShaleApp) {
            let end = Instant::now() + test_dir::HANG_GUARD;
            loop {
                self.frame(app, vec![]);
                let jobs = [&crate::git::install_ui::GIT_DETECT, &crate::git::install_ui::GIT_CHECK, &crate::gitsync::wizard::VAULT_PLACE];
                if !jobs.iter().any(|k| app.busy.is_running(k)) {
                    let before = app.sync.rects.clone();
                    self.frame(app, vec![]);
                    if app.sync.rects == before {
                        return;
                    }
                }
                assert!(Instant::now() < end, "the page did not settle");
                std::thread::sleep(Duration::from_millis(10));
            }
        }

        fn click(&mut self, app: &mut ShaleApp, key: &str) -> bool {
            let p = app.sync.rects.iter().find(|r| r.0 == key).unwrap_or_else(|| panic!("no {key}: {:?}", app.sync.rects)).1.center();
            let b = |pressed| egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
            let mut changed = self.frame(app, vec![egui::Event::PointerMoved(p)]);
            changed |= self.frame(app, vec![b(true)]);
            changed |= self.frame(app, vec![b(false)]);
            changed | self.frame(app, vec![])
        }

        fn typ(&mut self, app: &mut ShaleApp, key: &str, text: &str) -> bool {
            let mut changed = self.click(app, key);
            changed |= self.frame(app, vec![egui::Event::Text(text.into())]);
            changed | self.frame(app, vec![])
        }
    }

    // spec: SYNC-004, SYNC-014, SYNC-015, SYNC-047, SYNC-089, ZAM-011
    #[test]
    fn settings_connect_a_remote_and_change_the_sync_settings() {
        let root = test_dir::TestDir::new("app-sync-ui");
        let git = hermetic();
        let remote = root.join("remote.git");
        std::fs::create_dir_all(&remote).unwrap();
        assert!(std::process::Command::new("git").args(["init", "--quiet", "--bare"]).arg(&remote).envs(git.env.iter().cloned()).status().unwrap().success());
        let v = root.join("vault");
        std::fs::create_dir_all(&v).unwrap();
        crate::fsutil::write_atomic(&v.join("Note.md"), b"hi\n").unwrap();
        // an address book: Shale's rules for personal data are put in when sync is turned on (SYNC-089, ZAM-011)
        std::fs::create_dir_all(v.join("Adressbuch")).unwrap();
        crate::fsutil::write_atomic(&v.join("Adressbuch/Max.md"), b"Max\n").unwrap();
        let mut app = app_on(&v);
        let mut h = H { ctx: egui::Context::default(), t: 0.0 };
        // the page has its final layout before the first click (#680, as #659): the look for git ends
        // after the first frame and changes the lines above the buttons, on a loaded machine late
        h.settle(&mut app);
        assert!(!app.sync.rects.iter().any(|r| r.0 == "enabled"), "no sync settings before there is a repository");
        assert!(app.sync.rects.iter().any(|r| r.0 == "turn-on") && !app.sync.rects.iter().any(|r| r.0 == "url"), "the wizard is the way in, the address field is under Advanced");
        h.click(&mut app, "advanced");
        h.typ(&mut app, "url", remote.to_str().unwrap());
        h.click(&mut app, "connect");
        assert!(git::is_repo(&v));
        assert_eq!(git::remote_url(&git, &v).as_deref(), remote.to_str());
        wait(&mut app);
        assert!(matches!(&app.sync.last, Some((_, Ok(s))) if s.contains("up to date")), "{:?}", app.sync.last);
        let o = std::process::Command::new("git").arg("-C").arg(&remote).args(["show", "main:Note.md"]).envs(git.env.iter().cloned()).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&o.stdout), "hi\n");
        assert!(std::fs::read_to_string(v.join(".gitignore")).unwrap().contains("/Adressbuch/\n"), "the rules are in the vault's .gitignore");
        let o = std::process::Command::new("git").arg("-C").arg(&remote).args(["ls-tree", "-r", "--name-only", "main"]).envs(git.env.iter().cloned()).output().unwrap();
        assert!(!String::from_utf8_lossy(&o.stdout).contains("Adressbuch"), "the address book stays on this computer: {}", String::from_utf8_lossy(&o.stdout));

        h.settle(&mut app);
        assert!(h.click(&mut app, "enabled"));
        assert!(!app.vdata.settings.sync.enabled);
        assert!(h.typ(&mut app, "prefix", "[n] "));
        assert_eq!(app.vdata.settings.sync.commit_prefix, "[n] ");
        crate::fsutil::write_atomic(&v.join("Note.md"), b"changed\n").unwrap();
        h.click(&mut app, "sync-now");
        wait(&mut app);
        let o = std::process::Command::new("git").arg("-C").arg(&remote).args(["log", "-1", "--format=%s", "main"]).envs(git.env.iter().cloned()).output().unwrap();
        assert!(String::from_utf8_lossy(&o.stdout).starts_with("[n] Sync from "), "{}", String::from_utf8_lossy(&o.stdout));
    }

    // spec: SYNC-014
    #[test]
    fn sync_014_a_failed_sync_shows_gits_error_in_the_settings_and_once_as_a_message_and_a_good_one_shows_its_time() {
        let root = test_dir::TestDir::new("app-sync-result");
        let git = hermetic();
        let remote = root.join("remote.git");
        std::fs::create_dir_all(&remote).unwrap();
        assert!(std::process::Command::new("git").args(["init", "--quiet", "--bare"]).arg(&remote).envs(git.env.iter().cloned()).status().unwrap().success());
        let v = root.join("vault");
        std::fs::create_dir_all(&v).unwrap();
        gitsync::connect(crate::git::TreeGuard::shared_test(), &git, &v, remote.to_str().unwrap()).unwrap();
        crate::fsutil::write_atomic(&v.join("Note.md"), b"hi\n").unwrap();
        let mut app = app_on(&v);
        let mut h = H { ctx: egui::Context::default(), t: 0.0 };
        let has = |texts: &[String], part: &str| texts.iter().any(|t| t.contains(part));

        app.after_sync(&v, Err("git push: remote said no".into()));
        let texts = h.texts(&mut app);
        assert!(has(&texts, "failed: git push: remote said no"), "{texts:?}");
        assert_eq!(app.toasts.iter().filter(|(t, _)| t.contains("Git sync failed: git push: remote said no")).count(), 1, "{:?}", app.toasts);
        // the same error again: shown in the settings, not announced again
        app.after_sync(&v, Err("git push: remote said no".into()));
        assert_eq!(app.toasts.iter().filter(|(t, _)| t.contains("Git sync failed")).count(), 1, "{:?}", app.toasts);
        // another error is announced
        app.after_sync(&v, Err("git fetch: no network".into()));
        assert_eq!(app.toasts.iter().filter(|(t, _)| t.contains("Git sync failed")).count(), 2, "{:?}", app.toasts);

        // a good sync replaces the error with its time and what it did
        app.start_sync();
        wait(&mut app);
        let texts = h.texts(&mut app);
        assert!(has(&texts, "Last sync ") && has(&texts, "up to date with the remote") && !has(&texts, "failed"), "{texts:?}");
    }

    // spec: SYNC-264
    #[test]
    fn sync_264_the_settings_name_a_drive_that_is_away_and_its_button_says_that_it_is_meant_to_go() {
        let root = test_dir::TestDir::new("app-sync-drive");
        let git = hermetic();
        let remote = root.join("remote.git");
        std::fs::create_dir_all(&remote).unwrap();
        assert!(std::process::Command::new("git").args(["init", "--quiet", "--bare"]).arg(&remote).envs(git.env.iter().cloned()).status().unwrap().success());
        let v = root.join("vault");
        std::fs::create_dir_all(v.join("Media")).unwrap();
        gitsync::connect(crate::git::TreeGuard::shared_test(), &git, &v, remote.to_str().unwrap()).unwrap();
        crate::fsutil::write_atomic(&v.join("Media/a.md"), b"a\n").unwrap();
        crate::git::drives::testing::mount(&v.join("Media"));
        let mut app = app_on(&v);
        let mut h = H { ctx: egui::Context::default(), t: 0.0 };
        app.start_sync();
        wait(&mut app);
        assert!(app.sync.away.is_empty() && matches!(app.sync.last, Some((_, Ok(_)))), "{:?}", app.sync.last);
        // the drive goes
        crate::git::drives::testing::unmount(&v.join("Media"));
        std::fs::remove_file(v.join("Media/a.md")).unwrap();
        app.start_sync();
        wait(&mut app);
        assert_eq!(app.sync.away, [PathBuf::from("Media")]);
        assert!(h.texts(&mut app).iter().any(|t| t.contains("The folder \"Media\" is a drive or share of its own and is away")));
        let remote_has = || !git.ok(&remote, &["ls-tree", "main", "Media/a.md"].map(std::ffi::OsStr::new)).unwrap().stdout.is_empty();
        assert!(remote_has(), "nothing was pushed");
        h.settle(&mut app);
        h.click(&mut app, "drive-goes");
        wait(&mut app);
        assert!(app.sync.away.is_empty() && !remote_has(), "{:?}", app.sync.last);
    }

    // spec: SYNC-264
    // the break: leave out the `away` of a vault without a repository in `remote_and_drives_ui`: its site waits for the drive and nothing can say that it is meant to go
    #[test]
    fn sync_264_a_vault_that_does_not_sync_has_the_button_too_and_it_starts_no_sync() {
        let root = test_dir::TestDir::new("app-drive-no-sync");
        let v = root.join("vault");
        let media = v.join("Media");
        std::fs::create_dir_all(&media).unwrap();
        crate::fsutil::write_atomic(&media.join("a.md"), b"a\n").unwrap();
        crate::git::drives::testing::mount(&media);
        crate::git::drives::note_listed(&v, || Ok(b"Media/a.md\0".to_vec())).unwrap();
        crate::git::drives::testing::unmount(&media);
        let mut app = app_on(&v);
        let mut h = H { ctx: egui::Context::default(), t: 0.0 };
        assert!(h.texts(&mut app).iter().any(|t| t.contains("The folder \"Media\" is a drive or share of its own and is away. Nothing is published")));
        h.settle(&mut app);
        h.click(&mut app, "drive-goes");
        assert!(!app.sync.running() && app.sync.last.is_none(), "{:?}", app.sync.last);
        assert_eq!(crate::git::drives::away(&v).unwrap(), Vec::<PathBuf>::new());
        assert!(media.join("a.md").exists());
    }

    // spec: SYNC-250, SEC-105
    #[test]
    fn sync_250_the_same_lfs_refusal_is_told_once_by_the_sync_and_the_download() {
        let root = test_dir::TestDir::new("app-sync-lfs-told");
        let v = root.join("vault");
        std::fs::create_dir_all(&v).unwrap();
        let mut app = app_on(&v);
        let told = |app: &ShaleApp, part: &str| app.toasts.iter().filter(|(t, _)| t.contains(part)).count();
        let refusal = "“a.mp3” was not uploaded, so nothing was pushed: 192.168.1.5 is not the server itself";
        for _ in 0..2 {
            app.after_sync(&v, Err(refusal.into()));
            app.whole_pull_ended(Err(refusal.into()));
        }
        assert_eq!((told(&app, "Git sync failed"), told(&app, "Downloading the LFS files failed")), (1, 1), "{:?}", app.toasts);
        // another problem is told, and the old one again after a success
        app.whole_pull_ended(Err("another".into()));
        app.whole_pull_ended(Ok(()));
        app.whole_pull_ended(Err("another".into()));
        assert_eq!(told(&app, "Downloading the LFS files failed"), 3, "{:?}", app.toasts);
    }

    // spec: JOB-011
    #[test]
    fn job_011_a_running_sync_is_a_task_the_button_waits_for_that_cannot_stop_and_that_ends_with_the_sync() {
        let root = test_dir::TestDir::new("app-sync-task");
        let mut git = hermetic();
        let remote = root.join("remote.git");
        std::fs::create_dir_all(&remote).unwrap();
        assert!(std::process::Command::new("git").args(["init", "--quiet", "--bare"]).arg(&remote).envs(git.env.iter().cloned()).status().unwrap().success());
        let v = root.join("vault");
        std::fs::create_dir_all(&v).unwrap();
        gitsync::connect(crate::git::TreeGuard::shared_test(), &git, &v, remote.to_str().unwrap()).unwrap();
        // the commit of the sync waits in a hook until the test opens the gate, so the sync runs as long as the test wants
        let hooks = root.join("hooks");
        std::fs::create_dir_all(&hooks).unwrap();
        let hook = hooks.join("pre-commit");
        std::fs::write(&hook, "#!/bin/sh\nwhile [ ! -e .git/shale-test-gate ]; do sleep 0.05; done\n").unwrap();
        #[cfg(unix)]
        std::fs::set_permissions(&hook, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        git.env.retain(|(k, _)| k != "GIT_CONFIG_COUNT");
        git.env.extend([("GIT_CONFIG_COUNT", "2"), ("GIT_CONFIG_KEY_1", "core.hooksPath"), ("GIT_CONFIG_VALUE_1", hooks.to_str().unwrap())].map(|(k, v)| (OsString::from(k), OsString::from(v))));
        crate::fsutil::write_atomic(&v.join("Note.md"), b"hi\n").unwrap();

        let mut app = app_on(&v);
        app.sync.git = git;
        let mut h = H { ctx: egui::Context::default(), t: 0.0 };
        h.settle(&mut app);
        assert!(app.busy.list().is_empty());
        h.click(&mut app, "sync-now");
        let task = app.busy.info(&GIT_SYNC).expect("the running sync is listed");
        assert_eq!((task.label.as_str(), task.cancellable), ("Syncing with git…", false), "a sync is not stopped half way");
        assert!(app.sync.running());
        // no second sync from the button, from a key or from the timer
        assert!(!app.start_sync_with(app.sync.git.clone()));
        h.click(&mut app, "sync-now");
        assert_eq!(app.busy.list().len(), 1);
        std::fs::write(v.join(".git/shale-test-gate"), "").unwrap();
        wait(&mut app);
        assert!(app.busy.list().is_empty(), "the task ends with the sync");
        assert!(matches!(&app.sync.last, Some((_, Ok(_)))), "{:?}", app.sync.last);
        let o = std::process::Command::new("git").arg("-C").arg(&remote).args(["show", "main:Note.md"]).envs(app.sync.git.env.iter().cloned()).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&o.stdout), "hi\n", "the sync did its work");
    }

    // spec: SYNC-013
    #[test]
    fn autosave_waits_while_the_sync_changes_files() {
        let root = test_dir::TestDir::new("app-sync-busy");
        crate::fsutil::write_atomic(&root.join("N.md"), b"disk\n").unwrap();
        let mut app = app_on(&root);
        app.open(Path::new("N.md"), false);
        let doc = app.notes.get_mut(Path::new("N.md")).unwrap();
        doc.text = "edited\n".into();
        doc.dirty = true;
        doc.last_edit = Instant::now() - Duration::from_secs(5);
        let guard = app.sync.tree.try_hold().unwrap();
        app.autosave();
        assert_eq!(crate::fsutil::read_to_string(root.join("N.md")).unwrap(), "disk\n");
        assert!(app.notes[Path::new("N.md")].dirty);
        drop(guard);
        app.autosave();
        assert_eq!(crate::note_props::unstamped(&crate::fsutil::read_to_string(root.join("N.md")).unwrap()), "edited\n");
    }

    // spec: SYNC-013
    #[test]
    fn autosave_skips_while_another_thread_holds_the_tree_and_saves_after_it_lets_go() {
        let root = test_dir::TestDir::new("app-sync-lock");
        crate::fsutil::write_atomic(&root.join("N.md"), b"disk\n").unwrap();
        let mut app = app_on(&root);
        app.open(Path::new("N.md"), false);
        let doc = app.notes.get_mut(Path::new("N.md")).unwrap();
        doc.text = "edited\n".into();
        doc.dirty = true;
        doc.last_edit = Instant::now() - Duration::from_secs(5);
        let lock = app.sync.tree.clone();
        let (held_tx, held_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let job = std::thread::spawn(move || {
            let _g = lock.hold();
            held_tx.send(()).unwrap();
            let _ = release_rx.recv();
        });
        held_rx.recv().unwrap();
        app.autosave();
        assert_eq!(crate::fsutil::read_to_string(root.join("N.md")).unwrap(), "disk\n");
        assert!(app.notes[Path::new("N.md")].dirty);
        release_tx.send(()).unwrap();
        job.join().unwrap();
        app.autosave();
        assert_eq!(crate::note_props::unstamped(&crate::fsutil::read_to_string(root.join("N.md")).unwrap()), "edited\n");
        assert!(!app.notes[Path::new("N.md")].dirty);
    }

    // spec: CLI-013
    #[test]
    fn cli_013_the_windows_sync_converts_its_vault_lock_and_gives_it_back() {
        use crate::vault_lock::VaultLock;
        let root = test_dir::TestDir::new("app-sync-vault-lock");
        let git = hermetic();
        let remote = root.join("remote.git");
        std::fs::create_dir_all(&remote).unwrap();
        assert!(std::process::Command::new("git").args(["init", "--quiet", "--bare"]).arg(&remote).envs(git.env.iter().cloned()).status().unwrap().success());
        let v = root.join("vault");
        std::fs::create_dir_all(&v).unwrap();
        gitsync::connect(crate::git::TreeGuard::shared_test(), &git, &v, remote.to_str().unwrap()).unwrap();
        let data = root.join("data");
        let mut app = app_on(&v);
        app.vault_lock = Some(VaultLock::acquire(&data, &v, true, None).unwrap().unwrap());
        app.start_sync();
        assert!(app.sync.running());
        wait(&mut app);
        assert!(matches!(&app.sync.last, Some((_, Ok(_)))), "the sync worked: {:?}", app.sync.last);
        // the window holds its lock shared again: no exclusive lock for a command, a shared one for anyone
        assert!(VaultLock::acquire(&data, &v, false, None).unwrap().is_none());
        assert!(VaultLock::acquire(&data, &v, true, None).unwrap().is_some());
        // another holder of the vault (a second open of the lock file) is in the way: the sync says so and changes nothing
        let other = VaultLock::acquire(&data, &v, true, None).unwrap().unwrap();
        app.sync.last = None;
        app.sync.last_start = None;
        app.start_sync();
        wait(&mut app);
        let Some((_, Err(why))) = &app.sync.last else { panic!("the sync must not run: {:?}", app.sync.last) };
        assert!(why.contains("Another Shale command holds this vault"), "{why}");
        drop(other);
    }

    // spec: SYNC-013
    #[test]
    fn a_panic_inside_the_sync_does_not_keep_the_tree_locked() {
        let lock = TreeLock::default();
        let l2 = lock.clone();
        let _ = std::thread::spawn(move || {
            let _g = l2.hold();
            panic!("the job failed");
        })
        .join();
        assert!(lock.try_hold().is_some());
        let g = lock.try_hold().unwrap();
        assert!(lock.try_hold().is_none());
        assert!(lock.hold_for(Duration::from_millis(20)).is_none());
        drop(g);
        assert!(lock.hold_for(Duration::from_millis(20)).is_some());
    }

    // spec: CFG-005, CFG-006, SYNC-015
    #[test]
    fn vault_settings_and_state_live_in_the_vault() {
        let root = test_dir::TestDir::new("app-vdata");
        crate::fsutil::write_atomic(&root.join("One.md"), b"1\n").unwrap();
        std::fs::create_dir_all(root.join(".shale")).unwrap();
        crate::fsutil::write_atomic(&root.join(".shale/settings.json"), br#"{"version": 1, "people_dir": "Kontakte", "sync": {"interval_minutes": 2}}"#).unwrap();
        crate::fsutil::write_atomic(&root.join(".shale/state.json"), br#"{"version": 1, "open_files": ["One.md"], "last_import_folder": "Inbox"}"#).unwrap();
        let mut app = app_on(&root);
        assert_eq!(app.vdata.settings.people_dir, "Kontakte");
        assert_eq!(app.vdata.settings.sync.interval(), Duration::from_secs(120));
        assert_eq!(app.current_path().as_deref(), Some(Path::new("One.md")));
        assert_eq!(app.vdata.state.last_import_folder, "Inbox");
        app.vdata.state.recent_tags = vec!["t".into()];
        app.save_vault_state().unwrap();
        let text = crate::fsutil::read_to_string(root.join(".shale/state.json")).unwrap();
        assert!(text.contains("\"t\""), "{text}");
    }

    // spec: SYNC-016
    #[test]
    fn the_settings_say_that_git_lfs_is_missing_and_offer_nothing() {
        let root = test_dir::TestDir::new("app-lfs-missing");
        crate::fsutil::write_atomic(&root.join("Note.md"), b"hi\n").unwrap();
        let git = hermetic();
        assert!(std::process::Command::new("git").arg("-C").arg(&root).args(["init", "--quiet"]).envs(git.env.iter().cloned()).status().unwrap().success());
        git::known::trust(&root).unwrap();
        let mut app = app_on(&root);
        let mut h = H { ctx: egui::Context::default(), t: 0.0 };
        h.frame(&mut app, vec![]);
        assert_eq!(app.sync.lfs, lfs::Status::default());
        assert!(app.sync.rects.iter().any(|r| r.0 == "enabled"), "the other sync settings are there");
        assert!(!app.sync.rects.iter().any(|r| r.0 == "lfs-setup"), "{:?}", app.sync.rects);
    }

    // spec: SYNC-016, SYNC-017, SYNC-018
    #[test]
    fn the_button_stores_media_with_git_lfs_and_the_sync_uploads_it() {
        let Some(git) = hermetic_lfs() else { return };
        let root = test_dir::TestDir::new("app-lfs");
        let remote = root.join("remote.git");
        std::fs::create_dir_all(&remote).unwrap();
        assert!(std::process::Command::new("git").args(["init", "--quiet", "--bare"]).arg(&remote).envs(git.env.iter().cloned()).status().unwrap().success());
        let v = root.join("vault");
        std::fs::create_dir_all(&v).unwrap();
        // a vault that was a repository before Shale knew about LFS, with a song in its history
        assert!(std::process::Command::new("git").arg("-C").arg(&v).args(["init", "--quiet"]).envs(git.env.iter().cloned()).status().unwrap().success());
        git::known::trust(&v).unwrap();
        crate::fsutil::write_atomic(&v.join("Song.mp3"), &[200u8; 50]).unwrap();
        gitsync::connect(crate::git::TreeGuard::shared_test(), &git, &v, remote.to_str().unwrap()).unwrap();
        let mut app = app_on(&v);
        app.sync.git = git.clone();
        app.start_sync();
        wait(&mut app);
        app.refresh_lfs();
        assert!(app.sync.lfs.version.is_some() && !app.sync.lfs.stores_media);
        let mut h = H { ctx: egui::Context::default(), t: 0.0 };
        h.settle(&mut app);
        h.click(&mut app, "lfs-setup");
        wait(&mut app);
        assert!(app.sync.lfs.stores_media, "{:?}", app.toasts);
        assert!(app.toasts.iter().any(|(t, _)| t.contains("stored with Git LFS")), "{:?}", app.toasts);
        assert!(matches!(&app.sync.last, Some((_, Ok(s))) if s.contains("up to date")), "{:?}", app.sync.last);
        h.frame(&mut app, vec![]);
        assert!(!app.sync.rects.iter().any(|r| r.0 == "lfs-setup"), "the button is gone once it is done");
        let o = std::process::Command::new("git").arg("-C").arg(&remote).args(["show", "main:Song.mp3"]).envs(git.env.iter().cloned()).output().unwrap();
        assert!(String::from_utf8_lossy(&o.stdout).starts_with("version https://git-lfs"), "the remote holds a pointer");
        assert_eq!(std::fs::read(v.join("Song.mp3")).unwrap(), vec![200u8; 50]);
    }

    // spec: SYNC-100
    #[test]
    fn sync_100_the_convert_button_counts_asks_and_moves_the_plain_pictures_and_pdfs_in_a_task() {
        let Some(git) = hermetic_lfs() else { return };
        let root = test_dir::TestDir::new("app-lfs-convert");
        let remote = root.join("remote.git");
        std::fs::create_dir_all(&remote).unwrap();
        assert!(std::process::Command::new("git").args(["init", "--quiet", "--bare"]).arg(&remote).envs(git.env.iter().cloned()).status().unwrap().success());
        let v = root.join("vault");
        std::fs::create_dir_all(&v).unwrap();
        assert!(std::process::Command::new("git").arg("-C").arg(&v).args(["init", "--quiet"]).envs(git.env.iter().cloned()).status().unwrap().success());
        git::known::trust(&v).unwrap();
        crate::fsutil::write_atomic(&v.join("Photo.png"), &[201u8; 50]).unwrap();
        crate::fsutil::write_atomic(&v.join("Plan.pdf"), &[202u8; 70]).unwrap();
        // old files, as in a vault that has been used for a while (git re-reads a file whose time is not older than its index, and the filter would store it)
        for old in ["Photo.png", "Plan.pdf"] {
            std::fs::File::options().write(true).open(v.join(old)).unwrap().set_modified(std::time::UNIX_EPOCH + Duration::from_secs(1_700_000_000)).unwrap();
        }
        gitsync::connect(crate::git::TreeGuard::shared_test(), &git, &v, remote.to_str().unwrap()).unwrap();
        let mut app = app_on(&v);
        app.sync.git = git.clone();
        app.start_sync();
        wait(&mut app);
        app.refresh_lfs();
        let mut h = H { ctx: egui::Context::default(), t: 0.0 };
        h.settle(&mut app);
        h.click(&mut app, "lfs-setup");
        wait(&mut app);
        assert!(app.sync.lfs.stores_media, "{:?}", app.toasts);
        h.frame(&mut app, vec![]);
        assert!(app.sync.rects.iter().any(|r| r.0 == "lfs-convert"), "the convert button takes the place of the setup button");
        // the button counts in a task, then asks with the count and the size
        h.click(&mut app, "lfs-convert");
        assert!(app.busy.is_running(&LFS_CONVERT), "a task of the registry");
        assert!(app.sync.lfs_job_running(), "no sync starts meanwhile");
        // collected without the dialog of the question (a frame of the whole window draws that)
        let ctx = egui::Context::default();
        let end = Instant::now() + test_dir::HANG_GUARD;
        while app.sync.convert.running() {
            assert!(Instant::now() < end, "the count did not finish");
            std::thread::sleep(Duration::from_millis(10));
            app.lfs_convert_collect(&ctx);
        }
        let ask = app.sync.convert.ask.clone().unwrap_or_else(|| panic!("the question; toasts: {:?}", app.toasts));
        assert_eq!((ask.files.len(), ask.bytes), (2, 120));
        // yes (the dialog clears the question first): one commit in a task, then the sync uploads the files
        app.sync.convert.ask = None;
        app.start_lfs_convert();
        assert!(app.busy.is_running(&LFS_CONVERT));
        wait(&mut app);
        assert!(app.toasts.iter().any(|(t, _)| t.contains("2 picture(s) and PDF(s) are stored with Git LFS now")), "{:?}", app.toasts);
        let shown = |what: &str| String::from_utf8_lossy(&std::process::Command::new("git").arg("-C").arg(&remote).args(["show", what]).envs(git.env.iter().cloned()).output().unwrap().stdout).into_owned();
        assert!(shown("main:Photo.png").starts_with("version https://git-lfs") && shown("main:Plan.pdf").starts_with("version https://git-lfs"), "the remote holds pointers");
        assert_eq!(std::fs::read(v.join("Photo.png")).unwrap(), vec![201u8; 50]);
        // nothing left: the count says so and asks nothing
        app.start_lfs_convert_count();
        wait(&mut app);
        assert!(app.sync.convert.ask.is_none() && app.toasts.iter().any(|(t, _)| t.contains("nothing to move")), "{:?}", app.toasts);
    }

    /// Frames until no download runs and none waits.
    fn wait_pulls(app: &mut ShaleApp) {
        let ctx = egui::Context::default();
        crate::ui_test_support::poll_until("the download finished", || {
            app.lfs_pull_tick(&ctx);
            app.sync.pull.is_none() && app.sync.pulls.is_empty()
        });
    }

    // spec: SYNC-020
    #[test]
    fn a_finished_sync_is_followed_by_a_pull_only_when_the_setting_is_always() {
        let root = test_dir::TestDir::new("app-lfs-always");
        crate::fsutil::write_atomic(&root.join(".gitattributes"), b"*.mp3 filter=lfs diff=lfs merge=lfs -text\n").unwrap();
        let git = hermetic();
        assert!(std::process::Command::new("git").arg("-C").arg(&root).args(["init", "--quiet"]).envs(git.env.iter().cloned()).status().unwrap().success());
        git::known::trust(&root).unwrap();
        let mut app = app_on(&root);
        // on demand, the default: nothing is pulled
        assert_eq!(app.vdata.settings.sync.lfs_download, LfsDownload::OnDemand);
        app.after_sync(&root, Ok(Report::default()));
        assert!(app.sync.pulls.is_empty() && app.sync.pull.is_none());
        // always: the pull is queued, runs in the background, and says why when it cannot (no git-lfs here)
        app.vdata.settings.sync.lfs_download = LfsDownload::Always;
        app.after_sync(&root, Ok(Report::default()));
        assert_eq!(app.sync.pulls.len(), 1);
        wait_pulls(&mut app);
        assert!(app.toasts.iter().any(|(t, _)| t.contains("Downloading the LFS files failed") && t.contains("not installed")), "{:?}", app.toasts);
        // a failed sync pulls nothing
        app.after_sync(&root, Err("offline".into()));
        assert!(app.sync.pulls.is_empty());
        // and a vault without LFS lines has nothing to pull
        std::fs::remove_file(root.join(".gitattributes")).unwrap();
        app.after_sync(&root, Ok(Report::default()));
        assert!(app.sync.pulls.is_empty());
    }

    // spec: SYNC-020
    #[test]
    fn a_download_the_player_asks_for_runs_in_the_background_and_hands_the_file_back() {
        let Some(git) = hermetic_lfs() else { return };
        let root = test_dir::TestDir::new("app-lfs-pull");
        let remote = root.join("remote.git");
        std::fs::create_dir_all(&remote).unwrap();
        assert!(std::process::Command::new("git").args(["init", "--quiet", "--bare"]).arg(&remote).envs(git.env.iter().cloned()).status().unwrap().success());
        let (a, b) = (root.join("a"), root.join("b"));
        for v in [&a, &b] {
            std::fs::create_dir_all(v).unwrap();
            gitsync::connect(crate::git::TreeGuard::shared_test(), &git, v, remote.to_str().unwrap()).unwrap();
        }
        let song = vec![77u8; 3000];
        crate::fsutil::write_atomic(&a.join("Song.mp3"), &song).unwrap();
        let opts = git::Options { host: "a".into(), stamp: "2026-11-14 1200".into(), ..Default::default() };
        gitsync::sync(&git, &a, &opts, &TreeLock::default()).unwrap();
        let mut app = app_on(&b);
        app.sync.git = git.clone();
        app.start_sync();
        wait(&mut app);
        let abs = b.join("Song.mp3");
        assert!(lfs::parse_pointer(&std::fs::read(&abs).unwrap()).is_some(), "synced as a pointer");
        // the player asks; the app downloads and tells the player
        let ctx = egui::Context::default();
        let looks = crate::media::look::Looks::of(&ctx);
        assert!(looks.wait_for(&ctx, &abs).is_some_and(|f| f.pointer.is_some()), "the look-up sees the pointer");
        app.media.toggle(&ctx, &abs, Path::new("Note.md"));
        app.media.use_silent_output();
        wait_pulls(&mut app);
        assert_eq!(std::fs::read(&abs).unwrap(), song);
        looks.forget(&abs);
        assert!(looks.wait_for(&ctx, &abs).is_some_and(|f| f.pointer.is_none()), "the look-up sees the real file");
        assert_eq!(app.media.notice(&ctx, &abs), None);
    }

    // spec: JOB-026
    #[test]
    fn job_026_the_lfs_download_queue_is_a_task_that_names_the_file_cannot_stop_and_shows_in_the_settings() {
        // the real git-lfs with its filters set up: without either a download ends at once with an error, before it ever waits for the tree lock,
        // and the task is gone before the settings are drawn (a race the test lost on a loaded machine)
        let Some(git) = hermetic_lfs() else { return };
        let root = test_dir::TestDir::new("app-lfs-task");
        assert!(std::process::Command::new("git").arg("-C").arg(&root).args(["init", "--quiet"]).envs(git.env.iter().cloned()).status().unwrap().success());
        assert!(std::process::Command::new("git").arg("-C").arg(&root).args(["lfs", "install", "--local"]).envs(git.env.iter().cloned()).output().unwrap().status.success());
        git::known::trust(&root).unwrap();
        let mut app = app_on(&root);
        app.sync.git = git;
        // the jobs of the opening (rescan, tag learner) take a while on a loaded machine, and one that has run for
        // JOB-022's time is listed and may hold the tree lock: they are waited for, so that the lists and the lock below are the download's alone (#1167)
        crate::ui_test_support::Headless::new_held().settle(&mut app);
        let ctx = egui::Context::default();
        // the download waits for the tree lock, so it runs as long as the test wants
        let guard = app.sync.tree.try_hold().expect("the lock is free");
        app.sync.pulls.push_back(Some(root.join("Song.mp3")));
        app.sync.pulls.push_back(None);
        app.lfs_pull_tick(&ctx);
        let task = app.busy.info(&LFS_DOWNLOAD).expect("the download is a task");
        assert_eq!((task.label.as_str(), task.cancellable), ("Downloading Song.mp3 from Git LFS…", false));
        assert_eq!(app.sync.pulls.len(), 1, "the other one waits behind it");
        // the settings show it with a spinner
        let mut h = H { ctx: egui::Context::default(), t: 0.0 };
        let shown = h.texts(&mut app);
        assert!(shown.iter().any(|t| t == "Downloading Song.mp3 from Git LFS…"), "{shown:?}");
        drop(guard);
        wait_pulls(&mut app);
        assert!(!app.busy.is_running(&LFS_DOWNLOAD), "no download task is left");
        // the whole vault has its own text
        let guard = app.sync.tree.try_hold().expect("the lock is free");
        app.sync.pulls.push_back(None);
        app.lfs_pull_tick(&ctx);
        assert_eq!(app.busy.info(&LFS_DOWNLOAD).map(|t| t.label), Some("Downloading the LFS files of the vault…".to_string()));
        drop(guard);
        wait_pulls(&mut app);
        // a download that finds its task still listed waits for the next frame and is not lost
        let held = app.busy.begin(LFS_DOWNLOAD, "held by the test").unwrap();
        app.sync.pulls.push_back(None);
        app.lfs_pull_tick(&ctx);
        assert!(app.sync.pull.is_none() && app.sync.pulls.len() == 1);
        drop(held);
        wait_pulls(&mut app);
        assert!(!app.busy.is_running(&LFS_DOWNLOAD));
    }
}
