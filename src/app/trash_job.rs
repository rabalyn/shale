//! The trash and a restore as jobs off the window's thread (VAULT-073, #1429): what is asked for, and what the window does once the job has
//! ended. The job itself is the one of a move ([`super::move_job`]): the same hold of the files, the same frame, the same ends.

use super::history::{BeforeTrash, RecordDelete};
use super::move_job::Ask;
use super::{ShaleApp, View};
use crate::git::TreeGuard;
use crate::people::waiting::Entry;
use crate::vault::{rel_to_string, trash_origin, LinkUpdate, Vault};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// Whether something is at `path`; None: that cannot be told.
fn there(path: &Path) -> Option<bool> {
    match path.symlink_metadata() {
        Ok(_) => Some(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(false),
        Err(_) => None,
    }
}

/// What a job of the trash brings back besides, written as its steps are done: also a job that is lost says what it did.
#[derive(Default)]
pub(super) struct Extra {
    /// where the file is now in the trash
    went: Option<PathBuf>,
    /// what could not be done beside it
    note: Option<String>,
    /// the paths whose snapshot before the trash was not made (DATA-043)
    again: Vec<PathBuf>,
    /// the deletion is in the history (SYNC-046)
    recorded: bool,
    /// the job removed the waiting values it was given (PPL-067): what could not be removed
    waiting: Option<Vec<String>>,
}

#[derive(Clone, Default)]
pub(super) struct Brought(Arc<Mutex<Extra>>);

impl Brought {
    fn lock(&self) -> MutexGuard<'_, Extra> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn take(&self) -> Extra {
        std::mem::take(&mut *self.lock())
    }
}

/// The work of the trash on the job's thread. All that follows from the file being gone and writes something is done here: the window
/// may be closing and never take the job's answer (VAULT-073).
pub(super) struct TrashWork {
    keep: Option<BeforeTrash>,
    /// the paths `keep` is to snapshot
    taken: Vec<PathBuf>,
    record: Option<RecordDelete>,
    named: Vec<Entry>,
    out: Brought,
}

impl TrashWork {
    pub(super) fn run(self, vault: &mut Vault, tree: &TreeGuard, rel: &Path) -> std::io::Result<()> {
        let note = self.keep.and_then(|keep| keep(tree));
        if note.is_some() {
            self.out.lock().again = self.taken;
        }
        self.out.lock().note = note;
        let went = vault.trash(tree, rel)?;
        self.out.lock().went = Some(went);
        if there(&vault.abs(rel)) != Some(false) {
            return Ok(());
        }
        if !self.named.is_empty() {
            let failed = crate::app::approve::remove_waiting(tree, &vault.root, rel, &self.named);
            self.out.lock().waiting = Some(failed);
        }
        let recorded = self.record.is_some_and(|record| record(tree));
        self.out.lock().recorded = recorded;
        Ok(())
    }
}

impl ShaleApp {
    /// What the job of the trash of `rel` is given, asked when it starts, and the paths whose snapshot it took over: when no thread
    /// can be started the job is gone, and they are given back.
    pub(super) fn trash_work(&mut self, rel: &Path, named: &[Entry]) -> (TrashWork, Vec<PathBuf>) {
        let (taken, keep) = self.history_before_trash_later(rel).map_or((Vec::new(), None), |(taken, keep)| (taken, Some(keep)));
        let work = TrashWork { keep, taken: taken.clone(), record: self.history_delete_later(rel), named: named.to_vec(), out: self.move_job.brought() };
        (work, taken)
    }

    /// Move the file or folder `rel` to the trash. `named`: the waiting values the question before it named (PPL-067).
    pub(crate) fn start_trash(&mut self, rel: &Path, named: Vec<Entry>) {
        self.start_trash_job(Ask::Trash { rel: rel.to_path_buf(), named, said: None }, None);
    }

    /// [`ShaleApp::start_trash`] for a caller that has the lock on the vault's files already (`tree`): the job takes it over (SYNC-145).
    pub(crate) fn start_trash_held(&mut self, tree: TreeGuard, rel: &Path, said: String) {
        self.start_trash_job(Ask::Trash { rel: rel.to_path_buf(), named: Vec::new(), said: Some(said) }, Some(tree));
    }

    fn start_trash_job(&mut self, ask: Ask, held: Option<TreeGuard>) {
        if let Err(why) = self.start_job(ask, held) {
            self.toast(why);
        }
    }

    /// Put `trash_rel` (an entry of `.trash/<date>/`, a folder moved whole included) back at `orig`, its original path
    /// (VAULT-057, VAULT-059): never over something that is there; the message says so and the item stays.
    pub(crate) fn start_restore(&mut self, trash_rel: &Path, orig: &Path, from_view: bool) {
        let ask = Ask::Restore { trash_rel: trash_rel.to_path_buf(), orig: orig.to_path_buf(), from_view };
        if let Err(why) = self.start_job(ask, None) {
            self.restore_refused(&why, from_view);
        }
    }

    /// Put the item moved to the trash last back at its original path (VAULT-020).
    pub(crate) fn start_restore_last(&mut self) {
        let Some(v) = self.vault.as_ref() else { return };
        while let Some(t) = self.trashed.last() {
            // taken out of the trash by hand
            if std::fs::symlink_metadata(v.abs(t)).is_err() {
                self.trashed.pop();
                continue;
            }
            let Some(orig) = trash_origin(t) else { return self.restore_refused("that is not an entry of the dated trash", false) };
            let trash_rel: PathBuf = t.clone();
            return self.start_restore(&trash_rel, &orig, false);
        }
        self.toast("There is nothing to restore from this session");
    }

    fn restore_refused(&mut self, why: &str, from_view: bool) {
        let message = format!("Could not restore: {why}");
        match from_view {
            true => self.trash_view.error = Some(message),
            false => self.toast(message),
        }
        self.trash_view.loaded = false;
    }

    /// The job of the trash has ended. Only when the file is gone and the job says where it is in the trash do its buffers and tabs go.
    /// They were saved before the job and could not be edited during it, so nothing typed is lost, and none of them can make the file
    /// again. A file that is gone and not known to be in the trash (a drive that dropped out reads so) counts as not moved: buffers, tabs,
    /// waiting values and history stay.
    pub(super) fn trash_done(&mut self, tree: &TreeGuard, rel: &Path, result: Result<LinkUpdate, String>, extra: Extra, named: &[Entry], said: Option<String>) {
        let gone = self.vault.as_ref().and_then(|v| there(&v.abs(rel))).map(|there| !there);
        let removed = extra.waiting.is_some();
        if let Some(failed) = extra.waiting {
            self.waiting_removed(rel, failed);
        }
        if extra.recorded {
            self.history_refresh();
        }
        if let Some(note) = extra.note {
            self.toast(note);
        }
        // the snapshot before the trash was not made: what still has a file waits for one as before; what went is recorded as deleted
        let again: Vec<PathBuf> = extra.again.into_iter().filter(|p| self.vault.as_ref().is_some_and(|v| there(&v.abs(p)) != Some(false))).collect();
        self.history_ask_again(&again);
        let moved = gone == Some(true) && extra.went.is_some();
        if let Some(why) = result.as_ref().err().filter(|_| !moved) {
            self.toast(format!("Could not move to trash: {why}"));
        }
        // a scan that began before brings the file back
        self.rescan.drop_flight();
        match gone {
            Some(true) if moved => {
                if !extra.recorded {
                    self.history_trashed(rel);
                }
                let first = extra.went.clone();
                self.trashed.extend(extra.went);
                self.drop_buffers_below(rel);
                self.drag.gone(rel);
                for t in self.all_tabs_mut() {
                    if t.view.path().map(|p| p.starts_with(rel)).unwrap_or(false) {
                        t.view = t.back.pop().unwrap_or(View::Empty);
                    }
                    t.back.retain(|b| !b.path().map(|p| p.starts_with(rel)).unwrap_or(false));
                    t.fwd.retain(|b| !b.path().map(|p| p.starts_with(rel)).unwrap_or(false));
                }
                let text = format!("Moved “{}” to the vault's .trash folder. Right-click the empty space in the file list and choose “Trash…” to put it back (or “Restore last deleted”)", rel_to_string(rel));
                let mut message = crate::messages::Message::new(text);
                if let Some((trash_rel, orig)) = first.and_then(|t| crate::vault::trash_origin(&t).map(|orig| (t, orig))) {
                    message = message.link(crate::i18n::tr("message-restore"), crate::messages::Target::Restore { trash_rel, orig });
                }
                self.say(message);
                if let Some(said) = said {
                    self.toast(said);
                }
                self.remember_open_files();
                if !removed {
                    self.waiting_deleted(tree, rel, named);
                }
            }
            Some(false) => {}
            // where the file is cannot be told: the buffers stay, and no save makes a file for them
            _ => {
                let below: Vec<PathBuf> = self.buffer_paths().into_iter().filter(|p| p.starts_with(rel)).collect();
                if let Some(v) = self.vault.as_mut() {
                    v.unplaced.extend(below);
                }
            }
        }
        self.settle_after_swap();
        self.index_unsaved_notes();
    }

    /// The job of a restore has ended.
    pub(super) fn restore_done(&mut self, trash_rel: &Path, orig: &Path, result: Result<LinkUpdate, String>, from_view: bool) {
        let back = result.is_ok() || self.vault.as_ref().is_some_and(|v| there(&v.abs(trash_rel)) == Some(false) && there(&v.abs(orig)) == Some(true));
        self.rescan.drop_flight();
        self.settle_after_swap();
        self.index_unsaved_notes();
        if !back {
            return self.restore_refused(&result.err().unwrap_or_default(), from_view);
        }
        self.trashed.retain(|t| t != trash_rel);
        let again = match self.vault.as_ref().map_or(0, |v| v.backlinks(orig).len()) {
            0 => String::new(),
            1 => ". 1 note links to it again".to_string(),
            n => format!(". {n} notes link to it again"),
        };
        self.trash_view.error = None;
        self.trash_view.loaded = false;
        self.say(crate::messages::Message::new(format!("Restored “{}”{again}", rel_to_string(orig))).open(crate::messages::Target::Note(orig.to_path_buf())));
    }
}

/// For the tests: the trash and a restore as the window makes them, run until they have ended.
#[cfg(test)]
impl ShaleApp {
    pub fn trash(&mut self, rel: &Path) {
        self.start_trash(rel, Vec::new());
        self.finish_move_job();
    }

    pub fn restore_trashed(&mut self) {
        self.start_restore_last();
        self.finish_move_job();
    }
}
