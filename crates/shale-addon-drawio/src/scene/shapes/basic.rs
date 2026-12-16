//! The basic shapes (DIO-072): boxes, ellipses, polygons, cylinders, notes, arrows and actors, in unit space.

use super::{fr, Args, Fill, Line, Part, Pb, K};
use shale_source_protocol::PathCmd;

type Pts = Vec<(f64, f64)>;

/// A shape with no path (the picture of an `image` shape is not a path).
pub fn nothing(_: &Args) -> Vec<Part> {
    Vec::new()
}

/// A rectangle, rounded with `rounded=1`.
pub fn rectangle(a: &Args) -> Vec<Part> {
    if a.flag("rounded", false) {
        return rounded(a);
    }
    vec![Part::fill_stroke(Pb::rect(0.0, 0.0, 1.0, 1.0).done())]
}

/// A rectangle with rounded corners: `arcSize` is a percent of the shorter side (15 when missing), pixels with `absoluteArcSize=1`.
pub fn rounded(a: &Args) -> Vec<Part> {
    let arc = a.num("arcSize", 15.0).max(0.0);
    let r = if a.flag("absoluteArcSize", false) { arc } else { a.w.min(a.h) * arc / 100.0 };
    let r = r.min(a.w / 2.0).min(a.h / 2.0).max(0.0);
    vec![Part::fill_stroke(Pb::rrect(0.0, 0.0, 1.0, 1.0, fr(r, a.w), fr(r, a.h)).done())]
}

/// A rectangle whose short sides are half circles.
pub fn terminator(a: &Args) -> Vec<Part> {
    let r = a.w.min(a.h) / 2.0;
    vec![Part::fill_stroke(Pb::rrect(0.0, 0.0, 1.0, 1.0, fr(r, a.w), fr(r, a.h)).done())]
}

pub fn ellipse(_: &Args) -> Vec<Part> {
    vec![Part::fill_stroke(Pb::ellipse(0.5, 0.5, 0.5, 0.5).done())]
}

/// Two ellipses, the second 4 pixels inside the first.
pub fn double_ellipse(a: &Args) -> Vec<Part> {
    let (ix, iy) = (fr(4.0, a.w).min(0.25), fr(4.0, a.h).min(0.25));
    vec![Part::fill_stroke(Pb::ellipse(0.5, 0.5, 0.5, 0.5).done()), Part::stroke(Pb::ellipse(0.5, 0.5, 0.5 - ix, 0.5 - iy).done())]
}

pub fn rhombus_points() -> Pts {
    vec![(0.5, 0.0), (1.0, 0.5), (0.5, 1.0), (0.0, 0.5)]
}

pub fn rhombus(_: &Args) -> Vec<Part> {
    vec![Part::fill_stroke(Pb::poly(&rhombus_points()).done())]
}

pub fn triangle_points() -> Pts {
    vec![(0.0, 0.0), (1.0, 0.5), (0.0, 1.0)]
}

/// A triangle that points to the east, turned by `direction`.
pub fn triangle(_: &Args) -> Vec<Part> {
    vec![Part::fill_stroke(Pb::poly(&triangle_points()).done())]
}

/// `size` (0.25 of the width) is the inset of the top and bottom edges.
pub fn hexagon_points(a: &Args) -> Pts {
    let s = a.size_frac(0.25, a.w);
    vec![(s, 0.0), (1.0 - s, 0.0), (1.0, 0.5), (1.0 - s, 1.0), (s, 1.0), (0.0, 0.5)]
}

pub fn hexagon(a: &Args) -> Vec<Part> {
    vec![Part::fill_stroke(Pb::poly(&hexagon_points(a)).done())]
}

/// `size` (0.25 of the width) is how far the top edge is shifted.
pub fn parallelogram_points(a: &Args) -> Pts {
    let s = a.size_frac(0.25, a.w);
    vec![(s, 0.0), (1.0, 0.0), (1.0 - s, 1.0), (0.0, 1.0)]
}

pub fn parallelogram(a: &Args) -> Vec<Part> {
    vec![Part::fill_stroke(Pb::poly(&parallelogram_points(a)).done())]
}

/// `size` (0.2 of the width) is the inset of the top edge.
pub fn trapezoid_points(a: &Args) -> Pts {
    let s = a.size_frac(0.2, a.w);
    vec![(s, 0.0), (1.0 - s, 0.0), (1.0, 1.0), (0.0, 1.0)]
}

pub fn trapezoid(a: &Args) -> Vec<Part> {
    vec![Part::fill_stroke(Pb::poly(&trapezoid_points(a)).done())]
}

/// The body of a cylinder whose caps have the half height `dy_px` pixels (at most a quarter of the height).
pub fn cylinder_parts(a: &Args, dy_px: f64) -> Vec<Part> {
    let dy = fr(dy_px.max(0.0).min(a.h / 4.0), a.h);
    let body = Pb::new()
        .m(0.0, dy)
        .c(0.0, dy * (1.0 - K), 0.5 * (1.0 - K), 0.0, 0.5, 0.0)
        .c(0.5 + 0.5 * K, 0.0, 1.0, dy * (1.0 - K), 1.0, dy)
        .l(1.0, 1.0 - dy)
        .c(1.0, 1.0 - dy + K * dy, 0.5 + 0.5 * K, 1.0, 0.5, 1.0)
        .c(0.5 * (1.0 - K), 1.0, 0.0, 1.0 - dy + K * dy, 0.0, 1.0 - dy)
        .z()
        .done();
    let rim = Pb::new().m(0.0, dy).c(0.0, dy + K * dy, 0.5 * (1.0 - K), 2.0 * dy, 0.5, 2.0 * dy).c(0.5 + 0.5 * K, 2.0 * dy, 1.0, dy + K * dy, 1.0, dy).done();
    vec![Part::fill_stroke(body), Part::stroke(rim)]
}

/// A cylinder; the caps are a quarter of the height, at most 20 pixels (assumed).
pub fn cylinder(a: &Args) -> Vec<Part> {
    cylinder_parts(a, 20.0)
}

/// A cylinder whose cap height is `size` (15 pixels when missing).
pub fn cylinder3(a: &Args) -> Vec<Part> {
    cylinder_parts(a, a.num("size", 15.0))
}

/// A cloud: eight bumps on a ring, each a curve whose control point is pushed out from the middle of its chord.
pub fn cloud(_: &Args) -> Vec<Part> {
    const N: usize = 8;
    let node = |i: usize| {
        let t = std::f64::consts::TAU * (i % N) as f64 / N as f64 + std::f64::consts::PI / 8.0;
        (0.5 + 0.4 * t.cos(), 0.5 + 0.4 * t.sin())
    };
    let mut pb = Pb::new().m(node(0).0, node(0).1);
    for i in 0..N {
        let (a, b) = (node(i), node(i + 1));
        let mid = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
        let (ox, oy) = (mid.0 - 0.5, mid.1 - 0.5);
        let len = ox.hypot(oy).max(1.0e-9);
        let ctrl = (mid.0 + ox / len * 0.12, mid.1 + oy / len * 0.12);
        pb = pb.q(ctrl.0, ctrl.1, b.0, b.1);
    }
    vec![Part::fill_stroke(pb.z().done())]
}

/// A note with a folded corner of `size` pixels (30).
pub fn note(a: &Args) -> Vec<Part> {
    let s = a.num("size", 30.0).max(0.0);
    let (f, g) = (fr(s.min(a.w), a.w), fr(s.min(a.h), a.h));
    let outline = Pb::poly(&[(0.0, 0.0), (1.0 - f, 0.0), (1.0, g), (1.0, 1.0), (0.0, 1.0)]).done();
    let fold = Pb::poly(&[(1.0 - f, 0.0), (1.0 - f, g), (1.0, g)]).done();
    vec![Part::fill_stroke(outline), Part::new(fold, Fill::Shade, Line::Main)]
}

/// A card with the top left corner cut by `size` pixels (30).
pub fn card(a: &Args) -> Vec<Part> {
    let s = a.num("size", 30.0).max(0.0);
    let (f, g) = (fr(s.min(a.w), a.w), fr(s.min(a.h), a.h));
    vec![Part::fill_stroke(Pb::poly(&[(f, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0), (0.0, g)]).done())]
}

/// A box with a pointer at the bottom: `size` (30) is the length of the pointer, `base` (20) its width, `position` (0.5) where it starts
/// and `position2` (0.42) where its tip is, both as fractions of the width.
pub fn callout(a: &Args) -> Vec<Part> {
    let body = 1.0 - fr(a.num("size", 30.0), a.h);
    let half = fr(a.num("base", 20.0) / 2.0, a.w).min(0.5);
    let at = a.num("position", 0.5).clamp(0.0, 1.0);
    let tip = a.num("position2", 0.42).clamp(0.0, 1.0);
    let (x0, x1) = ((at - half).max(0.0), (at + half).min(1.0));
    vec![Part::fill_stroke(Pb::poly(&[(0.0, 0.0), (1.0, 0.0), (1.0, body), (x1, body), (tip, 1.0), (x0, body), (0.0, body)]).done())]
}

pub fn step_points(a: &Args) -> Pts {
    let s = a.size_frac(0.25, a.w);
    vec![(0.0, 0.0), (1.0 - s, 0.0), (1.0, 0.5), (1.0 - s, 1.0), (0.0, 1.0), (s, 0.5)]
}

/// A chevron.
pub fn step(a: &Args) -> Vec<Part> {
    vec![Part::fill_stroke(Pb::poly(&step_points(a)).done())]
}

/// A cube: the front face, the top face and the side face, each `size` pixels deep (20).
pub fn cube(a: &Args) -> Vec<Part> {
    let s = a.num("size", 20.0).max(0.0);
    let (f, g) = (fr(s.min(a.w), a.w), fr(s.min(a.h), a.h));
    let outline = Pb::poly(&[(0.0, g), (f, 0.0), (1.0, 0.0), (1.0, 1.0 - g), (1.0 - f, 1.0), (0.0, 1.0)]).done();
    let top = Pb::poly(&[(0.0, g), (f, 0.0), (1.0, 0.0), (1.0 - f, g)]).done();
    let side = Pb::poly(&[(1.0 - f, g), (1.0, 0.0), (1.0, 1.0 - g), (1.0 - f, 1.0)]).done();
    let edges = Pb::open(&[(0.0, g), (1.0 - f, g), (1.0, 0.0)]).m(1.0 - f, g).l(1.0 - f, 1.0).done();
    vec![Part::fill_stroke(outline), Part::new(top, Fill::Light, Line::None), Part::new(side, Fill::Shade, Line::None), Part::stroke(edges)]
}

/// A folder with its tab at the top left (`tabWidth` 60, `tabHeight` 20, `tabPosition` left or right).
pub fn folder(a: &Args) -> Vec<Part> {
    tabbed(a, 60.0, 20.0)
}

/// A package: a folder with a smaller tab (`tabWidth` 20, `tabHeight` 10 when missing).
pub fn package(a: &Args) -> Vec<Part> {
    tabbed(a, 20.0, 10.0)
}

fn tabbed(a: &Args, tab_w: f64, tab_h: f64) -> Vec<Part> {
    let tw = fr(a.num("tabWidth", tab_w).min(a.w), a.w);
    let th = fr(a.num("tabHeight", tab_h).min(a.h), a.h);
    let slope = fr(a.num("tabHeight", tab_h) * 0.4, a.w).min(1.0 - tw);
    let right = a.style.get("tabPosition").map(str::trim) == Some("right");
    let pts = if right { vec![(0.0, th), (1.0 - tw - slope, th), (1.0 - tw, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] } else { vec![(0.0, 0.0), (tw, 0.0), (tw + slope, th), (1.0, th), (1.0, 1.0), (0.0, 1.0)] };
    vec![Part::fill_stroke(Pb::poly(&pts).done())]
}

/// A horizontal line through the middle.
pub fn line(_: &Args) -> Vec<Part> {
    vec![Part::stroke(Pb::open(&[(0.0, 0.5), (1.0, 0.5)]).done())]
}

/// A block arrow to the east: `arrowWidth` (0.5 of the height) and `arrowSize` (0.2 of the shorter side, as the length of the head).
pub fn single_arrow(a: &Args) -> Vec<Part> {
    let (y0, hs) = arrow_dims(a);
    vec![Part::fill_stroke(Pb::poly(&[(0.0, y0), (1.0 - hs, y0), (1.0 - hs, 0.0), (1.0, 0.5), (1.0 - hs, 1.0), (1.0 - hs, 1.0 - y0), (0.0, 1.0 - y0)]).done())]
}

/// A block arrow with a head at both ends.
pub fn double_arrow(a: &Args) -> Vec<Part> {
    let (y0, hs) = arrow_dims(a);
    let hs = hs.min(0.5);
    vec![Part::fill_stroke(Pb::poly(&[(0.0, 0.5), (hs, 0.0), (hs, y0), (1.0 - hs, y0), (1.0 - hs, 0.0), (1.0, 0.5), (1.0 - hs, 1.0), (1.0 - hs, 1.0 - y0), (hs, 1.0 - y0), (hs, 1.0)]).done())]
}

/// The top of the shaft and the length of the head as a fraction of the width.
fn arrow_dims(a: &Args) -> (f64, f64) {
    let width = a.num("arrowWidth", 0.5).clamp(0.0, 1.0);
    let head = fr(a.num("arrowSize", 0.2).max(0.0) * a.w.min(a.h), a.w);
    ((1.0 - width) / 2.0, head)
}

/// A plus: the arms are `size` (0.2) times the shorter side thick.
pub fn cross(a: &Args) -> Vec<Part> {
    let half = a.num("size", 0.2).clamp(0.0, 1.0) * a.w.min(a.h) / 2.0;
    let (tx, ty) = (fr(half, a.w).min(0.5), fr(half, a.h).min(0.5));
    let (x0, x1, y0, y1) = (0.5 - tx, 0.5 + tx, 0.5 - ty, 0.5 + ty);
    vec![Part::fill_stroke(Pb::poly(&[(x0, 0.0), (x1, 0.0), (x1, y0), (1.0, y0), (1.0, y1), (x1, y1), (x1, 1.0), (x0, 1.0), (x0, y1), (0.0, y1), (0.0, y0), (x0, y0)]).done())]
}

/// An L: `dx` (20) is the thickness of the vertical bar and `dy` (20) of the horizontal one.
pub fn corner(a: &Args) -> Vec<Part> {
    let (f, g) = (fr(a.num("dx", 20.0), a.w), fr(a.num("dy", 20.0), a.h));
    vec![Part::fill_stroke(Pb::poly(&[(0.0, 0.0), (1.0, 0.0), (1.0, g), (f, g), (f, 1.0), (0.0, 1.0)]).done())]
}

/// A T: `dx` (20) is the thickness of the stem and `dy` (20) of the bar.
pub fn tee(a: &Args) -> Vec<Part> {
    let (f, g) = (fr(a.num("dx", 20.0), a.w) / 2.0, fr(a.num("dy", 20.0), a.h));
    vec![Part::fill_stroke(Pb::poly(&[(0.0, 0.0), (1.0, 0.0), (1.0, g), (0.5 + f, g), (0.5 + f, 1.0), (0.5 - f, 1.0), (0.5 - f, g), (0.0, g)]).done())]
}

/// A curly bracket, open to the left.
pub fn curly_bracket(_: &Args) -> Vec<Part> {
    let pb = Pb::new().m(1.0, 0.0).q(0.5, 0.0, 0.5, 0.2).l(0.5, 0.4).q(0.5, 0.5, 0.0, 0.5).q(0.5, 0.5, 0.5, 0.6).l(0.5, 0.8).q(0.5, 1.0, 1.0, 1.0);
    vec![Part::stroke(pb.done())]
}

/// The silhouette of a person: a head and a body.
pub fn actor(_: &Args) -> Vec<Part> {
    let head = Pb::ellipse(0.5, 0.15, 0.22, 0.15).done();
    let body: Vec<PathCmd> = Pb::new().m(0.1, 1.0).l(0.1, 0.72).q(0.1, 0.45, 0.3, 0.4).l(0.7, 0.4).q(0.9, 0.45, 0.9, 0.72).l(0.9, 1.0).z().done();
    vec![Part::fill_stroke(head), Part::fill_stroke(body)]
}
