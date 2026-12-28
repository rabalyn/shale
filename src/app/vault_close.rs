//! Closing a vault and leaving one for another (VAULT-035, VAULT-036, VAULT-037, rabalyn/shale#584):
//! the open vault is saved and its sync waited for, everything the window keeps per vault is
//! dropped in one place ([`ShaleApp::drop_vault_state`]), and Close forgets the vault and, when
//! asked, removes Shale's own folders from it.

use super::vault_load::After;
use super::{ShaleApp, TasksFilter};
use crate::busy::{Cancel, Key, Task};
use crate::git::{TreeGuard, TreeLock};
use crate::known_vaults::canonical;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How long a switch or a close waits for a running sync (SYNC-013) before the vault stays open.
pub(crate) const SYNC_WAIT: Duration = Duration::from_secs(30);

/// The task of a close or switch that waits for the sync (JOB-003).
pub(crate) const LEAVE_WAIT: Key = Key::new("vault-leave-wait");

/// What waits for the sync, for the updates of the group lists (#1431) and for the chat saves (CHAT-581).
#[derive(Clone)]
pub(crate) enum Leave {
    Open(PathBuf, After),
    Close(PathBuf, Remove),
    /// "Close this vault (back to the start screen)" of the settings: the vault is left, and stays in the list
    Start,
    /// "Restore the original" of the user guide, when the guide's copy is the open vault: it is left before the copy is replaced
    RestoreGuide,
}

/// A close or switch that waits for a running sync. Nothing blocks: the window keeps drawing, and
/// [`ShaleApp::vault_leave_tick`] carries on when the sync has ended.
pub(crate) struct PendingLeave {
    what: Leave,
    // held while it waits: the task is listed as long as this lives
    _task: Task,
    cancel: Cancel,
    since: Instant,
}

/// Which of Shale's folders Close removes from the vault's folder (VAULT-035).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Remove {
    /// `.shale/`: the vault's settings and state
    pub shale: bool,
    /// `.trash/`: the notes deleted from the vault
    pub trash: bool,
}

/// Remove the folders `what` names from the vault folder `root`, and nothing else: not the notes,
/// not the attachments, never a `.git`. There is no system trash in Shale, so this is a plain
/// delete limited to exactly `<root>/.shale` and `<root>/.trash`; a link by that name is removed
/// as a link, never followed. Returns what could not be removed.
pub fn remove_shale_files(tree: &TreeGuard, root: &Path, what: Remove) -> Vec<String> {
    if let Err(e) = tree.covers(root) {
        return vec![e.to_string()];
    }
    let mut problems = Vec::new();
    for (wanted, name) in [(what.shale, ".shale"), (what.trash, crate::vault::TRASH_DIR)] {
        if !wanted {
            continue;
        }
        let path = root.join(name);
        let removed = match std::fs::symlink_metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
            Ok(m) if m.is_dir() => std::fs::remove_dir_all(&path),
            Ok(_) => std::fs::remove_file(&path),
        };
        if let Err(e) = removed {
            problems.push(format!("Could not remove {name}/ from {}: {e}", root.display()));
        }
    }
    problems
}

/// The text of the task that waits, which says what it waits for: a sync, the updates of the group lists, a chat save; with none of them it is a graph view that waits for the
/// lock on the vault's files (SYNC-146).
pub(super) fn leave_wait_text(sync: bool, groups: bool, saves: bool) -> String {
    match (sync, groups, saves) {
        (true, true, true) => "Waiting for the sync, the group lists and a chat save to finish…".to_string(),
        (true, true, false) => "Waiting for the sync and the group lists…".to_string(),
        (true, false, true) => "Waiting for the sync and a chat save to finish…".to_string(),
        (true, false, false) => "Waiting for the sync to finish…".to_string(),
        (false, true, true) => "Waiting for the group lists and a chat save to finish…".to_string(),
        (false, true, false) => "Waiting for the group lists to be updated…".to_string(),
        (false, false, true) => "Waiting for a chat save to finish…".to_string(),
        (false, false, false) => crate::i18n::tr("graph-leave-waiting"),
    }
}

impl ShaleApp {
    /// Drop everything the window keeps for the vault being left, so the next one shows nothing of
    /// it (VAULT-037): tabs, panes and their editors, the buffers, the caches of the index, the
    /// search, the graphs, the file list, the thread overview, the history, the sync of the vault,
    /// the rescan, the jobs that work on its files and the dialogs that were about it. Mail, the
    /// calendar, the feeds and the global settings stay. The undo histories are written and
    /// dropped too. The vault's own settings and state (`vdata`) are saved before and replaced
    /// after by the caller.
    pub(crate) fn drop_vault_state(&mut self) {
        // the last guard for the chat saves that wait: none is dropped silently, and the archive forgets the vault (CHAT-581)
        self.archive_drop_vault();
        // the last net, while the vault, its lock and its tree are still here: the updates of the group lists that are left are finished within the tree wait,
        // and what could not be done is told by name (#1431). The leaves wait for them without freezing first (`leave_ready`), so this rarely has anything to do.
        let left = self.groups_finish_now();
        self.groups_tell_left(&left);
        self.media.stop();
        self.undo.close();
        // the last net for a dialog with text in it (DATA-033, #1509): the leaves refuse while one is open, so this is for a way that was not asked first
        self.keep_dialog_text_when_dropped();
        self.modal = None;
        // a capture that was asked in the vault being left goes with it (TPL-098)
        self.capture_follow.end();
        self.tabbar.tabs.clear();
        self.tabbar.active = 0;
        self.panes.reset();
        self.clear_buffers();
        self.scenes = Default::default();
        self.status = Default::default();
        self.vault_cache = Default::default();
        self.tree = Default::default();
        self.search = Default::default();
        self.tasks = TasksFilter::default();
        // the views that changed are written before they go (LINK-072)
        // nothing unsaved: no lock is asked for. Unsaved: one try (the leave waited for the lock before, without freezing, `leave_blocked`); when it is not got the views
        // go to the recovery folder and the person is told where. The window does not wait (SYNC-146)
        if self.graphs.has_unsaved() {
            match self.sync.tree.try_hold() {
                Some(held) => {
                    for problem in self.graphs.flush_all(&held) {
                        self.toast(problem);
                    }
                    drop(held);
                }
                None => self.keep_unsaved_graph_views(),
            }
        }
        self.graphs = crate::graph::Graphs::new();
        self.thread = Default::default();
        self.tag_learner = crate::import::tagwords::TagLearner::new();
        self.person_colours = crate::people::colour::State::new();
        self.bib.reset();
        self.vault_check = Default::default();
        self.vault_lock = None;
        self.publishing.stop();
        self.publishing = Default::default();
        self.sink_marks = Default::default();
        self.addons_app.sinks.stop();
        self.addons_app.sinks = Default::default();
        self.history.drop_vault();
        self.waiting_vault_changed();
        self.sync.drop_vault();
        self.rescan.reset();
        self.state_tick = (crate::scheduler::now(), None, false);
        self.trashed.clear();
        self.trash_auto.leave();
        self.outside_copy = None;
        self.media_index.stop();
        self.diagram_index.stop();
        self.outside_opens.clear();
        self.link_preview.open = None;
        self.forget_link_cards();
        self.mail.restore = None;
        self.mail.vault = None;
        self.usage.places.vault = None;
        self.usage.places.linked = Default::default();
        // the folders are looked at again the next time the list is shown
        self.presence.clear();
    }

    /// What a close or switch has to wait for: a move of files (VAULT-074), a running sync, the updates of the group lists in closed notes (#1431), a chat save that waits (CHAT-581), or a graph view with a change that waits while
    /// another job holds the lock on the vault's files (SYNC-146).
    fn leave_blocked(&self) -> bool {
        self.move_job.running() || self.addons_move.running() || self.sync.running() || self.groups_pending() || self.archive_waits() || self.graphs_wait_for_lock() || self.diagrams_saving()
    }

    fn diagrams_saving(&self) -> bool {
        self.diagram_tabs.saving().next().is_some()
    }

    /// A graph view has a change that waits and another job holds the lock that its write needs.
    pub(crate) fn graphs_wait_for_lock(&self) -> bool {
        self.graphs.has_unsaved() && self.sync.tree.is_held()
    }

    /// The lock is held by another job at the last moment: the bytes of each view that was not written go to the recovery folder (`graphs/<id>.json`), and the person is
    /// told where, or that they could not be kept either (SYNC-146).
    fn keep_unsaved_graph_views(&mut self) {
        for (id, title, bytes) in self.graphs.unsaved_files(crate::scheduler::unix_now()) {
            let rel = PathBuf::from("graphs").join(format!("{}.json", id.as_str()));
            let said = match self.place_text(&format!("graph-{}", id.as_str()), &rel, &bytes) {
                Ok(file) => crate::i18n::tr_args("graph-view-kept-in-recovery", &[("name", title.as_str()), ("where", &file.display().to_string())]),
                Err(why) => crate::i18n::tr_args("graph-view-not-kept", &[("name", title.as_str()), ("why", why.as_str())]),
            };
            self.toast(said);
        }
    }

    /// A sync runs, the group lists are being updated, a chat save waits, or a graph view waits for the lock (SYNC-146): the close or switch `what` waits for it, as a task with Cancel (VAULT-036,
    /// VAULT-037, PPL-057, CHAT-581). False: nothing runs or waits, go on now. One wait at a time; a second one is ignored.
    pub(crate) fn defer_leave(&mut self, what: Leave) -> bool {
        if !self.leave_blocked() {
            return false;
        }
        if self.pending_leave.is_none() {
            let (moving, sync, groups, saves) = (self.move_job.running() || self.addons_move.running(), self.sync.running(), self.groups_pending(), self.archive_waits());
            let text = if moving {
                crate::i18n::tr("vault-leave-moving")
            } else if self.diagrams_saving() && !(sync || groups || saves) {
                crate::i18n::tr("diagram-leave-saving")
            } else {
                leave_wait_text(sync, groups, saves)
            };
            if let Some(mut task) = self.busy.begin(LEAVE_WAIT, text) {
                let cancel = task.cancellable();
                self.chat.archive.failed = None;
                self.pending_leave = Some(PendingLeave { what, _task: task, cancel, since: Instant::now() });
            }
        }
        true
    }

    /// The one way every leave of the open vault (a switch, Close, back to the start screen, the user guide) gets ready, so that it is not copied (#1431):
    /// wait for the sync, the updates and the chat saves, save what is open, and wait again when that save made a new update (a group note that is saved by the flush
    /// changes closed notes). True: the vault may be dropped now. False: it waits (`pending_leave`, and `what` is carried out when it is over), or a buffer
    /// could not be saved. After a wait everything runs again, so the history holds the notes the updates wrote.
    ///
    /// A dialog that holds text (or input that is not written) is asked first: the vault is not left, nothing waits, nothing is saved or dropped, and a message
    /// names the dialog (DATA-033, #1509). A leave that waited and finds one now is refused the same way, once, and is over.
    pub(crate) fn leave_ready(&mut self, what: &Leave) -> bool {
        if self.dialog_holds_leave() {
            return false;
        }
        // (the window keeps painting while the add-ons make the files)
        self.ask_diagrams_to_save();
        self.groups_compare_held();
        if self.defer_leave(what.clone()) || !self.prepare_vault_switch() {
            return false;
        }
        !self.defer_leave(what.clone())
    }

    /// Every frame, after the sync's result was taken in: carry out the close or switch that waited.
    pub(crate) fn vault_leave_tick(&mut self) {
        self.vault_leave_step(Instant::now());
    }

    /// [`Self::vault_leave_tick`] at the time `now`: Cancel drops the wait and keeps the vault; a
    /// sync or updates that still run, or a chat save or a graph view that still waits, after [`SYNC_WAIT`] end it with a message and keep the vault, and so does a chat save that failed.
    pub(crate) fn vault_leave_step(&mut self, now: Instant) {
        let Some(p) = &self.pending_leave else { return };
        if p.cancel.is_cancelled() {
            self.pending_leave = None;
        } else if let Some(why) = self.chat.archive.failed.take() {
            // a save that waited failed: the vault stays, and the person is told (the save itself was told when it failed)
            self.pending_leave = None;
            self.toast(format!("A chat save failed ({why}), so the vault is not left."));
        } else if self.leave_blocked() {
            let others = self.move_job.running() || self.addons_move.running() || self.sync.running() || self.groups_pending() || self.archive_waits() || self.graphs_wait_for_lock();
            let limit = if others { SYNC_WAIT } else { super::diagram_save::LEAVE_LIMIT };
            // a move of files takes as long as it takes: the leave waits for it until it is done or cancelled (VAULT-074)
            if !self.addons_move.running() && now.saturating_duration_since(p.since) >= limit {
                self.pending_leave = None;
                let why = if !others {
                    crate::i18n::tr("diagram-leave-still-saving")
                } else if self.sync.running() {
                    "The sync is still running, so the vault is not left. Try again when it is done".to_string()
                } else if self.groups_pending() {
                    crate::i18n::tr("group-leave-still-updating")
                } else if self.archive_waits() {
                    "A chat save is still waiting, so the vault is not left. The save stays and is made when it can be; try again when it is done".to_string()
                } else {
                    crate::i18n::tr("graph-leave-still-busy")
                };
                self.toast(why);
            }
        } else if let Some(p) = self.pending_leave.take() {
            match p.what {
                Leave::Open(path, after) => self.open_vault_in_background(&path, after),
                Leave::Close(path, remove) => self.close_vault(&path, remove),
                Leave::Start => {
                    self.leave_open_vault();
                }
                Leave::RestoreGuide => self.restore_guide_original(),
            }
        }
    }

    /// Close the vault in `path`: forget it (the notes stay where they are) and remove what `remove`
    /// names (VAULT-035). When it is the open vault, its buffers are saved and its sync waited for,
    /// it is closed, and the start screen shows the vault list (VAULT-036).
    /// Leave the open vault, whose buffers are saved (`prepare_vault_switch`): remember its tabs,
    /// save its state and drop everything the window keeps for it. The start screen shows.
    pub(crate) fn drop_open_vault(&mut self) {
        self.remember_open_files();
        self.save_vault_data_final();
        self.drop_vault_state();
        self.calendar.vault_root = None;
        self.calendar.tree = crate::git::TreeLock::unbound();
        *self.vault = None;
        self.vdata = Default::default();
    }

    /// "Close this vault (back to the start screen)" of the settings (VAULT-036): the way of [`close_vault`](Self::close_vault) without forgetting the vault. A running sync
    /// is waited for, a buffer that could not be saved keeps the vault open with its text (DATA-009), then the vault's state and settings are saved
    /// (the settings are kept for the next start when they cannot be) and everything the window keeps for it is dropped. The vault is not the one to open at the next start.
    /// True: the vault is left now. False: it waits for the sync (`pending_leave` is set), or it stays open because a buffer could not be saved (the settings stay open then).
    pub(crate) fn leave_open_vault(&mut self) -> bool {
        if self.vault.is_none() || !self.leave_ready(&Leave::Start) {
            return false;
        }
        self.drop_open_vault();
        self.cfg.vault = None;
        self.save_config();
        true
    }

    pub(crate) fn close_vault(&mut self, path: &Path, remove: Remove) {
        let path = canonical(path);
        let is_open = self.vault.as_ref().is_some_and(|v| canonical(&v.root) == path);
        if is_open {
            if !self.leave_ready(&Leave::Close(path.clone(), remove)) {
                return;
            }
            self.drop_open_vault();
        }
        // the folders are removed under the vault's lock, tried once; busy, they stay and the vault stays in the list, so that it can be asked again
        let lock = TreeLock::for_vault(&path);
        let held = (remove != Remove::default()).then(|| lock.try_hold());
        if matches!(held, Some(None)) {
            self.toast(crate::i18n::tr("templates-tree-busy"));
            self.save_config();
            if is_open {
                self.open_vault_menu();
            }
            return;
        }
        self.cfg.vaults.forget(&path);
        if self.cfg.vault.as_deref().is_some_and(|v| canonical(v) == path) {
            self.cfg.vault = None;
        }
        for p in held.flatten().map(|tree| remove_shale_files(&tree, &path, remove)).unwrap_or_default() {
            self.toast(p);
        }
        self.save_config();
        if is_open {
            self.open_vault_menu();
        }
    }
}
