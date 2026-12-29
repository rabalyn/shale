//! The label of an edge (DIO-084): its value, drawn at the point of the route its geometry names (`place::label_point`). With `relative="1"`, `x` goes
//! from -1 (start) over 0 (middle) to 1 (end) along the length of the routed edge and `y` is the distance across it (positive is up on an edge that
//! goes right); without it the point is the middle between the first and the last point. `offset` is added. A vertex that is a child of the edge
//! with `relative="1"` has its top left there (`place::on_edge`).

use crate::model::Point;
use crate::scene::place::label_point;
use crate::scene::text;
use crate::scene::Scene;
use shale_source_protocol::TextBox;

/// The text box of the label of the edge `i`, none for an edge with no label.
pub fn text_of(sc: &Scene, i: usize, route: &[Point]) -> Option<TextBox> {
    let cell = &sc.page.cells[i];
    let label = sc.names.label(i, &sc.styles[i], sc.limits);
    let at = label_point(route, cell.geometry.as_ref());
    text::edge_box(&label, &sc.styles[i], (at.x, at.y))
}
