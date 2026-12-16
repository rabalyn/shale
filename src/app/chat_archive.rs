//! Archiving chats in the window (CHAT-400…CHAT-415, #762): what a click on a message, the room's
//! menu or the consent prompt asked for is done here, with the vault of the window. Notes are written
//! the way the window writes any note (CHAT-411): a note that is open in a tab is changed in its
//! buffer (with an undo step of its own) and saved by the autosave, any other through the vault's
//! atomic write; nothing is written while a sync is changing the files; the note a message is saved
//! into is found by the block ids it holds.

use super::ShaleApp;
use crate::chat::archive::auto::{self, Room};
use crate::chat::archive::files;
use crate::chat::archive::follow;
use crate::chat::archive::save::{self, Job};
use crate::chat::archive::state::{self, Pending, Prompt, Request, Step, Then, What};
use crate::chat::archive::{consent, NoteIo};
use crate::chat::{Attachment, ChatRef};
use crate::vault::Vault;
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The automatic archive looks at the rooms that have news once a second at most.
const AUTO_EVERY: Duration = Duration::from_secs(1);

/// While files of the automatic archive are on their way, the window looks at them this often (the source
/// and the writing thread wake it, too).
const FILES_EVERY: Duration = Duration::from_millis(500);

/// What the archive writes through in the window: the vault, and the buffers of the notes that are open.
pub(crate) struct AppIo<'a> {
    pub vault: &'a mut Vault,
    pub notes: &'a mut HashMap<PathBuf, super::NoteDoc>,
    pub undo: &'a mut crate::undo::Histories,
}

impl NoteIo for AppIo<'_> {
    fn vault(&self) -> &Vault {
        self.vault
    }

    fn open_text(&self, rel: &Path) -> Option<&str> {
        self.notes.get(rel).map(|d| d.text.as_str())
    }

    fn create(&mut self, rel: &Path, text: &str) -> io::Result<PathBuf> {
        self.vault.create_file_private(rel, text)
    }

    fn edit(&mut self, rel: &Path, f: &dyn Fn(&str) -> Option<String>) -> io::Result<bool> {
        let Some(doc) = self.notes.get_mut(rel) else { return self.vault.edit_note(rel, f) };
        if let Some(why) = &doc.unreadable {
            return Err(io::Error::other(format!("it could not be read: {why}")));
        }
        let Some(new) = f(&doc.text).filter(|n| *n != doc.text) else { return Ok(false) };
        // one undo step of its own: the text before and after
        self.undo.of(rel).checkpoint(&doc.text);
        doc.text = new.into();
        doc.dirty = true;
        doc.last_edit = crate::scheduler::now() - Duration::from_secs(10);
        self.undo.of(rel).checkpoint(&doc.text);
        Ok(true)
    }

    fn save_media(&mut self, dir: &Path, name: &str, data: &[u8]) -> io::Result<PathBuf> {
        let root = self.vault.root.clone();
        crate::media::in_folder::save_private(&root, dir, name, data, false).map(|r| r.0)
    }

    fn forget_undo(&mut self, rel: &Path) {
        self.undo.forget_note(rel);
    }

    fn forget_text(&mut self, texts: &[String]) {
        forget_clipboard(texts);
    }

    fn purge_store(&self) -> io::Result<PathBuf> {
        crate::git::purge::store_dir(&self.vault.root).map_err(io::Error::other)
    }
}

/// The record of the questions that were answered, for a scan: empty without a folder of the queue (nothing was answered, #1508). A record that cannot be read
/// asks nothing now and says so once; a damaged one was set aside and says so once; a Delete that was interrupted is finished first (the purge of the history
/// must not be lost). `Err` when nothing is asked now (what was told is in `told`).
fn question_records(io: &mut AppIo, st: &mut crate::chat::archive::state::ArchiveState, dir: Option<&std::path::Path>, now: i64, told: &mut Vec<String>) -> Result<Vec<crate::chat::archive::questions::Record>, ()> {
    use crate::chat::archive::questions;
    let Some(dir) = dir else { return Ok(vec![]) };
    let records = match questions::read(dir) {
        Ok(r) => r,
        Err(e) => {
            // really nothing is asked: what was answered Keep is not known now
            if !st.questions_damaged_told {
                st.questions_damaged_told = true;
                told.push(format!("The record of the questions about deleted messages could not be read, so nothing is asked now: {e}"));
            }
            st.questions_show = false;
            return Err(());
        }
    };
    if !st.questions_damaged_told && !questions::damaged(dir).is_empty() {
        st.questions_damaged_told = true;
        told.push("The record of the questions about deleted messages was damaged and was set aside as questions.json.broken-… beside the purge queue; what you answered Keep is asked again.".to_string());
    }
    if records.iter().any(|r| r.deleting && !r.deleted) && questions::finish(io, dir, now).is_err() {
        told.push("Taking your text out of the copies of a note was not finished; Shale tries again.".to_string());
    }
    Ok(questions::read(dir).unwrap_or(records))
}

/// Does the clipboard hold one of the texts of a deleted message?
pub(super) fn clipboard_holds(clip: &str, texts: &[String]) -> bool {
    texts.iter().any(|t| !t.is_empty() && clip.contains(t.as_str()))
}

/// Empty the system clipboard when it holds one of the texts (CHAT-444; best effort: a clipboard that cannot be
/// reached is left alone).
pub(super) fn forget_clipboard(texts: &[String]) {
    if texts.is_empty() {
        return;
    }
    if let Ok(mut clipboard) = arboard::Clipboard::new() {
        if clipboard.get_text().is_ok_and(|c| clipboard_holds(&c, texts)) {
            let _ = clipboard.clear();
        }
    }
}

/// The answers of the window to the questions about the text below deleted messages, done (OWN-016): Keep is remembered, Delete takes exactly the blocks that were shown out of the
/// note and its copies. What could not be written waits (told once) and is returned; what the note says has changed since it was shown is told, and it asks again.
fn do_answers(
    io: &mut AppIo,
    st: &mut crate::chat::archive::state::ArchiveState,
    dir: &std::path::Path,
    answers: Vec<crate::chat::archive::questions::Answer>,
    now: i64,
    told: &mut Vec<String>,
) -> Vec<crate::chat::archive::questions::Answer> {
    use crate::chat::archive::questions::{self, Deleted, Reply};
    let mut waiting = vec![];
    for a in answers {
        let done = match a.reply {
            Reply::Keep => questions::keep(dir, &a.question.note, &a.question.anchor, now).map(|_| Deleted::Done),
            Reply::Delete => questions::delete(io, dir, &a.question, now),
        };
        let name = crate::vault::rel_to_string(&a.question.note);
        match done {
            Ok(Deleted::Done) => st.questions.retain(|q| !(q.note == a.question.note && q.anchor == a.question.anchor)),
            Ok(Deleted::Changed) => told.push(format!("{name} changed since it was shown: it asks again.")),
            Ok(Deleted::Nothing) => told.push(format!("Your text in {name} was not taken out: the note could not be changed.")),
            // not written: the answer waits and is tried again
            Err(e) => {
                // told once; the answer stays and is tried again later
                if st.answers_told.insert((a.question.note.clone(), a.question.anchor.clone())) {
                    told.push(format!("Could not answer for {name}: {e}. Shale tries again."));
                }
                waiting.push(a);
            }
        }
    }
    waiting
}

impl ShaleApp {
    /// The lock on the vault's files for what the archive does in a frame by itself: taken when it is free right now. While a sync or a move has
    /// it nothing is done, what was to be done stays where it is, and the release wakes the window (PERF-027). The window never waits for the lock
    /// here: that stopped it for up to 30 seconds, again and again for as long as the sync ran.
    fn archive_tree(&mut self, ctx: &eframe::egui::Context) -> Option<crate::git::TreeGuard> {
        self.try_hold_sync_tree_or_wake(Some(ctx.clone()))
    }

    /// The archive folder of the settings, as a folder of the vault: below the addons folder (ADDON-002, CHAT-412),
    /// checked again each time it is used (ADDON-006). A refusal names the setting; the action stops and nothing is written.
    pub(super) fn archive_folder(&self) -> Result<PathBuf, String> {
        let Some(vault) = self.vault.as_ref() else { return Err("Open a vault first: chats are saved into it".into()) };
        if let Some(why) = self.sources_blocked() {
            return Err(why);
        }
        crate::addons::source_path(&vault.root, &self.vdata.settings, crate::source_folders::Source::Chat, &self.cfg.chat_archive_folder)
            .map(|p| p.as_path().to_path_buf())
            .map_err(|e| format!("The folder for saved chats is not usable ({e}). Change it in Settings → Matrix."))
    }

    /// A click on a message or the room's menu asked to save: ask for the consent first when it was not given (CHAT-400).
    pub fn archive_request(&mut self, req: Request) {
        let Some(entry) = self.cfg.chat_accounts.iter().find(|e| e.id == req.chat.account) else { return };
        if self.vault.is_none() {
            self.toast("Open a vault first: chats are saved into it");
            return;
        }
        if !consent::given(entry) {
            self.chat.archive.prompt = Some(Prompt { account: req.chat.account.clone(), typed: String::new(), then: Some(Then::Save(req)) });
            return;
        }
        if !self.chat.archive.pending.iter().any(|p| p.req == req) {
            self.archive_step(req, Instant::now());
        }
    }

    /// One step of a request: it goes on to the save, waits for a timeline or a file, or says why not.
    fn archive_step(&mut self, req: Request, since: Instant) {
        match state::prepare(&mut self.chat, &req, since.elapsed() > state::FILE_WAIT) {
            Step::Wait => self.chat.archive.pending.push(Pending { req, since }),
            Step::Fail(why) => self.toast(why),
            Step::Ready(p) => self.archive_save(&req, p),
        }
    }

    fn archive_save(&mut self, req: &Request, p: state::Prepared) {
        let Some(entry) = self.cfg.chat_accounts.iter().find(|e| e.id == req.chat.account).cloned() else { return };
        let folder = match self.archive_folder() {
            Ok(f) => f,
            Err(e) => return self.toast(e),
        };
        let room_name = self.chat.account(&req.chat.account).and_then(|a| a.rooms.get(&req.chat.room)).map(|r| r.name.clone()).unwrap_or_else(|| req.chat.room.clone());
        let Some(_tree) = self.hold_sync_tree() else { return };
        let Some(vault) = self.vault.as_mut() else { return };
        let bytes = |a: &Attachment| p.files.get(&a.source).cloned();
        let job = Job { entry: &entry, room_id: &req.chat.room, room_name: &room_name, folder: &folder, scope: p.scope, thread_root: p.thread_root.as_deref(), events: &p.events, bytes: &bytes };
        let mut io = AppIo { vault, notes: &mut self.notes, undo: &mut self.undo };
        let result = save::save(&mut io, &job);
        // "Save to vault and copy link" (CHAT-437): the link to the message where it is written
        let link = match (&req.what, &self.chat.archive.link_after_save) {
            (What::Range { from, to }, Some(event)) if from == to && from == event && result.is_ok() => crate::chat::archive::index::Index::read(&io).link(&entry.user_id, event),
            _ => None,
        };
        if link.is_some() {
            self.chat.archive.link_after_save = None;
            self.chat.archive.copy = link;
        }
        match result {
            Ok(o) => {
                let mut msg = o.message();
                for problem in &p.problems {
                    msg.push_str(&format!(". {problem}"));
                }
                self.toast(msg.clone());
                if let Some(note) = o.note {
                    self.chat.archive.saved = Some((note, msg));
                }
                if let What::Range { from, to } = &req.what {
                    if self.chat.archive.selection.get(&req.chat).is_some_and(|s| s.from == *from && s.to.as_deref() == Some(to.as_str())) {
                        self.chat.archive.selection.remove(&req.chat);
                    }
                }
            }
            Err(e) => self.toast(e),
        }
    }

    /// The consent was typed in the prompt (CHAT-400): keep it and go on with what asked for it.
    pub fn archive_consent(&mut self, account: &str, typed: &str, then: Option<Then>) {
        let now = crate::time::now();
        let Some(entry) = self.cfg.chat_accounts.iter_mut().find(|e| e.id == account) else { return };
        if !consent::give(entry, typed, now) {
            self.toast("That is not the sentence: nothing is saved");
            return;
        }
        self.save_config();
        match then {
            Some(Then::Save(req)) => self.archive_request(req),
            Some(Then::Auto(chat)) => self.archive_auto(&chat, true),
            None => {}
        }
    }

    /// Switch the automatic archive of a room on or off (CHAT-409). On needs the consent.
    pub fn archive_auto(&mut self, chat: &ChatRef, on: bool) {
        let now = crate::time::now();
        let Some(entry) = self.cfg.chat_accounts.iter_mut().find(|e| e.id == chat.account) else { return };
        if on && !consent::given(entry) {
            self.chat.archive.prompt = Some(Prompt { account: chat.account.clone(), typed: String::new(), then: Some(Then::Auto(chat.clone())) });
            return;
        }
        if !consent::set_auto(entry, &chat.room, on, now) {
            return;
        }
        let name = self.chat.account(&chat.account).and_then(|a| a.rooms.get(&chat.room)).map(|r| r.name.clone()).unwrap_or_else(|| chat.room.clone());
        self.save_config();
        if on {
            self.chat.archive.dirty.insert(chat.clone());
            self.toast(format!("“{name}” is archived into the vault from now on, one note per day, from the start of this month"));
        } else {
            self.toast(format!("“{name}” is not archived any more. The notes stay"));
        }
    }

    /// Does the automatic archive of this room save attachments: the room's own setting, else the account-wide one (CHAT-461, CHAT-420).
    fn room_attachments(&self, account: &str, room: &str) -> bool {
        self.cfg.chat_accounts.iter().find(|e| e.id == account).is_some_and(|e| consent::attachments(e, room, self.cfg.chat_archive_attachments))
    }

    /// Set the room's own say on saving attachments (CHAT-461): on, off, or None as the account. The room is archived
    /// automatically (the setting is kept with it); the archive looks at the room again by itself.
    pub fn archive_attachments(&mut self, chat: &ChatRef, value: Option<bool>) {
        let Some(entry) = self.cfg.chat_accounts.iter_mut().find(|e| e.id == chat.account) else { return };
        if !consent::set_attachments(entry, &chat.room, value) {
            return;
        }
        let name = self.chat.account(&chat.account).and_then(|a| a.rooms.get(&chat.room)).map(|r| r.name.clone()).unwrap_or_else(|| chat.room.clone());
        let says = match value {
            Some(true) => "saves attachments",
            Some(false) => "does not save attachments",
            None => "saves attachments as the account does",
        };
        self.save_config();
        self.chat.archive.dirty.insert(chat.clone());
        self.toast(format!("The archive of “{name}” {says}"));
    }

    /// The archive folders the open menus of rooms ask for (CHAT-461): looked up in the notes.
    fn archive_room_dir(&mut self) {
        let Some(chat) = self.chat.archive.want_dir.take() else { return };
        let Some(user) = self.cfg.chat_accounts.iter().find(|e| e.id == chat.account).map(|e| e.user_id.clone()) else { return };
        let dir = self.vault.as_mut().and_then(|vault| {
            let io = AppIo { vault, notes: &mut self.notes, undo: &mut self.undo };
            crate::chat::archive::index::Index::read(&io).room_dir(&user, &chat.room).map(Path::to_path_buf)
        });
        self.chat.archive.room_dirs.insert(chat, (dir, Instant::now()));
    }

    /// Every frame: the saves that wait, and the rooms that have news for the automatic archive.
    pub fn archive_tick(&mut self, ctx: &eframe::egui::Context) {
        for p in std::mem::take(&mut self.chat.archive.pending) {
            self.archive_step(p.req, p.since);
        }
        // the rooms to archive are loaded even when no tab shows them
        let rooms: Vec<(String, String)> = self.cfg.chat_accounts.iter().filter(|e| consent::given(e)).flat_map(|e| e.auto_archive.iter().map(|r| (e.id.clone(), r.room.clone()))).collect();
        for (account, room) in &rooms {
            self.chat.open_room(account, room);
        }
        // a changed setting for the files looks at every room again (CHAT-420)
        let files_cfg = (self.cfg.chat_archive_attachments, self.cfg.chat_archive_max_file_mb, rooms.iter().map(|(a, r)| self.room_attachments(a, r)).collect::<Vec<bool>>());
        if self.chat.archive.files_cfg.as_ref() != Some(&files_cfg) {
            self.chat.archive.files_cfg = Some(files_cfg);
            self.chat.archive.dirty.extend(rooms.iter().map(|(account, room)| ChatRef { account: account.clone(), room: room.clone() }));
        }
        self.archive_sync(ctx);
        self.archive_follow(ctx);
        self.archive_questions(ctx);
        self.archive_files(ctx, &rooms);
        self.archive_room_search();
        self.archive_menu_link();
        self.archive_room_dir();
    }

    /// The question about the text below deleted messages (OWN-016): the notes are scanned when the vault or an open buffer has changed and stayed so for a moment, the window
    /// opens when there is something to ask that was not put off and the person is not typing (until then they are told once), and what was answered is done: Keep is remembered,
    /// Delete takes exactly the blocks that were shown out of the note and its copies. Nothing is written while a sync changes the files: the answers wait in the state until it is
    /// done, and none is dropped. It runs with the frames the window has anyway, and with the one that the end of the sync asks for.
    fn archive_questions(&mut self, ctx: &eframe::egui::Context) {
        use crate::chat::archive::questions::{self, Answer};
        if self.vault.is_none() {
            return;
        }
        let now = crate::time::now();
        let replies = crate::chat::archive::ui::questions_window(ctx, &mut self.chat.archive);
        for (note, anchor, reply) in replies {
            if let Some(question) = self.chat.archive.questions.iter().find(|q| q.note == note && q.anchor == anchor).cloned() {
                // one answer for a note and a block id: the last one wins
                self.chat.archive.answers.retain(|a| !(a.question.note == note && a.question.anchor == anchor));
                self.chat.archive.answers.push(Answer { question, reply });
                self.chat.archive.answers_retry = None;
            }
        }
        // has the vault, or a note that is open, changed since the notes were looked at?
        let key = self.vault.as_ref().map(|v| (v.generation, self.notes.values().fold(0u64, |a, d| a.wrapping_add(d.text.rev())))).unwrap_or_default();
        let st = &mut self.chat.archive;
        if st.questions_seen.as_ref().map(|s| s.0) != Some(key) {
            st.questions_seen = Some((key, Instant::now()));
        }
        let settled = st.questions_seen.as_ref().is_some_and(|s| s.1.elapsed() > Duration::from_secs(1));
        let scan = st.questions_show || (settled && st.questions_key != Some(key));
        // the questions that waited for the person to stop typing are shown as soon as they have (no scan for that)
        if !st.questions_ready.is_empty() && !ctx.egui_wants_keyboard_input() && !st.questions_open {
            st.questions = std::mem::take(&mut st.questions_ready);
            st.questions_open = true;
            st.questions_told = false;
        }
        // answers that failed are tried again after a while or when the notes changed, not every frame
        let retry = st.answers_retry.is_none_or(|t| t.elapsed() > Duration::from_secs(30)) || st.questions_key != Some(key);
        let answering = !st.answers.is_empty() && retry;
        if !scan && !answering {
            return;
        }
        // writing waits for the sync to be done, the window does not
        let Some(_tree) = self.archive_tree(ctx) else { return };
        let Some(vault) = self.vault.as_mut() else { return };
        let mut io = AppIo { vault, notes: &mut self.notes, undo: &mut self.undo };
        // The folder of the queue has the ID of the vault, and an ID is written into the vault: only an answer that is carried out makes it. A scan looks at the
        // folder that is there; a vault without an ID has none, nothing was ever queued, and opening it writes nothing (#1508). An answer stays in the state when the
        // folder cannot be made.
        let dir = if answering {
            let Ok(dir) = io.purge_store() else { return };
            Some(dir)
        } else {
            crate::git::purge::existing_store(&io.vault.root)
        };
        let mut told = vec![];
        let answers = if answering { std::mem::take(&mut self.chat.archive.answers) } else { vec![] };
        let waiting = match &dir {
            Some(dir) => do_answers(&mut io, &mut self.chat.archive, dir, answers, now, &mut told),
            None => vec![],
        };
        if !waiting.is_empty() {
            self.chat.archive.answers_retry = Some(Instant::now());
        }
        // (what is waiting was not tried now: it stays, with what failed)
        let mut kept: Vec<Answer> = std::mem::take(&mut self.chat.archive.answers);
        kept.extend(waiting);
        self.chat.archive.answers = kept;
        if scan || !told.is_empty() {
            let st = &mut self.chat.archive;
            st.questions_key = Some(key);
            let Ok(records) = question_records(&mut io, st, dir.as_deref(), now, &mut told) else {
                for t in told {
                    self.toast(t);
                }
                return;
            };
            let all = questions::scan(&io, &records);
            if let Some(dir) = &dir {
                let _ = questions::reconcile(dir, &records, &all);
            }
            st.questions_total = all.len();
            let unanswered: Vec<_> = all.iter().filter(|q| !q.kept).cloned().collect();
            let fresh = unanswered.iter().any(|q| !st.questions_later.contains(&(q.note.clone(), q.anchor.clone())));
            if st.questions_show {
                // asked for from the settings: everything, what was kept too, and what was put off
                st.questions_show = false;
                st.questions = all;
                st.questions_open = !st.questions.is_empty();
            } else if !st.questions_open && fresh {
                if ctx.egui_wants_keyboard_input() {
                    // (not while the person types: the result of this scan is kept and shown when they stop)
                    st.questions_ready = unanswered.clone();
                    if !st.questions_told {
                        st.questions_told = true;
                        told.push(format!("{} deleted messages have text of yours below them. Shale asks when you stop typing, or from Settings, Matrix.", unanswered.len()));
                    }
                } else {
                    st.questions = unanswered;
                    st.questions_open = true;
                    st.questions_told = false;
                }
            } else if st.questions_open {
                // the list shown follows the notes: what was answered or changed elsewhere goes, what is new comes
                st.questions = unanswered;
                st.questions_open = !st.questions.is_empty();
            }
        }
        for t in told {
            self.toast(t);
        }
    }

    /// The archive follows the server (CHAT-438…CHAT-441): what the sources answered (a text that could be read at last, an
    /// edit, a deletion) is written into the blocks it belongs to, and what is still to be asked is sent to them. Both
    /// through the window's way of writing a note (CHAT-411), nothing while a sync changes the files.
    fn archive_follow(&mut self, ctx: &eframe::egui::Context) {
        for e in self.cfg.chat_accounts.iter().filter(|e| !consent::given(e)) {
            self.chat.archive.follow.forget(&e.id);
        }
        if self.vault.is_none() {
            return;
        }
        if self.chat.archive.follow.has_answers() {
            let Some(_tree) = self.archive_tree(ctx) else { return };
            for (account, events) in self.chat.archive.follow.take_answers() {
                let (Some(entry), Some(vault)) = (self.cfg.chat_accounts.iter().find(|e| e.id == account).cloned(), self.vault.as_mut()) else { continue };
                let mut io = AppIo { vault, notes: &mut self.notes, undo: &mut self.undo };
                // what was written is told as a whole result is, and what failed besides it (CHAT-578)
                let (written, failed) = match follow::apply(&mut io, &entry, &events) {
                    Ok(written) => (written, vec![]),
                    Err(partial) => (partial.written, partial.failed),
                };
                let left = written.iter().filter(|w| w.left && self.chat.archive.left_alone.insert(w.path.clone())).count();
                if left > 0 {
                    self.toast(format!("{left} chat notes were left as they are: a newer Shale wrote their check line. Update Shale."));
                }
                for e in failed {
                    self.toast(e);
                }
            }
        }
        self.archive_open_deletions(ctx);
        if let Some(vault) = self.vault.as_mut() {
            let io = AppIo { vault, notes: &mut self.notes, undo: &mut self.undo };
            self.chat.pump_archive_follow(&io);
        }
        if self.chat.archive.follow.busy() {
            ctx.request_repaint_after(AUTO_EVERY);
        }
    }

    /// The deletions whose note could not be changed are tried again (CHAT-578): when a vault is opened and then at most hourly, at a quiet moment (the tree lock is free), by the
    /// same steps as the deletion itself. A note that still cannot be changed keeps its entry, with no new line in the report and no new message.
    fn archive_open_deletions(&mut self, ctx: &eframe::egui::Context) {
        const EVERY: Duration = Duration::from_secs(3600);
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) else { return };
        if self.chat.archive.open_retry.as_ref().is_some_and(|(r, at)| *r == root && at.elapsed() < EVERY) {
            return;
        }
        let kept = crate::git::purge::existing_store(&root).and_then(|dir| crate::chat::archive::open::count(&dir));
        if kept == Some(0) || (kept.is_none() && crate::git::purge::existing_store(&root).is_none()) {
            self.chat.archive.open_retry = Some((root, Instant::now()));
            return;
        }
        // the look at the notes and the change of one are made under one guard, and the guard is the one of this vault (SYNC-145): no move comes between
        let Some(tree) = self.archive_tree(ctx) else { return };
        if tree.covers(&root).is_err() {
            return;
        }
        self.chat.archive.open_retry = Some((root, Instant::now()));
        let Some(vault) = self.vault.as_mut() else { return };
        let mut io = AppIo { vault, notes: &mut self.notes, undo: &mut self.undo };
        if let Err(e) = crate::chat::archive::open::retry(&mut io) {
            self.toast(format!("Could not try the deleted messages that wait for a note again: {e}"));
        }
        drop(tree);
    }

    /// The message whose menu is open: whether it is archived, and the link to it (CHAT-437), for the menu's next frame.
    fn archive_menu_link(&mut self) {
        let Some((chat, event)) = self.chat.archive.want_link.take() else { return };
        let Some(vault) = self.vault.as_mut() else { return };
        let Some(user) = self.cfg.chat_accounts.iter().find(|e| e.id == chat.account).map(|e| e.user_id.clone()) else { return };
        let io = AppIo { vault, notes: &mut self.notes, undo: &mut self.undo };
        match crate::chat::archive::index::Index::read(&io).link(&user, &event) {
            Some(link) => self.chat.archive.links.insert(event, link),
            None => self.chat.archive.links.remove(&event),
        };
    }

    /// The search of the room that is shown (CHAT-435): the messages of its archive notes that match what is
    /// typed, looked for once for each text. The loaded messages are searched by the view itself.
    fn archive_room_search(&mut self) {
        let a = &mut self.chat.archive;
        let Some(chat) = a.search_for.clone().filter(|_| a.search_open) else { return };
        let want = (chat.clone(), a.search.clone());
        if a.note_query.as_ref() == Some(&want) {
            return;
        }
        let user = self.cfg.chat_accounts.iter().find(|e| e.id == chat.account).map(|e| e.user_id.clone());
        let hits = match (user, self.vault.as_mut()) {
            (Some(user), Some(vault)) => {
                let io = AppIo { vault, notes: &mut self.notes, undo: &mut self.undo };
                crate::chat::archive::search::note_hits(&io, &user, &chat.room, &want.1, crate::chat::archive::search::LIMIT)
            }
            _ => vec![],
        };
        self.chat.archive.note_hits = hits;
        self.chat.archive.note_query = Some(want);
    }

    /// The rooms that have news are brought to match their notes (CHAT-409), and the files they are
    /// missing are queued (CHAT-420).
    fn archive_sync(&mut self, ctx: &eframe::egui::Context) {
        if self.chat.archive.dirty.is_empty() || self.vault.is_none() {
            return;
        }
        // the rooms wait while the source folders are moved, or while a newer Shale's layout is not known (ADDON-028)
        if self.sources_blocked().is_some() {
            ctx.request_repaint_after(AUTO_EVERY);
            return;
        }
        if self.chat.archive.last_auto.is_some_and(|t| t.elapsed() < AUTO_EVERY) {
            ctx.request_repaint_after(AUTO_EVERY);
            return;
        }
        let Some(_tree) = self.archive_tree(ctx) else { return };
        self.chat.archive.last_auto = Some(Instant::now());
        let folder = match self.archive_folder() {
            Ok(f) => f,
            Err(e) => {
                self.chat.archive.dirty.clear();
                return self.toast(e);
            }
        };
        let mut told = vec![];
        let limit = files::limit_bytes(self.cfg.chat_archive_max_file_mb);
        let mut left = 0usize;
        for chat in std::mem::take(&mut self.chat.archive.dirty) {
            let Some(entry) = self.cfg.chat_accounts.iter().find(|e| e.id == chat.account).cloned() else { continue };
            let Some(since) = consent::auto_since(&entry, &chat.room).filter(|_| consent::given(&entry)) else { continue };
            let events = state::loaded_events(&self.chat, &chat);
            let room_name = self.chat.account(&chat.account).and_then(|a| a.rooms.get(&chat.room)).map(|r| r.name.clone()).unwrap_or_else(|| chat.room.clone());
            let Some(vault) = self.vault.as_mut() else { return };
            let mut io = AppIo { vault, notes: &mut self.notes, undo: &mut self.undo };
            let room = Room { entry: &entry, room_id: &chat.room, room_name: &room_name, folder: &folder, since };
            // a day that cannot be written stops no other (CHAT-578): what was written is handled as a whole result is, and what failed is told once for each message (a note that is stuck
            // would say the same with every new message of the room)
            let (written, failed, ran) = match auto::sync_room(&mut io, &room, &events) {
                Ok(written) => (written, vec![], true),
                Err(partial) => (partial.written, partial.failed, partial.ran),
            };
            for e in failed {
                if self.chat.archive.stuck_told.insert(e.clone()) {
                    told.push(e);
                }
            }
            if !ran {
                continue;
            }
            // notes of a newer Shale are left as they are; that is said once, with their number, not for each note (OWN-003)
            left += written.iter().filter(|w| w.left && self.chat.archive.left_alone.insert(w.path.clone())).count();
            // one line for the notes of the days this round made (a new room has several)
            let made: Vec<_> = written.iter().filter(|w| w.created).collect();
            if let Some(first) = made.first() {
                let room_dir = first.path.parent().and_then(Path::parent).unwrap_or(&first.path);
                let days = if made.len() > 1 { format!(" ({} days)", made.len()) } else { String::new() };
                told.push(format!("Archiving “{room_name}” into {}{days}", crate::vault::rel_to_string(room_dir)));
            }
            if consent::attachments(&entry, &chat.room, self.cfg.chat_archive_attachments) {
                self.chat.archive.files.enqueue(files::wanted(&io, &entry, &chat, since, limit, &events));
            }
        }
        if left > 0 {
            told.push(format!("{left} chat notes were left as they are: a newer Shale wrote their check line. Update Shale."));
        }
        for t in told {
            self.toast(t);
        }
    }

    /// The files of the automatic archive, in the background (CHAT-420…CHAT-422): what no longer belongs in
    /// the queue goes, the next files are asked of the source (no more than the bound allows), a file that
    /// arrived is written into the files folder of its note (`<chat folder>/data/<YYYY>/<MM>/<note> files/`, ADDON-014) on a thread of its own and then linked in its message's block.
    fn archive_files(&mut self, ctx: &eframe::egui::Context, rooms: &[(String, String)]) {
        let on = self.vault.is_some();
        let limit = files::limit_bytes(self.cfg.chat_archive_max_file_mb);
        // the rooms whose archive saves attachments, each by the room's own setting or the account's (CHAT-461)
        let active: Vec<ChatRef> = rooms.iter().filter(|(account, room)| self.room_attachments(account, room)).map(|(account, room)| ChatRef { account: account.clone(), room: room.clone() }).collect();
        self.chat.archive.files.retain(|w| on && w.size <= limit && active.contains(&w.chat));
        if self.chat.archive.files.is_idle() {
            return;
        }
        if on {
            self.chat.pump_archive_files();
        }
        // a write that ended: link the file in its block; while a sync changes the files the end of the write stays where it is
        if self.chat.archive.files.is_writing() {
            let Some(_tree) = self.archive_tree(ctx) else { return };
            if let Some((w, result)) = self.chat.archive.files.poll_write() {
                match result {
                    Ok(rel) => self.archive_link_file(&w, &rel),
                    // a folder of the vault moved after the file's folder was worked out: nothing was written, and the file is asked for again (SYNC-145)
                    Err(why) if why == files::FOLDER_MOVED => self.chat.archive.files.requeue(&w),
                    Err(why) => self.chat.archive.files.failed(&w, &format!("Could not save {}: {why}", w.name)),
                }
            }
        }
        // the next file that arrived is written
        while on && self.chat.archive.files.can_write() {
            let Some(tree) = self.archive_tree(ctx) else { return };
            let Some((w, bytes)) = self.chat.archive.files.next_write() else { break };
            let Some(entry) = self.cfg.chat_accounts.iter().find(|e| e.id == w.chat.account).cloned() else { continue };
            let event = state::loaded_events(&self.chat, &w.chat).into_iter().find(|e| e.event_id == w.event_id && save::attachment_of(e).is_some_and(|a| a.source == w.key));
            // the chat folder is checked again on this use (ADDON-006): a refusal names the setting and writes nothing
            let folder = match self.archive_folder() {
                Ok(f) => f,
                Err(why) => {
                    self.chat.archive.files.failed(&w, &why);
                    continue;
                }
            };
            let Some(vault) = self.vault.as_mut() else { break };
            let root = vault.root.clone();
            let io = AppIo { vault, notes: &mut self.notes, undo: &mut self.undo };
            // the message changed meanwhile (deleted, or its file saved by hand): the file is not needed
            let Some(dir) = event.and_then(|e| files::files_dir(&io, &folder, &entry, &e)) else {
                self.chat.archive.files.done(&w);
                continue;
            };
            let (name, wake) = (w.name.clone(), ctx.clone());
            // the folder was worked out under the lock, which is let go before the job writes: the job takes the lock in steps and compares the count of moves with the one
            // of now (SYNC-145)
            let (lock, noted) = (self.sync.tree.clone(), tree.moves());
            let rx = crate::jobs::spawn(move || write_file(&lock, noted, &root, &dir, &name, &bytes), move || wake.request_repaint());
            self.chat.archive.files.begin_write(&w, rx);
            break;
        }
        if !self.chat.archive.files.is_idle() {
            ctx.request_repaint_after(FILES_EVERY);
        }
    }

    /// Put the link of a file that was written into its message's block. The caller holds the lock on the vault's files.
    fn archive_link_file(&mut self, w: &files::Want, rel: &Path) {
        let Some(entry) = self.cfg.chat_accounts.iter().find(|e| e.id == w.chat.account).cloned() else { return };
        let event = state::loaded_events(&self.chat, &w.chat).into_iter().find(|e| e.event_id == w.event_id);
        let (Some(event), Some(vault)) = (event, self.vault.as_mut()) else { return self.chat.archive.files.failed(w, "The message is not loaded any more.") };
        let mut io = AppIo { vault, notes: &mut self.notes, undo: &mut self.undo };
        match files::link(&mut io, &entry, &event, rel) {
            Ok(_) => self.chat.archive.files.done(w),
            Err(e) => self.chat.archive.files.failed(w, &e),
        }
    }
}

/// The write of a file of the archive, on a thread of its own: under the lock on the vault's files, taken in steps, and only when no folder was moved since `noted`
/// (the count of moves when the folder `dir` was worked out). Otherwise nothing is written and the answer says so (`files::FOLDER_MOVED`).
pub(super) fn write_file(tree: &crate::git::TreeLock, noted: u64, root: &Path, dir: &Path, name: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    let never = std::sync::atomic::AtomicBool::new(false);
    let held = tree.hold_in_steps(&never).ok_or("the vault's files could not be taken")?;
    if held.moves() != noted {
        return Err(files::FOLDER_MOVED.to_string());
    }
    held.covers(root).map_err(|e| e.to_string())?;
    crate::media::in_folder::save_private(root, dir, name, bytes, true).map(|r| r.0).map_err(|e| e.to_string())
}
