//! The chrome of the panels that float over a canvas: their frame, the blocker that keeps clicks
//! on a panel from reaching the canvas, and the record of control rects the UI tests read.

use eframe::egui::{self, Color32, CornerRadius, Rect, Sense, Ui};

/// The frame of a floating panel (toolbar, zoom bar, style panel, picker, banner). This module says which colours lie on a canvas
/// (DRAW-052): a panel is part of the interface and takes the theme's `visuals`, for its ground as for everything in it, whatever
/// colour the canvas below has. What is painted on the canvas itself takes [`canvas_ink`].
pub fn panel_frame(visuals: &egui::Visuals) -> egui::Frame {
    egui::Frame::new().fill(visuals.window_fill()).stroke(visuals.window_stroke()).corner_radius(CornerRadius::same(8)).inner_margin(egui::Margin::same(6)).shadow(egui::epaint::Shadow {
        offset: [0, 2],
        blur: 8,
        spread: 0,
        color: Color32::from_black_alpha(if visuals.dark_mode { 80 } else { 30 }),
    })
}

/// The colour of a warning on a panel: the theme's, moved until it reads there, as egui's own is faint on a light theme (DRAW-052).
pub fn panel_warning(visuals: &egui::Visuals) -> Color32 {
    crate::themes::lift_all(crate::theme::palette().warn, &[visuals.window_fill()], visuals.strong_text_color(), crate::themes::TEXT_CONTRAST)
}

/// The colour of a text or line painted on the canvas itself: it follows the canvas (`dark`), not the theme (DRAW-052).
pub fn canvas_ink(dark: bool) -> Color32 {
    if dark {
        Color32::from_gray(200)
    } else {
        Color32::from_gray(70)
    }
}

/// Block canvas input behind a floating panel. It cannot be seen, so Tab does not stop on it (UX-002).
pub fn blocker(ui: &mut Ui, r: Rect, salt: &str) {
    ui.interact(r, ui.scope_id().with(salt), Sense::CLICK | Sense::DRAG);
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
