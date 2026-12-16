//! The shapes of tables and entity relationship diagrams (DIO-075): the partial rectangle, which is also what a table row and a table cell are.
//! The crow's foot ends of an edge are in `edge/heads.rs`, a table is a swimlane (`container.rs`) or a rectangle with rows.

use super::{Args, Fill, Line, Part, Pb};

/// A rectangle of which only the sides named by `top`, `left`, `bottom` and `right` (each 1 when missing) are drawn; the inside is filled whole.
pub fn partial_rectangle(a: &Args) -> Vec<Part> {
    let mut parts = vec![Part::new(Pb::rect(0.0, 0.0, 1.0, 1.0).done(), Fill::Main, Line::None)];
    let sides: [(&str, [(f64, f64); 2]); 4] = [("top", [(0.0, 0.0), (1.0, 0.0)]), ("right", [(1.0, 0.0), (1.0, 1.0)]), ("bottom", [(0.0, 1.0), (1.0, 1.0)]), ("left", [(0.0, 0.0), (0.0, 1.0)])];
    for (key, line) in sides {
        if a.flag(key, true) {
            parts.push(Part::stroke(Pb::open(&line).done()));
        }
    }
    parts
}
