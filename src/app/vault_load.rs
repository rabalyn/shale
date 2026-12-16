//! Loading a vault off the UI thread (NET-019, rabalyn/shale#513, #525): `Vault::open` reads every
//! note, which on a network share or an on-demand cloud folder takes long enough to freeze the
//! window. [`VaultLoad`] runs it on a worker thread as a task of the busy registry; the start
//! screen shows a spinner and Cancel meanwhile, and the main window appears when the vault has
//! arrived. The switch of the open vault (VAULT-037) uses the same state.

use super::vault_close::{Settled, SYNC_WAIT};
use super::ShaleApp;
use crate::actions::lock::VaultLock;
use crate::busy::{Busy, Cancel, Key, Task};
use crate::vault::Vault;
use eframe::egui;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The task of a vault being read.
pub const VAULT_OPEN: Key = Key::new("vault-open");

/// How the vault is read; a test replaces it with a slow or gated one.
type Opener = Arc<dyn Fn(&Path) -> Result<Vault, String> + Send + Sync>;

/// What happens once the vault has arrived.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum After {
    #[default]
    Nothing,
    /// `--view`: the view the command line asked for
    View(String),
    /// the user guide's vault (DEV-020): open this note of it, at this heading when there is one
    /// (SYNC-082). It is not one of the known vaults and not the vault opened last (VAULT-029).
    Guide(PathBuf, Option<String>),
}

/// What the worker brings: the vault (or why not) and the lock the window holds on it (CLI-013).
type Opened = Result<(Vault, Option<VaultLock>), String>;

/// The load that runs: for this folder.
struct Flight {
    path: PathBuf,
    // held while the load runs: the task is listed as long as the flight lives, so Cancel frees it at once
    _task: Task,
    cancel: Cancel,
    rx: Receiver<Result<Opened, String>>,
    after: After,
}

/// What a finished load brings.
pub struct Loaded {
    pub path: PathBuf,
    pub result: Result<Vault, String>,
    /// the shared lock on the vault that the window holds while it is open (CLI-013)
    pub lock: Option<VaultLock>,
    pub after: After,
}

/// The vault being read, and why the last load failed.
pub struct VaultLoad {
    flight: Option<Flight>,
    /// why the last load failed, for the start screen; cleared by the next start
    pub error: Option<String>,
    opener: Opener,
    /// the data folder whose `locks` hold the vault locks (CLI-013); none: no lock is taken
    locks: Option<PathBuf>,
    /// a vault that has arrived while the one that is open still has chat saves or buffers to be written (CHAT-581): it is kept and looked at again in the next frame,
    /// and since when
    held: Option<Loaded>,
    held_since: Option<Instant>,
}

impl Default for VaultLoad {
    fn default() -> Self {
        Self::new(None)
    }
}

impl VaultLoad {
    /// `locks`: the data folder in which the vault is locked while it is open (CLI-013).
    pub fn new(locks: Option<PathBuf>) -> Self {
        Self { flight: None, error: None, opener: Arc::new(|p| Vault::open(p).map_err(|e| e.to_string())), locks, held: None, held_since: None }
    }

    pub fn is_loading(&self) -> bool {
        self.flight.is_some() || self.held.is_some()
    }

    /// The folder being read (or the one that has arrived and waits for the open vault to be left).
    pub fn target(&self) -> Option<&Path> {
        self.flight.as_ref().map(|f| f.path.as_path()).or_else(|| self.held.as_ref().map(|h| h.path.as_path()))
    }

    /// Keep a vault that has arrived until the open one can be left (CHAT-581): `poll` gives it back in the next frame. `now`: the time of the first frame it waited.
    pub(crate) fn hold(&mut self, loaded: Loaded, now: Instant) {
        self.held_since.get_or_insert(now);
        self.held = Some(loaded);
    }

    /// Is a vault that has arrived kept until the open one can be left?
    #[cfg(test)]
    pub(crate) fn is_held(&self) -> bool {
        self.held.is_some()
    }

    /// How long a vault that has arrived has been kept.
    pub(crate) fn held_for(&self, now: Instant) -> Duration {
        self.held_since.map_or(Duration::ZERO, |s| now.saturating_duration_since(s))
    }

    /// The vault that was kept is let go of (opened, or given up).
    pub(crate) fn end_hold(&mut self) {
        self.held_since = None;
    }

    /// The name the start screen shows: the folder's name.
    pub fn name(&self) -> Option<String> {
        self.target().map(folder_name)
    }

    /// Read the vault in `path` on a worker thread. False: a load already runs.
    /// `must_exist`: the folder of a known vault is never made (VAULT-038): when it is not there the
    /// load fails.
    pub fn start(&mut self, busy: &Busy, path: &Path, after: After, must_exist: bool, ctx: Option<egui::Context>) -> bool {
        if self.flight.is_some() {
            return false;
        }
        let Some(mut task) = busy.begin(VAULT_OPEN, format!("Opening {}…", folder_name(path))) else { return false };
        let cancel = task.cancellable();
        self.error = None;
        let (open, root, locks) = (self.opener.clone(), path.to_path_buf(), self.locks.clone());
        let (labeller, wait) = (task.labeller(), cancel.clone());
        let rx = crate::jobs::spawn(
            move || {
                let lock = locks.and_then(|dir| hold_shared(&dir, &root, &labeller, &wait));
                tracing::info_span!("flow.vault_open.scan", peer = "disk").in_scope(|| if must_exist && !root.is_dir() { Err("its folder is missing".to_string()) } else { open(&root) }).map(|v| (v, lock))
            },
            move || {
                if let Some(c) = ctx {
                    c.request_repaint();
                }
            },
        );
        self.flight = Some(Flight { path: path.to_path_buf(), _task: task, cancel, rx, after });
        true
    }

    /// Take in a finished load. A load that was cancelled (here or by the indicator) is dropped:
    /// its result is ignored when it arrives.
    pub fn poll(&mut self) -> Option<Loaded> {
        if let Some(kept) = self.held.take() {
            return Some(kept);
        }
        let f = self.flight.as_ref()?;
        if f.cancel.is_cancelled() {
            self.flight = None;
            return None;
        }
        let result = match f.rx.try_recv() {
            Ok(r) => r.and_then(|r| r),
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err("the load stopped unexpectedly".to_string()),
        };
        let f = self.flight.take()?;
        let (result, lock) = match result {
            Ok((vault, lock)) => (Ok(vault), lock),
            Err(e) => (Err(e), None),
        };
        Some(Loaded { path: f.path, result, lock, after: f.after })
    }

    /// Drop the load; the start screen is usable again at once.
    pub fn cancel(&mut self) {
        // (a worker that waits for the vault lock of a sync from the command line stops waiting)
        if let Some(f) = &self.flight {
            f.cancel.cancel();
        }
        self.flight = None;
        self.held = None;
        self.held_since = None;
    }

    #[cfg(test)]
    pub(crate) fn with_locks(&mut self, data_dir: PathBuf) {
        self.locks = Some(data_dir);
    }

    #[cfg(test)]
    pub(crate) fn with_opener(&mut self, f: impl Fn(&Path) -> Result<Vault, String> + Send + Sync + 'static) {
        self.opener = Arc::new(f);
    }
}

/// The shared lock on the vault that the window holds while it is open (CLI-013). A sync from the
/// command line holds it exclusive: the task says so and waits until it is done, or `cancel`. A
/// lock that cannot be taken at all (a broken data folder) does not keep the vault from opening (NET-004).
fn hold_shared(data_dir: &Path, vault: &Path, label: &crate::busy::Labeller, cancel: &Cancel) -> Option<VaultLock> {
    match VaultLock::acquire(data_dir, vault, true, None) {
        Ok(Some(lock)) => Some(lock),
        Ok(None) => {
            label.step("waiting for a sync from the command line");
            VaultLock::acquire_until_cancelled(data_dir, vault, true, cancel).ok().flatten()
        }
        Err(_) => None,
    }
}

fn folder_name(p: &Path) -> String {
    p.file_name().map_or_else(|| p.to_string_lossy().into_owned(), |n| n.to_string_lossy().into_owned())
}

impl ShaleApp {
    /// Open a vault without freezing the window: flush the open one, then read the new one on a
    /// worker thread (NET-019). The start screen shows the progress; [`Self::vault_load_tick`]
    /// finishes the open when the vault has arrived.
    pub fn open_vault_in_background(&mut self, path: &Path, after: After) {
        // one load at a time: Cancel it first
        if self.vault_load.is_loading() {
            return;
        }
        self.chat.archive.failed = None;
        // a running sync, the updates of the group lists and the chat saves that wait end first, without freezing the window (VAULT-037, PPL-057, CHAT-581)
        if !self.leave_ready(&super::vault_close::Leave::Open(path.to_path_buf(), after.clone())) {
            return;
        }
        // a known vault's folder is never made silently (VAULT-038); that is looked at on the worker
        let must_exist = self.cfg.vaults.contains(path);
        let ctx = self.ctx.clone();
        self.vault_load.start(&self.busy, path, after, must_exist, ctx);
    }

    /// Every frame: take in a vault that has arrived and open it, or show why it did not load.
    pub(crate) fn vault_load_tick(&mut self, ctx: &egui::Context) {
        self.vault_load_step(ctx, Instant::now());
    }

    /// [`Self::vault_load_tick`] at the time `now`. A vault that has arrived while another one is open waits until the chat saves of the open one are written and its buffers
    /// are saved (`old_vault_settled`): the result is kept, not dropped, and looked at again in the next frame. It ends with a message after [`SYNC_WAIT`], or at once when
    /// something cannot be saved: the open vault stays then.
    pub(crate) fn vault_load_step(&mut self, ctx: &egui::Context, now: Instant) {
        if self.vault_load.is_loading() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        // the vault that is open is not left while updates of its group lists run or wait: they are finished first (#1431)
        if self.vault.is_some() && self.groups_pending() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
            return;
        }
        let Some(loaded) = self.vault_load.poll() else { return };
        if loaded.result.is_ok() && self.vault.is_some() {
            match self.old_vault_settled(now) {
                Settled::Yes => {}
                Settled::Wait if self.vault_load.held_for(now) < SYNC_WAIT => {
                    self.vault_load.hold(loaded, now);
                    return;
                }
                Settled::Wait => {
                    self.vault_load.end_hold();
                    self.toast(if self.archive_waits() {
                        "A chat save is still waiting, so the vault is not switched. The save stays; try again when it is done".to_string()
                    } else if self.groups_pending() {
                        crate::i18n::tr("group-leave-still-updating")
                    } else {
                        "The sync is still changing files in the vault, so it is not switched. Try again when it is done".to_string()
                    });
                    return;
                }
                Settled::No(why) => {
                    self.vault_load.end_hold();
                    self.toast(why);
                    return;
                }
            }
        }
        self.vault_load.end_hold();
        self.vault_loaded(loaded);
    }

    /// A vault has arrived and the open one, if any, is settled: open it.
    fn vault_loaded(&mut self, loaded: Loaded) {
        match loaded.result {
            Ok(v) => {
                let known = !matches!(loaded.after, After::Guide(..));
                self.finish_open_vault(&loaded.path, v, known);
                self.vault_lock = loaded.lock;
                match loaded.after {
                    After::Nothing => {}
                    After::View(v) => self.show_start_view(Some(&v)),
                    After::Guide(rel, heading) => {
                        if self.vault.as_ref().is_some_and(|v| v.file(&rel).is_some()) {
                            match heading {
                                Some(h) => self.open_link(&rel.with_extension("").to_string_lossy(), Some(h), None, false),
                                None => self.open(&rel, false),
                            }
                        }
                    }
                }
            }
            Err(e) => {
                // (with a vault open the start screen is not there to show it)
                if self.vault.is_some() {
                    self.toast(format!("Could not open “{}”: {e}. Use Locate… or Forget in the vault list.", self.cfg.vaults.label_of(&loaded.path)));
                }
                self.vault_load.error = Some(format!("Could not open vault: {e}"));
            }
        }
    }
}
