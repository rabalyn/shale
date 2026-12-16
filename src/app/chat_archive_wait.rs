//! A chat save that waits (CHAT-580, CHAT-581, #1419). A click on "Save to vault" never waits in the frame: the request is queued with the vault it was clicked in,
//! prepared when its timeline and files are here (30 seconds at most), and written when the lock on the vault's files is free, in the order of the clicks and with
//! the lock taken once. A save the person asked for is then either on disk in the vault where it was clicked, or in the recovery folder, or still waiting while
//! the program and the vault are open, or cancelled by the person, or told to have failed while the window is still open: leaving the vault, closing the window and
//! the end of the program each have a rule for it (`defer_leave`, `prepare_vault_switch`, `vault_load_step`, `archive_may_close`, `archive_finish_at_exit`,
//! `archive_drop_vault`).

use super::ShaleApp;
use crate::chat::archive::save::{self, Job};
use crate::chat::archive::state::{self, Closing, Pending, Prepared, Request, Step, What};
use crate::chat::archive::{consent, ui as aui};
use crate::chat::Attachment;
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
        let list = std::mem::take(&mut self.chat.archive.pending);
        if list.is_empty() {
            return;
        }
        let list = self.archive_prepare(list, now, false);
        let mut left = self.archive_checked(list);
        if left.iter().any(|p| p.ready.is_some()) {
            left = self.archive_write_ready(left, ctx);
        }
        left.append(&mut self.chat.archive.pending);
        self.chat.archive.pending = left;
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
    fn archive_write_ready(&mut self, list: Vec<Pending>, ctx: Option<&egui::Context>) -> Vec<Pending> {
        if self.addons_move.running() {
            if let Some(ctx) = ctx {
                ctx.request_repaint_after(MOVE_EVERY);
            }
            return list;
        }
        let Some(_tree) = self.try_hold_sync_tree_or_wake(ctx.cloned()) else { return list };
        let mut left = Vec::with_capacity(list.len());
        for p in list {
            if p.ready.is_some() {
                self.archive_write_one(p);
            } else {
                left.push(p);
            }
        }
        left
    }

    /// Write one request that is ready; the caller holds the lock. A failure is told and ends the request.
    fn archive_write_one(&mut self, p: Pending) {
        let Pending { req, ready, .. } = p;
        let Some(mut prepared) = ready else { return };
        if let Err(why) = self.archive_save(&req, &mut prepared) {
            self.archive_ended(&req, why);
        }
    }

    /// A request ended without being written: the person is told, whoever waits for the saves is told (`failed`), and the wish to copy its link is dropped.
    pub(super) fn archive_ended(&mut self, req: &Request, why: String) {
        if let What::Range { from, to } = &req.what {
            if from == to && self.chat.archive.link_after_save.as_ref() == Some(from) {
                self.chat.archive.link_after_save = None;
            }
        }
        self.toast(why.clone());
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

    /// The window was asked to close (a line next to `close_requested`, CHAT-581): true when it may. While a save waits it may not: the close is cancelled, a small window
    /// says why, and the window closes by itself when the last save is written (`archive_close_tick`).
    pub(crate) fn archive_may_close(&mut self, ctx: &egui::Context) -> bool {
        if self.chat.archive.pending.is_empty() {
            return true;
        }
        self.chat.archive.failed = None;
        self.archive_run(Some(ctx), Instant::now());
        let a = &mut self.chat.archive;
        if a.pending.is_empty() {
            return match a.failed.take() {
                None => true,
                Some(why) => {
                    a.closing = Closing::Failed(why);
                    false
                }
            };
        }
        a.closing = Closing::Waiting;
        false
    }

    /// Every frame: the window that waits for a save before it closes, and the close itself when the last one is written. A save that failed keeps the window open.
    pub(super) fn archive_close_tick(&mut self, ctx: &egui::Context) {
        let a = &mut self.chat.archive;
        let state = a.closing.clone();
        let text = match state {
            Closing::No => return,
            Closing::Waiting if a.pending.is_empty() => {
                match a.failed.take() {
                    None => {
                        a.closing = Closing::No;
                        self.archive_close(ctx);
                    }
                    Some(why) => a.closing = Closing::Failed(why),
                }
                return;
            }
            Closing::Waiting => format!("{}. Shale closes when it is saved.", a.pending[0].line()),
            Closing::Failed(why) => format!("A chat save failed, so Shale stays open: {why}"),
        };
        match aui::closing_window(ctx, &text, &mut self.chat.rects) {
            Some(aui::CloseAnswer::Stay) => {
                // the person stays: a close that a held message started (Send now) does not close the window behind their back
                self.chat.archive.closing = Closing::No;
                self.chat.quit = crate::chat::composer::hold::Quit::No;
            }
            Some(aui::CloseAnswer::CloseWithoutSaving) => self.archive_give_up(ctx),
            None => {}
        }
    }

    /// "Close without saving": the person gives up the saves that wait. Nothing is written, and the window closes.
    pub(crate) fn archive_give_up(&mut self, ctx: &egui::Context) {
        let a = &mut self.chat.archive;
        a.pending.clear();
        a.link_after_save = None;
        a.failed = None;
        a.closing = Closing::No;
        self.archive_close(ctx);
    }

    /// Ask the window to close, unless messages that were sent with "Send now" are still being handed over: the branch of `Quit::Leaving` closes it when they are stored
    /// (`archive_leaving_tick`), and a close before that would cut them off.
    fn archive_close(&mut self, ctx: &egui::Context) {
        if !matches!(self.chat.quit, crate::chat::composer::hold::Quit::Leaving(_)) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    /// Every frame while messages were sent with "Send now" and the window is leaving (`Quit::Leaving`): a chat save that waits shows the window of the close once (it also catches
    /// a failure), and the window closes when the messages are stored, no save waits and no window is open.
    pub(crate) fn archive_leaving_tick(&mut self, ctx: &egui::Context) {
        if self.archive_waits() && self.chat.archive.closing == Closing::No {
            self.archive_may_close(ctx);
        }
        if self.chat.may_close() && !self.archive_waits() && self.chat.archive.closing == Closing::No {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }

    /// The end of the program (`on_exit`): nobody is asked and no window is left to wait with, so the saves that wait are written now, with the lock waited for for `wait`
    /// at the longest (`give_up`: files and threads that are not here are not waited for). A save that cannot be made (the lock does not come, the write fails) is put
    /// into the recovery folder as the note it would have become, with the files that are here, and only when the consent is given; nothing is written anywhere
    /// else. This is the first thing `on_exit` does, before the buffers are saved (a save may land in a buffer). Self-contained, so that a forced end of the session can
    /// call it with its own deadline.
    pub(crate) fn archive_finish_at_exit(&mut self, wait: Duration) {
        let list = std::mem::take(&mut self.chat.archive.pending);
        if list.is_empty() {
            return;
        }
        // what ends here is told on stderr (the toasts are never seen at the end); no name of a file and no text of a message is printed
        let told = self.toasts.len();
        let list = self.archive_prepare(list, Instant::now(), true);
        let ready = self.archive_checked(list);
        for (m, _) in self.toasts.iter().skip(told) {
            eprintln!("a chat save was not made: {m}");
        }
        if ready.is_empty() {
            return;
        }
        let before = self.sync.tree_wait.replace(wait);
        let tree = self.hold_sync_tree_following();
        self.sync.tree_wait = before;
        for p in ready {
            let Pending { req, ready, .. } = p;
            let Some(mut prepared) = ready else { continue };
            let made = if tree.is_some() { self.archive_save(&req, &mut prepared) } else { Err("the files of the vault were in use".to_string()) };
            let Err(why) = made else { continue };
            match self.archive_rescue(&req, Some(&mut prepared)) {
                Ok(path) => eprintln!("a chat save could not be made ({why}); its messages are in the recovery folder: {}", path.display()),
                Err(e) => eprintln!("a chat save could not be made ({why}) and could not be rescued either: {e}"),
            }
        }
    }

    /// Put the messages of a request that is ready into the recovery folder, as the note a save would have made, and the files that are here beside it (DATA-011). Only
    /// when the account has given the consent. Returns where the note went.
    pub(crate) fn archive_rescue(&self, req: &Request, ready: Option<&mut Prepared>) -> Result<PathBuf, String> {
        let prepared = ready.ok_or("its messages were not here yet")?;
        // the messages as they are now, as a save would write them: one that was deleted or edited while the save waited is not rescued with its old text or its file (CHAT-581)
        state::refresh_events(&mut prepared.events, &state::loaded_events(&self.chat, &req.chat));
        let entry = self.cfg.chat_accounts.iter().find(|e| e.id == req.chat.account).ok_or("the account is not here any more")?;
        if !consent::given(entry) {
            return Err("storing chats is not consented to".to_string());
        }
        let room_name = self.chat.account(&req.chat.account).and_then(|a| a.rooms.get(&req.chat.room)).map(|r| r.name.clone()).unwrap_or_else(|| req.chat.room.clone());
        let job = Job { entry, room_id: &req.chat.room, room_name: &room_name, folder: Path::new(""), scope: prepared.scope, thread_root: prepared.thread_root.as_deref(), events: &prepared.events, bytes: &no_bytes };
        let (rel, text) = save::rescue_text(&job).ok_or("there is no message to keep")?;
        let (root, date) = (&self.recovery.root, crate::today::today_string());
        let note = crate::recovery::rescue(root, &date, &rel, text.as_bytes()).map_err(|e| e.to_string())?;
        // the files go beside the note by the same function as the files of a save in the vault: a name from a server becomes one clean file name with the harmless suffix and the
        // mark of a download, nothing is reached through a link or overwritten (SEC-047, SEC-091)
        let day = root.join(&date);
        let beside = note.strip_prefix(&day).map_err(|e| e.to_string())?.with_extension("");
        for e in &prepared.events {
            let Some(a) = save::attachment_of(e) else { continue };
            let Some(bytes) = prepared.files.get(&a.source) else { continue };
            if let Err(e) = crate::media::in_folder::save_private(&day, &beside, &a.name, bytes, false) {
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
