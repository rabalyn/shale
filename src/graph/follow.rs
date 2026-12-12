//! The graph tab can follow the open note (LINK-040): when another note is opened, in any pane, the view moves to it, once, and rests.
//! The pin button of the line above the graph switches it on and off; the switch is the vault's setting `graph_follow`.

use super::GraphView;
use eframe::egui::{self, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2};
use std::path::Path;

/// The name of the pin button, and what it says when it is pointed at.
pub(super) const FOLLOW: &str = "Follow the open note";
const TIP: &str = "Follow the open note: the graph moves to the note you open (in any pane) and lights it. Off: the graph stays as it is.";
/// The pin button is a square of this side, in points.
const SIDE: f32 = 22.0;
/// The view has arrived when it is this near its target, in points; each frame it goes this share of the way.
const NEAR: f32 = 0.5;
const STEP: f32 = 0.3;

/// A pin as a toggle button: a pushed-in pin (the accent colour and a background) while the graph follows. It has the name
/// “Follow the open note” and says whether it is on, for a screen reader, and shows its tooltip.
pub(super) fn pin_button(ui: &mut Ui, on: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(SIDE), Sense::click());
    let p = crate::theme::palette();
    if on {
        ui.painter().rect_filled(rect, 5.0, p.bg_active);
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, 5.0, p.bg_hover);
    }
    let colour = if on {
        p.accent
    } else if resp.hovered() {
        p.text_strong
    } else {
        p.muted
    };
    let stroke = Stroke::new(1.5, colour);
    let middle = rect.center();
    // the head of the pin, and its needle
    let head = Rect::from_center_size(middle + Vec2::new(0.0, -3.0), Vec2::new(8.0, 6.0));
    ui.painter().rect_stroke(head, 2.0, stroke, StrokeKind::Middle);
    ui.painter().line_segment([middle + Vec2::new(0.0, 0.0), middle + Vec2::new(0.0, 7.0)], stroke);
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, FOLLOW));
    crate::clickable::pointer(resp).on_hover_text(TIP)
}

impl GraphView {
    /// Look at the open note of this frame: when it is another one than the view went to last, and it is in the graph, start moving to
    /// it. With the switch off nothing is remembered, so turning it on goes to the note that is open then. The filter is not touched.
    pub(super) fn follow_note(&mut self, current: Option<&Path>) {
        if !self.follow {
            self.followed = None;
            self.glide = None;
            return;
        }
        let key = current.map(crate::vault::rel_to_string);
        if key == self.followed {
            return;
        }
        self.followed = key.clone();
        self.glide = key.filter(|k| self.nodes.iter().any(|n| n.key == *k));
        if self.glide.is_some() {
            // the view is moved by this, no longer fitted
            self.auto_fit = false;
        }
    }

    /// One step of the move to the followed note, which puts it in the middle of the view; whether it has to go on, so the frame asks
    /// for another one. It ends when the note is there (a few frames), and the person's own panning or zooming ends it too.
    pub(super) fn glide_step(&mut self) -> bool {
        let Some(key) = self.glide.clone() else { return false };
        let Some(i) = self.nodes.iter().position(|n| n.key == key) else {
            self.glide = None;
            return false;
        };
        let target = -self.pos[i] * self.zoom;
        let away = target - self.offset;
        if away.length() <= NEAR {
            self.offset = target;
            self.glide = None;
            return false;
        }
        self.offset += away * STEP;
        true
    }
}
