//! Where the notices at the bottom left of the window stand, one above the other (the notice of the recovery folder, of a crash whose window did not open, #1451, and of a kept post, #1459).
//!
//! Each notice is a frame of its own, and several can appear at the same start. A notice that took a fixed place would cover the next one, so [`notice`] puts each one
//! above the ones drawn before it in the same pass, by their measured height: the first stands at the bottom, the next above it, and so on. A new notice calls [`notice`]
//! after the others and needs no place of its own.
//!
//! A notice covers no control that is needed (CFG-105): it is drawn above the panels and below every dialog, menu and popup (`Order::Middle`), it stands in the room
//! that the window says is free ([`set_room`]: beside the ribbon, above the vault switcher and the status bar), and in a small window each one gets its share of
//! that room and scrolls inside it.

use crate::theme;
use eframe::egui::{self, Align2, CornerRadius, Id, LayerId, Order, Pos2, Rect, Stroke};

/// How far the lowest notice stands above the bottom edge of a window that did not say its room (the start screen).
const BOTTOM: f32 = 56.0;
/// How far it stands from the left edge of such a window.
const LEFT: f32 = 60.0;
/// How far it stands beside the ribbon.
const BESIDE: f32 = 16.0;
/// The margins and the line of a notice's frame, both sides together.
const FRAME: egui::Vec2 = egui::vec2(26.0, 18.0);
/// The least height the text of a notice gets.
const MIN_TEXT: f32 = 24.0;
/// The space between two notices.
const GAP: f32 = 8.0;
/// How wide a notice may be.
const WIDTH: f32 = 420.0;

/// How high the notices of one pass are so far.
#[derive(Clone, Default)]
struct Used {
    pass: u64,
    height: f32,
    /// The areas of the notices drawn so far in this pass, and of the pass before.
    ids: Vec<Id>,
    last: Vec<Id>,
}

/// What the window said is free in one pass: the right edge of the ribbon and the upper edge of what stands at the bottom.
#[derive(Clone, Copy)]
struct Room {
    pass: u64,
    left: f32,
    bottom: f32,
}

/// The window says where the notices of this pass may stand: right of `ribbon` (its right edge) and above `bottom` (the upper edge of the vault switcher or of the
/// status bar), from the rectangles they were drawn at.
pub fn set_room(ctx: &egui::Context, ribbon: f32, bottom: f32) {
    let room = Room { pass: ctx.cumulative_pass_nr(), left: ribbon, bottom };
    ctx.data_mut(|d| d.insert_temp(Id::unique("notice-room"), room));
}

/// The room for the notices of this pass.
fn room(ctx: &egui::Context) -> Rect {
    let screen = ctx.content_rect();
    let pass = ctx.cumulative_pass_nr();
    let said = ctx.data(|d| d.get_temp::<Room>(Id::unique("notice-room"))).filter(|r| r.pass == pass);
    let (left, bottom) = said.map_or((screen.min.x + LEFT, screen.max.y - BOTTOM), |r| (r.left + BESIDE, r.bottom - GAP));
    Rect::from_min_max(Pos2::new(left, screen.min.y + GAP), Pos2::new(screen.max.x - GAP, bottom))
}

/// The height that the notices of this pass use so far, and how many there are in all (as many as in the pass before, at
/// least); a new pass starts at nothing.
fn used(ctx: &egui::Context) -> (f32, usize) {
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| {
        let used = d.get_temp_mut_or_default::<Used>(Id::unique("notice-stack"));
        if used.pass != pass {
            let last = std::mem::take(&mut used.ids);
            *used = Used { pass, height: 0.0, ids: Vec::new(), last };
        }
        (used.height, used.last.len().max(used.ids.len() + 1))
    })
}

/// Is `layer` a notice of this pass or of the one before (CFG-105): code that takes a `Order::Middle` layer for a window or for
/// the view below leaves these out.
pub fn is_notice(ctx: &egui::Context, layer: LayerId) -> bool {
    if layer.order != Order::Middle {
        return false;
    }
    let pass = ctx.cumulative_pass_nr();
    let used = ctx.data(|d| d.get_temp::<Used>(Id::unique("notice-stack")));
    used.is_some_and(|u| u.pass + 1 >= pass && (u.ids.contains(&layer.id) || (u.pass == pass && u.last.contains(&layer.id))))
}

/// How a notice looks: an error (the recovery folder, a crash) or a plain notice (a kept post).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Look {
    Error,
    Plain,
}

/// The id of the area of the notice `name` (a test looks its rectangle up by it).
pub fn area_id(name: &str) -> Id {
    Id::unique(("notice", name))
}

/// Draw one notice named `name` above the ones drawn before it in this pass; `add` fills it. The rectangle of its frame.
pub fn notice(ctx: &egui::Context, name: &str, look: Look, add: impl FnOnce(&mut egui::Ui)) -> Rect {
    let p = theme::palette();
    let (fill, line) = match look {
        Look::Error => (p.banner_error_bg, p.link_missing),
        Look::Plain => (p.banner_notice_bg, p.accent),
    };
    let (below, count) = used(ctx);
    let room = room(ctx);
    // each notice gets the same share of the room: none leaves the window and none covers another
    let n = count as f32;
    let high = ((room.height() - (n - 1.0) * GAP) / n - FRAME.y).max(MIN_TEXT);
    let wide = (room.width() - FRAME.x).min(WIDTH);
    let at = Pos2::new(room.min.x, room.max.y - below);
    let rect = egui::Area::new(area_id(name))
        .order(Order::Middle)
        .pivot(Align2::LEFT_BOTTOM)
        .fixed_pos(at)
        .show(ctx, |ui| {
            egui::Frame::new().fill(fill).stroke(Stroke::new(1.0, line.gamma_multiply(if look == Look::Error { 0.7 } else { 0.6 }))).corner_radius(CornerRadius::same(8)).inner_margin(egui::Margin::symmetric(12, 8)).show(ui, |ui| {
                ui.set_max_width(wide);
                egui::ScrollArea::vertical().max_height(high).min_scrolled_height(high).show(ui, |ui| {
                    add(ui);
                    show_focused(ui);
                });
            });
        })
        .response
        .rect;
    ctx.data_mut(|d| {
        let used = d.get_temp_mut_or_default::<Used>(Id::unique("notice-stack"));
        used.height += rect.height() + GAP;
        used.ids.push(area_id(name));
    });
    rect
}

/// A button of a notice that just got the keyboard is scrolled into view (UX-002).
fn show_focused(ui: &mut egui::Ui) {
    let Some(focused) = ui.memory(|m| m.focused()).and_then(|id| ui.ctx().read_response(id)) else { return };
    if focused.layer_id == ui.layer_id() && focused.gained_focus() && !ui.clip_rect().contains_rect(focused.rect) {
        ui.scroll_to_rect(focused.rect, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The rectangles of `heights.len()` notices with texts of those lengths, as the last pass of one frame drew them.
    fn stacked(heights: &[usize]) -> Vec<Rect> {
        let ctx = egui::Context::default();
        let mut rects = vec![];
        for t in 0..3 {
            let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::Vec2::new(1000.0, 700.0))), time: Some(f64::from(t) * 0.1), ..Default::default() };
            // no painter takes the frame: the test reads the rects of the notices
            let mut out = ctx.run_ui(raw, |ui| {
                rects.clear();
                for (i, words) in heights.iter().enumerate() {
                    rects.push(notice(ui.ctx(), &format!("n{i}"), if i == 1 { Look::Plain } else { Look::Error }, |ui| {
                        ui.label("a long text of a notice ".repeat(*words));
                    }));
                }
            });
            out.textures_delta.clear();
        }
        rects
    }

    // spec: CRASH-006
    #[test]
    fn crash_006_notices_one_above_the_other_do_not_overlap_whatever_their_text() {
        let rects = stacked(&[12, 2, 25]);
        assert_eq!(rects.len(), 3);
        for (i, a) in rects.iter().enumerate() {
            for b in &rects[i + 1..] {
                assert!(!a.intersects(*b), "{a:?} and {b:?} overlap");
            }
        }
        // the first stands at the bottom, each next one above the one before, and none leaves the window
        assert!(rects[0].max.y > rects[1].max.y && rects[1].max.y > rects[2].max.y, "{rects:?}");
        assert!(rects[0].max.y <= 700.0 && rects[2].min.y >= 0.0, "{rects:?}");
        // a notice that is taller moves the ones above it, by its measured height
        let taller = stacked(&[40, 2]);
        let shorter = stacked(&[2, 2]);
        assert!(taller[1].max.y < shorter[1].max.y, "{taller:?} {shorter:?}");
    }

    // spec: CFG-105
    #[test]
    fn cfg_105_a_button_below_the_fold_of_a_small_window_is_scrolled_to_when_it_gets_the_keyboard() {
        // the break: take the call of `show_focused` out of `notice`
        let ctx = egui::Context::default();
        let (mut button, mut area) = (Rect::NOTHING, Rect::NOTHING);
        for t in 0..12 {
            let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::Vec2::new(500.0, 220.0))), time: Some(f64::from(t) * 0.5), ..Default::default() };
            let mut out = ctx.run_ui(raw, |ui| {
                area = notice(ui.ctx(), "long", Look::Error, |ui| {
                    ui.label("a long text of a notice ".repeat(40));
                    let b = ui.button("Dismiss");
                    if t == 3 {
                        b.request_focus();
                    }
                    button = b.rect;
                });
            });
            out.textures_delta.clear();
        }
        assert!(area.min.y >= 0.0 && area.max.y <= 220.0, "{area:?}");
        assert!(area.contains_rect(button), "the button is in view: {button:?} in {area:?}");
    }
}
