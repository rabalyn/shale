//! Archiving chats in the window (CHAT-400…CHAT-415, #762): what a click on a message, the room's
//! menu or the consent prompt asked for is done here, with the vault of the window. Notes are written
//! the way the window writes any note (CHAT-411): a note that is open in a tab is changed in its
//! buffer (with an undo step of its own) and saved by the autosave, any other through the vault's
//! atomic write; nothing is written while a sync is changing the files; the note a message is saved
//! into is found by the block ids it holds.

use super::ShaleApp;
use crate::chat::archive::auto::{self, Room};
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
        self.vault.create_file(rel, text)
    }

    fn edit(&mut self, rel: &Path, f: &dyn Fn(&str) -> Option<String>) -> io::Result<bool> {
        let Some(doc) = self.notes.get_mut(rel) else { return self.vault.edit_note(rel, f) };
        if let Some(why) = &doc.unreadable {
            return Err(io::Error::other(format!("it could not be read: {why}")));
        }
        let Some(new) = f(&doc.text).filter(|n| *n != doc.text) else { return Ok(false) };
        // one undo step of its own: the text before and after
        self.undo.of(rel).checkpoint(&doc.text);
        doc.text = new;
        doc.dirty = true;
        doc.last_edit = Instant::now() - Duration::from_secs(10);
        self.undo.of(rel).checkpoint(&doc.text);
        Ok(true)
    }

    fn save_media(&mut self, name: &str, data: &[u8], date: (i32, u32, u32)) -> io::Result<PathBuf> {
        let root = self.vault.root.clone();
        crate::media::save_bytes(&root, name, data, date)
    }
}

impl ShaleApp {
    /// The archive folder of the settings, as a folder of the vault.
    fn archive_folder(&self) -> Result<PathBuf, String> {
        crate::import::clean_folder(&self.cfg.chat_archive_folder).map_err(|e| format!("The folder for saved chats is not usable ({e}). Change it in Settings → Matrix."))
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
        match save::save(&mut io, &job) {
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
        let now = crate::calendar::time::now();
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
        let now = crate::calendar::time::now();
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
            self.toast(format!("“{name}” is archived into the vault from now on, one note per month, from the start of this month"));
        } else {
            self.toast(format!("“{name}” is not archived any more. The notes stay"));
        }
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
        if self.chat.archive.dirty.is_empty() || self.vault.is_none() {
            return;
        }
        if self.chat.archive.last_auto.is_some_and(|t| t.elapsed() < AUTO_EVERY) {
            ctx.request_repaint_after(AUTO_EVERY);
            return;
        }
        let Some(_tree) = self.hold_sync_tree() else { return };
        self.chat.archive.last_auto = Some(Instant::now());
        let folder = match self.archive_folder() {
            Ok(f) => f,
            Err(e) => {
                self.chat.archive.dirty.clear();
                return self.toast(e);
            }
        };
        let mut told = vec![];
        for chat in std::mem::take(&mut self.chat.archive.dirty) {
            let Some(entry) = self.cfg.chat_accounts.iter().find(|e| e.id == chat.account).cloned() else { continue };
            let Some(since) = consent::auto_since(&entry, &chat.room).filter(|_| consent::given(&entry)) else { continue };
            let events = state::loaded_events(&self.chat, &chat);
            let room_name = self.chat.account(&chat.account).and_then(|a| a.rooms.get(&chat.room)).map(|r| r.name.clone()).unwrap_or_else(|| chat.room.clone());
            let Some(vault) = self.vault.as_mut() else { return };
            let mut io = AppIo { vault, notes: &mut self.notes, undo: &mut self.undo };
            let room = Room { entry: &entry, room_id: &chat.room, room_name: &room_name, folder: &folder, since };
            match auto::sync_room(&mut io, &room, &events) {
                Ok(written) => told.extend(written.into_iter().filter(|w| w.created).map(|w| format!("Archiving “{room_name}” into {}", crate::markdown::strip_md_ext(&crate::vault::rel_to_string(&w.path))))),
                Err(e) => told.push(e),
            }
        }
        for t in told {
            self.toast(t);
        }
    }
}
