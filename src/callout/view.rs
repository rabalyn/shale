//! A callout in the reading view (EDIT-159): one box in the colours of its type (CFG-085) with a bar
//! at the left, the icon and the bold title, a chevron when it can be folded, and its body below.
//! The mark in the note is the fold state; a flip is returned for the caller to write, and the box
//! follows at once, also when the note cannot be written (the view then differs from the file until
//! the note says something else).

use super::model::Callout;
use super::{palette, Fold};
use crate::i18n::tr;
use crate::layout::{paint_icon, Icon};
use crate::theme;
use crate::thesis::Lang;
use eframe::egui::{self, text::LayoutJob, CornerRadius, FontId, Id, Margin, Pos2, Rect, Role, Sense, Shape, Stroke, TextFormat, Ui, Vec2, WidgetInfo};

/// The gap between the icon, the title and the chevron, in lines.
const GAP: f32 = 0.5;

/// Whether the body of `c` shows now: the mark of the note, unless a flip that could not be written
/// (kept in the screen's memory under `id`) was made on top of that very mark.
pub fn is_open(ui: &Ui, id: Id, c: &Callout) -> bool {
    let kept = ui.data(|d| d.get_temp::<(Option<Fold>, Fold)>(id)).filter(|(file, _)| *file == c.fold);
    kept.map_or(!c.starts_folded(), |(_, shown)| shown != Fold::Closed)
}

/// What the title row of an attendee list shows at its right (EDIT-469): the count, and "Add person" where one can be added
/// (`button`); `add` is set by a click on it.
pub struct Attend {
    pub count: Option<String>,
    pub button: bool,
    pub add: bool,
}

/// The count and the button of an attendee list at the right end of the title row `rect`, left of the chevron.
fn attend_side(ui: &mut Ui, rect: Rect, attend: &mut Attend, base: f32, colour: egui::Color32) {
    let layout = egui::Layout::right_to_left(egui::Align::Center);
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect).layout(layout), |ui| {
        if attend.button {
            let add = egui::Button::new(egui::RichText::new(tr("attendees-add-person")).size(base * 0.85)).small();
            attend.add |= crate::clickable::pointer(ui.add(add)).clicked();
        }
        if let Some(count) = &attend.count {
            ui.label(egui::RichText::new(count).size(base * 0.85).color(colour));
        }
    });
}

/// Draw the callout `c` with `base` as the text size; `body` draws its body, when it is open. A
/// click on the title of a foldable callout (or Enter and Space on it with the focus) gives the mark
/// the callout has now: the caller writes the other one into the note.
pub fn show(ui: &mut Ui, id: Id, c: &Callout, (lang, base): (Lang, f32), attend: Option<&mut Attend>, body: impl FnOnce(&mut Ui)) -> Option<Fold> {
    let open = is_open(ui, id, c);
    let t = palette::tokens(&theme::palette(), c.drawn_kind());
    let title = c.shown_title(lang);
    let mut flipped = None;
    let frame = egui::Frame::new().fill(t.tint).corner_radius(CornerRadius::same(4)).inner_margin(Margin { left: 14, right: 10, top: 8, bottom: 8 });
    let drawn = frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        let (icon, gap) = (base * 1.2, base * GAP);
        let chevron = if c.foldable() { base * 0.9 + gap } else { 0.0 };
        let styled = crate::fonts::styled(true, false);
        let mut job = LayoutJob::simple(title.clone(), FontId::new(base, styled.family), t.title, ui.available_width() - icon - gap - chevron - attend.as_ref().map_or(0.0, |_| base * 14.0));
        if styled.fake_bold {
            job.sections[0].format = TextFormat { extra_letter_spacing: 0.3, ..job.sections[0].format.clone() };
        }
        let galley = ui.painter().layout_job(job);
        let sense = crate::text_select::sense(ui, Sense::hover());
        let (rect, room) = ui.allocate_exact_size(Vec2::new(ui.available_width(), galley.size().y.max(icon)), sense);
        paint_icon(ui.painter(), Rect::from_min_size(Pos2::new(rect.left(), rect.center().y - icon / 2.0), Vec2::splat(icon)), Icon::Callout(c.drawn_kind()), t.bar);
        crate::text_select::paint(ui, &room, Pos2::new(rect.left() + icon + gap, rect.center().y - galley.size().y / 2.0), galley, t.title);
        if c.foldable() {
            let resp = crate::clickable::button_like(ui, ui.interact(rect, id.with("title"), Sense::click()));
            resp.widget_info(|| WidgetInfo::selected(Role::Button, true, open, &title));
            paint_chevron(ui, Rect::from_center_size(Pos2::new(rect.right() - base * 0.45, rect.center().y), Vec2::splat(base * 0.9)), open, t.title);
            if resp.clicked() {
                let next = if open { Fold::Closed } else { Fold::Open };
                ui.data_mut(|d| d.insert_temp(id, (c.fold, next)));
                ui.ctx().request_repaint();
                flipped = Some(next);
            }
        }
        if let Some(attend) = attend {
            attend_side(ui, rect.with_max_x(rect.right() - chevron), attend, base, t.title);
        }
        if open {
            ui.add_space(base * 0.3);
            body(ui);
        }
    });
    let r = drawn.response.rect;
    ui.painter().rect_filled(Rect::from_min_max(r.min, Pos2::new(r.min.x + 4.0, r.max.y)), CornerRadius { nw: 4, sw: 4, ne: 0, se: 0 }, t.bar);
    ui.add_space(6.0);
    flipped
}

/// A chevron in `rect`: pointing down for an open callout, to the right for a closed one.
fn paint_chevron(ui: &Ui, rect: Rect, open: bool, colour: egui::Color32) {
    let (c, h) = (rect.center(), rect.width() * 0.3);
    let points = if open { vec![c + Vec2::new(-h, -h * 0.5), c + Vec2::new(0.0, h * 0.5), c + Vec2::new(h, -h * 0.5)] } else { vec![c + Vec2::new(-h * 0.5, -h), c + Vec2::new(h * 0.5, 0.0), c + Vec2::new(-h * 0.5, h)] };
    ui.painter().add(Shape::line(points, Stroke::new(1.5, colour)));
}
