//! The pulse that pulls the eye to a place: a soft box in the accent colour that beats and fades. It marks the row of a picked
//! setting (CFG-073) and the line a jump from elsewhere landed on (EDIT-335). Times are egui's input time.

use crate::theme;
use eframe::egui::{Context, Rect, Shape, Stroke, StrokeKind};

/// How long the box stays, in seconds.
pub const DURATION: f64 = 1.8;
/// The time of one beat of the pulse.
const BEAT: f64 = 0.6;

/// Whether the person asked for no animation (`animation_time` 0, which the screenshots set too):
/// the box then stays as it is and ends, with no pulse and no fade.
pub fn steady(ctx: &Context) -> bool {
    ctx.global_style().animation_time == 0.0
}

/// How strong the box is, 0 to 1, `elapsed` seconds after the start: it beats and fades; steady
/// without animation until it ends.
pub fn intensity(elapsed: f64, steady: bool) -> f32 {
    if !(0.0..DURATION).contains(&elapsed) {
        return 0.0;
    }
    if steady {
        return 1.0;
    }
    let fade = (1.0 - elapsed / DURATION).sqrt();
    let beat = 0.5 + 0.5 * (std::f64::consts::TAU * elapsed / BEAT).cos();
    (fade * (0.35 + 0.65 * beat)) as f32
}

/// The box around `around` with the strength `k`: a light fill and a frame outside it.
pub fn shapes(around: Rect, k: f32) -> Shape {
    let accent = theme::palette().accent;
    Shape::Vec(vec![Shape::rect_filled(around, 4.0, accent.gamma_multiply(0.16 * k)), Shape::rect_stroke(around, 4.0, Stroke::new(2.0, accent.gamma_multiply(k)), StrokeKind::Outside)])
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: CFG-073
    #[test]
    fn cfg_073_the_box_starts_strong_beats_and_has_faded_when_the_time_is_up() {
        assert_eq!(intensity(0.0, false), 1.0);
        let peak = |from: f64, to: f64| (0..100).map(|i| intensity(from + (to - from) * i as f64 / 100.0, false)).fold(0.0, f32::max);
        assert!(peak(0.0, 0.6) > peak(1.2, 1.8), "it fades");
        assert!(intensity(0.3, false) < intensity(0.0, false) * 0.6, "it beats: the middle of a beat is dim");
        assert_eq!(intensity(DURATION, false), 0.0);
        assert_eq!(intensity(DURATION + 5.0, false), 0.0);
        assert_eq!(intensity(-1.0, false), 0.0, "not before the start");
    }

    // spec: CFG-073
    #[test]
    fn cfg_073_without_animation_the_box_stands_still_until_the_time_is_up() {
        assert!([0.0, 0.3, 1.0, 1.7].iter().all(|t| intensity(*t, true) == 1.0));
        assert_eq!(intensity(DURATION, true), 0.0);
    }
}
