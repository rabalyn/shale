//! What a diagram tab draws for editing (EXT-351, EXT-353): undo, redo and save in the toolbar, the state of the edits, the selected item and the drag that moves it. A drag costs no call:
//! the outline follows the pointer and one op is sent on release.

use super::tab::{DiagramTab, Out};
use crate::diagram::hit_test;
use crate::diagram_canvas::View;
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

/// A connector follows its ends and is not dragged.
fn movable(item: &DisplayItem) -> bool {
    item.kind != ItemKind::Edge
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
    }

    /// The item of the page shown at `pos`.
    fn item_at(&self, pos: Pos2, view: View) -> Option<&DisplayItem> {
        let shown = self.shown()?;
        hit_test(&shown.page, &shown.index, view.to_world(pos), view.zoom, &HashSet::new()).map(|h| h.item)
    }

    /// Selects by a click and moves by a drag that starts on an item; true when the drag is an item's, so that the canvas does not pan.
    pub(super) fn drag_item(&mut self, ui: &Ui, resp: &Response, canvas: Rect) -> bool {
        if self.doc.is_none() {
            return false;
        }
        let view = self.camera.view(canvas);
        let takes = self.takes_edits();
        if resp.drag_started() || resp.clicked() {
            let at = ui.input(|i| i.pointer.press_origin()).or_else(|| resp.interact_pointer_pos());
            let hit = at.and_then(|pos| self.item_at(pos, view).map(|item| (item.id.clone(), movable(item), view.to_world(pos))));
            if let Some(doc) = self.doc.as_mut() {
                doc.selected = hit.as_ref().map(|h| h.0.clone());
                doc.drag = hit.filter(|h| takes && h.1 && resp.drag_started()).map(|h| h.2);
            }
        }
        let Some((id, start)) = self.doc.as_ref().and_then(|d| Some((d.selected.clone()?, d.drag?))) else { return false };
        if resp.drag_stopped() {
            if let Some(doc) = self.doc.as_mut() {
                doc.drag = None;
            }
            if let Some(end) = resp.interact_pointer_pos().map(|p| view.to_world(p)) {
                let by = end - start;
                if by.length() * view.zoom >= 1.0 {
                    self.apply(vec![EditOp::Move { ids: vec![id], dx: f64::from(by.x), dy: f64::from(by.y) }]);
                }
            }
        }
        true
    }

    /// The outline of the selected item, where a drag would leave it.
    pub(super) fn paint_selection(&self, ui: &Ui, painter: &Painter, view: View) {
        let Some(doc) = &self.doc else { return };
        let Some(id) = &doc.selected else { return };
        let Some(item) = self.shown().and_then(|s| s.page.items.iter().find(|i| i.id == *id)) else { return };
        let [x, y, w, h] = item.bounds.map(|v| v as f32);
        let by = match (doc.drag, ui.input(|i| i.pointer.latest_pos())) {
            (Some(start), Some(now)) => view.to_world(now) - start,
            _ => egui::Vec2::ZERO,
        };
        let min = view.to_screen(Pos2::new(x, y) + by);
        let max = view.to_screen(Pos2::new(x + w, y + h) + by);
        painter.rect_stroke(Rect::from_min_max(min, max), 0.0, Stroke::new(1.5, theme::palette().link), StrokeKind::Outside);
    }
}
