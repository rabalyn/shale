//! A `<details>` block in the reading view (EDIT-188): a row with a chevron and the bold title, and under it, indented
//! behind a thin line, the body drawn as the note text it is. The block starts as its `open` attribute says; a click on the
//! chevron or the title flips it for this view (the note is not written, as the tag is the author's).

use crate::markdown::details::Details;
use crate::theme;
use eframe::egui::{self, Id, Margin, Pos2, Rect, Role, Sense, Shape, Stroke, Ui, Vec2, WidgetInfo};

/// Whether the body of `d` shows now: the flip of a click, else the attribute of the tag.
pub(super) fn is_open(ui: &Ui, id: Id, d: &Details) -> bool {
    ui.data(|data| data.get_temp::<bool>(id)).unwrap_or(d.open)
}

/// Draw the block `d` with `base` as the text size. `title` draws the title and tells whether a plain click was made on it
/// (which flips the block like the chevron does); `body` draws the body, when the block is open.
pub(super) fn show(ui: &mut Ui, id: Id, d: &Details, base: f32, title: impl FnOnce(&mut Ui) -> bool, body: impl FnOnce(&mut Ui)) {
    let open = is_open(ui, id, d);
    let mut flip = false;
    ui.horizontal_top(|ui| {
        let size = base * 0.9;
        let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size + 4.0), Sense::click());
        let resp = crate::clickable::button_like(ui, resp);
        resp.widget_info(|| WidgetInfo::selected(Role::Button, true, open, &d.summary));
        paint_chevron(ui, Rect::from_center_size(rect.center(), Vec2::splat(size)), open, theme::palette().text);
        flip |= resp.clicked();
        flip |= title(ui);
    });
    if flip {
        ui.data_mut(|data| data.insert_temp(id, !open));
        ui.ctx().request_repaint();
    }
    if open {
        let framed = egui::Frame::new().inner_margin(Margin { left: 14, ..Margin::ZERO }).show(ui, |ui| {
            ui.set_width(ui.available_width());
            body(ui);
        });
        let r = framed.response.rect;
        ui.painter().line_segment([Pos2::new(r.left() + 5.0, r.top()), Pos2::new(r.left() + 5.0, r.bottom())], Stroke::new(2.0, theme::palette().faint));
    }
    ui.add_space(6.0);
}

/// A chevron in `rect`: pointing down for an open block, to the right for a closed one.
fn paint_chevron(ui: &Ui, rect: Rect, open: bool, colour: egui::Color32) {
    let (c, h) = (rect.center(), rect.width() * 0.3);
    let points = if open { vec![c + Vec2::new(-h, -h * 0.5), c + Vec2::new(0.0, h * 0.5), c + Vec2::new(h, -h * 0.5)] } else { vec![c + Vec2::new(-h * 0.5, -h), c + Vec2::new(h * 0.5, 0.0), c + Vec2::new(-h * 0.5, h)] };
    ui.painter().add(Shape::line(points, Stroke::new(1.5, colour)));
}
