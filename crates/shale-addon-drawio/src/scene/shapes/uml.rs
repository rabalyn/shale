//! The UML shapes (DIO-074): actor, lifeline, frame, boundary, entity, control, destroy, component, lollipop and socket. A class box is a swimlane
//! with rows (`container.rs`), a package is a folder (`basic.rs`).

use super::{fr, Args, Fill, Line, Part, Pb, K};

/// A stick figure: a head, a body, arms and legs. The head is a circle a quarter of the height across.
pub fn uml_actor(a: &Args) -> Vec<Part> {
    let rx = fr(a.h * 0.125, a.w).min(0.5);
    let head = Pb::ellipse(0.5, 0.125, rx, 0.125).done();
    let limbs = Pb::open(&[(0.5, 0.25), (0.5, 0.65)]).m(0.0, 0.4).l(1.0, 0.4).m(0.5, 0.65).l(0.0, 1.0).m(0.5, 0.65).l(1.0, 1.0).done();
    vec![Part::fill_stroke(head), Part::stroke(limbs)]
}

/// A participant box (`size`, 40 pixels high) over a dashed life line.
pub fn uml_lifeline(a: &Args) -> Vec<Part> {
    let g = fr(a.num("size", 40.0), a.h);
    vec![Part::fill_stroke(Pb::rect(0.0, 0.0, 1.0, g).done()), Part::new(Pb::open(&[(0.5, g), (0.5, 1.0)]).done(), Fill::None, Line::Dashed)]
}

/// The head of a lifeline: the label sits in the box.
pub fn lifeline_label(a: &Args) -> [f64; 4] {
    [0.0, 0.0, 1.0, fr(a.num("size", 40.0), a.h)]
}

/// A frame with a tag at the top left: `width` (60) and `height` (30) of the tag.
pub fn uml_frame(a: &Args) -> Vec<Part> {
    let (tw, th) = (fr(a.num("width", 60.0), a.w), fr(a.num("height", 30.0), a.h));
    let (cx, cy) = (fr(8.0, a.w).min(tw), fr(8.0, a.h).min(th));
    let tag = Pb::poly(&[(0.0, 0.0), (tw, 0.0), (tw, th - cy), (tw - cx, th), (0.0, th)]).done();
    vec![Part::fill_stroke(Pb::rect(0.0, 0.0, 1.0, 1.0).done()), Part::fill_stroke(tag)]
}

/// The tag of a frame.
pub fn frame_label(a: &Args) -> [f64; 4] {
    [0.0, 0.0, fr(a.num("width", 60.0), a.w), fr(a.num("height", 30.0), a.h)]
}

/// A circle with a bar at its left, joined by a short line.
pub fn uml_boundary(_: &Args) -> Vec<Part> {
    vec![Part::fill_stroke(Pb::ellipse(0.62, 0.5, 0.38, 0.5).done()), Part::stroke(Pb::open(&[(0.0, 0.2), (0.0, 0.8)]).m(0.0, 0.5).l(0.24, 0.5).done())]
}

/// A circle with a line under it.
pub fn uml_entity(_: &Args) -> Vec<Part> {
    vec![Part::fill_stroke(Pb::ellipse(0.5, 0.45, 0.5, 0.45).done()), Part::stroke(Pb::open(&[(0.0, 1.0), (1.0, 1.0)]).done())]
}

/// A circle with an arrow head on top.
pub fn uml_control(_: &Args) -> Vec<Part> {
    vec![Part::fill_stroke(Pb::ellipse(0.5, 0.58, 0.5, 0.42).done()), Part::stroke(Pb::open(&[(0.42, 0.0), (0.58, 0.08), (0.42, 0.16)]).done())]
}

/// A cross: the end of a life line.
pub fn uml_destroy(_: &Args) -> Vec<Part> {
    vec![Part::stroke(Pb::open(&[(0.0, 0.0), (1.0, 1.0)]).m(1.0, 0.0).l(0.0, 1.0).done())]
}

/// A box with two small boxes on its left side: `jettyWidth` (20) and `jettyHeight` (10).
pub fn component(a: &Args) -> Vec<Part> {
    let (jw, jh) = (fr(a.num("jettyWidth", 20.0), a.w).min(0.5), fr(a.num("jettyHeight", 10.0), a.h).min(0.25));
    let x1 = (jw * 1.5).min(1.0);
    vec![Part::fill_stroke(Pb::rect(jw / 2.0, 0.0, 1.0, 1.0).done()), Part::fill_stroke(Pb::rect(0.0, 0.25, x1, 0.25 + jh).done()), Part::fill_stroke(Pb::rect(0.0, 0.6, x1, 0.6 + jh).done())]
}

/// A provided interface: a circle (`size` 10 pixels across) at the right end of a line.
pub fn lollipop(a: &Args) -> Vec<Part> {
    let d = a.num("size", 10.0).max(0.0);
    let (rx, ry) = (fr(d / 2.0, a.w).min(0.5), fr(d / 2.0, a.h).min(0.5));
    vec![Part::fill_stroke(Pb::ellipse(1.0 - rx, 0.5, rx, ry).done()), Part::stroke(Pb::open(&[(0.0, 0.5), (1.0 - 2.0 * rx, 0.5)]).done())]
}

/// A required interface: an arc that opens to the right, at the right end of a line.
pub fn requires(a: &Args) -> Vec<Part> {
    let d = a.num("size", 10.0).max(0.0);
    let (rx, ry) = (fr(d / 2.0, a.w).min(0.5), fr(d / 2.0, a.h).min(0.5));
    let cx = 1.0 - rx;
    let arc = Pb::new().m(cx, 0.5 - ry).c(cx - K * rx, 0.5 - ry, cx - rx, 0.5 - K * ry, cx - rx, 0.5).c(cx - rx, 0.5 + K * ry, cx - K * rx, 0.5 + ry, cx, 0.5 + ry);
    vec![Part::stroke(arc.done()), Part::stroke(Pb::open(&[(0.0, 0.5), (cx - rx, 0.5)]).done())]
}
