//! Where the notices at the bottom left of the window stand, one above the other (the notice of the recovery folder, of a crash whose window did not open, #1451, and of a kept post, #1459).
//!
//! Each notice is a frame of its own, and several can appear at the same start. A notice that took a fixed place would cover the next one, so [`notice`] puts each one
//! above the ones drawn before it in the same pass, by their measured height: the first stands at the bottom, the next above it, and so on. A new notice calls [`notice`]
//! after the others and needs no place of its own.

use crate::theme;
use eframe::egui::{self, Align2, CornerRadius, Id, Order, Pos2, Rect, Stroke};

/// How far the lowest notice stands above the bottom edge of the window.
const BOTTOM: f32 = 56.0;
/// The space between two notices.
const GAP: f32 = 8.0;
/// How wide a notice may be.
const WIDTH: f32 = 420.0;

/// How high the notices of one pass are so far.
#[derive(Clone, Copy, Default)]
struct Used {
    pass: u64,
    height: f32,
}

/// The height the notices of this pass use so far; a new pass starts at nothing.
fn used(ctx: &egui::Context) -> f32 {
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| {
        let used = d.get_temp_mut_or_default::<Used>(Id::unique("notice-stack"));
        if used.pass != pass {
            *used = Used { pass, height: 0.0 };
        }
        used.height
    })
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
    let below = used(ctx);
    let screen = ctx.content_rect();
    let at = Pos2::new(screen.min.x + 60.0, screen.max.y - BOTTOM - below);
    let rect = egui::Area::new(area_id(name))
        .order(Order::Tooltip)
        .pivot(Align2::LEFT_BOTTOM)
        .fixed_pos(at)
        .show(ctx, |ui| {
            egui::Frame::new().fill(fill).stroke(Stroke::new(1.0, line.gamma_multiply(if look == Look::Error { 0.7 } else { 0.6 }))).corner_radius(CornerRadius::same(8)).inner_margin(egui::Margin::symmetric(12, 8)).show(ui, |ui| {
                ui.set_max_width(WIDTH);
                add(ui);
            });
        })
        .response
        .rect;
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Used>(Id::unique("notice-stack")).height += rect.height() + GAP);
    rect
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
}
