//! Loading a vault off the UI thread (NET-019, rabalyn/shale#513, #525): `Vault::open_existing` reads every
//! note, which on a network share or an on-demand cloud folder takes long enough to freeze the
//! window. [`VaultLoad`] runs it on a worker thread as a task of the busy registry; the start
//! screen shows a spinner and Cancel meanwhile, and the main window appears when the vault has
//! arrived. The switch of the open vault (VAULT-037) uses the same state.

use super::ShaleApp;
use crate::busy::{Busy, Cancel, Key, Task};
use crate::vault::place::{self, Place};
use crate::vault::Vault;
use crate::vault_lock::VaultLock;
use eframe::egui;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::Arc;
use std::time::Instant;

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
type Opened = Result<(Vault, Option<VaultLock>, Place), String>;

/// The load that runs: for this folder.
struct Flight {
    path: PathBuf,
    // held while the load runs: the task is listed as long as the flight lives, so Cancel frees it at once
    _task: Task,
    cancel: Cancel,
    rx: Receiver<Result<Opened, String>>,
    /// what the worker has sent, looked at by [`VaultLoad::arrived`] and not yet taken in
    ready: Option<Result<Opened, String>>,
    after: After,
}

/// What a finished load brings.
pub struct Loaded {
    pub path: PathBuf,
    pub result: Result<Vault, String>,
    /// the shared lock on the vault that the window holds while it is open (CLI-013)
    pub lock: Option<VaultLock>,
    /// what the worker saw of the folder, noted when the vault is taken in (DATA-050)
    pub place: Place,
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
    /// the message that the vault that has been read waits for a dialog was told for this load (#1509)
    held_told: bool,
    /// the message that the vault that has been read waits for unsaved text of the open vault was told for this load (DATA-037)
    unsaved_told: bool,
    /// the message that the vault that has been read waits for a chat save of the open vault was told for this load (CHAT-581)
    save_told: bool,
}

impl Default for VaultLoad {
    fn default() -> Self {
        Self::new(None)
    }
}

impl VaultLoad {
    /// `locks`: the data folder in which the vault is locked while it is open (CLI-013).
    pub fn new(locks: Option<PathBuf>) -> Self {
        Self { flight: None, error: None, opener: Arc::new(|p| Vault::open_chosen(p).map_err(|e| e.to_string())), locks, held_told: false, unsaved_told: false, save_told: false }
    }

    pub fn is_loading(&self) -> bool {
        self.flight.is_some()
    }

    /// The folder being read.
    pub fn target(&self) -> Option<&Path> {
        self.flight.as_ref().map(|f| f.path.as_path())
    }

    /// The name the start screen shows: the folder's name.
    pub fn name(&self) -> Option<String> {
        self.target().map(folder_name)
    }

    /// Read the vault in `path` on a worker thread. False: a load already runs.
    /// The folder of a vault is never made here (VAULT-038, DATA-050): when it is not there the load fails.
    pub fn start(&mut self, busy: &Busy, path: &Path, after: After, ctx: Option<egui::Context>) -> bool {
        if self.flight.is_some() {
            return false;
        }
        let Some(mut task) = busy.begin(VAULT_OPEN, format!("Opening {}…", folder_name(path))) else { return false };
        let cancel = task.cancellable();
        self.error = None;
        self.held_told = false;
        self.unsaved_told = false;
        self.save_told = false;
        let (open, root, locks) = (self.opener.clone(), path.to_path_buf(), self.locks.clone());
        let (labeller, wait) = (task.labeller(), cancel.clone());
        // a test folder is not removed while this load may still make it again (DEV-055)
        #[cfg(test)]
        let in_use = test_dir::in_use(path);
        let rx = crate::jobs::spawn(
            move || {
                #[cfg(test)]
                let _in_use = in_use;
                // the stored form of the path, once, here and not on the window's thread: the lock of the vault is looked up by it (SYNC-145)
                let root = crate::known_vaults::canonical(&root);
                let lock = locks.and_then(|dir| hold_shared(&dir, &root, &labeller, &wait));
                tracing::info_span!("flow.vault_open.scan", peer = "disk").in_scope(|| open(&root)).map(|v| {
                    let place = place::look(&v.root);
                    (v, lock, place)
                })
            },
            move || {
                if let Some(c) = ctx {
                    c.request_repaint();
                }
            },
        );
        self.flight = Some(Flight { path: path.to_path_buf(), _task: task, cancel, rx, ready: None, after });
        true
    }

    /// Take in a finished load. A load that was cancelled (here or by the indicator) is dropped:
    /// its result is ignored when it arrives.
    pub fn poll(&mut self) -> Option<Loaded> {
        let f = self.flight.as_mut()?;
        if f.cancel.is_cancelled() {
            self.flight = None;
            return None;
        }
        let result = match f.ready.take().map_or_else(|| f.rx.try_recv(), Ok) {
            Ok(r) => r.and_then(|r| r),
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err("the load stopped unexpectedly".to_string()),
        };
        let f = self.flight.take()?;
        let (result, lock, place) = match result {
            Ok((vault, lock, place)) => (Ok(vault), lock, place),
            Err(e) => (Err(e), None, Place::default()),
        };
        Some(Loaded { path: f.path, result, lock, place, after: f.after })
    }

    /// Has the worker brought a vault, so that [`Self::poll`] would take it in now? A load that failed is not one: it goes on to `poll` as it always did, and nothing is dropped by an
    /// error. The result is kept for `poll` (#1509: a vault that has been read can wait for a dialog).
    pub fn arrived(&mut self) -> bool {
        let Some(f) = self.flight.as_mut() else { return false };
        if f.cancel.is_cancelled() {
            return false;
        }
        if f.ready.is_none() {
            f.ready = match f.rx.try_recv() {
                Ok(r) => Some(r),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => Some(Err("the load stopped unexpectedly".to_string())),
            };
        }
        matches!(f.ready, Some(Ok(Ok(_))))
    }

    /// True the first time it is asked in a load: the message that the vault that has been read waits for a dialog is told once per load (#1509).
    pub fn tell_held_once(&mut self) -> bool {
        !std::mem::replace(&mut self.held_told, true)
    }

    /// True the first time it is asked in a load: the message that the vault that has been read waits for unsaved text is told once per load (DATA-037).
    pub fn tell_unsaved_once(&mut self) -> bool {
        !std::mem::replace(&mut self.unsaved_told, true)
    }

    /// True the first time it is asked in a load: the message that the vault that has been read waits for a chat save is told once per load (CHAT-581).
    pub fn tell_save_once(&mut self) -> bool {
        !std::mem::replace(&mut self.save_told, true)
    }

    /// Drop the load; the start screen is usable again at once.
    pub fn cancel(&mut self) {
        // (a worker that waits for the vault lock of a sync from the command line stops waiting)
        if let Some(f) = &self.flight {
            f.cancel.cancel();
        }
        self.flight = None;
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
        let ctx = self.ctx.clone();
        self.vault_load.start(&self.busy, path, after, ctx);
    }

    /// A vault that has been read must wait: the question of a close is open, a chat save of the open vault waits (`arrival_waits_for_saves`), or a buffer of the vault that is open has unsaved text (typed while the vault was read,
    /// which `leave_ready` could not have saved). The buffers are saved now when the lock of the vault's files is free (never a wait: this is a frame), and the arrival
    /// waits this frame either way, so the next one looks at the group lists again. A buffer that stays unsaved keeps the vault from being taken in; it is told once,
    /// naming the file, and the vault comes in when the buffers are clean. Cancel of the load works meanwhile (DATA-037, VAULT-037).
    fn arrival_waits_for_text(&mut self) -> bool {
        if self.close_hold.asking() {
            return true;
        }
        if self.vault.is_none() {
            return false;
        }
        // before the buffers: a chat save may land in an open one
        if self.arrival_waits_for_saves() {
            return true;
        }
        if self.dirty_buffers().is_empty() {
            return false;
        }
        // (once per load: a save that keeps failing is tried again by the autosave with its growing pauses, not every frame)
        if !self.vault_load.unsaved_told {
            if let Some(tree) = self.try_hold_sync_tree() {
                self.flush_buffers(&tree);
            }
        }
        if let Some(bad) = self.first_dirty_buffer(Path::new("")) {
            if self.vault_load.tell_unsaved_once() {
                let file = crate::vault::rel_to_string(&bad);
                let told = self.unplaced_unsaved(&bad).unwrap_or_else(|| crate::i18n::tr_args("vault-load-unsaved", &[("file", file.as_str())]));
                self.toast_note(told, bad.to_path_buf());
            }
        }
        true
    }

    /// The chat saves of the open vault when another one has been read (CHAT-581): they are tried now (never a wait in this frame), and the arrival waits while one is left,
    /// told once per load; Cancel of the load, or of the save, works meanwhile. A save that failed ends the load: the open vault stays, and the person is told why.
    fn arrival_waits_for_saves(&mut self) -> bool {
        let ctx = self.ctx.clone();
        self.archive_run(ctx.as_ref(), Instant::now());
        if let Some(why) = self.chat.archive.failed.take() {
            self.vault_load.cancel();
            self.toast(format!("A chat save failed ({why}), so the vault is not switched."));
            return true;
        }
        let Some(line) = self.chat.archive.pending.first().map(|p| p.line()) else { return false };
        if self.vault_load.tell_save_once() {
            self.toast(format!("The vault has been read, but: {line}. The vault is opened when that is done"));
        }
        true
    }

    /// Every frame: take in a vault that has arrived and open it, or show why it did not load.
    pub(crate) fn vault_load_tick(&mut self, ctx: &egui::Context) {
        self.vault_cache.poll();
        if self.vault_load.is_loading() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        if self.vault_load.arrived() {
            self.groups_compare_held();
        }
        // the vault that is open is not left while updates of its group lists run or wait: they are finished first (#1431)
        if self.vault.is_some() && self.groups_pending() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
            return;
        }
        // a vault that has been read is not taken in while a dialog holds text: taking it in drops the dialog (#1509). It is told once, and the vault is taken in
        // when the dialog is gone; Cancel of the load still works
        if self.vault_load.arrived() && self.open_dialog_text().dialog().is_some() {
            if self.vault_load.tell_held_once() {
                self.dialog_holds_load();
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
            return;
        }
        // nor while text of the open vault is unsaved, or the question of a close is open (DATA-037): what was typed during the load is saved first
        if self.vault_load.arrived() && self.arrival_waits_for_text() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
            return;
        }
        let Some(loaded) = self.vault_load.poll() else { return };
        match loaded.result {
            Ok(v) => {
                let known = !matches!(loaded.after, After::Guide(..));
                let root = v.root.clone();
                self.finish_open_vault(&loaded.path, v, known);
                place::set(&root, loaded.place);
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
                    let hint = if self.cfg.vaults.contains(&loaded.path) { " Use Locate… or Forget in the vault list." } else { "" };
                    self.toast(format!("Could not open “{}”: {e}{hint}", self.cfg.vaults.label_of(&loaded.path)));
                }
                self.vault_load.error = Some(format!("Could not open vault: {e}"));
            }
        }
    }
}
