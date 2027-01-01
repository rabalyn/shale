//! A rename or a move that the person asks for runs off the window's thread (VAULT-072, #1429), stage 1: while it runs the window draws an
//! overlay and takes no input, and nothing else of the window that writes or reads the folder runs.
//!
//! The steps: check the request and take the lock of the vault's files (waiting for a sync, with Cancel); save every unsaved buffer (one that
//! cannot be saved refuses the move); give a copy of the index (`Vault::detached`) and the lock to a thread, which runs the one journaled
//! rename routine (`Vault::rename_journaled`, VAULT-075); take the copy over as the window's index and follow the moved files. If the window's
//! index changed meanwhile, the folder is read again off the window's thread first. No elapsed time decides anything but the wait for the lock.

use super::person_note::PersonMove;
use super::rename_all_job::Batch;
use super::trash_job::{Brought, TrashWork};
use super::{diagram_index, formula_problems, links_message, moved_path, rewrite_problems, ShaleApp};
use crate::git::TreeGuard;
use crate::i18n::{tr, tr_args};
use crate::markdown;
use crate::people::waiting::Entry;
use crate::vault::move_claims::{Claims, Wanted};
use crate::vault::{move_journal, rel_to_string, LinkUpdate, Stamp, Vault, TRASH_DIR};
use eframe::egui;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;

/// How often the folder is read again when the window's index changed during the move, before it is read on the window's thread.
const REREADS: u8 = 3;

#[cfg(test)]
#[path = "move_job_tests.rs"]
mod tests;

/// Why the files did not move, for the person. Windows refuses to move a file, or a folder with a file in it, that another program has open:
/// with "sharing violation" (32), "lock violation" (33) or, for a folder, only with "access denied" (5) (#1809).
/// The files that are open are looked for and named.
#[cfg(windows)]
fn why_not_moved(e: &std::io::Error, root: &Path, rel: &Path) -> String {
    if !matches!(e.raw_os_error(), Some(5 | 32 | 33)) {
        return e.to_string();
    }
    let held: Vec<String> = held_below(&root.join(rel)).iter().map(|p| format!("“{}”", rel_to_string(p.strip_prefix(root).unwrap_or(p)))).collect();
    match held.is_empty() {
        true => tr_args("move-job-maybe-held", &[("why", e.to_string().as_str())]),
        false => tr_args("move-job-held", &[("files", held.join(", ").as_str())]),
    }
}

/// Linux and macOS move what another program has open, so their own words are the reason.
#[cfg(not(windows))]
fn why_not_moved(e: &std::io::Error, _: &Path, _: &Path) -> String {
    e.to_string()
}

/// The first files and folders at or below `top` that are open in a program, three at most; a very big folder is not looked through to its end.
#[cfg(windows)]
fn held_below(top: &Path) -> Vec<PathBuf> {
    const NAMED: usize = 3;
    const LOOKED_AT: usize = 20_000;
    let (mut held, mut todo, mut seen) = (Vec::new(), vec![top.to_path_buf()], 0);
    while let Some(path) = todo.pop().filter(|_| held.len() < NAMED && seen < LOOKED_AT) {
        seen += 1;
        if path.symlink_metadata().is_ok_and(|m| m.is_dir()) {
            todo.extend(std::fs::read_dir(&path).into_iter().flatten().flatten().map(|e| e.path()));
        }
        if crate::fsutil::is_open_elsewhere(&path) {
            held.push(path);
        }
    }
    held
}

/// What was asked for.
pub(crate) enum Ask {
    Rename {
        rel: PathBuf,
        to: PathBuf,
        notice: Option<String>,
    },
    Into {
        rel: PathBuf,
        into: PathBuf,
    },
    /// `named`: the waiting values the question before it named (PPL-067); `said`: what is also told when it is done.
    Trash {
        rel: PathBuf,
        named: Vec<Entry>,
        said: Option<String>,
    },
    /// `from_view`: asked in the Trash tab, which shows a refusal itself.
    Restore {
        trash_rel: PathBuf,
        orig: PathBuf,
        from_view: bool,
    },
    /// "Rename all" of the vault check.
    Findings(Box<Batch>),
}

/// A move that was checked while the lock of the files is held.
pub(super) struct Plan {
    pub(super) rel: PathBuf,
    pub(super) to: PathBuf,
    pub(super) is_dir: bool,
    pub(super) update_links: bool,
    pub(super) tell: Tell,
    /// the open notes the job leaves to the window, from its start on
    pub(super) claims: Option<Claims>,
    /// the buffers of what moves whose file was not there before the job started: the job cannot have moved them (VAULT-072)
    pub(super) gone: Vec<PathBuf>,
}

/// The links of the open notes, by the path each note has after the move.
type OpenLinks = Vec<(PathBuf, Option<Wanted>)>;

/// Where the file of an open buffer is after a move that failed.
enum Place {
    Old,
    New,
    /// at both paths, at neither, or one of them cannot be looked at
    Unknown,
}

fn place(old: &Path, new: &Path) -> Place {
    let there = |p: &Path| match p.symlink_metadata() {
        Ok(_) => Some(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(false),
        Err(_) => None,
    };
    match (there(old), there(new)) {
        (Some(true), Some(false)) => Place::Old,
        (Some(false), Some(true)) => Place::New,
        _ => Place::Unknown,
    }
}

/// What the person is told when it is done.
pub(super) enum Tell {
    Renamed { notice: Option<String> },
    Moved { into: PathBuf, person: Option<PersonMove> },
    Trashed { named: Vec<Entry>, said: Option<String> },
    Restored { from_view: bool },
    Finding(Box<Batch>),
}

/// What a job does on its thread.
enum Work {
    Rename,
    Trash(TrashWork),
    Restore,
}

/// What a job brings back: the changed index and how the move ended.
pub(super) struct Done {
    vault: Box<Vault>,
    result: Result<LinkUpdate, String>,
    failed: Vec<(PathBuf, String)>,
}

pub(super) enum Stage {
    /// The sync has the lock: the only step that can be cancelled.
    Waiting { ask: Ask, since: Option<f64> },
    /// The lock is taken and the move is checked; the job starts with the next frame.
    Ready { plan: Plan, tree: Arc<TreeGuard>, reread: bool },
    /// The job renames, or reads the folder again (`tries` times so far). `seen` is the count of changes of the window's index at its start.
    /// `tree` is the window's own hold of the lock, shared with the job: a job that is lost does not free the files before the window has followed.
    Running { plan: Plan, tree: Arc<TreeGuard>, seen: u64, tries: u8, done: Receiver<Done> },
}

/// The state of the move job of the window.
#[derive(Default)]
pub(crate) struct MoveJob {
    /// a move ended without the lock: the waiting values may still name the old path
    pub(super) unsettled: bool,
    /// the moves (from, to, a folder) that the waiting updates of the group lists have not followed yet: the move ended without the lock (VAULT-077)
    unfollowed: Vec<(PathBuf, PathBuf, bool)>,
    stage: Option<Stage>,
    /// what the running or last job of the trash has done so far
    brought: Brought,
    /// The safety copies of the buffers that could not be saved while the move held the files (DATA-042).
    pub(super) copies: super::move_frame::SafetyCopies,
    /// The end of the program left the running job to itself: nothing is written from the buffers any more.
    left: bool,
    /// The "Rename all" that has ended and is not told yet: it is, once the files are free.
    pub(super) report: Option<Box<Batch>>,
    /// The unplaced file that "Save as…" was asked for, its vault, and the answer while the vault's files are in use (VAULT-078).
    pub(super) save_as: Option<(PathBuf, PathBuf, Option<PathBuf>)>,
    /// What a test does on the job's thread before the move: wait for a gate, arm a fault, panic.
    #[cfg(test)]
    pub(crate) hook: Option<Box<dyn FnOnce() + Send>>,
    /// What a test does on the job's thread after the move, outside its net: a panic here loses the job.
    #[cfg(test)]
    pub(crate) after: Option<Box<dyn FnOnce() + Send>>,
    /// The next job ends with an error, whatever it did.
    #[cfg(test)]
    pub(crate) fail: bool,
    /// The next thread of a job can not be started.
    #[cfg(test)]
    pub(crate) no_thread: bool,
    /// How often the folder was read again for the running or last move.
    #[cfg(test)]
    pub(crate) rereads: u8,
}

impl MoveJob {
    /// The updates of the group lists that were to follow these moves are finished or named as left: the vault is let go of (VAULT-077).
    pub(super) fn forget_unfollowed(&mut self) {
        self.unfollowed.clear();
    }

    /// Where the job of the trash writes what it has done.
    pub(super) fn brought(&self) -> Brought {
        self.brought.clone()
    }

    /// A move was asked for and has not ended.
    pub(crate) fn running(&self) -> bool {
        self.stage.is_some() || self.has_report()
    }

    /// The move holds the lock of the vault's files: whoever would wait for it on the window's thread is refused at once.
    pub(crate) fn holds_tree(&self) -> bool {
        self.left || matches!(self.stage, Some(Stage::Ready { .. } | Stage::Running { .. }))
    }

    /// How many hold the lock of the running job: the window, and the job while it has not ended.
    #[cfg(test)]
    pub(crate) fn lock_holders(&self) -> usize {
        match &self.stage {
            Some(Stage::Running { tree, .. }) => Arc::strong_count(tree),
            _ => 0,
        }
    }

    /// The job takes the file of a buffer away, or puts one there: it is not edited meanwhile.
    pub(super) fn takes(&self, buffer: &Path) -> bool {
        let at = match &self.stage {
            Some(Stage::Waiting { ask: Ask::Trash { rel, .. }, .. }) => rel,
            Some(Stage::Waiting { ask: Ask::Restore { orig, .. }, .. }) => orig,
            Some(Stage::Ready { plan, .. } | Stage::Running { plan, .. }) => match plan.tell {
                Tell::Trashed { .. } => &plan.rel,
                Tell::Restored { .. } => &plan.to,
                _ => return false,
            },
            _ => return false,
        };
        buffer.starts_with(at)
    }

    pub(super) fn waiting(&self) -> bool {
        matches!(self.stage, Some(Stage::Waiting { .. }))
    }

    /// The path that moves and where to.
    pub(super) fn names(&self) -> Option<(String, String)> {
        let (from, to) = match self.stage.as_ref()? {
            Stage::Waiting { ask: Ask::Findings(batch), .. } => return batch.todo.front().map(|f| (rel_to_string(&f.rel), f.proposed.clone().unwrap_or_default())),
            Stage::Waiting { ask: Ask::Rename { rel, to, .. }, .. } => (rel, to),
            Stage::Waiting { ask: Ask::Into { rel, into }, .. } => (rel, into),
            Stage::Waiting { ask: Ask::Trash { rel, .. }, .. } => return Some((rel_to_string(rel), TRASH_DIR.to_string())),
            Stage::Waiting { ask: Ask::Restore { trash_rel, orig, .. }, .. } => (trash_rel, orig),
            Stage::Ready { plan, .. } | Stage::Running { plan, .. } if matches!(plan.tell, Tell::Trashed { .. }) => return Some((rel_to_string(&plan.rel), TRASH_DIR.to_string())),
            Stage::Ready { plan, .. } | Stage::Running { plan, .. } => (&plan.rel, &plan.to),
        };
        Some((rel_to_string(from), rel_to_string(to)))
    }
}

impl ShaleApp {
    /// [`ShaleApp::rename`] as a job. `Err`: nothing was started and nothing changed.
    pub(crate) fn start_rename(&mut self, rel: &Path, new_name: &str) -> Result<(), String> {
        let to = self.renamed_path(rel, new_name)?;
        if to == rel {
            return Ok(());
        }
        let notice = to.file_name().and_then(|n| crate::fsutil::portable_notice("Renamed to", new_name, &n.to_string_lossy(), crate::fsutil::TYPED_NAME_MAX));
        let v = self.vault.as_ref().ok_or("no vault")?;
        if v.abs(&to).exists() && !crate::fsutil::is_case_only_rename(&v.abs(rel), &v.abs(&to)) {
            return Err("a file with that name already exists".into());
        }
        self.start_job(Ask::Rename { rel: rel.to_path_buf(), to, notice }, None)
    }

    /// [`ShaleApp::move_into`] as a job. `Err`: nothing was started and nothing changed.
    pub(crate) fn start_move(&mut self, rel: &Path, into: &Path) -> Result<(), String> {
        if rel.parent().unwrap_or(Path::new("")) == into {
            return Ok(());
        }
        self.check_move_target(rel, into)?;
        self.start_job(Ask::Into { rel: rel.to_path_buf(), into: into.to_path_buf() }, None)
    }

    /// The person note a move makes, if any, and the path `rel` gets in `into`.
    pub(super) fn check_move_target(&self, rel: &Path, into: &Path) -> Result<(Option<PersonMove>, PathBuf), String> {
        // a note moved into an own address book becomes a person note without its date prefix (PPL-024)
        let person = self.person_move(rel, into)?;
        let plain = into.join(rel.file_name().unwrap_or_default());
        let to = match person.as_ref().map(|p| p.to.clone()).filter(|to| *to != plain) {
            Some(to) => to,
            None => self.vault.as_ref().ok_or("no vault")?.move_target(rel, into).map_err(|e| e.to_string())?,
        };
        Ok((person, to))
    }

    /// `held`: the lock, when the caller has it already and must not let it go before the job (SYNC-145).
    pub(super) fn start_job(&mut self, ask: Ask, held: Option<TreeGuard>) -> Result<(), String> {
        if self.move_job.running() {
            return Err(self.move_busy_message());
        }
        if self.addons_move.running() {
            return Err(tr("files-being-moved"));
        }
        // a copy of pasted or outside files writes into the vault without the lock: it could make again a folder that moves away
        if !self.drag.paste.running.is_empty() || self.outside_copy.is_some() {
            return Err(tr("move-job-copying"));
        }
        // a diagram is written by its add-on, which takes a moment: its edits are saved before the lock is taken (EXT-367)
        if self.diagram_tabs.dirty().next().is_some() {
            if self.sync.tree.try_hold().is_some() {
                self.settle_diagrams(super::diagram_save::LEAVE_LIMIT);
            } else {
                // (asked for while the sync has the lock; written when the wait has got it, see `move_wait`)
                self.ask_diagrams_to_save();
            }
        }
        self.move_job.stage = match held.or_else(|| self.try_hold_sync_tree()) {
            Some(tree) => self.ready(ask, tree, false)?,
            None => Some(Stage::Waiting { ask, since: None }),
        };
        if let Some(ctx) = &self.ctx {
            ctx.request_repaint();
        }
        Ok(())
    }

    /// What was asked for, checked under the lock that was just taken.
    fn ready(&mut self, ask: Ask, tree: TreeGuard, reread: bool) -> Result<Option<Stage>, String> {
        Ok(match ask {
            Ask::Findings(batch) => self.batch_next(batch, Arc::new(tree), reread),
            ask => {
                let plan = self.plan_move(ask, &tree)?;
                Some(Stage::Ready { plan, tree: Arc::new(tree), reread })
            }
        })
    }

    /// Before the job: the trash and a restore leave the other files where they are, so only the buffers of what goes or comes must be saved.
    fn save_for(&mut self, tree: &TreeGuard, tell: Option<&Tell>, rel: &Path, to: &Path) -> Result<(), String> {
        let at = match tell {
            Some(Tell::Trashed { .. }) => rel,
            Some(Tell::Restored { .. }) => to,
            _ => return self.save_all_for_move(tree),
        };
        self.flush_dirty(tree);
        let Some(p) = self.first_dirty_buffer(at) else { return Ok(()) };
        Err(self.unplaced_unsaved(&p).unwrap_or_else(|| match tell {
            Some(Tell::Trashed { .. }) => format!("“{}” has changes that could not be saved, so “{}” is not moved to the trash", rel_to_string(&p), rel_to_string(at)),
            _ => tr_args("move-job-unsaved", &[("name", rel_to_string(&p).as_str())]),
        }))
    }

    /// Save what is unsaved; one buffer that cannot be saved refuses the move before anything changed.
    pub(super) fn save_all_for_move(&mut self, tree: &TreeGuard) -> Result<(), String> {
        self.flush_dirty(tree);
        // (a held group note is compared before anything moves, PPL-073, VAULT-077)
        self.groups_typing_over(tree, true);
        self.groups_before_move();
        match self.dirty_buffers().first() {
            Some(p) => Err(self.unplaced_unsaved(p).unwrap_or_else(|| tr_args("move-job-unsaved", &[("name", rel_to_string(p).as_str())]))),
            None => Ok(()),
        }
    }

    fn plan_move(&mut self, ask: Ask, tree: &TreeGuard) -> Result<Plan, String> {
        let (rel, to, update_links, tell) = match ask {
            // (planned one by one: `batch_next`)
            Ask::Findings(_) => return Err("no name fits".into()),
            Ask::Trash { rel, named, said } => (rel, PathBuf::new(), false, Tell::Trashed { named, said }),
            Ask::Restore { trash_rel, orig, from_view } => (trash_rel, orig, false, Tell::Restored { from_view }),
            Ask::Rename { rel, to, notice } => (rel, to, self.cfg.update_links_on_rename, Tell::Renamed { notice }),
            Ask::Into { rel, into } => {
                self.save_all_for_move(tree)?;
                let (person, to) = self.check_move_target(&rel, &into)?;
                (rel, to, true, Tell::Moved { into, person })
            }
        };
        self.save_for(tree, Some(&tell), &rel, &to)?;
        let v = self.vault.as_ref().ok_or("no vault")?;
        if v.abs(&rel).symlink_metadata().is_err() {
            return Err(tr_args("move-job-gone", &[("name", rel_to_string(&rel).as_str())]));
        }
        let is_dir = v.abs(&rel).is_dir();
        Ok(Plan { rel, to, is_dir, update_links, tell, claims: None, gone: Vec::new() })
    }

    pub(crate) fn move_busy_message(&self) -> String {
        let name = self.move_job.names().map(|n| n.0).unwrap_or_default();
        tr_args("move-job-busy", &[("name", name.as_str())])
    }

    /// Take the next step of the move, if it is due. Never blocks. `now` is the window's clock, for the wait for the lock.
    pub(crate) fn move_job_poll(&mut self, now: f64) {
        self.settle_retry();
        let Some(stage) = self.move_job.stage.take() else { return self.tell_batch() };
        self.move_job.stage = match stage {
            Stage::Waiting { ask, since } => self.move_wait(ask, since.unwrap_or(now), now),
            Stage::Ready { plan, tree, reread } => self.move_spawn(plan, tree, reread),
            Stage::Running { plan, tree, seen, tries, done } => match done.try_recv() {
                Err(TryRecvError::Empty) => Some(Stage::Running { plan, tree, seen, tries, done }),
                Ok(done) => self.move_done(plan, tree, seen, tries, done),
                Err(TryRecvError::Disconnected) => self.move_lost(plan, &tree),
            },
        };
    }

    fn move_wait(&mut self, ask: Ask, since: f64, now: f64) -> Option<Stage> {
        // (the frame is the move's, so nothing else takes in what the add-on answers for a diagram with edits)
        self.look_at_diagrams();
        let Some(tree) = self.try_hold_sync_tree() else {
            if now - since >= super::sync::TREE_WAIT.as_secs_f64() {
                self.toast("The sync is still changing files in the vault; try again in a moment".to_string());
                return None;
            }
            return Some(Stage::Waiting { ask, since: Some(since) });
        };
        self.write_built_diagrams(&tree);
        // (the add-on has not answered yet: the move waits for it as it did for the lock)
        if self.diagram_tabs.saving().next().is_some() && now - since < super::sync::TREE_WAIT.as_secs_f64() {
            return Some(Stage::Waiting { ask, since: Some(since) });
        }
        // the holder of the lock may have changed files that the window has not read yet: the job reads the folder first
        match self.ready(ask, tree, true) {
            Ok(stage) => stage,
            Err(why) => {
                self.toast(why);
                None
            }
        }
    }

    fn move_spawn(&mut self, mut plan: Plan, tree: Arc<TreeGuard>, reread: bool) -> Option<Stage> {
        // what the rest of the frame that asked for the move may have typed
        if let Err(why) = self.save_for(&tree, Some(&plan.tell), &plan.rel, &plan.to) {
            self.toast(why);
            return None;
        }
        plan.gone = self.gone_below(&plan.rel);
        let seen = self.vault.changes();
        let mut vault = self.vault.as_ref()?.detached();
        // the open notes are the window's: the job does not write them
        let open = self.notes.iter().filter(|(_, d)| d.unreadable.is_none()).map(|(rel, _)| rel.clone());
        vault.claims = plan.update_links.then(|| Claims::new(&plan.rel, &plan.to, plan.is_dir, open));
        plan.claims.clone_from(&vault.claims);
        let (rel, to, update_links) = (plan.rel.clone(), plan.to.clone(), plan.update_links);
        let base = move_journal::default_base();
        let books = self.vdata.settings.book_folders();
        self.move_job.brought = Brought::default();
        let mut taken = Vec::new();
        let work = match &plan.tell {
            Tell::Trashed { named, .. } => {
                let (work, paths) = self.trash_work(&rel, named);
                taken = paths;
                Work::Trash(work)
            }
            Tell::Restored { .. } => Work::Restore,
            _ => Work::Rename,
        };
        #[cfg(test)]
        let (hook, after) = (self.move_job.hook.take(), self.move_job.after.take());
        #[cfg(test)]
        let fail = std::mem::take(&mut self.move_job.fail);
        let done = self.move_thread((vault, tree.clone()), move |(mut vault, tree)| {
            // the one routine of the work (for a rename: with its journal); a panic in it gives the window back and leaves the journal
            let run = catch_unwind(AssertUnwindSafe(|| {
                #[cfg(test)]
                if let Some(hook) = hook {
                    hook();
                }
                if reread {
                    vault.rescan();
                }
                match work {
                    Work::Rename => vault.rename_journaled(&tree, &base, &books, &rel, &to, update_links),
                    Work::Trash(trash) => trash.run(&mut vault, &tree, &rel).map(|()| LinkUpdate::default()),
                    Work::Restore => vault.restore_to(&tree, &rel, &to).map(|_| LinkUpdate::default()),
                }
                .map_err(|e| why_not_moved(&e, &vault.root, &rel))
            }));
            let result = run.unwrap_or_else(|_| Err(tr("move-job-panicked")));
            #[cfg(test)]
            let result = if fail { Err("made to fail".to_string()) } else { result };
            // (also after an error: the files may have moved all the same)
            tree.moved();
            if result.is_err() {
                // what is on disk now, whatever the failed move left there
                vault.rescan();
            }
            let failed = vault.failed_rewrites.clone();
            #[cfg(test)]
            if let Some(after) = after {
                after();
            }
            Done { vault: Box::new(vault), result, failed }
        });
        match done {
            Ok(done) => Some(Stage::Running { plan, tree, seen, tries: 0, done }),
            Err((why, _)) => {
                self.history_ask_again(&taken);
                self.toast_note(tr_args("move-job-failed", &[("name", rel_to_string(&plan.rel).as_str()), ("why", why.as_str())]), plan.rel.to_path_buf());
                None
            }
        }
    }

    /// Start a thread of the job and hand it `data`; when no thread can be started `data` comes back, so that the lock and what was done are kept.
    fn move_thread<T: Send + 'static>(&mut self, data: T, job: impl FnOnce(T) -> Done + Send + 'static) -> Result<Receiver<Done>, (String, T)> {
        #[cfg(test)]
        if std::mem::take(&mut self.move_job.no_thread) {
            return Err(("no thread".into(), data));
        }
        let (give, take) = mpsc::channel::<T>();
        let (send, done) = mpsc::channel();
        let ctx = self.ctx.clone();
        let spawned = std::thread::Builder::new().name("move-files".into()).spawn(move || {
            let Ok(data) = take.recv() else { return };
            // a window that is gone does not want it: the lock is let go with what is dropped here
            let _ = send.send(job(data));
            if let Some(ctx) = ctx {
                ctx.request_repaint();
            }
        });
        match spawned {
            Ok(_) => {
                // (a thread that is gone already ends the job as a lost one)
                let _ = give.send(data);
                Ok(done)
            }
            Err(e) => Err((e.to_string(), data)),
        }
    }

    /// The job ended: take its index over, or have the folder read again when the window's index changed meanwhile.
    fn move_done(&mut self, plan: Plan, tree: Arc<TreeGuard>, seen: u64, tries: u8, done: Done) -> Option<Stage> {
        // another vault is open: the journal finishes what is left when this one is opened again
        if self.vault.as_ref().is_none_or(|v| v.uid != done.vault.uid) {
            return None;
        }
        let Done { vault, mut result, mut failed } = done;
        let now = self.vault.changes();
        // (asked of the index from before the move: it is taken over or read again below)
        let open = if now == seen {
            let open = self.open_note_links(&plan);
            let old = self.vault.as_mut()?.take_over(*vault);
            // (without a thread the old index is dropped here, with the closure)
            let _ = std::thread::Builder::new().spawn(move || drop(old));
            open
        } else {
            if tries < REREADS {
                #[cfg(test)]
                {
                    self.move_job.rereads = tries + 1;
                }
                let fresh = self.vault.as_ref()?.detached();
                let started = self.move_thread((fresh, result, failed), |(mut fresh, result, failed)| {
                    fresh.rescan();
                    Done { vault: Box::new(fresh), result, failed }
                });
                match started {
                    Ok(done) => return Some(Stage::Running { plan, tree, seen: now, tries: tries + 1, done }),
                    Err((_, (_, kept_result, kept_failed))) => (result, failed) = (kept_result, kept_failed),
                }
            }
            let open = self.open_note_links(&plan);
            self.vault.as_mut()?.rescan();
            open
        };
        self.move_finish(plan, &tree, result, failed, open)
    }

    /// The job is gone without a word: the window reads the folder itself and follows what the disk says moved, under its own hold of the lock.
    fn move_lost(&mut self, plan: Plan, tree: &Arc<TreeGuard>) -> Option<Stage> {
        tree.moved();
        let open = self.open_note_links(&plan);
        if let Some(v) = self.vault.as_mut() {
            v.rescan();
        }
        self.move_finish(plan, tree, Err(tr("move-job-panicked")), Vec::new(), open)
    }

    fn forget_typed_titles(&mut self) {
        for t in self.all_tabs_mut() {
            t.title_for = None;
        }
    }

    /// Where the links of each open note that is left to the window have to point, asked before the window's index changes. Every one of
    /// them is listed: one whose buffer is gone is read from the disk, and one whose text cannot be had has `None`.
    fn open_note_links(&self, plan: &Plan) -> OpenLinks {
        let (Some(claims), Some(v)) = (&plan.claims, self.vault.as_ref()) else { return Vec::new() };
        let links = |before: &PathBuf| {
            let now = claims.after(before);
            let text = match self.notes.get(before) {
                Some(doc) => doc.unreadable.is_none().then(|| doc.text.to_string()),
                None => crate::fsutil::read_to_string(v.abs(&now)).ok(),
            };
            let wanted = text.map(|t| v.links_of_open_note(claims, before, &t));
            (now, wanted)
        };
        claims.window_notes().iter().map(links).collect()
    }

    /// Change the links of the notes that were left to the window, under the hold of the move: in the buffer where there is one, else in the
    /// file. The journal that was kept for them goes once every one is done; a note that could not be is added to `failed` and keeps it.
    fn rewrite_open_notes(&mut self, tree: &TreeGuard, claims: Option<&Claims>, open: OpenLinks, changed: &mut Vec<PathBuf>, failed: &mut Vec<(PathBuf, String)>) {
        let failures = failed.len();
        for (rel, wanted) in open {
            let done = match wanted {
                None => Err(tr("move-job-note-unread")),
                Some(wanted) if self.notes.contains_key(&rel) => self.relink_buffer(tree, &rel, &wanted),
                Some(wanted) => self.relink_file(tree, &rel, &wanted),
            };
            match done {
                Ok(true) => changed.push(rel),
                Ok(false) => {}
                Err(why) => failed.push((rel, why)),
            }
        }
        if let Some(journal) = claims.and_then(Claims::journal).filter(|_| failed.len() == failures) {
            let _ = std::fs::remove_file(journal);
        }
    }

    /// The links of an open note, as one undo step, saved. False: it has the right links already.
    fn relink_buffer(&mut self, tree: &TreeGuard, rel: &Path, wanted: &Wanted) -> Result<bool, String> {
        let Some(doc) = self.notes.get(rel) else { return Err(tr("move-job-note-unread")) };
        if doc.unreadable.is_some() {
            return Err(tr("move-job-note-unread"));
        }
        let text = doc.text.to_string();
        let Some(new) = self.vault.as_ref().and_then(|v| v.rewritten_links(rel, &text, wanted)) else { return Ok(false) };
        if !self.rewrite_saved_note(tree, rel, &text, &new) {
            self.edit_note_text_held(tree, rel, &text, |_| Some(new.clone()))?;
        }
        let linked = self.notes.get(rel).is_some_and(|d| !d.dirty && self.vault.as_ref().is_some_and(|v| v.rewritten_links(rel, &d.text, wanted).is_none()));
        if linked {
            Ok(true)
        } else {
            Err(tr("move-job-note-unsaved"))
        }
    }

    /// The links of a note that was left to the window and has no buffer any more: in the file, as it is now. False: it has the right links.
    fn relink_file(&mut self, tree: &TreeGuard, rel: &Path, wanted: &Wanted) -> Result<bool, String> {
        let Some(v) = self.vault.as_mut() else { return Err(tr("move-job-note-unread")) };
        let text = crate::fsutil::read_to_string(v.abs(rel)).map_err(|e| e.to_string())?;
        let Some(new) = v.rewritten_links(rel, &text, wanted) else { return Ok(false) };
        match v.edit_note(tree, rel, |disk| (disk == text).then(|| new.clone())) {
            Ok(true) => {
                self.history.note_saved(rel);
                Ok(true)
            }
            Ok(false) => Err(tr("move-job-note-unsaved")),
            Err(e) => Err(e.to_string()),
        }
    }

    /// A buffer without edits holds what the file holds: the file gets the new links as the rewrite of a closed note does, with no `modified:`
    /// for what the person did not type, and the buffer takes them as one undo step. False: not written (edited, or the write failed).
    fn rewrite_saved_note(&mut self, tree: &TreeGuard, rel: &Path, text: &str, new: &str) -> bool {
        if self.notes.get(rel).is_none_or(|d| d.dirty) {
            return false;
        }
        let Some(v) = self.vault.as_mut() else { return false };
        if !matches!(v.edit_note(tree, rel, |disk| (disk == text).then(|| new.to_string())), Ok(true)) {
            return false;
        }
        if let Some(doc) = self.notes.get_mut(rel) {
            self.undo.of(rel).checkpoint(&doc.text);
            doc.text = new.to_string().into();
            doc.base = Stamp::of(new);
            self.undo.of(rel).checkpoint(new);
        }
        self.editors_follow(rel, text, new);
        self.history.note_saved(rel);
        true
    }

    /// The new index holds what is on disk; what is typed and not saved yet is put into it again.
    pub(super) fn index_unsaved_notes(&mut self) {
        let unsaved: Vec<PathBuf> = self.notes.iter().filter(|(_, d)| d.dirty).map(|(rel, _)| rel.clone()).collect();
        for rel in unsaved {
            if let (Some(doc), Some(v)) = (self.notes.get(&rel), self.vault.as_mut()) {
                v.set_note_text(&rel, &doc.text);
            }
        }
    }

    fn move_finish(&mut self, plan: Plan, tree: &Arc<TreeGuard>, result: Result<LinkUpdate, String>, failed: Vec<(PathBuf, String)>, open: OpenLinks) -> Option<Stage> {
        let Plan { rel, to, is_dir, tell, claims, gone, .. } = plan;
        match tell {
            Tell::Trashed { named, said } => {
                let brought = self.move_job.brought().take();
                self.trash_done(tree, &rel, result, brought, &named, said);
                return None;
            }
            Tell::Restored { from_view } => {
                self.restore_done(&rel, &to, result, from_view);
                return None;
            }
            _ => {}
        }
        let mut places = if result.is_err() { self.buffer_places(&rel, &to, is_dir) } else { Vec::new() };
        // another program had taken these away: this move did not, so it says nothing about where they are
        places.retain(|(old, _, _)| !gone.contains(old));
        // an error can come after the files moved (a lost connection): the disk says
        let happened = result.is_ok() || self.vault.as_ref().is_some_and(|v| v.abs(&rel).symlink_metadata().is_err() && v.abs(&to).symlink_metadata().is_ok());
        let why_not = result.as_ref().err().cloned();
        if let Err(why) = &result {
            self.toast_note(tr_args("move-job-failed", &[("name", rel_to_string(&rel).as_str()), ("why", why.as_str())]), rel.to_path_buf());
            self.forget_typed_titles();
        }
        let mut changed = result.unwrap_or_default();
        let mut failed = if happened { self.follow_move(Some(tree), &rel, &to, is_dir, &changed.changed, failed) } else { failed };
        self.settle_places(happened, places);
        self.settle_waiting(Some(tree));
        // (a scan that began before the move brings the old paths back)
        self.rescan.drop_flight();
        // (after the follow: a tab of a moved file has its new path by now)
        self.settle_after_swap();
        self.index_unsaved_notes();
        if happened {
            // (after the reload above: the buffers without edits hold what the disk holds)
            self.rewrite_open_notes(tree, claims.as_ref(), open, &mut changed.changed, &mut failed);
        }
        if let Tell::Finding(mut batch) = tell {
            batch.ended(&rel, if happened { Ok(changed.changed.len()) } else { Err(why_not.as_deref().unwrap_or_default()) });
            return self.batch_next(batch, tree.clone(), false);
        }
        if happened {
            self.tell_done(tree, (rel, to), tell, &changed, &failed);
        }
        None
    }

    /// The buffers at or below `rel` that have no file. One that cannot be looked at is not among them: it may be there.
    fn gone_below(&self, rel: &Path) -> Vec<PathBuf> {
        let Some(v) = self.vault.as_ref() else { return Vec::new() };
        let gone = |p: &PathBuf| p.starts_with(rel) && v.abs(p).symlink_metadata().is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound);
        self.buffer_paths().into_iter().filter(gone).collect()
    }

    /// The buffers a move was about, each with the path it was to get and where its file is now.
    fn buffer_places(&self, rel: &Path, to: &Path, is_dir: bool) -> Vec<(PathBuf, PathBuf, Place)> {
        let Some(v) = self.vault.as_ref() else { return Vec::new() };
        let target = |old: &Path| match old.strip_prefix(rel) {
            Ok(rest) if rest.as_os_str().is_empty() => Some(to.to_path_buf()),
            Ok(rest) if is_dir => Some(to.join(rest)),
            _ => None,
        };
        let moving = self.buffer_paths().into_iter().filter_map(|old| target(&old).map(|new| (old, new)));
        moving.map(|(old, new)| (place(&v.abs(&old), &v.abs(&new)), old, new)).map(|(at, old, new)| (old, new, at)).collect()
    }

    /// After a move that failed, when the whole did not move (a folder of which a part did): each buffer goes where its own file is. Where that
    /// cannot be told the buffer stays, and no save makes a file for it; so also when the whole moved and the file is not there.
    fn settle_places(&mut self, happened: bool, places: Vec<(PathBuf, PathBuf, Place)>) {
        for (old, new, at) in places {
            match at {
                Place::New if !happened => self.after_move(&old, &new, false, &[]),
                Place::Unknown => {
                    if let Some(v) = self.vault.as_mut() {
                        v.unplaced.insert(if happened { new } else { old });
                    }
                }
                _ => {}
            }
        }
    }

    fn tell_done(&mut self, tree: &TreeGuard, (rel, to): (PathBuf, PathBuf), tell: Tell, changed: &LinkUpdate, failed: &[(PathBuf, String)]) {
        match tell {
            Tell::Renamed { notice } => self.tell_renamed(&rel, &to, notice, changed, failed),
            Tell::Moved { into, person } => {
                self.tell_moved(&rel, &to, &into, changed, failed);
                // the person note is made inside the same hold as the move: a sync cannot get in between (SYNC-145)
                if let Some(p) = &person {
                    self.make_person_note(tree, &to, p.created.as_deref());
                }
            }
            Tell::Trashed { .. } | Tell::Restored { .. } | Tell::Finding(_) => {}
        }
    }

    /// PPL-067: what an interrupted move left of the waiting values is done now; without the lock, as soon as it is free.
    pub(super) fn settle_waiting(&mut self, tree: Option<&TreeGuard>) {
        self.move_job.unsettled = tree.is_none();
        let Some(tree) = tree else { return };
        self.groups_follow_moves(tree);
        let Some(v) = self.vault.as_ref() else { return };
        v.settle_waiting(tree, &move_journal::default_base());
        self.waiting_changed();
    }

    /// What waits to be written into a file follows that file (VAULT-072): downloads, uploads and group updates.
    pub(super) fn follow_waiting_work(&mut self, remap: &dyn Fn(&Path) -> Option<PathBuf>) {
        self.link_downloads.moved(remap);
        self.history.groups.moved(remap);
        if let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) {
            self.dms.moved(&root, remap);
        }
    }

    /// What [`Self::settle_waiting`] could not do without the lock is done as soon as it is free. Asked in every frame: the move job is polled only while a move runs.
    pub(super) fn settle_retry(&mut self) {
        if self.move_job.unsettled {
            let tree = self.try_hold_sync_tree_or_wake(self.ctx.clone());
            self.settle_waiting(tree.as_ref());
        }
    }

    /// A file was moved without the lock of this window (the move of the source folders): the waiting updates of the group lists take its new path as soon as the lock is free (VAULT-077).
    pub(super) fn follow_later(&mut self, from: &Path, to: &Path) {
        self.move_job.unfollowed.push((from.to_path_buf(), to.to_path_buf(), false));
        self.move_job.unsettled = true;
    }

    /// Whether a move ended whose new paths the waiting updates of the group lists do not have yet: none of them starts until then (VAULT-077).
    pub(super) fn moves_unfollowed(&self) -> bool {
        !self.move_job.unfollowed.is_empty()
    }

    /// The waiting updates of the group lists take the new paths of the moves made, one after the other (VAULT-077).
    fn groups_follow_moves(&mut self, tree: &TreeGuard) {
        let moves = std::mem::take(&mut self.move_job.unfollowed);
        if moves.is_empty() {
            return;
        }
        self.groups_moved(tree, &|p| moves.iter().fold(None, |at: Option<PathBuf>, (rel, to, is_dir)| moved_path(rel, to, *is_dir, at.as_deref().unwrap_or(p)).or(at)));
    }

    /// What the window does after files moved, under the hold of the move. Returns the notes whose links could not be written, with why.
    pub(super) fn follow_move(&mut self, tree: Option<&TreeGuard>, rel: &Path, to: &Path, is_dir: bool, changed: &[PathBuf], failed: Vec<(PathBuf, String)>) -> Vec<(PathBuf, String)> {
        // (the waiting values first, as they name the note: PPL-067)
        if let Some(tree) = tree {
            self.waiting_moved(tree, rel, to);
        }
        self.after_move(rel, to, is_dir, changed);
        self.move_job.unfollowed.push((rel.to_path_buf(), to.to_path_buf(), is_dir));
        if let Some(tree) = tree {
            self.groups_follow_moves(tree);
        }
        // (not in `after_move`, which the move of the source folders calls without the lock: only the file list and the rename mark the homes of sinks, XWIKI-148)
        if let Some(tree) = tree {
            self.mark_moved_into_homes(tree, rel, to, is_dir);
        }
        let failed = self.rewrite_reasons(failed);
        self.remember_open_files();
        failed
    }

    pub(super) fn tell_renamed(&mut self, rel: &Path, to: &Path, notice: Option<String>, changed: &LinkUpdate, failed: &[(PathBuf, String)]) {
        if let Some(m) = rewrite_problems("Renamed", &changed.changed, failed) {
            self.say(crate::messages::Message::new(format!("{m}{}{}", formula_problems(changed), diagram_index::diagram_problems(changed))).open(crate::messages::Target::Note(to.to_path_buf())));
        } else {
            let shown = to.file_name().map(|n| markdown::strip_md_ext(&n.to_string_lossy()).to_string()).unwrap_or_default();
            let head = notice.unwrap_or_else(|| format!("Renamed to “{shown}”"));
            let text = format!("{head}{}{}{}{}", links_message(changed), formula_problems(changed), diagram_index::diagram_problems(changed), self.left_addons_notice(rel, to));
            self.say(crate::messages::Message::new(text).open(crate::messages::Target::Note(to.to_path_buf())));
        }
    }

    pub(super) fn tell_moved(&mut self, rel: &Path, to: &Path, into: &Path, changed: &LinkUpdate, failed: &[(PathBuf, String)]) {
        if let Some(m) = rewrite_problems("Moved", &changed.changed, failed) {
            self.toast_note(format!("{m}{}{}", formula_problems(changed), diagram_index::diagram_problems(changed)), to.to_path_buf());
        }
        if !into.as_os_str().is_empty() {
            self.tree.expanded.insert(into.to_path_buf());
        }
        let name = rel.file_name().map(|n| markdown::strip_md_ext(&n.to_string_lossy()).to_string()).unwrap_or_default();
        let place = if into.as_os_str().is_empty() { "the vault".to_string() } else { format!("“{}”", rel_to_string(into)) };
        let text = format!("Moved “{name}” to {place}{}{}{}{}", links_message(changed), formula_problems(changed), diagram_index::diagram_problems(changed), self.left_addons_notice(rel, to));
        self.say(crate::messages::Message::new(text).open(crate::messages::Target::Note(to.to_path_buf())));
    }

    /// Drop the move that only waits for the lock: nothing was changed.
    pub(crate) fn cancel_waiting_move(&mut self) {
        if self.move_job.waiting() {
            self.move_job.stage = None;
            self.forget_typed_titles();
            self.toast(tr("move-job-cancelled"));
        }
    }

    /// The end of the program: a move that has ended is followed, one that runs is left to itself (its journal finishes it at the next start)
    /// and its lock is free as soon as its thread is done. The buffers then still name the old paths, so nothing is written from them any more:
    /// what is not saved goes to the recovery folder.
    pub(crate) fn move_job_at_end(&mut self) {
        if matches!(self.move_job.stage, Some(Stage::Running { .. })) {
            self.move_job_poll(0.0);
        }
        self.move_job.left |= matches!(self.move_job.stage, Some(Stage::Running { .. }));
        self.move_job.stage = None;
    }

    /// Whether this frame is not the window's usual one: a session that ends has saved everything and holds the files (DATA-038), and while a move runs
    /// only what [`ShaleApp::move_frame`] calls runs (VAULT-072).
    pub(super) fn frame_taken(&mut self, ui: &mut egui::Ui) -> bool {
        if self.program_end.ended_by_system() {
            return true;
        }
        let moving = self.move_job.running();
        if moving {
            self.move_frame(ui);
        }
        moving
    }
}

/// For the tests: a rename or a move as the window makes it, run until it has ended.
#[cfg(test)]
impl ShaleApp {
    pub fn rename(&mut self, rel: &Path, new_name: &str) -> Result<(), String> {
        self.start_rename(rel, new_name)?;
        self.finish_move_job();
        Ok(())
    }

    /// Move `rel` into the folder `into`; `Ok` with the path it has now.
    pub fn move_into(&mut self, rel: &Path, into: &Path) -> Result<PathBuf, String> {
        if rel.parent().unwrap_or(Path::new("")) == into {
            return Ok(rel.to_path_buf());
        }
        let to = self.check_move_target(rel, into)?.1;
        self.start_move(rel, into)?;
        self.finish_move_job();
        match self.vault.as_ref().is_some_and(|v| v.abs(&to).exists()) {
            true => Ok(to),
            false => Err(format!("not moved: {:?}", self.toasts)),
        }
    }

    /// Take every step of the move job, as frames would. The number of steps only guards against a hang (DEV-130); a step is a
    /// millisecond of the clock that the wait for the lock counts.
    pub(crate) fn finish_move_job(&mut self) {
        for step in 0..120_000u32 {
            self.move_job_poll(f64::from(step) / 1000.0);
            if !self.move_job.running() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        panic!("the move job did not end");
    }
}
