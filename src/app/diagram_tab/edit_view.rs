//! What a diagram tab draws for editing (EXT-351, EXT-353): undo, redo and save in the toolbar, the state of the edits, the selected item and the drags that move and resize it. A drag costs no call:
//! the outline follows the pointer and one op is sent on release.

use super::edit_tools::resized;
use super::tab::{DiagramTab, Out};
use crate::diagram::hit_test;
use crate::diagram_canvas::{paint_corner_handles, resize_corners, View, CORNER_HIT_PX};
use crate::i18n::tr;
use crate::theme;
use eframe::egui::{self, Key, Modifiers, Painter, Pos2, Rect, Response, RichText, Stroke, StrokeKind, Ui};
use shale_source_protocol::{DisplayItem, EditOp, ItemKind};
use std::collections::HashSet;

/// A button of the toolbar that may be greyed.
fn button(ui: &mut Ui, enabled: bool, text: &str, tip: &str) -> bool {
    let b = ui.add_enabled(enabled, egui::Button::new(text));
    b.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, tip));
    b.on_hover_text(tip).clicked()
}

fn bounds(item: &DisplayItem) -> Rect {
    let [x, y, w, h] = item.bounds.map(|v| v as f32);
    Rect::from_min_size(Pos2::new(x, y), egui::vec2(w, h))
}

/// A turned item has no corners to grab: its sides do not follow the axes.
fn resizable(item: &DisplayItem) -> bool {
    item.kind != ItemKind::Edge && !item.fixed.size && item.rotation == 0.0
}

/// A connector follows its ends and is not dragged.
fn movable(item: &DisplayItem) -> bool {
    item.kind != ItemKind::Edge && !item.fixed.place
}

impl DiagramTab {
    pub(super) fn edit_bar(&mut self, ui: &mut Ui, out: &mut Vec<Out>) {
        let Some(doc) = &self.doc else { return };
        let (undo, redo, dirty, separate) = (doc.can_undo(), doc.can_redo(), doc.dirty(), doc.error.is_some() && doc.built().is_some());
        let error = doc.error.clone();
        if button(ui, undo, &tr("diagram-undo"), &tr("diagram-undo-tip")) {
            self.undo();
        }
        if button(ui, redo, &tr("diagram-redo"), &tr("diagram-redo-tip")) {
            self.redo();
        }
        self.tools_bar(ui);
        if button(ui, dirty, &tr("diagram-save"), &tr("diagram-save-tip")) {
            out.push(Out::Save);
        }
        if dirty {
            ui.label(RichText::new(tr("diagram-unsaved")).color(theme::palette().muted));
        }
        if let Some(why) = error {
            ui.label(RichText::new(why).color(theme::palette().link_missing));
            if separate && button(ui, true, &tr("diagram-save-separate"), &tr("diagram-save-separate-tip")) {
                out.push(Out::SaveSeparately);
            }
        }
    }

    /// Ctrl+Z, Ctrl+Y and Ctrl+Shift+Z, as in a drawing.
    pub(super) fn edit_keys(&mut self, ui: &Ui) {
        if self.doc.is_none() {
            return;
        }
        let (redo, undo) = ui.input_mut(|i| {
            let redo = i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z) || i.consume_key(Modifiers::COMMAND, Key::Y);
            (redo, !redo && i.consume_key(Modifiers::COMMAND, Key::Z))
        });
        if redo {
            self.redo();
        }
        if undo {
            self.undo();
        }
        self.tool_keys(ui);
    }

    /// The item of the page shown at `pos`.
    fn item_at(&self, pos: Pos2, view: View) -> Option<&DisplayItem> {
        let shown = self.shown()?;
        hit_test(&shown.page, &shown.index, view.to_world(pos), view.zoom, &HashSet::new()).map(|h| h.item)
    }

    /// The corner of the selected item at `pos`, for a resize.
    fn corner_at(&self, pos: Pos2, view: View) -> Option<usize> {
        let item = self.selected_item().filter(|i| resizable(i))?;
        resize_corners(bounds(item), view.zoom).iter().position(|(c, _)| view.to_screen(*c).distance(pos) <= CORNER_HIT_PX)
    }

    /// Selects by a click, resizes by a drag of a corner of the selection and moves by one that starts on an item; true when the drag is an item's, so that the canvas does not pan. A
    /// double click types the text, a click after "Connect" picks the other end.
    pub(super) fn drag_item(&mut self, ui: &Ui, resp: &Response, canvas: Rect) -> bool {
        if self.doc.is_none() {
            return false;
        }
        let view = self.camera.view(canvas);
        if resp.drag_started() || resp.clicked() {
            self.press(ui, resp, view);
        }
        self.release(resp, view) || self.doc.as_ref().is_some_and(|d| d.selected.is_some() && (d.drag.is_some() || d.resizing.is_some()))
    }

    fn press(&mut self, ui: &Ui, resp: &Response, view: View) {
        let takes = self.takes_edits();
        let Some(pos) = ui.input(|i| i.pointer.press_origin()).or_else(|| resp.interact_pointer_pos()) else { return };
        let corner = if takes && resp.drag_started() { self.corner_at(pos, view) } else { None };
        if let Some(corner) = corner {
            if let Some(doc) = self.doc.as_mut() {
                doc.resizing = Some((corner, view.to_world(pos)));
            }
            return;
        }
        let hit = self.item_at(pos, view).map(|item| (item.id.clone(), movable(item)));
        if resp.clicked() && self.doc.as_ref().is_some_and(|d| d.connecting.is_some()) {
            self.connect_to(hit.map(|h| h.0));
            return;
        }
        if let Some(doc) = self.doc.as_mut() {
            doc.selected = hit.as_ref().map(|h| h.0.clone());
            doc.drag = hit.filter(|h| takes && h.1 && resp.drag_started()).map(|_| view.to_world(pos));
        }
        if resp.double_clicked() {
            self.start_typing();
        }
    }

    /// Sends the one op of a drag that ended; true at that frame, so that it still counts as the item's.
    fn release(&mut self, resp: &Response, view: View) -> bool {
        if !resp.drag_stopped() {
            return false;
        }
        let end = resp.interact_pointer_pos().map(|p| view.to_world(p));
        let selected = self.selected_item().map(|i| (i.id.clone(), bounds(i)));
        let Some(doc) = self.doc.as_mut() else { return false };
        let (drag, resizing) = (doc.drag.take(), doc.resizing.take());
        let (Some(end), Some((id, r))) = (end, selected) else { return drag.is_some() || resizing.is_some() };
        let moved = |start: Pos2| (end - start).length() * view.zoom >= 1.0;
        if let Some((corner, start)) = resizing {
            if moved(start) {
                let new = resized(r, corner, end - start);
                let (dx, dy) = (f64::from(new.min.x - r.min.x), f64::from(new.min.y - r.min.y));
                let (dw, dh) = (f64::from(new.width() - r.width()), f64::from(new.height() - r.height()));
                self.apply(vec![EditOp::Resize { id, dx, dy, dw, dh }]);
            }
            return true;
        }
        if let Some(start) = drag {
            if moved(start) {
                let by = end - start;
                self.apply(vec![EditOp::Move { ids: vec![id], dx: f64::from(by.x), dy: f64::from(by.y) }]);
            }
            return true;
        }
        false
    }

    /// The outline of the selected item, where a drag would leave it, with the corners that resize it.
    pub(super) fn paint_selection(&self, ui: &Ui, painter: &Painter, view: View) {
        let Some(doc) = &self.doc else { return };
        let Some(item) = self.selected_item() else { return };
        let mut r = bounds(item);
        let now = ui.input(|i| i.pointer.latest_pos()).map(|p| view.to_world(p));
        if let Some(((corner, start), now)) = doc.resizing.zip(now) {
            r = resized(r, corner, now - start);
        } else if let Some((start, now)) = doc.drag.zip(now) {
            r = r.translate(now - start);
        }
        let on_screen = Rect::from_min_max(view.to_screen(r.min), view.to_screen(r.max));
        painter.rect_stroke(on_screen, 0.0, Stroke::new(1.5, theme::palette().link), StrokeKind::Outside);
        if resizable(item) && self.takes_edits() {
            let corners = resize_corners(r, view.zoom).map(|(c, _)| view.to_screen(c));
            paint_corner_handles(painter, corners, egui::Color32::WHITE);
        }
    }
}
