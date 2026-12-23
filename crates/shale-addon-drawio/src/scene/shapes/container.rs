//! Swimlanes and tables (DIO-076): a title bar of `startSize` pixels (40 for `shape=swimlane`; the 23 comes from the style name `swimlane`) and a body. `horizontal=0` puts the bar on the left side. `swimlaneFillColor` fills
//! the body, `swimlaneLine=0` leaves out the outline of the body, `separatorColor` draws the line between the bar and the body. The children of a
//! swimlane are placed from its top left (not from its body), see `place.rs`; the class boxes of UML and the tables of ER are swimlanes with rows.

use super::{fr, Args, Fill, Line, Part, Pb};

fn vertical_bar(a: &Args) -> bool {
    !a.flag("horizontal", true)
}

/// The size of the title bar as a fraction of the side it cuts.
fn bar(a: &Args) -> f64 {
    let size = a.num("startSize", 40.0).max(0.0);
    if vertical_bar(a) {
        fr(size, a.w)
    } else {
        fr(size, a.h)
    }
}

/// The title bar and the body.
pub fn swimlane(a: &Args) -> Vec<Part> {
    let s = bar(a);
    let (head, body, divider) =
        if vertical_bar(a) { (Pb::rect(0.0, 0.0, s, 1.0), Pb::rect(s, 0.0, 1.0, 1.0), Pb::open(&[(s, 0.0), (s, 1.0)])) } else { (Pb::rect(0.0, 0.0, 1.0, s), Pb::rect(0.0, s, 1.0, 1.0), Pb::open(&[(0.0, s), (1.0, s)])) };
    let body_line = if a.flag("swimlaneLine", true) { Line::Main } else { Line::None };
    let mut parts = vec![Part::fill_stroke(head.done())];
    if s < 1.0 {
        parts.push(Part::new(body.done(), Fill::Body, body_line));
    }
    if a.style.get("separatorColor").is_some() && s > 0.0 && s < 1.0 {
        parts.push(Part::new(divider.done(), Fill::None, Line::Separator));
    }
    parts
}

/// The title bar: the label sits in it.
pub fn swimlane_label(a: &Args) -> [f64; 4] {
    let s = bar(a);
    if vertical_bar(a) {
        [0.0, 0.0, s, 1.0]
    } else {
        [0.0, 0.0, 1.0, s]
    }
}

/// A table: with `startSize=0` a filled rectangle, else a swimlane with its title bar (40 when missing). The lines between its rows and columns are
/// drawn by the item (`vertex.rs`), from the places of its children.
pub fn table(a: &Args) -> Vec<Part> {
    if bar(a) <= 0.0 {
        vec![Part::fill_stroke(Pb::rect(0.0, 0.0, 1.0, 1.0).done())]
    } else {
        swimlane(a)
    }
}

/// The title of a table (the whole box when it has no title bar).
pub fn table_label(a: &Args) -> [f64; 4] {
    if bar(a) <= 0.0 {
        [0.0, 0.0, 1.0, 1.0]
    } else {
        swimlane_label(a)
    }
}
