//! The chrome of the panels that float over a canvas: their frame, the blocker that keeps clicks
//! on a panel from reaching the canvas, and the record of control rects the UI tests read.

use eframe::egui::{self, Color32, CornerRadius, Rect, Sense, Stroke, Ui};

/// The frame of a floating panel (toolbar, zoom bar, style panel).
pub fn panel_frame(dark: bool) -> egui::Frame {
    let (fill, stroke) = if dark { (Color32::from_rgb(35, 35, 41), Color32::from_rgb(60, 60, 70)) } else { (Color32::WHITE, Color32::from_rgb(220, 220, 228)) };
    egui::Frame::new().fill(fill).stroke(Stroke::new(1.0, stroke)).corner_radius(CornerRadius::same(8)).inner_margin(egui::Margin::same(6)).shadow(egui::epaint::Shadow {
        offset: [0, 2],
        blur: 8,
        spread: 0,
        color: Color32::from_black_alpha(if dark { 80 } else { 30 }),
    })
}

/// Block canvas input behind a floating panel.
pub fn blocker(ui: &mut Ui, r: Rect, salt: &str) {
    ui.interact(r, ui.scope_id().with(salt), Sense::click_and_drag());
}

/// The screen rect of every button and control drawn in a frame, by name (the UI tests click them).
#[derive(Default)]
pub struct UiRects(Vec<(String, Rect)>);

impl UiRects {
    pub fn clear(&mut self) {
        self.0.clear();
    }

    pub fn push(&mut self, name: impl Into<String>, rect: Rect) {
        self.0.push((name.into(), rect));
    }

    pub fn extend(&mut self, rects: impl IntoIterator<Item = (String, Rect)>) {
        self.0.extend(rects);
    }

    /// The records in the order they were pushed.
    #[cfg(test)]
    pub fn iter(&self) -> std::slice::Iter<'_, (String, Rect)> {
        self.0.iter()
    }
}
