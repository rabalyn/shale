//! The text box over the canvas while the text or the label of an item is typed.

use super::Document;
use crate::diagram_canvas::{dark_variant, parse_color, View, ACCENT};
use eframe::egui::{self, Color32, CornerRadius, Key, Painter, Rect, Stroke, StrokeKind, Ui, UiBuilder, Vec2};

/// The widget id of the box for the item `id`.
pub(super) fn box_id(id: &str) -> egui::Id {
    egui::Id::unique(("draw-text", id))
}

/// Show the box, if one is open; what the helpers of the box ask of the window.
pub(super) fn text_editor<D: Document>(doc: &mut D, ui: &mut Ui, painter: &Painter, view: &View, dark: bool, vault: &crate::vault::Vault) -> Option<D::Action> {
    let id = doc.live_text()?;
    let spec = doc.text_box(&id)?;
    let mut action = None;
    let ed = doc.editor_mut();
    let size = spec.size as f32 * ed.camera.zoom;
    let fid = egui::FontId::new(size, spec.font);
    let color = parse_color(&spec.color).map(|c| if dark { dark_variant(c) } else { c }).unwrap_or(Color32::GRAY);
    let galley = ui.painter().layout_no_wrap(format!("{}WW", ed.text_buf), fid.clone(), color);
    let (r, align) = match spec.container {
        Some((cb, centre)) => {
            let cr = Rect::from_min_max(view.to_screen(cb.min), view.to_screen(cb.max));
            let h = (galley.size().y.max(size * 1.3) + 6.0).min(cr.height().max(size * 1.4));
            (Rect::from_center_size(view.to_screen(centre), Vec2::new((cr.width() - 8.0).max(60.0), h)), egui::Align::Center)
        }
        None => {
            let pos = view.to_screen(spec.at);
            let w = galley.size().x.max(60.0) + 10.0;
            let h = galley.size().y.max(size * 1.3) + 6.0;
            (Rect::from_min_size(pos - Vec2::new(3.0, 3.0), Vec2::new(w, h)), egui::Align::Min)
        }
    };
    let w = r.width();
    let mut child = ui.new_child(UiBuilder::new().max_rect(r));
    // `[[`, `[[p ` and `[!` work here as in notes; the popups take their keys first
    let te_id = box_id(&id);
    ed.assist.id = te_id;
    if let Some(at) = ed.text_cursor.take() {
        let mut state = egui::text_edit::TextEditState::load(ui.ctx(), te_id).unwrap_or_default();
        state.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(at))));
        state.store(ui.ctx(), te_id);
    }
    let keys = ed.assist.take_keys(&mut child, &mut ed.text_buf, vault);
    if let Some(a) = keys.action {
        action = Some(D::box_action(a));
    }
    ed.assist.arm(&ed.text_buf, keys.handled);
    let out = egui::TextEdit::multiline(&mut ed.text_buf)
        .align(egui::Align2([align, egui::Align::TOP]))
        .font(fid)
        .text_color(color)
        .frame(egui::Frame::NONE)
        .desired_width(w)
        .desired_rows(1)
        // Esc and Tab stay with the text box (the popups and the commit handle them)
        .event_filter(egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true })
        .id(te_id)
        .show(&mut child);
    if let (_, Some(a)) = ed.assist.after(&mut child, &mut ed.text_buf, vault, &out, true, keys.handled) {
        action = Some(D::box_action(a));
    }
    // from the first key on the typed text is an unsaved edit (DATA-031)
    doc.typed(ui.ctx());
    let out = out.response.response;
    painter.rect_stroke(r, CornerRadius::same(2), Stroke::new(1.0, ACCENT), StrokeKind::Outside);
    let popup = doc.editor().assist.is_open();
    if !out.has_focus() && (!out.lost_focus() || popup) {
        out.request_focus();
    }
    let esc = ui.input(|i| i.key_pressed(Key::Escape));
    if (out.lost_focus() && !popup) || esc {
        doc.commit_text(ui);
    }
    action
}
