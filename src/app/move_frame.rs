//! The frame while a move runs (VAULT-072, #1429). **Everything is off unless it is called here**: the window draws what moves, the tabs and the
//! editor of the open notes and text files, the question of a close and the toasts, and runs nothing else. No background tick, no menu, no key of
//! the program, no sidebar and no view of another kind: whatever is added to the window later is off during a move by itself.
//!
//! What the editor asks of the window is not done either ([`ShaleApp::refuse_requests`]); what it writes itself needs the lock of the vault's
//! files, which the move holds. Text that is not saved for longer than the limit of DATA-001 is also put into the recovery folder (DATA-042).

use super::{ShaleApp, View};
use crate::i18n::{tr, tr_args};
use crate::theme;
use eframe::egui;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How often the window looks for the answer of the job's thread.
const LOOK: Duration = Duration::from_millis(100);

/// The safety copy of one buffer (DATA-042): the file in the recovery folder, the text it holds and when it was written (or tried).
pub(crate) struct SafetyCopy {
    file: Option<PathBuf>,
    bytes: Vec<u8>,
    at: Instant,
}

/// The safety copies by the path of the buffer.
pub(crate) type SafetyCopies = HashMap<PathBuf, SafetyCopy>;

impl ShaleApp {
    /// The whole frame while a move runs, and the one of a session that ends.
    pub(crate) fn move_frame(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        crate::overlay::begin_frame(&ctx);
        if self.ctx.is_none() {
            self.ctx = Some(ctx.clone());
        }
        // a session that ends has saved everything: nothing is edited after that (DATA-038)
        if !self.program_end.ended_by_system() {
            self.move_status(ui);
            self.move_tabs(ui);
            self.move_editor(ui);
        }
        self.close_hold_ui(&ctx);
        // (nothing is opened while a move runs)
        self.paint_toasts(ui);
        self.refuse_requests(&ctx);
        // (after the editor: what was typed in this frame is in the buffers when the window follows)
        self.move_job_poll(ctx.input(|i| i.time));
        self.keep_safety_copies();
        if self.move_job.running() {
            ctx.request_repaint_after(LOOK);
        } else {
            ctx.request_repaint();
        }
    }

    /// What moves where, what the job does now, and Cancel while it waits for the lock.
    fn move_status(&mut self, ui: &mut egui::Ui) {
        let Some((from, to)) = self.move_job.names() else { return };
        let waiting = self.move_job.waiting();
        let mut cancel = false;
        egui::Panel::top("move-status").resizable(false).show(ui, |ui| {
            ui.label(egui::RichText::new(tr("move-job-title")).strong());
            theme::paragraph(ui, tr_args("move-job-body", &[("from", from.as_str()), ("to", to.as_str())]));
            ui.horizontal(|ui| {
                ui.add(crate::spinner::Spinner::new());
                ui.label(if waiting { tr("move-job-waiting") } else { tr("move-job-working") });
                cancel = waiting && ui.button(tr("close-hold-cancel")).clicked();
            });
            theme::hint(ui, tr("move-job-meanwhile"));
        });
        if cancel {
            self.cancel_waiting_move();
        }
    }

    /// The tabs, to go from one open note to another. None is opened or closed.
    fn move_tabs(&mut self, ui: &mut egui::Ui) {
        let titles: Vec<String> = self.tabbar.tabs.iter().map(|t| self.tab_title(&t.view)).collect();
        let mut active = self.tabbar.active;
        egui::Panel::top("move-tabs").resizable(false).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                for (i, title) in titles.iter().enumerate() {
                    if ui.selectable_label(i == active, title).clicked() {
                        active = i;
                    }
                }
            });
        });
        self.tabbar.active = active;
    }

    /// The editor of the open note or text file; every other view waits for the end of the move.
    fn move_editor(&mut self, ui: &mut egui::Ui) {
        let view = self.tabbar.tabs.get(self.tabbar.active).map(|t| t.view.clone());
        egui::CentralPanel::default().frame(egui::Frame::new().fill(theme::palette().bg_primary).inner_margin(16.0)).show(ui, |ui| match view {
            // (what goes to the trash, or comes back from it, is not edited: VAULT-073)
            Some(View::Note(rel)) if !self.move_job.takes(&rel) => self.move_note(ui, &rel),
            Some(View::Text(rel)) if !self.move_job.takes(&rel) => self.move_text(ui, &rel),
            _ => drop(theme::hint(ui, tr("move-job-view-waits"))),
        });
    }

    /// The editor of a note, as in its tab, without title, toolbars and view. What it asks of the window is not done.
    fn move_note(&mut self, ui: &mut egui::Ui, rel: &Path) {
        let active = self.tabbar.active;
        let fonts = self.fonts.editor();
        let (Some(doc), Some(vault)) = (self.notes.get_mut(rel).filter(|d| d.unreadable.is_none()), self.vault.as_ref()) else {
            theme::hint(ui, tr("move-job-view-waits"));
            return;
        };
        let tab = &mut self.tabbar.tabs[active];
        if tab.reading {
            theme::hint(ui, tr("move-job-view-waits"));
            return;
        }
        tab.editor.apply_settings(&self.cfg, &self.vdata.settings, &self.media);
        if let Some(sel) = tab.place.restore_cursor.take() {
            tab.editor.restore_selection_chars(ui.ctx(), &doc.text, sel);
        }
        let (ctrl, undo) = (self.cfg.ctrl_to_follow, &mut self.undo);
        let shown = egui::ScrollArea::vertical()
            .id_salt(("note-scroll", tab.id))
            .auto_shrink([false, false])
            .show(ui, |ui| doc.text.edit(|t| crate::fonts::with_family(&fonts.rendered, || tab.editor.show(ui, t, vault, crate::editor::Note { rel, undo }, &fonts, ctrl)), |r| r.0));
        let (before, (changed, action)) = shown.inner;
        tab.place.cursor = tab.editor.selection_chars(ui.ctx()).or(tab.place.cursor);
        if changed {
            doc.dirty = true;
            doc.last_edit = crate::scheduler::now();
            self.thesis.after_typing(&mut self.vault, (rel, &*doc), &mut tab.editor, before);
        }
        if let Some(action) = action {
            self.refuse_editor_action(action);
        }
    }

    /// The editor of a text file that can be edited; its file is not read again while the move runs.
    fn move_text(&mut self, ui: &mut egui::Ui, rel: &Path) {
        let size = (self.fonts.editor().rendered.size * 0.9).round();
        match self.text_tabs.get_mut(rel).filter(|t| t.doc.is_some()) {
            Some(tab) => crate::text_view::ui::edit_only(ui, tab, rel, size),
            None => drop(theme::hint(ui, tr("move-job-view-waits"))),
        }
    }

    /// The editor asked the window for something (a link to follow, a note to make, a download): nothing of it is done during a move.
    fn refuse_editor_action(&mut self, action: crate::editor::EditorAction) {
        use crate::editor::EditorAction;
        match action {
            EditorAction::Say(text) | EditorAction::Pasted(text) => self.toast(text),
            // a paste that the editor holds back for a question goes in as it is
            EditorAction::AskLiftHeadings(text) => {
                if let Some(tab) = self.tabbar.tabs.get_mut(self.tabbar.active) {
                    tab.editor.pending_paste = Some(text);
                }
            }
            _ => self.toast(tr("move-job-refused")),
        }
    }

    /// What was handed over to a later step of the usual frame is thrown away now, so that it is not done after the move either: files to copy
    /// into the vault, the question about pasted paths, a dropped file, a menu of the editor.
    fn refuse_requests(&mut self, ctx: &egui::Context) {
        let requests = crate::media::clipboard::take_requests(ctx);
        let question = crate::media::clipboard::take_question(ctx);
        let dropped = ctx.input(|i| !i.raw.dropped_files.is_empty());
        if !requests.is_empty() || question.is_some() || dropped {
            self.toast(tr("move-job-refused"));
        }
        if let Some(message) = crate::media::clipboard::end_frame(ctx) {
            self.toast(message);
        }
        crate::editor::menu::popup::close(ctx);
    }

    /// DATA-042: the buffers that are not saved for longer than the limit of DATA-001, each with its bytes.
    fn overdue_buffers(&mut self) -> Vec<(PathBuf, Vec<u8>)> {
        let (now, limit) = (crate::scheduler::now(), super::autosave_limit());
        self.look_at_buffers();
        let overdue = |dirty: bool, edit: Instant, retry: &crate::scheduler::Retry| dirty && now >= retry.due(edit, limit, limit);
        let notes = self.notes.iter().filter(|(_, d)| d.unreadable.is_none() && overdue(d.dirty, d.last_edit, &d.retry)).map(|(rel, d)| (rel.clone(), d.text.clone().into_bytes()));
        let texts = self.text_tabs.iter().filter_map(|(rel, t)| t.doc.as_ref().filter(|d| overdue(d.dirty, d.last_edit, &d.retry)).map(|d| (rel.clone(), d.rescue_bytes())));
        notes.chain(texts).collect()
    }

    /// DATA-042: write the safety copy of every overdue buffer whose text is not in one; at most once per limit for each. The new copy is there
    /// before the one before it is removed.
    pub(super) fn keep_safety_copies(&mut self) {
        if !self.move_job.running() {
            return;
        }
        let limit = super::autosave_limit();
        for (rel, bytes) in self.overdue_buffers() {
            let now = crate::scheduler::now();
            if self.move_job.copies.get(&rel).is_some_and(|c| c.bytes == bytes || now < c.at + limit) {
                continue;
            }
            let old = self.move_job.copies.remove(&rel).and_then(|c| c.file);
            let file = match self.place_text(&format!("move:{}", crate::vault::rel_to_string(&rel)), &rel, &bytes) {
                Ok(file) => {
                    old.iter().filter(|o| **o != file).for_each(|o| self.remove_safety_copy(o));
                    Some(file)
                }
                Err(why) => {
                    self.toast_note(tr_args("move-job-copy-failed", &[("name", crate::vault::rel_to_string(&rel).as_str()), ("why", why.as_str())]), rel.to_path_buf());
                    old
                }
            };
            // (a copy that failed holds no text of now: it is tried again after the limit)
            let bytes = if file.is_some() { bytes } else { Vec::new() };
            self.move_job.copies.insert(rel, SafetyCopy { file, bytes, at: now });
        }
    }

    /// Remove the safety copies of the buffers that have been saved since. The copy of a buffer that is not saved, or gone, stays.
    pub(crate) fn drop_safety_copies(&mut self) {
        if self.move_job.copies.is_empty() {
            return;
        }
        let saved = |rel: &Path| {
            let note = self.notes.get(rel).map(|d| !d.dirty && d.save_error.is_none() && d.unreadable.is_none());
            note.or_else(|| self.text_tabs.get(rel).and_then(|t| t.doc.as_ref()).map(|d| !d.dirty && d.save_error.is_none())) == Some(true) && !self.is_dirty_at(rel)
        };
        let done: Vec<PathBuf> = self.move_job.copies.keys().filter(|rel| saved(rel)).cloned().collect();
        for rel in done {
            if let Some(file) = self.move_job.copies.remove(&rel).and_then(|c| c.file) {
                self.remove_safety_copy(&file);
            }
        }
    }

    /// The file of a safety copy, and the folders it was alone in, so that the next start does not tell of an empty one. Nothing outside the recovery folder is removed (DATA-044).
    pub(super) fn remove_safety_copy(&self, file: &Path) {
        if !crate::recovery::is_own_file(&self.recovery.root, file) || std::fs::remove_file(file).is_err() {
            return;
        }
        let root = &self.recovery.root;
        for folder in file.ancestors().skip(1).take_while(|f| f.starts_with(root) && *f != root.as_path()) {
            if std::fs::remove_dir(folder).is_err() {
                return;
            }
        }
    }
}

#[cfg(test)]
#[path = "move_frame_tests.rs"]
mod tests;
