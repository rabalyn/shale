//! Archiving chats in the window (CHAT-400…CHAT-415, #762): what a click on a message, the room's
//! menu or the consent prompt asked for is done here, with the vault of the window. Notes are written
//! the way the window writes any note (CHAT-411): a note that is open in a tab is changed in its
//! buffer (with an undo step of its own) and saved by the autosave, any other through the vault's
//! atomic write; nothing is written while a sync is changing the files; the note a message is saved
//! into is found by the block ids it holds.

use super::buffers::BufferKind;
use super::ShaleApp;
use crate::chat::archive::auto::{self, Room};
use crate::chat::archive::files;
use crate::chat::archive::follow;
use crate::chat::archive::save::{self, Job};
use crate::chat::archive::state::{self, Prompt, Request, Then, What};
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
    /// The other open files: only read, for what they link before it is saved (#1889).
    pub drawings: &'a HashMap<PathBuf, crate::drawing::DrawingDoc>,
    pub texts: &'a HashMap<PathBuf, crate::text_view::ui::TextTab>,
    pub diagrams: &'a super::diagram_tab::DiagramTabs,
    /// The lock on the vault's files, when this may write (SYNC-160).
    pub tree: Option<&'a crate::git::TreeGuard>,
}

/// The [`AppIo`] of the window `$app`, whose vault is borrowed already as `$vault`.
macro_rules! app_io {
    ($app:expr, $vault:expr, $tree:expr) => {
        $crate::app::chat_archive::AppIo { vault: $vault, notes: &mut $app.notes, undo: &mut $app.undo, drawings: &$app.drawings, texts: &$app.text_tabs, diagrams: &$app.diagram_tabs, tree: $tree }
    };
}
#[cfg(test)]
pub(crate) use app_io;

impl NoteIo for AppIo<'_> {
    fn vault(&self) -> &Vault {
        self.vault
    }

    fn tree(&self) -> io::Result<&crate::git::TreeGuard> {
        self.tree.ok_or_else(|| io::Error::other(crate::i18n::tr("templates-tree-busy")))
    }

    fn open_text(&self, rel: &Path) -> Option<&str> {
        // (the buffer of a note that cannot be read is empty: its file is looked at, and it counts as one that cannot be read)
        self.notes.get(rel).filter(|d| d.unreadable.is_none()).map(|d| d.text.as_str())
    }

    fn open_files(&self) -> Vec<(PathBuf, Option<String>)> {
        let of = |kind: &BufferKind| -> Vec<(PathBuf, Option<String>)> {
            match kind {
                BufferKind::Note => self.notes.iter().filter(|(_, d)| d.unreadable.is_none()).map(|(p, d)| (p.clone(), Some(d.text.to_string()))).collect(),
                // (one that is only shown, or could not be read, has nothing that its file does not have)
                BufferKind::Drawing => self.drawings.iter().map(|(p, d)| (p, d.text_to_search().ok(), d.dirty)).filter(|(_, text, dirty)| text.is_some() || *dirty).map(|(p, text, _)| (p.clone(), text)).collect(),
                BufferKind::Text => self.texts.iter().filter_map(|(p, t)| Some((p.clone(), Some(t.doc.as_ref()?.text.clone())))).collect(),
                // the add-on holds the diagram: what an unsaved change of it links cannot be told
                BufferKind::Diagram => self.diagrams.paths().filter(|p| self.diagrams.get(p).is_some_and(|t| t.dirty())).map(|p| (p.clone(), None)).collect(),
            }
        };
        BufferKind::ALL.iter().flat_map(of).collect()
    }

    fn create(&mut self, rel: &Path, text: &str) -> io::Result<PathBuf> {
        let tree = self.tree.ok_or_else(|| io::Error::other(crate::i18n::tr("templates-tree-busy")))?;
        self.vault.create_file_private(tree, rel, text)
    }

    fn edit(&mut self, rel: &Path, f: &dyn Fn(&crate::git::TreeGuard, &str) -> Option<String>) -> io::Result<bool> {
        let Some(doc) = self.notes.get_mut(rel) else {
            let tree = self.tree.ok_or_else(|| io::Error::other(crate::i18n::tr("templates-tree-busy")))?;
            return self.vault.edit_note(tree, rel, |text| f(tree, text));
        };
        let tree = self.tree.ok_or_else(|| io::Error::other(crate::i18n::tr("templates-tree-busy")))?;
        if let Some(why) = &doc.unreadable {
            return Err(io::Error::other(format!("it could not be read: {why}")));
        }
        let Some(new) = f(tree, &doc.text).filter(|n| *n != doc.text) else { return Ok(false) };
        // one undo step of its own: the text before and after
        self.undo.of(rel).checkpoint(&doc.text);
        doc.text = new.into();
        doc.dirty = true;
        doc.last_edit = crate::scheduler::now() - Duration::from_secs(10);
        self.undo.of(rel).checkpoint(&doc.text);
        Ok(true)
    }

    fn save_media(&mut self, dir: &Path, name: &str, data: &[u8]) -> io::Result<PathBuf> {
        let tree = self.tree.ok_or_else(|| io::Error::other(crate::i18n::tr("templates-tree-busy")))?;
        let root = self.vault.root.clone();
        crate::media::in_folder::save_private(tree, &root, dir, name, data, false).map(|r| r.0)
    }

    fn forget_undo(&mut self, rel: &Path) {
        self.undo.forget_note(rel);
    }

    fn forget_text(&mut self, texts: &[String]) {
        forget_clipboard(texts);
    }

    fn purge_store(&self) -> io::Result<PathBuf> {
        match self.tree {
            Some(tree) => crate::git::purge::store_dir_held(tree, &self.vault.root),
            None => crate::git::purge::try_store_dir(&self.vault.root),
        }
        .map_err(io::Error::other)
    }
}

/// The record of the questions that were answered, for the result of a look: empty without a folder of the queue (nothing was answered, #1508). A record that cannot be read
/// asks nothing now and says so once; a damaged one was set aside and says so once; a Delete that was interrupted is finished first (the purge of the history
/// must not be lost); when that changed the notes, the result of the look is not used and they are looked at again. `Err` when nothing is asked now (what was
/// told is in `told`).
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
    if records.iter().any(|r| r.deleting && !r.deleted) {
        match questions::finish(io, dir, now) {
            Ok(n) if n > 0 => {
                st.questions_key = None;
                return Err(());
            }
            Ok(_) => {}
            Err(_) => told.push("Taking your text out of the copies of a note was not finished; Shale tries again.".to_string()),
        }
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

/// Take in the result of the look (OWN-029), under the lock: the records are read now (an answer Keep given while the look ran counts), a Delete that was interrupted is
/// finished (the notes changed then, so the result is dropped and the notes are looked at again), the records are brought in line with the notes, and the window opens or
/// follows. Nothing is done when there is no result of the state of now.
fn take_in_look(io: &mut AppIo, st: &mut crate::chat::archive::state::ArchiveState, dir: Option<&Path>, typing: bool, now: i64, told: &mut Vec<String>) {
    use crate::chat::archive::questions;
    let Some((key, mut all)) = st.look_done.take() else { return };
    st.questions_key = Some(key);
    let Ok(records) = question_records(io, st, dir, now, told) else { return };
    questions::mark_kept(&mut all, &records);
    if let Some(dir) = dir {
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
        if typing {
            // (not while the person types: the result of this look is kept and shown when they stop)
            st.questions_ready = unanswered.clone();
            if !st.questions_told {
                st.questions_told = true;
                told.push(format!("{} deleted messages have text of yours below them. Shale asks when you stop typing, or from Settings → Add-ons → Matrix.", unanswered.len()));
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
            .map_err(|e| format!("The folder for saved chats is not usable ({e}). Change it in Settings → Add-ons → Matrix."))
    }

    /// A click on a message or the room's menu asked to save: ask for the consent first when it was not given (CHAT-400). The request is then queued and tried at once
    /// (`archive_queue`): it is written in this frame when the lock on the vault's files is free, else it waits with a line above the timeline (CHAT-580).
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
            self.archive_queue(req);
        }
    }

    /// Write the messages of a request that is ready, with the newest version of each that is loaded now (CHAT-580). The caller holds the lock on the vault's files.
    /// What is told or written is the same as for any note (CHAT-411); a refusal is returned in words, and nothing is toasted here.
    pub(super) fn archive_save(&mut self, tree: &crate::git::TreeGuard, req: &Request, p: &mut state::Prepared) -> Result<(), String> {
        let entry = self.cfg.chat_accounts.iter().find(|e| e.id == req.chat.account).cloned().ok_or("The account of these chat messages is not here any more, so nothing was saved.")?;
        if !consent::given(&entry) {
            return Err("The consent for saving chats was withdrawn, so nothing was saved.".into());
        }
        let folder = self.archive_folder()?;
        let room_name = self.chat.account(&req.chat.account).and_then(|a| a.rooms.get(&req.chat.room)).map(|r| r.name.clone()).unwrap_or_else(|| req.chat.room.clone());
        // an edit or a deletion that came while the save waited counts: each message is written as it is now; one that is not loaded any more is written as it was
        let unloaded = state::refresh_events(&mut p.events, &state::loaded_events(&self.chat, &req.chat));
        let Some(vault) = self.vault.as_mut() else { return Err("Open a vault first: chats are saved into it".into()) };
        let bytes = |a: &Attachment| p.files.get(&a.source).cloned();
        let job = Job { entry: &entry, room_id: &req.chat.room, room_name: &room_name, folder: &folder, scope: p.scope, thread_root: p.thread_root.as_deref(), events: &p.events, bytes: &bytes };
        let mut io = app_io!(self, vault, Some(tree));
        let o = save::save(&mut io, &job)?;
        // "Save to vault and copy link" (CHAT-437): the link to the message where it is written
        let link = match &req.what {
            What::Range { from, to } if from == to && self.chat.archive.link_after_save.as_ref() == Some(from) => crate::chat::archive::index::Index::read(&io).link(&entry.user_id, from),
            _ => None,
        };
        if link.is_some() {
            self.chat.archive.link_after_save = None;
            self.chat.archive.copy = link;
        }
        let mut msg = o.message();
        for problem in &p.problems {
            msg.push_str(&format!(". {problem}"));
        }
        match &o.note {
            Some(note) => self.toast_note(msg.clone(), note.clone()),
            None => self.toast(msg.clone()),
        }
        if let Some(note) = o.note {
            self.chat.archive.saved = Some((note, msg));
        }
        if let What::Range { from, to } = &req.what {
            if self.chat.archive.selection.get(&req.chat).is_some_and(|s| s.from == *from && s.to.as_deref() == Some(to.as_str())) {
                self.chat.archive.selection.remove(&req.chat);
            }
        }
        // a message that is not loaded any more may have been deleted or edited since: the server is asked, and the note follows the answer (CHAT-438)
        if !unloaded.is_empty() {
            self.chat.archive.follow.touched(&req.chat.account, &req.chat.room, unloaded);
        }
        Ok(())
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
            let io = app_io!(self, vault, None);
            crate::chat::archive::index::Index::read(&io).room_dir(&user, &chat.room).map(Path::to_path_buf)
        });
        self.chat.archive.room_dirs.insert(chat, (dir, Instant::now()));
    }

    /// Every frame: the saves that wait, and the rooms that have news for the automatic archive.
    pub fn archive_tick(&mut self, ctx: &eframe::egui::Context) {
        // the saves that wait (CHAT-580); while the question of a close is open it follows them (`archive_follow_question`, CHAT-581)
        let now = Instant::now();
        self.archive_run(Some(ctx), now);
        self.archive_pending_repaint(ctx, now);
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

    /// The question about the text below deleted messages (OWN-016, OWN-029): the notes are looked at, on a thread of its own, when the vault or an open buffer has changed and
    /// stayed so for a moment; the window opens when there is something to ask that was not put off and the person is not typing (until then they are told once), and what
    /// was answered is done: Keep is remembered, Delete takes exactly the blocks that were shown out of the note and its copies. Nothing is written while a sync changes the
    /// files: the answers and the result of the look wait in the state until it is done, and none is dropped. It runs with the frames the window has anyway, and with the one
    /// that the end of the sync or of the look asks for.
    fn archive_questions(&mut self, ctx: &eframe::egui::Context) {
        if self.vault.is_none() {
            return;
        }
        self.questions_replies(ctx);
        let key = self.questions_key_now();
        self.questions_look(ctx, key);
        self.questions_write(ctx, key);
    }

    /// What the window's answers asked for: one answer for a note and a block id, the last one wins.
    fn questions_replies(&mut self, ctx: &eframe::egui::Context) {
        use crate::chat::archive::questions::Answer;
        let replies = crate::chat::archive::ui::questions_window(ctx, &mut self.chat.archive);
        for (note, anchor, reply) in replies {
            if let Some(question) = self.chat.archive.questions.iter().find(|q| q.note == note && q.anchor == anchor).cloned() {
                self.chat.archive.answers.retain(|a| !(a.question.note == note && a.question.anchor == anchor));
                self.chat.archive.answers.push(Answer { question, reply });
                self.chat.archive.answers_retry = None;
            }
        }
    }

    /// The state of the notes that a look is for: the vault (its uid, so that the result of another vault is never taken in), its generation, and the sum of the revisions of
    /// the open buffers.
    pub(super) fn questions_key_now(&self) -> state::LookKey {
        self.vault.as_ref().map(|v| (v.uid, v.generation, self.notes.values().fold(0u64, |a, d| a.wrapping_add(d.text.rev())))).unwrap_or_default()
    }

    /// Start the look when the state of the notes settled (or the settings asked), and take in what a look sent. One look at a time; the window only takes handles on the notes
    /// (`questions::handles`), the reading is on the thread, which wakes the window when it is done.
    fn questions_look(&mut self, ctx: &eframe::egui::Context, key: state::LookKey) {
        let st = &mut self.chat.archive;
        if st.questions_seen.as_ref().map(|s| s.0) != Some(key) {
            st.questions_seen = Some((key, Instant::now()));
        }
        let settled = st.questions_seen.as_ref().is_some_and(|s| s.1.elapsed() > Duration::from_secs(1));
        // the questions that waited for the person to stop typing are shown as soon as they have (no look for that)
        if !st.questions_ready.is_empty() && !crate::clickable::canvas_focus::typing(ctx) && !st.questions_open {
            st.questions = std::mem::take(&mut st.questions_ready);
            st.questions_open = true;
            st.questions_told = false;
        }
        st.poll_look();
        // a result of a state that is not the state of now is dropped: a new look is made when the notes have settled
        if st.look_done.as_ref().is_some_and(|(k, _)| *k != key) {
            st.look_done = None;
        }
        let wanted = st.questions_show || (settled && st.questions_key != Some(key));
        if !wanted || st.look.is_some() || st.look_done.is_some() {
            return;
        }
        let Some(vault) = self.vault.as_mut() else { return };
        let io = app_io!(self, vault, None);
        let notes = crate::chat::archive::questions::handles(&io);
        let wake = ctx.clone();
        let rx = crate::jobs::spawn(move || crate::chat::archive::questions::scan_handles(&notes), move || wake.request_repaint());
        self.chat.archive.look = Some(state::Look { key, rx });
    }

    /// What needs the lock on the vault's files: the answers, and the result of the look. Neither waits for it in the frame: they stay where they are and the release wakes
    /// the window (PERF-027). An answer that is done changes the notes, so the result that was waiting is dropped and the notes are looked at again.
    fn questions_write(&mut self, ctx: &eframe::egui::Context, key: state::LookKey) {
        let now = crate::time::now();
        let st = &mut self.chat.archive;
        let take = st.look_done.as_ref().is_some_and(|(k, _)| *k == key);
        // answers that failed are tried again once for each change of the notes, or after a while, not every frame
        let retry = st.answers_retry.is_none_or(|t| t.elapsed() > Duration::from_secs(30)) || st.answers_key != Some(key);
        let answering = !st.answers.is_empty() && retry;
        if !take && !answering {
            return;
        }
        // writing waits for the sync to be done, the window does not
        let Some(tree) = self.archive_tree(ctx) else { return };
        let Some(vault) = self.vault.as_mut() else { return };
        let mut io = app_io!(self, vault, Some(&tree));
        // The folder of the queue has the ID of the vault, and an ID is written into the vault: only an answer that is carried out makes it. The result of a look is compared with the
        // folder that is there; a vault without an ID has none, nothing was ever queued, and opening it writes nothing (#1508). An answer stays in the state when the
        // folder cannot be made.
        let dir = if answering {
            let Ok(dir) = io.purge_store() else { return };
            Some(dir)
        } else {
            crate::git::purge::existing_store(&io.vault.root)
        };
        let mut told = vec![];
        if let Some(dir) = dir.as_deref().filter(|_| answering) {
            let answers = std::mem::take(&mut self.chat.archive.answers);
            let before = answers.len();
            let mut waiting = do_answers(&mut io, &mut self.chat.archive, dir, answers, now, &mut told);
            let st = &mut self.chat.archive;
            st.answers_key = Some(key);
            if !waiting.is_empty() {
                st.answers_retry = Some(Instant::now());
            }
            // (what is waiting was not done now: it stays, with what was asked since)
            waiting.append(&mut st.answers);
            st.answers = waiting;
            // something was done: the notes are not what the look saw
            if st.answers.len() < before {
                st.look_done = None;
                st.questions_key = None;
            }
        }
        let typing = crate::clickable::canvas_focus::typing(ctx);
        take_in_look(&mut io, &mut self.chat.archive, dir.as_deref(), typing, now, &mut told);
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
            let Some(tree) = self.archive_tree(ctx) else { return };
            for (account, events) in self.chat.archive.follow.take_answers() {
                let (Some(entry), Some(vault)) = (self.cfg.chat_accounts.iter().find(|e| e.id == account).cloned(), self.vault.as_mut()) else { continue };
                let mut io = app_io!(self, vault, Some(&tree));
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
        // (it only reads through `io`)
        if let Some(vault) = self.vault.uncounted().as_mut() {
            let io = app_io!(self, vault, None);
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
        let kept = crate::git::purge::existing_store(&root).and_then(|dir| crate::git::purge::open::count(&dir));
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
        let mut io = app_io!(self, vault, Some(&tree));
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
        let io = app_io!(self, vault, None);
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
                let io = app_io!(self, vault, None);
                crate::chat::archive::search::note_hits(&io, &user, &chat.room, &want.1, usize::MAX)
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
        let Some(tree) = self.archive_tree(ctx) else { return };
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
            let mut io = app_io!(self, vault, Some(&tree));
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
            let Some(tree) = self.archive_tree(ctx) else { return };
            if let Some((w, result)) = self.chat.archive.files.poll_write() {
                match result {
                    // a move that came after the write: a link to where the file is not would say nothing (VAULT-077); it is asked for again
                    Ok(rel) if !self.vault.as_ref().is_some_and(|v| v.abs(&rel).is_file()) => self.chat.archive.files.requeue(&w),
                    Ok(rel) => self.archive_link_file(&tree, &w, &rel),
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
            let io = app_io!(self, vault, None);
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
    fn archive_link_file(&mut self, tree: &crate::git::TreeGuard, w: &files::Want, rel: &Path) {
        let Some(entry) = self.cfg.chat_accounts.iter().find(|e| e.id == w.chat.account).cloned() else { return };
        let event = state::loaded_events(&self.chat, &w.chat).into_iter().find(|e| e.event_id == w.event_id);
        let (Some(event), Some(vault)) = (event, self.vault.as_mut()) else { return self.chat.archive.files.failed(w, "The message is not loaded any more.") };
        let mut io = app_io!(self, vault, Some(tree));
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
    crate::media::in_folder::save_private(&held, root, dir, name, bytes, true).map(|r| r.0).map_err(|e| e.to_string())
}
