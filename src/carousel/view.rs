//! A carousel in the reading view (EDIT-143): one slide at a time, the buttons "Previous image" and
//! "Next image", a dot per image, the caption and "2 / 6" below; the arrow keys go through the
//! images while the pointer is over it, and they go round at the ends. Which image is shown is
//! state of the screen (by carousel), not of the note.

use super::{Carousel, Slide};
use crate::theme;
use eframe::egui::{self, Id, Key, Modifiers, Pos2, Rect, Role, Sense, Shape, Stroke, Ui, Vec2, WidgetInfo};

/// The accessibility label of the button to the image before.
pub const PREVIOUS: &str = "Previous image";
/// The accessibility label of the button to the image after.
pub const NEXT: &str = "Next image";
const BUTTON: f32 = 24.0;
const DOT: f32 = 9.0;

/// The label of the position: "2 / 6" for the second of six images.
pub fn position(shown: usize, of: usize) -> String {
    format!("{} / {of}", shown + 1)
}

/// The image after (or, with `back`, before) `shown` of `len`: from the last one it goes to the first.
pub fn step(shown: usize, len: usize, back: bool) -> usize {
    if back {
        (shown + len - 1) % len
    } else {
        (shown + 1) % len
    }
}

/// Draw the carousel `c`; `id` tells it from the other carousels (its image is kept by it), and
/// `draw` draws one image the way the reading view draws an embed on a line of its own.
pub fn show(ui: &mut Ui, id: Id, c: &Carousel, mut draw: impl FnMut(&mut Ui, &Slide)) {
    let len = c.slides.len();
    let mut at = ui.data(|d| d.get_temp::<usize>(id)).unwrap_or(0).min(len - 1);
    let mut slide = Rect::NOTHING;
    let frame = egui::Frame::new().inner_margin(egui::Margin { left: 12, right: 4, top: 2, bottom: 2 }).show(ui, |ui| {
        ui.set_width(ui.available_width());
        if let Some(t) = &c.title {
            crate::text_select::label(ui, egui::Label::new(egui::RichText::new(t).strong().color(theme::palette().text_strong)));
            ui.add_space(2.0);
        }
        slide = ui.scope(|ui| draw(ui, &c.slides[at])).response.rect;
        if let Some(caption) = &c.slides[at].caption {
            crate::text_select::label(ui, egui::Label::new(egui::RichText::new(caption).color(theme::palette().muted)));
        }
        at = bar(ui, id, at, len);
    });
    let r = frame.response.rect;
    ui.painter().line_segment([r.left_top() + Vec2::new(2.0, 0.0), r.left_bottom() + Vec2::new(2.0, 0.0)], Stroke::new(3.0, theme::palette().accent.gamma_multiply(0.7)));
    at = arrow_keys(ui, r, slide, at, len);
    if ui.data(|d| d.get_temp::<usize>(id)) != Some(at) {
        ui.data_mut(|d| d.insert_temp(id, at));
        ui.ctx().request_repaint();
    }
    ui.add_space(6.0);
}

/// The row of the buttons, "2 / 6" and the dots, in `ui`; the image shown after it.
pub fn bar(ui: &mut Ui, id: Id, shown: usize, len: usize) -> usize {
    let mut at = shown;
    ui.horizontal(|ui| {
        if nav(ui, id.with("previous"), PREVIOUS, true) {
            at = step(at, len, true);
        }
        if nav(ui, id.with("next"), NEXT, false) {
            at = step(at, len, false);
        }
        ui.label(egui::RichText::new(position(at, len)).color(theme::palette().muted));
        for n in 0..len {
            if dot(ui, id.with(("dot", n)), n, n == at) {
                at = n;
            }
        }
    });
    at
}

/// The height of the `bar` row.
pub const BAR_HEIGHT: f32 = BUTTON + 4.0;

/// Whether a widget inside `slide` has the keyboard: the card of a video or a sound the user clicked
/// (MEDIA-004). Its keys are its own then (EDIT-208).
fn slide_has_keyboard(ctx: &egui::Context, slide: Rect) -> bool {
    ctx.memory(|m| m.focused()).and_then(|id| ctx.read_response(id)).is_some_and(|r| slide.contains_rect(r.rect))
}

/// ← and → while the pointer is over `area`, and no widget of the shown `slide` has the keyboard: the
/// slide shown after the keys of this frame.
pub fn arrow_keys(ui: &Ui, area: Rect, slide: Rect, shown: usize, len: usize) -> usize {
    if !ui.rect_contains_pointer(area) || slide_has_keyboard(ui.ctx(), slide) {
        return shown;
    }
    let (left, right) = ui.input_mut(|i| (i.consume_key(Modifiers::NONE, Key::ArrowLeft), i.consume_key(Modifiers::NONE, Key::ArrowRight)));
    if left == right {
        shown
    } else {
        step(shown, len, left)
    }
}

/// A round-cornered button with a triangle; true when clicked.
fn nav(ui: &mut Ui, id: Id, label: &str, back: bool) -> bool {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(BUTTON), Sense::hover());
    let r = ui.interact(rect, id, Sense::click_and_drag());
    let r = crate::clickable::ringed(ui, r);
    r.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
    let p = theme::palette();
    ui.painter().rect_filled(rect, 4.0, if r.hovered() { p.bg_hover } else { p.widget_bg });
    let (c, h) = (rect.center(), BUTTON * 0.22);
    let s = if back { -1.0 } else { 1.0 };
    let tri = vec![Pos2::new(c.x + s * h, c.y), Pos2::new(c.x - s * h * 0.8, c.y - h * 1.1), Pos2::new(c.x - s * h * 0.8, c.y + h * 1.1)];
    ui.painter().add(Shape::convex_polygon(tri, p.text, Stroke::NONE));
    r.on_hover_text(label).clicked()
}

/// The dot of image `n`: filled for the one shown; true when clicked.
fn dot(ui: &mut Ui, id: Id, n: usize, shown: bool) -> bool {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(DOT + 5.0, BUTTON), Sense::hover());
    let r = crate::clickable::ringed(ui, ui.interact(rect, id, Sense::click_and_drag()));
    r.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("Image {}", n + 1)));
    let p = theme::palette();
    let colour = if shown {
        p.accent
    } else if r.hovered() {
        p.muted
    } else {
        p.faint
    };
    ui.painter().circle_filled(rect.center(), DOT / 2.0, colour);
    r.clicked()
}
