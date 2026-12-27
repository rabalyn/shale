//! The one spinner of the window (PERF-082, JOB-043, #1674): a ring of 8 dots whose bright one moves on in steps, so that it
//! costs almost no energy. egui's `Spinner` asks for the next frame at once and so draws the whole window without a pause for as long as it is
//! shown; this one asks only for the picture of its next step (`request_repaint_after`), and for none while nobody can see it.
//!
//! - Work that ends within [`APPEARS_AFTER`] shows none.
//! - [`FAST`] steps a second, after [`SLOWS_AFTER`] one.
//! - It stands still while the window is not focused, minimized or hidden, and while it is scrolled out of view.
//! - All spinners step at the same instants (the steps are counted from egui's clock), so ten cost what one costs.
//!
//! Finished work must wake the window by itself (the `notify` of its job): a spinner that stands still asks for nothing.

use eframe::egui::{self, vec2, Color32, Id, Rect, Response, Sense, Ui, Widget};
use std::f32::consts::TAU;
use std::time::Duration;

/// Work that ends within this many seconds shows no spinner.
const APPEARS_AFTER: f64 = 1.0;
/// After this many seconds on the screen a spinner slows down.
const SLOWS_AFTER: f64 = 10.0;
/// Seconds between two steps: 4 a second, then 1 a second.
const FAST: f64 = 0.25;
const SLOW: f64 = 1.0;
const DOTS: u8 = 8;
/// A picture is asked for this much after its instant, so that rounding never puts it before the step it is for.
const PAST: f64 = 0.001;

/// Since when a spinner has been there, and the last pass of the window that had it.
#[derive(Clone, Copy)]
struct Shown {
    since: f64,
    pass: u64,
}

/// A spinner: `ui.add(Spinner::new())`. It takes its room from the start, and shows its dots when it has been there for [`APPEARS_AFTER`].
#[must_use = "put it into a ui with `ui.add`"]
#[derive(Default, Clone, Copy)]
pub(crate) struct Spinner {
    size: Option<f32>,
    color: Option<Color32>,
}

impl Spinner {
    /// As high as the style's controls, in the color of strong text.
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Width and height.
    pub(crate) fn size(mut self, size: f32) -> Self {
        self.size = Some(size);
        self
    }

    pub(crate) fn color(mut self, color: Color32) -> Self {
        self.color = Some(color);
        self
    }

    /// Paint it over `rect` without taking room. The spinners painted like this into one `Ui` count their time together.
    pub(crate) fn paint_at(self, ui: &Ui, rect: Rect) {
        self.paint(ui, rect, ui.scope_id().with("spinner-at"));
    }

    fn paint(self, ui: &Ui, rect: Rect, id: Id) {
        let ctx = ui.ctx();
        let (now, still) = ui.input(|i| {
            let window = i.viewport();
            (i.time, !i.focused || window.minimized == Some(true) || window.occluded == Some(true))
        });
        let pass = ctx.cumulative_pass_nr();
        let since = ctx.data_mut(|d| {
            let shown = d.get_temp_mut_or_insert_with(id, || Shown { since: now, pass });
            // not there in the pass before: this is other work, which starts its time anew
            if shown.pass + 1 < pass {
                shown.since = now;
            }
            shown.pass = pass;
            shown.since
        });
        if !ui.is_rect_visible(rect) {
            return;
        }
        let age = now - since;
        if age < APPEARS_AFTER {
            if !still {
                ctx.request_repaint_after(Duration::from_secs_f64(APPEARS_AFTER - age + PAST));
            }
            return;
        }
        let period = if age < SLOWS_AFTER { FAST } else { SLOW };
        let bright = (now / period).floor().rem_euclid(f64::from(DOTS)) as u8;
        let color = self.color.unwrap_or_else(|| ui.visuals().strong_text_color());
        let radius = (rect.height().min(rect.width()) * 0.5 - 2.0).max(2.0);
        let dot = (radius * 0.28).max(1.0);
        for n in 0..DOTS {
            let (sin, cos) = (TAU * f32::from(n) / f32::from(DOTS)).sin_cos();
            // the further behind the bright one, the fainter
            let behind = (bright + DOTS - n) % DOTS;
            ui.painter().circle_filled(rect.center() + radius * vec2(cos, sin), dot, color.gamma_multiply(1.0 - 0.11 * f32::from(behind)));
        }
        if !still {
            ctx.request_repaint_after(Duration::from_secs_f64(period - now.rem_euclid(period) + PAST));
        }
    }
}

impl Widget for Spinner {
    fn ui(self, ui: &mut Ui) -> Response {
        let size = self.size.unwrap_or_else(|| ui.style().spacing.interact_size.y);
        let (rect, response) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
        response.widget_info(|| egui::WidgetInfo::new(egui::Role::ProgressIndicator));
        self.paint(ui, rect, response.id);
        response
    }
}

#[cfg(test)]
mod tests;
