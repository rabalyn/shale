//! The label of an edge (DIO-084): its value, drawn at the point of the route its geometry names. `x` goes from -1 (start) over 0 (middle) to 1
//! (end) along the length of the routed edge, `y` is the distance across it, and `offset` is added. A vertex that is a child of the edge with
//! `relative="1"` is placed the same way (`place::on_edge`).

use crate::model::{Geometry, Point};
use crate::scene::place::route_point;
use crate::scene::text;
use crate::scene::Scene;
use shale_source_protocol::TextBox;

/// Where the label of the edge goes.
pub fn label_point(route: &[Point], geometry: Option<&Geometry>) -> Point {
    let (x, y, off) = match geometry {
        Some(g) if g.relative => (g.x, g.y, g.offset),
        Some(g) => (0.0, 0.0, g.offset),
        None => (0.0, 0.0, None),
    };
    let p = route_point(route, x, y);
    let off = off.unwrap_or(Point { x: 0.0, y: 0.0 });
    Point { x: p.x + off.x, y: p.y + off.y }
}

/// The text box of the label of the edge `i`, none for an edge with no label.
pub fn text_of(sc: &Scene, i: usize, route: &[Point]) -> Option<TextBox> {
    let cell = &sc.page.cells[i];
    let label = sc.names.label(i, &sc.styles[i], sc.limits);
    let at = label_point(route, cell.geometry.as_ref());
    text::edge_box(&label, &sc.styles[i], (at.x, at.y))
}
