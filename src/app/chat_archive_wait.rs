//! A chat save that waits (CHAT-580, CHAT-581, #1419). A click on "Save to vault" never waits in the frame: the request is queued with the vault it was clicked in,
//! prepared when its timeline and files are here (30 seconds at most), and written when the lock on the vault's files is free, in the order of the clicks and with
//! the lock taken once. A save the person asked for is then either on disk in the vault where it was clicked, or in the recovery folder, or still waiting while
//! the program and the vault are open, or cancelled by the person, or told to have failed while the window is still open: leaving the vault, closing the window and
//! the end of the program each have a rule for it (`defer_leave`, `prepare_vault_switch`, `arrival_waits_for_saves`, `archive_keep`, `archive_drop_vault`).
//!
//! **A close** (DATA-037): the saves that wait are one step of `keep_texts`, so a close has one question for everything. The check of a close only tries the lock: a save that
//! can still go through is listed as waiting and nothing of it is put into the recovery folder. The end of the program, which cannot wait any longer, writes or rescues it.

use super::keep_texts::Unkept;
use super::ShaleApp;
use crate::chat::archive::consent;
use crate::chat::archive::save::{self, Job};
use crate::chat::archive::state::{self, Pending, Prepared, Request, Step, What};
use crate::chat::{Attachment, ChatRef};
use crate::i18n::{tr, tr_args};
use eframe::egui;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// While the source folders are being moved a save looks again this often.
const MOVE_EVERY: Duration = Duration::from_secs(1);

/// A little after the end of the wait for files, so that the frame it asks for is past it.
const SLACK: Duration = Duration::from_millis(50);

/// What the recovery folder gets of an attachment when there are no bytes to give.
fn no_bytes(_: &Attachment) -> Option<Arc<Vec<u8>>> {
    None
}

/// What the question of a close knows a waiting save by (DATA-037).
fn save_id(p: &Pending) -> String {
    format!("chat-save:{}", p.id)
}

/// What the question of a close says of a save: why it could not be made, or what it waits for.
fn save_why(p: &Pending) -> String {
    match (&p.stuck, &p.ready, &p.req.what) {
        (Some(why), _, _) => why.clone(),
        (None, Some(_), _) => tr("keep-why-chat-sync"),
        (None, None, What::Thread { .. }) => tr("keep-why-chat-thread"),
        (None, None, _) => tr("keep-why-chat-files"),
    }
}

/// Who runs over the saves that wait.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Run {
    /// a frame of the window, or a leave of the vault: a save that fails is told and ends
    Frame,
    /// a frame while the question of a close is open: as `Check`, but a save that is stuck is left alone (not a try in every frame)
    Asking,
    /// the check of a close (also "Try again"): a save that fails goes to the recovery folder, and one that cannot go there either stays, stuck, for the question
    Check,
}

/// Is this save tried now? (A stuck one waits for "Try again" while the question is open.)
fn tries(p: &Pending, run: Run) -> bool {
    p.ready.is_some() && !(run == Run::Asking && p.stuck.is_some())
}

impl ShaleApp {
    /// Does a chat save wait (for the files, for a thread or for the lock)? Leaving the vault and closing the window wait for it.
    pub(crate) fn archive_waits(&self) -> bool {
        !self.chat.archive.pending.is_empty()
    }

    /// A request was clicked and the consent is given: queue it with the vault of the click and try it at once, so that a free lock saves in this very frame.
    pub(super) fn archive_queue(&mut self, req: Request) {
        let root = self.vault.as_ref().map(|v| crate::known_vaults::canonical(&v.root)).unwrap_or_default();
        let now = Instant::now();
        self.chat.archive.pending.push(Pending::new(req, now, root));
        let ctx = self.ctx.clone();
        self.archive_run(ctx.as_ref(), now);
    }

    /// One run over the saves that wait: they are prepared, checked, and written when the lock is free right now (it never waits for the lock: the release wakes the
    /// window, PERF-027). What is not written stays in `pending`, in the order of the clicks. `now` is the time of the frame.
    pub(crate) fn archive_run(&mut self, ctx: Option<&egui::Context>, now: Instant) {
        self.archive_run_as(ctx, now, if self.close_hold.asking() { Run::Asking } else { Run::Frame });
    }

    /// [`Self::archive_run`] for who runs it. A save that the person gave up in a close that is under way is not touched: it is dropped at the end of the program, or it
    /// waits on when the window stays after all.
    fn archive_run_as(&mut self, ctx: Option<&egui::Context>, now: Instant, run: Run) {
        let list = std::mem::take(&mut self.chat.archive.pending);
        if list.is_empty() {
            return;
        }
        let waited = list.len();
        let (given_up, list): (Vec<Pending>, Vec<Pending>) = list.into_iter().partition(|p| self.close_hold.given_up(&save_id(p)));
        self.chat.archive.noting = run != Run::Frame;
        let list = self.archive_prepare(list, now, false);
        let mut left = self.archive_checked(list);
        if left.iter().any(|p| tries(p, run)) {
            left = self.archive_write_ready(left, ctx, run);
        }
        self.chat.archive.noting = false;
        left.append(&mut self.chat.archive.pending);
        left.extend(given_up);
        left.sort_by_key(|p| p.id);
        self.chat.archive.pending = left;
        if let (Run::Asking, true, Some(ctx)) = (run, self.chat.archive.pending.len() != waited, ctx) {
            // the question was drawn before this: it follows the list in the next frame, and closes the window when nothing is left
            ctx.request_repaint();
        }
    }

    /// Every request whose timeline and files are not here yet is asked again; one that has them is `ready`. A request that cannot be prepared ends with its words.
    /// `at_exit`: nothing is waited for any longer (the files that are not here are told, a thread that is not loaded fails).
    fn archive_prepare(&mut self, list: Vec<Pending>, now: Instant, at_exit: bool) -> Vec<Pending> {
        let mut out = Vec::with_capacity(list.len());
        for mut p in list {
            if p.ready.is_none() {
                let give_up = at_exit || now.saturating_duration_since(p.since) > state::FILE_WAIT;
                match state::prepare(&mut self.chat, &p.req, give_up) {
                    Step::Wait => {}
                    Step::Fail(why) => {
                        self.archive_ended(&p.req, why);
                        continue;
                    }
                    Step::Ready(prepared) => p.ready = Some(prepared),
                }
            }
            out.push(p);
        }
        out
    }

    /// A request goes into the vault where it was clicked and into no other, and needs its account and its consent: else it ends, and the person is told that nothing
    /// was saved (the account or the consent may be gone while it waited).
    fn archive_checked(&mut self, list: Vec<Pending>) -> Vec<Pending> {
        let open = self.vault.as_ref().map(|v| crate::known_vaults::canonical(&v.root));
        let mut keep = Vec::with_capacity(list.len());
        for p in list {
            let why = if open.as_ref() != Some(&p.root) {
                Some("The vault was left, so the chat messages were not saved.".to_string())
            } else {
                match self.cfg.chat_accounts.iter().find(|e| e.id == p.req.chat.account) {
                    None => Some("The account of these chat messages is not here any more, so nothing was saved.".to_string()),
                    Some(e) if !consent::given(e) => Some("The consent for saving chats was withdrawn, so nothing was saved.".to_string()),
                    Some(_) => None,
                }
            };
            match why {
                Some(why) => self.archive_ended(&p.req, why),
                None => keep.push(p),
            }
        }
        keep
    }

    /// Write the requests that are ready, with the lock taken once for all of them. None is written while the source folders are being moved, or while the lock is
    /// held by a sync (the request stays and the release of the lock wakes the window). Returns what is left.
    fn archive_write_ready(&mut self, list: Vec<Pending>, ctx: Option<&egui::Context>, run: Run) -> Vec<Pending> {
        if self.addons_move.running() {
            if let Some(ctx) = ctx {
                ctx.request_repaint_after(MOVE_EVERY);
            }
            return list;
        }
        let Some(tree) = self.try_hold_sync_tree_or_wake(ctx.cloned()) else { return list };
        let mut left = Vec::with_capacity(list.len());
        for p in list {
            if tries(&p, run) {
                left.extend(self.archive_write_one(&tree, p, run));
            } else {
                left.push(p);
            }
        }
        left
    }

    /// Write one request that is ready; the caller holds the lock. A failure is told and ends the request; in a close its messages go to the recovery folder first, as any text
    /// that cannot be saved (DATA-011), and when that fails too the request is given back, stuck: the question lists it, and "Try again" tries it again.
    fn archive_write_one(&mut self, tree: &crate::git::TreeGuard, mut p: Pending, run: Run) -> Option<Pending> {
        let prepared = p.ready.as_mut()?;
        let Err(why) = self.archive_save(tree, &p.req, prepared) else { return None };
        if run == Run::Frame {
            self.archive_ended(&p.req, why);
            return None;
        }
        match self.archive_rescue(&p.req, p.ready.as_mut()) {
            Ok(path) => {
                self.archive_forget_link(&p.req);
                self.toast(format!("A chat save could not be made ({why}); its messages are in the recovery folder: {}", path.display()));
                None
            }
            Err(e) => {
                eprintln!("a chat save could not be made ({why}) and could not be rescued either: {e}");
                p.stuck = Some(why);
                Some(p)
            }
        }
    }

    /// The wish to copy the link of the message of a request that will not be written.
    fn archive_forget_link(&mut self, req: &Request) {
        if let What::Range { from, to } = &req.what {
            if from == to && self.chat.archive.link_after_save.as_ref() == Some(from) {
                self.chat.archive.link_after_save = None;
            }
        }
    }

    /// A request ended without being written: the person is told, whoever waits for the saves is told (`failed`), and the wish to copy its link is dropped.
    pub(super) fn archive_ended(&mut self, req: &Request, why: String) {
        self.archive_forget_link(req);
        self.toast(why.clone());
        if self.chat.archive.noting {
            // a toast of a window that closes is never read: the question of the close says it
            self.chat.archive.ended.push(why.clone());
        }
        self.chat.archive.failed = Some(why);
    }

    /// A frame after the run: what waits for files asks for a frame at the moment the wait is over, so that it ends in a window at rest (CHAT-403).
    pub(super) fn archive_pending_repaint(&self, ctx: &egui::Context, now: Instant) {
        for p in self.chat.archive.pending.iter().filter(|p| p.ready.is_none()) {
            ctx.request_repaint_after(state::FILE_WAIT.saturating_sub(now.saturating_duration_since(p.since)) + SLACK);
        }
    }

    /// The saves that wait are tried now, before a vault is left by a way that does not wait (`prepare_vault_switch`): true when none is left. A save that is left, or one
    /// that failed, stops the leave with a message (like a buffer that could not be saved); the save stays where it is. This is done before the buffers are saved,
    /// because a save may land in an open buffer.
    pub(crate) fn archive_settle_for_leave(&mut self) -> bool {
        if self.chat.archive.pending.is_empty() {
            return true;
        }
        self.chat.archive.failed = None;
        let ctx = self.ctx.clone();
        self.archive_run(ctx.as_ref(), Instant::now());
        if let Some(why) = self.chat.archive.failed.take() {
            self.toast(format!("A chat save failed ({why}), so the vault is not left."));
            return false;
        }
        let Some(first) = self.chat.archive.pending.first() else { return true };
        let line = first.line();
        self.toast(format!("{line}, so the vault is not left. Try again when it is done, or cancel the save on its chat tab."));
        false
    }

    /// The step of `keep_texts` for the chat saves that wait (DATA-037, CHAT-581); what is kept nowhere is returned. **The check of a close** tries the saves with one try for
    /// the lock: one that still waits is returned as waiting, with the note it would become, and nothing of it goes to the recovery folder, because it can still go through.
    /// **The end of the program** has nobody left to wait with: `archive_finish_at_exit`.
    pub(super) fn archive_keep(&mut self) -> Vec<Unkept> {
        if self.program_end.ending() {
            return self.archive_finish_at_exit();
        }
        let ctx = self.ctx.clone();
        self.archive_run_as(ctx.as_ref(), Instant::now(), Run::Check);
        let mut out = Vec::new();
        let mut list = std::mem::take(&mut self.chat.archive.pending);
        for p in &mut list {
            if let Some(prepared) = &mut p.ready {
                state::refresh_events(&mut prepared.events, &state::loaded_events(&self.chat, &p.req.chat));
            }
            // the person made a copy of it ("Save a copy elsewhere…"): it is kept, and the end tries the vault once more
            if !self.archive_is_placed(p) {
                out.push(self.archive_unkept(p));
            }
        }
        self.chat.archive.pending = list;
        self.archive_add_ended(&mut out);
        out
    }

    /// A waiting save as the question of a close lists it.
    fn archive_unkept(&self, p: &Pending) -> Unkept {
        let name = tr_args("keep-name-chat", &[("room", self.archive_room_name(&p.req.chat).as_str())]);
        let (rel, bytes) = self.archive_note(p).map_or((PathBuf::new(), None), |(rel, text)| (rel, Some(text.into_bytes())));
        Unkept { waits: p.stuck.is_none(), ..Unkept::new(&save_id(p), name, save_why(p), rel, bytes) }
    }

    /// The saves that ended unwritten in this close (the account or the thread is gone): there is nothing to copy, and the question says why.
    fn archive_add_ended(&self, list: &mut Vec<Unkept>) {
        for (n, why) in self.chat.archive.ended.iter().enumerate() {
            let id = format!("chat-ended:{n}");
            if !list.iter().any(|u| u.id == id) {
                list.push(Unkept::new(&id, tr("keep-name-chat-step"), why.clone(), PathBuf::new(), None));
            }
        }
    }

    /// Every frame of the question of a close: a save that was written since (or cancelled) leaves the list, and the words of one that waits are those of now.
    pub(super) fn archive_follow_question(&self, list: &mut Vec<Unkept>) {
        list.retain_mut(|u| {
            if !u.id.starts_with("chat-save:") {
                return true;
            }
            let Some(p) = self.chat.archive.pending.iter().find(|p| save_id(p) == u.id) else { return false };
            (u.why, u.waits) = (save_why(p), p.stuck.is_none());
            true
        });
        self.archive_add_ended(list);
    }

    /// The note a waiting save would become, with the consent only.
    fn archive_note(&self, p: &Pending) -> Option<(PathBuf, String)> {
        self.archive_rescue_text(&p.req, p.ready.as_ref()?).ok()
    }

    /// Is the note of this save whole in a copy that the person made (DATA-037)?
    fn archive_is_placed(&self, p: &Pending) -> bool {
        self.archive_note(p).is_some_and(|(_, text)| self.close_hold.placed.holds(&save_id(p), text.as_bytes()).is_some())
    }

    /// Is there a save at the end of the program that is worth the wait for the lock? Not one that the person gave up or made a copy of.
    pub(super) fn archive_needs_wait(&self) -> bool {
        self.chat.archive.pending.iter().any(|p| !self.close_hold.given_up(&save_id(p)) && !self.archive_is_placed(p))
    }

    /// The end of the program (`archive_keep`, for a close and for the end of a session): nobody is asked and no window is left to wait with, so the saves that
    /// wait are written now, with one wait for the lock, as long as the end allows (`keep_texts`); files and threads that are not here are not waited for. A save that
    /// cannot be made (the lock does not come, the write fails) is put into the recovery folder as the note it would have become, with the files that are here, and only when
    /// the consent is given; nothing is written anywhere else. A save the person gave up ("Close without them") is dropped and written nowhere. It is done before the open
    /// files are saved (a save may land in a buffer). It runs no program. What is kept in no place is returned.
    pub(crate) fn archive_finish_at_exit(&mut self) -> Vec<Unkept> {
        let mut list = std::mem::take(&mut self.chat.archive.pending);
        list.retain(|p| !self.close_hold.given_up(&save_id(p)));
        if list.is_empty() {
            return Vec::new();
        }
        // what ends here is told on stderr (the toasts are never seen at the end); no name of a file and no text of a message is printed
        let told = self.toasts.len();
        let list = self.archive_prepare(list, Instant::now(), true);
        let ready = self.archive_checked(list);
        for (m, _) in self.toasts.iter().skip(told) {
            eprintln!("a chat save was not made: {m}");
        }
        if ready.is_empty() {
            return Vec::new();
        }
        let mut unkept = Vec::new();
        let tree = self.hold_sync_tree_following();
        for mut p in ready {
            let Some(prepared) = p.ready.as_mut() else { continue };
            let made = match &tree {
                Some(tree) => self.archive_save(tree, &p.req, prepared),
                None => Err("the files of the vault were in use".to_string()),
            };
            let Err(why) = made else { continue };
            // (a copy of the person holds the messages, not the files: with files the rescue is made all the same)
            if p.ready.as_ref().is_some_and(|r| r.files.is_empty()) && self.archive_is_placed(&p) {
                continue;
            }
            match self.archive_rescue(&p.req, p.ready.as_mut()) {
                Ok(path) => eprintln!("a chat save could not be made ({why}); its messages are in the recovery folder: {}", path.display()),
                Err(e) => {
                    eprintln!("a chat save could not be made ({why}) and could not be rescued either: {e}");
                    p.stuck = Some(why);
                    unkept.push(self.archive_unkept(&p));
                }
            }
        }
        unkept
    }

    /// The name of a room, or its id when it is not known.
    fn archive_room_name(&self, chat: &ChatRef) -> String {
        self.chat.account(&chat.account).and_then(|a| a.rooms.get(&chat.room)).map(|r| r.name.clone()).unwrap_or_else(|| chat.room.clone())
    }

    /// The note that the messages of a request would have become, and its place below a folder. Only when the account has given the consent.
    fn archive_rescue_text(&self, req: &Request, prepared: &Prepared) -> Result<(PathBuf, String), String> {
        let entry = self.cfg.chat_accounts.iter().find(|e| e.id == req.chat.account).ok_or("the account is not here any more")?;
        if !consent::given(entry) {
            return Err("storing chats is not consented to".to_string());
        }
        let room_name = self.archive_room_name(&req.chat);
        let job = Job { entry, room_id: &req.chat.room, room_name: &room_name, folder: Path::new(""), scope: prepared.scope, thread_root: prepared.thread_root.as_deref(), events: &prepared.events, bytes: &no_bytes };
        save::rescue_text(&job).ok_or_else(|| "there is no message to keep".to_string())
    }

    /// Put the messages of a request that is ready into the recovery folder, as the note a save would have made, and the files that are here beside it (DATA-011). Only
    /// when the account has given the consent. Returns where the note went.
    pub(crate) fn archive_rescue(&self, req: &Request, ready: Option<&mut Prepared>) -> Result<PathBuf, String> {
        let prepared = ready.ok_or("its messages were not here yet")?;
        // the messages as they are now, as a save would write them: one that was deleted or edited while the save waited is not rescued with its old text or its file (CHAT-581)
        state::refresh_events(&mut prepared.events, &state::loaded_events(&self.chat, &req.chat));
        let (rel, text) = self.archive_rescue_text(req, prepared)?;
        let (root, date) = (&self.recovery.root, crate::today::today_string());
        let note = crate::recovery::rescue(root, &date, &rel, text.as_bytes()).map_err(|e| e.to_string())?;
        // the files go beside the note by the same function as the files of a save in the vault: a name from a server becomes one clean file name with the harmless suffix and the
        // mark of a download, nothing is reached through a link or overwritten (SEC-047, SEC-091)
        let day = root.join(&date);
        let beside = note.strip_prefix(&day).map_err(|e| e.to_string())?.with_extension("");
        for e in &prepared.events {
            let Some(a) = save::attachment_of(e) else { continue };
            let Some(bytes) = prepared.files.get(&a.source) else { continue };
            if let Err(e) = crate::media::in_folder::save_private(&crate::git::TreeLock::for_vault(&day).hold(), &day, &beside, &a.name, bytes, false) {
                eprintln!("a file of a chat save could not be rescued: {e}");
            }
        }
        Ok(note)
    }

    /// The vault is being dropped (`drop_vault_state`, the last guard): what the gates before it let through, which is nothing, is not lost silently. A save that is ready goes
    /// to the recovery folder, and each is told; then the archive forgets the vault. An answer to a question about deleted messages that was not done is told, too.
    pub(crate) fn archive_drop_vault(&mut self) {
        let list = std::mem::take(&mut self.chat.archive.pending);
        for mut p in list {
            let line = p.line();
            let told = match self.archive_rescue(&p.req, p.ready.as_mut()) {
                Ok(path) => format!("{line}, but the vault was left. The messages are in the recovery folder: {}", path.display()),
                Err(why) => format!("{line}, but the vault was left, so nothing was saved ({why})."),
            };
            self.toast(told);
        }
        // the question for the consent that carried a save is closed with the vault: the save was asked for in it, and nothing was written
        if self.chat.archive.prompt.as_ref().is_some_and(|p| matches!(p.then, Some(state::Then::Save(_)))) {
            self.toast("The question about saving chat messages was closed because the vault was left. Nothing was saved.".to_string());
        }
        if !self.chat.archive.answers.is_empty() {
            self.toast("Your answer about text below deleted messages was not done. It is asked again when the vault is opened.".to_string());
        }
        self.chat.archive.drop_vault();
    }
}
