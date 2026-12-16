//! The flowchart shapes (DIO-072): process, document, tape, stored data, storage, input, loop limit, connectors, delay, display and the logic gates.

use super::basic::cylinder_parts;
use super::{fr, Args, Part, Pb, K};

/// A rectangle with a bar inside at each side: `size` (0.1 of the width).
pub fn process(a: &Args) -> Vec<Part> {
    let s = a.size_frac(0.1, a.w);
    vec![Part::fill_stroke(Pb::rect(0.0, 0.0, 1.0, 1.0).done()), Part::stroke(Pb::open(&[(s, 0.0), (s, 1.0)]).done()), Part::stroke(Pb::open(&[(1.0 - s, 0.0), (1.0 - s, 1.0)]).done())]
}

/// A page whose bottom edge is a wave: `size` (0.3) is how deep the wave is, as a part of the height.
pub fn document(a: &Args) -> Vec<Part> {
    let s = a.num("size", 0.3).clamp(0.0, 1.0);
    let base = 1.0 - s / 2.0;
    let rise = (base - s / 2.0).max(0.0);
    vec![Part::fill_stroke(Pb::new().m(0.0, 0.0).l(1.0, 0.0).l(1.0, base).c(0.7, rise, 0.3, 1.0, 0.0, base).z().done())]
}

/// A band with a wave at the top and at the bottom: `size` (0.4) is how deep the waves are.
pub fn tape(a: &Args) -> Vec<Part> {
    let d = a.num("size", 0.4).clamp(0.0, 1.0) * 0.25;
    let pb = Pb::new().m(0.0, d).c(0.15, 0.0, 0.35, 0.0, 0.5, d).c(0.65, 2.0 * d, 0.85, 2.0 * d, 1.0, d).l(1.0, 1.0 - d).c(0.85, 1.0, 0.65, 1.0, 0.5, 1.0 - d).c(0.35, 1.0 - 2.0 * d, 0.15, 1.0 - 2.0 * d, 0.0, 1.0 - d).z();
    vec![Part::fill_stroke(pb.done())]
}

/// A bar with a hollow left side and a rounded right side: `size` (0.1 of the width).
pub fn data_storage(a: &Args) -> Vec<Part> {
    let s = a.size_frac(0.1, a.w).max(0.02);
    let pb = Pb::new().m(0.0, 0.0).l(1.0 - s, 0.0).c(1.0, 0.0, 1.0, 1.0, 1.0 - s, 1.0).l(0.0, 1.0).c(s, 1.0, s, 0.0, 0.0, 0.0).z();
    vec![Part::fill_stroke(pb.done())]
}

/// A drum with a band of rims (a database).
pub fn datastore(a: &Args) -> Vec<Part> {
    let mut parts = cylinder_parts(a, a.h / 6.0);
    let dy = fr((a.h / 6.0).min(a.h / 4.0), a.h);
    for k in [2.0, 3.0] {
        let y = dy * k;
        parts.push(Part::stroke(Pb::new().m(0.0, y).c(0.0, y + K * dy, 0.5 * (1.0 - K), y + dy, 0.5, y + dy).c(0.5 + 0.5 * K, y + dy, 1.0, y + K * dy, 1.0, y).done()));
    }
    parts
}

/// A rectangle with a vertical and a horizontal line near the top left: `dx` and `dy` (20 pixels each).
pub fn internal_storage(a: &Args) -> Vec<Part> {
    let (f, g) = (fr(a.num("dx", 20.0), a.w), fr(a.num("dy", 20.0), a.h));
    vec![Part::fill_stroke(Pb::rect(0.0, 0.0, 1.0, 1.0).done()), Part::stroke(Pb::open(&[(f, 0.0), (f, 1.0)]).done()), Part::stroke(Pb::open(&[(0.0, g), (1.0, g)]).done())]
}

/// A rectangle with a slanted top: `size` (20 pixels) is the height of the slant.
pub fn manual_input(a: &Args) -> Vec<Part> {
    let g = fr(a.num("size", 20.0), a.h);
    vec![Part::fill_stroke(Pb::poly(&[(0.0, g), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]).done())]
}

/// A rectangle with the top corners cut: `size` (20 pixels).
pub fn loop_limit(a: &Args) -> Vec<Part> {
    let s = a.num("size", 20.0).max(0.0);
    let (f, g) = (fr(s, a.w).min(0.5), fr(s, a.h).min(1.0));
    vec![Part::fill_stroke(Pb::poly(&[(f, 0.0), (1.0 - f, 0.0), (1.0, g), (1.0, 1.0), (0.0, 1.0), (0.0, g)]).done())]
}

/// A pentagon that points down: `size` (0.375 of the height) is the length of the point.
pub fn off_page_connector(a: &Args) -> Vec<Part> {
    let g = a.num("size", 0.375).clamp(0.0, 1.0);
    vec![Part::fill_stroke(Pb::poly(&[(0.0, 0.0), (1.0, 0.0), (1.0, 1.0 - g), (0.5, 1.0), (0.0, 1.0 - g)]).done())]
}

/// A D: flat on the left, round on the right.
pub fn delay(_: &Args) -> Vec<Part> {
    let pb = Pb::new().m(0.0, 0.0).l(0.5, 0.0).c(0.5 + 0.5 * K, 0.0, 1.0, 0.5 - 0.5 * K, 1.0, 0.5).c(1.0, 0.5 + 0.5 * K, 0.5 + 0.5 * K, 1.0, 0.5, 1.0).l(0.0, 1.0).z();
    vec![Part::fill_stroke(pb.done())]
}

/// A screen: pointed on the left, round on the right; `size` (0.25 of the width) is the length of the point.
pub fn display(a: &Args) -> Vec<Part> {
    let s = a.size_frac(0.25, a.w);
    let pb = Pb::new().m(0.0, 0.5).l(s, 0.0).l(1.0 - s, 0.0).c(1.0, 0.0, 1.0, 1.0, 1.0 - s, 1.0).l(s, 1.0).z();
    vec![Part::fill_stroke(pb.done())]
}

/// The outline of an OR gate in the part of unit space from `x0` to 1.
fn or_outline(x0: f64) -> Part {
    let w = 1.0 - x0;
    let pb = Pb::new().m(x0, 0.0).c(x0 + 0.4 * w, 0.0, x0 + 0.75 * w, 0.1, 1.0, 0.5).c(x0 + 0.75 * w, 0.9, x0 + 0.4 * w, 1.0, x0, 1.0).c(x0 + 0.2 * w, 0.75, x0 + 0.2 * w, 0.25, x0, 0.0).z();
    Part::fill_stroke(pb.done())
}

/// The OR gate of logic diagrams.
pub fn or_gate(_: &Args) -> Vec<Part> {
    vec![or_outline(0.0)]
}

/// The exclusive OR gate: an OR gate with a second curve behind it.
pub fn xor_gate(_: &Args) -> Vec<Part> {
    vec![Part::stroke(Pb::new().m(0.0, 0.0).c(0.12, 0.25, 0.12, 0.75, 0.0, 1.0).done()), or_outline(0.12)]
}

/// A circle with a plus.
pub fn or_ellipse(_: &Args) -> Vec<Part> {
    vec![Part::fill_stroke(Pb::ellipse(0.5, 0.5, 0.5, 0.5).done()), Part::stroke(Pb::open(&[(0.5, 0.0), (0.5, 1.0)]).done()), Part::stroke(Pb::open(&[(0.0, 0.5), (1.0, 0.5)]).done())]
}

/// A circle with a cross.
pub fn sum_ellipse(_: &Args) -> Vec<Part> {
    let (lo, hi) = (0.5 - 0.5 * std::f64::consts::FRAC_1_SQRT_2, 0.5 + 0.5 * std::f64::consts::FRAC_1_SQRT_2);
    vec![Part::fill_stroke(Pb::ellipse(0.5, 0.5, 0.5, 0.5).done()), Part::stroke(Pb::open(&[(lo, lo), (hi, hi)]).done()), Part::stroke(Pb::open(&[(hi, lo), (lo, hi)]).done())]
}
