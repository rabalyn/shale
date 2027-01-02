//! Drawing the overlay: chips at the bottom right on a layer above everything, in colours of their own so that they read the same in
//! every theme and in a video.

use super::model::View;
use eframe::egui::{Align2, Color32, Context, CornerRadius, FontId, Id, LayerId, Order, Pos2, Rect, Stroke, StrokeKind, Vec2};

/// The size of the text of a chip, in points (readable at 1080p).
pub const FONT_SIZE: f32 = 22.0;
const MARGIN: f32 = 24.0;
const GAP: f32 = 8.0;

fn alpha(a: u8, opacity: f32) -> u8 {
    (f32::from(a) * opacity) as u8
}

pub fn paint(ctx: &Context, view: &View) {
    let painter = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::unique("key-overlay")));
    let screen = ctx.content_rect();
    let mut bottom = screen.bottom() - MARGIN;
    let right = screen.right() - MARGIN;
    let mut row = |text: &str, opacity: f32, fill: Color32, edge: Color32| {
        let galley = painter.layout_no_wrap(text.to_string(), FontId::monospace(crate::fonts::px(FONT_SIZE)), Color32::from_white_alpha(alpha(255, opacity)));
        let size = galley.size() + Vec2::new(24.0, 12.0);
        let rect = Rect::from_min_size(Pos2::new(right - size.x, bottom - size.y), size);
        painter.rect(rect, CornerRadius::same(8), fill, Stroke::new(2.0, edge), StrokeKind::Inside);
        painter.galley(Align2::CENTER_CENTER.align_size_within_rect(galley.size(), rect).min, galley, Color32::PLACEHOLDER);
        bottom = rect.top() - GAP;
    };
    if let Some(status) = &view.status {
        row(status, 1.0, Color32::from_rgb(30, 70, 140), Color32::from_rgb(120, 170, 255));
    }
    for (text, opacity) in view.chips.iter().rev() {
        row(text, *opacity, Color32::from_black_alpha(alpha(230, *opacity)), Color32::from_white_alpha(alpha(200, *opacity)));
    }
}
