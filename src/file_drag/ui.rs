//! The window's side of dragging files from the file list onto a note or a mail being written, and of
//! the menu and key that do the same without the mouse (#998).

use super::decide::{decide, Decision, Target};
use super::ComposeAreas;
use crate::app::{Action, ShaleApp, View};
use crate::mail::compose_ui::{Compose, Field};
use crate::panels::TreeDrag;
use crate::theme;
use eframe::egui::{self, CornerRadius, Key, Modifiers, Pos2, Rect, Stroke, Ui};
use egui::text::{CCursor, CCursorRange};
use std::path::Path;

/// The text of the menu entry that links a file into the open note (EDIT-217).
pub(crate) const MENU_LINK: &str = "Insert link into the open note";
/// The text of the menu entry that attaches a file to the mail being written (MAIL-249).
pub(crate) const MENU_ATTACH: &str = "Attach to the mail being written";
/// What the key says when no note is open in the editor (EDIT-217).
const NO_NOTE: &str = "Open a note in the editor first: there is nowhere to put the link";

impl ShaleApp {
    /// The note being edited (in the editor, not the reading view) in the active tab.
    fn note_in_editor(&self) -> Option<&Path> {
        match self.tabbar.tabs.get(self.tabbar.active) {
            Some(t) if !t.reading => match &t.view {
                View::Note(rel) if self.notes.contains_key(rel) => Some(rel.as_path()),
                _ => None,
            },
            _ => None,
        }
    }

    /// Is a note open in the editor (EDIT-217)?
    pub(crate) fn note_editor_open(&self) -> bool {
        self.note_in_editor().is_some()
    }

    /// Is a mail being written (MAIL-249)?
    pub(crate) fn mail_compose_open(&self) -> bool {
        self.mail.compose.is_some()
    }

    /// The target of a drop of files at `p` and the area to outline: the text of the note being edited, the text of
    /// the body of the mail being written, or the rest of its window (EDIT-210, MAIL-246, MAIL-247).
    fn file_target_at(&self, ctx: &egui::Context, p: Pos2) -> Option<(Target, Rect)> {
        let fresh = |a: &&ComposeAreas| a.frame + 1 >= ctx.cumulative_frame_nr();
        if let Some(a) = self.mail.compose.as_ref().and_then(|c| c.drop_areas.as_ref()).filter(fresh) {
            if a.body.contains(p) {
                return Some((Target::MailBody, a.body));
            }
            if a.window.contains(p) {
                return Some((Target::Mail, a.window));
            }
        }
        self.note_in_editor()?;
        let area = self.tabbar.tabs.get(self.tabbar.active)?.editor.last_area.filter(|r| r.contains(p))?;
        Some((Target::Editor, area))
    }

    /// While a file of the file list is dragged: over the text of a note or over a mail being written the drop is
    /// ours (the file list does not also move the file). Marks the target, says at the pointer what the drop does and
    /// carries it out when the button is let go; Esc cancels (EDIT-215, EDIT-216). True when the drag is over a target.
    pub(crate) fn file_drag_tick(&mut self, ctx: &egui::Context) -> bool {
        let Some(drag) = egui::DragAndDrop::payload::<TreeDrag>(ctx) else { return false };
        let Some(p) = ctx.input(|i| i.pointer.latest_pos()) else { return false };
        let Some((target, area)) = self.file_target_at(ctx, p) else { return false };
        let Some(vault) = self.vault.as_ref() else { return false };
        let from = if target == Target::Editor { self.note_in_editor().map(Path::to_path_buf) } else { None };
        let decision = decide(vault, std::slice::from_ref(&drag.0), target, from.as_deref());
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            egui::DragAndDrop::clear_payload(ctx);
            return true;
        }
        if ctx.input(|i| i.pointer.any_released()) {
            egui::DragAndDrop::clear_payload(ctx);
            self.file_drop(ctx, p, target, decision);
            return true;
        }
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("file-drag-target")));
        if !decision.is_noop() {
            painter.rect_filled(area, CornerRadius::same(4), theme::palette().accent.gamma_multiply(0.08));
            painter.rect_stroke(area, CornerRadius::same(4), Stroke::new(1.5, theme::palette().accent), egui::StrokeKind::Inside);
        }
        self.paint_hint_text(ctx, p, &decision.label);
        ctx.request_repaint();
        true
    }

    /// Carry out a drop of `decision` at `p` on `target` (EDIT-210, MAIL-246 to MAIL-248).
    fn file_drop(&mut self, ctx: &egui::Context, p: Pos2, target: Target, decision: Decision) {
        if let Some(hint) = decision.hint {
            self.toast(hint);
        }
        if !decision.insert.is_empty() {
            match target {
                Target::Editor => {
                    let Some(note) = self.note_in_editor().map(Path::to_path_buf) else { return };
                    let tab = &mut self.tabbar.tabs[self.tabbar.active];
                    let at = tab.editor.char_at(p);
                    tab.editor.insert_links(&note, at, decision.insert);
                    ctx.request_repaint();
                }
                _ => {
                    let at = self.mail.compose.as_ref().and_then(|c| c.drop_areas.as_ref()).map(|a| a.text.0.cursor_from_pos(p - a.text.1).index.0);
                    if let Some(c) = self.mail.compose.as_mut() {
                        insert_in_body(ctx, c, at, &decision.insert);
                    }
                }
            }
        }
        if !decision.attach.is_empty() {
            self.attach_vault_files(&decision.attach);
        }
    }

    /// The menu entries of a file of the file list that put it into the open note or the mail being written
    /// (EDIT-217, MAIL-249); each only while there is somewhere to put it.
    pub(crate) fn file_list_menu(&mut self, ui: &mut Ui, rel: &Path) {
        if self.note_editor_open() && ui.button(MENU_LINK).clicked() {
            self.actions.push(Action::InsertLink(rel.to_path_buf()));
            ui.close();
        }
        if self.mail_compose_open() && ui.button(MENU_ATTACH).clicked() {
            self.actions.push(Action::AttachToMail(rel.to_path_buf()));
            ui.close();
        }
    }

    /// Put the link of the file `rel` into the note being edited, at its cursor, as one undo step, and give the note the
    /// keyboard: the menu entry and the key (EDIT-217).
    pub(crate) fn insert_link_from_list(&mut self, rel: &Path) {
        let Some(note) = self.note_in_editor().map(Path::to_path_buf) else {
            self.toast(NO_NOTE);
            return;
        };
        let Some(vault) = self.vault.as_ref() else { return };
        let d = decide(vault, &[rel.to_path_buf()], Target::Editor, Some(&note));
        match d.hint {
            Some(hint) => self.toast(hint),
            None if d.insert.is_empty() => {}
            None => {
                self.tabbar.tabs[self.tabbar.active].editor.insert_links(&note, None, d.insert);
                if let Some(ctx) = &self.ctx {
                    ctx.request_repaint();
                }
                self.focus_editor();
            }
        }
    }

    /// Attach the file `rel` to the mail being written: the menu entry (MAIL-249).
    pub(crate) fn attach_from_list(&mut self, rel: &Path) {
        let Some(vault) = self.vault.as_ref() else { return };
        let d = decide(vault, &[rel.to_path_buf()], Target::Mail, None);
        match d.hint {
            Some(hint) => self.toast(hint),
            None => self.attach_vault_files(&d.attach),
        }
    }
}

/// Put `links` into the body of the mail at the char index `at` (the end of the body when none) and the cursor behind
/// them; the draft counts as changed (MAIL-247).
fn insert_in_body(ctx: &egui::Context, c: &mut Compose, at: Option<usize>, links: &str) {
    let byte = at.map_or(c.draft.body.len(), |a| crate::markdown::char_to_byte(&c.draft.body, a));
    let Some(new) = super::links::insert_at(&c.draft.body, byte, links) else { return };
    let end = byte + new.len() - c.draft.body.len();
    let chars = crate::markdown::byte_to_char(&new, end);
    c.draft.body = new;
    c.touch();
    let id = crate::mail::compose_ui::field_id(Field::Body);
    let mut state = egui::text_edit::TextEditState::load(ctx, id).unwrap_or_default();
    state.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(chars))));
    state.store(ctx, id);
}
