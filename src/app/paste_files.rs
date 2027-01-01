//! The pastes of files and pictures in the window (MEDIA-033): the copy into the vault runs in a background job, and when it has ended the links
//! or attachments are put where the paste was made.

use super::{ShaleApp, View};
use crate::busy::{Key, Task};
use crate::media::clipboard::{Reader, Watch};
use crate::media::paste_in::{self, Done, Item, Request, To};
use crate::vault::rel_to_string;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};

/// The task of a paste's copy (JOB-023): it can stop between two files. Each paste has its own number.
pub const PASTE_COPY: Key = Key::new("paste-copy");

/// A copy that runs, and where its result goes.
pub struct PasteCopy {
    root: PathBuf,
    to: To,
    job: Receiver<Result<Done, String>>,
    // held while the copy runs: listed with the other busy tasks, and gone with the vault's state (VAULT-037)
    _task: Task,
}

/// What the window holds for pasting files and pictures.
pub(crate) struct Pasting {
    /// where the clipboard's files and picture are read
    pub(crate) clipboard: Reader,
    watch: Watch,
    /// the copies that run
    pub(crate) running: Vec<PasteCopy>,
    count: u64,
}

impl Default for Pasting {
    fn default() -> Self {
        // a test never reads the real clipboard
        #[cfg(not(test))]
        let clipboard = Reader::system();
        #[cfg(test)]
        let clipboard = Reader::none();
        Self { clipboard, watch: Default::default(), running: Vec::new(), count: 0 }
    }
}

impl Pasting {
    /// Look at the input of a frame for a paste of files or a picture; the text is a message to show.
    pub(crate) fn arrive(&mut self, ctx: &eframe::egui::Context, raw: &mut eframe::egui::RawInput) -> Option<String> {
        self.watch.arrive(ctx, raw, &self.clipboard)
    }

    /// Whether the paste events of this frame answer a request of Shale's own (KEY-083).
    pub(crate) fn answers_own_request(&self) -> bool {
        self.watch.own_answer
    }
}

impl ShaleApp {
    /// Every frame: the copies of files that run, outside files (MEDIA-021) and pasted ones.
    pub(crate) fn file_copies_tick(&mut self) {
        self.outside_copy_tick();
        self.paste_tick();
    }

    /// The end of a frame, after the actions: start the pastes handed over, say what no one took, and ask for the next wake.
    pub(crate) fn frame_end(&mut self, ctx: &eframe::egui::Context) {
        self.start_pastes(ctx);
        if let Some(message) = crate::media::clipboard::end_frame(ctx) {
            self.toast(message);
        }
        self.ask_wakes(ctx);
        // the keys that the polls of the views left for later (KEY-091)
        crate::typed_ahead::keep(ctx, self.keymap.take_rest());
        // nothing has a menu where the menu key was pressed: what was typed behind it is dropped (KEY-092)
        if crate::clickable::menu_key::pressed(ctx) {
            crate::typed_ahead::forget(ctx);
        }
        // last: what has the focus now is what the keys wait for (KEY-092)
        crate::typed_ahead::end_frame(ctx);
    }

    /// The copies of the pastes handed over in this frame.
    pub(crate) fn start_pastes(&mut self, ctx: &eframe::egui::Context) {
        for request in crate::media::clipboard::take_requests(ctx) {
            self.start_paste(request);
        }
        if let Some(question) = crate::media::clipboard::take_question(ctx) {
            self.ask_about_paths(question);
        }
    }

    fn start_paste(&mut self, request: Request) {
        let how = match &request.to {
            To::Note { .. } => self.cfg.outside_files.choice().unwrap_or_default(),
            // an attachment is a file of the vault: a link to a place outside cannot be sent
            _ => crate::media::intake::Choice::Copy,
        };
        self.start_copy(request, how);
    }

    /// Bring what was pasted into the vault in a background job.
    pub(crate) fn start_copy(&mut self, Request { item, to }: Request, how: crate::media::intake::Choice) {
        let Some(v) = self.vault.as_ref() else {
            self.toast("Open a vault first: a pasted file is copied into it");
            return;
        };
        let (root, libraries, date) = (v.root.clone(), v.libraries().to_vec(), crate::media::local_date());
        let media = crate::media::MediaFolder::load(&root);
        let small: Vec<PathBuf> = v.files.iter().filter(|f| media.holds(&f.rel)).map(|f| f.rel.clone()).collect();
        self.drag.paste.count += 1;
        let label = match &item {
            Item::Picture(_) => "Saving the pasted picture…",
            Item::Files(_) => "Copying pasted files into the vault…",
        };
        let Some(mut task) = self.busy.begin(PASTE_COPY.with(&self.drag.paste.count.to_string()), label) else { return };
        let cancel = task.cancellable();
        let ctx = self.ctx.clone();
        let job_root = root.clone();
        let job = crate::jobs::spawn(
            move || paste_in::bring_in(&job_root, &libraries, &item, how, date, &small, &cancel),
            move || {
                if let Some(c) = ctx {
                    c.request_repaint();
                }
            },
        );
        self.drag.paste.running.push(PasteCopy { root, to, job, _task: task });
    }

    /// Every frame: deliver the copies that have ended.
    pub(crate) fn paste_tick(&mut self) {
        let mut i = 0;
        while i < self.drag.paste.running.len() {
            let done = match self.drag.paste.running[i].job.try_recv() {
                Ok(Ok(d)) => d,
                Ok(Err(why)) => Done { failed: vec![why], ..Done::default() },
                Err(TryRecvError::Empty) => {
                    i += 1;
                    continue;
                }
                Err(TryRecvError::Disconnected) => Done { failed: vec!["the copy stopped unexpectedly".into()], ..Done::default() },
            };
            let PasteCopy { root, to, .. } = self.drag.paste.running.remove(i);
            self.pasted_into_vault(root, to, done);
        }
    }

    fn pasted_into_vault(&mut self, root: PathBuf, to: To, done: Done) {
        let mut said = done.message();
        if done.put.is_empty() {
            self.toast(said);
            return;
        }
        let same_vault = self.vault.as_ref().is_some_and(|v| v.root == root);
        if !same_vault {
            self.toast(format!("{said}. Another vault is open now, so nothing was added; the files are in the media folder of the vault you pasted in"));
            return;
        }
        if done.copied > 0 {
            self.rescan();
        }
        let names: Vec<String> = done.put.iter().map(|p| p.rel.as_ref().map(|r| rel_to_string(r)).unwrap_or_else(|| p.link.clone())).collect();
        let gone = |what: &str| format!(". {what}, so nothing was added. The files: {}", names.join(", "));
        match to {
            To::Note { rel, text, at, line } => {
                let links: Vec<String> = done.put.iter().map(|p| p.link.clone()).collect();
                match self.paste_into_note(&rel, paste_in::Insert { before: text, at, line, links }) {
                    Ok(false) => {}
                    Ok(true) => said = format!("{said}. {}", paste_in::MOVED),
                    Err(why) => said.push_str(&gone(&why)),
                }
            }
            To::Mail { draft } => {
                if self.mail.compose.as_ref().is_some_and(|c| c.draft.id == draft) {
                    let rels: Vec<PathBuf> = done.put.iter().filter_map(|p| p.rel.clone()).collect();
                    self.attach_vault_files(&rels);
                } else {
                    said.push_str(&gone("The mail was closed"));
                }
            }
            To::Chat { account, room } => {
                let links: Vec<String> = done.put.iter().map(|p| p.link.clone()).collect();
                if !self.chat.composer.paste_links(crate::chat::ChatRef { account, room }, &links.join(" ")) {
                    said.push_str(&gone("That message box is gone"));
                }
            }
            To::Social { tab, account } => {
                let files: Vec<PathBuf> = done.put.iter().filter_map(|p| p.rel.as_ref().map(|r| root.join(r))).collect();
                if !self.social.queue_pictures(tab, &account, files) {
                    said.push_str(&gone("The post was closed"));
                }
            }
        }
        let mut message = crate::messages::Message::new(said);
        if let Some(first) = done.put.iter().find_map(|p| p.rel.clone()) {
            message = message.open(crate::messages::Target::Note(first));
        }
        self.say(message);
    }

    /// Put the links of a paste into the note `rel`: the editor that shows it does it as one step of its undo in its next frame; else the text is
    /// changed here. Ok(true): the place of the paste is gone and the links are at the cursor. Err: why they are nowhere.
    pub(super) fn paste_into_note(&mut self, rel: &std::path::Path, insert: paste_in::Insert) -> Result<bool, String> {
        self.check_target(rel)?;
        if self.current_path().as_deref() == Some(rel) && self.tabbar.tabs.get(self.tabbar.active).is_some_and(|t| !t.reading) {
            let elsewhere = self.notes.get(rel).is_some_and(|d| insert.place(&d.text, d.text.len()).elsewhere);
            self.tabbar.tabs[self.tabbar.active].editor.pending_insert.push((rel.to_path_buf(), insert));
            if let Some(ctx) = &self.ctx {
                ctx.request_repaint();
            }
            return Ok(elsewhere);
        }
        Ok(self.insert_into_doc(rel, &insert))
    }

    /// Err: why nothing can be put into the note `rel`.
    fn check_target(&mut self, rel: &std::path::Path) -> Result<(), String> {
        let name = rel_to_string(rel);
        if !self.all_tabs_mut().any(|t| matches!(&t.view, View::Note(p) if p == rel)) {
            return Err(format!("“{name}” was closed"));
        }
        let Some(doc) = self.notes.get(rel) else { return Err(format!("“{name}” is not loaded")) };
        if doc.unreadable.is_some() {
            return Err(format!("“{name}” could not be read, so it is not changed"));
        }
        Ok(())
    }

    /// Change the text of a note that no editor changes, as one step of its undo. True: the place of the paste was gone.
    fn insert_into_doc(&mut self, rel: &std::path::Path, insert: &paste_in::Insert) -> bool {
        let Some(doc) = self.notes.get_mut(rel) else { return false };
        let old = doc.text.to_string();
        let placed = insert.place(&old, old.len());
        let mut new = old.clone();
        new.replace_range(placed.at, &placed.text);
        let history = self.undo.of(rel);
        history.checkpoint(&old);
        history.checkpoint(&new);
        doc.text = new.clone().into();
        doc.dirty = true;
        doc.last_edit = crate::scheduler::now();
        if let Some(v) = self.vault.as_mut() {
            v.set_note_text(rel, &new);
        }
        placed.elsewhere
    }

    /// After the notes are drawn: put in what a paste left for an editor that was not drawn with that note this frame (another tab was chosen, or
    /// the tab went to another note), so that nothing is lost.
    pub(crate) fn deliver_left_inserts(&mut self) {
        let left: Vec<(PathBuf, paste_in::Insert)> = self.all_tabs_mut().flat_map(|t| std::mem::take(&mut t.editor.pending_insert)).collect();
        for (rel, insert) in left {
            match self.check_target(&rel) {
                Ok(()) => {
                    if self.insert_into_doc(&rel, &insert) {
                        self.toast(paste_in::MOVED);
                    }
                }
                Err(why) => self.toast(format!("{why}, so nothing was added")),
            }
        }
    }
}

#[cfg(test)]
#[path = "paste_files_tests.rs"]
mod tests;
