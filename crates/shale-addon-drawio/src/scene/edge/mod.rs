//! Edges (DIO-080 to DIO-084): the ends, the route, the arrow heads and the label of a connector, as one item of the kind `edge`.
//!
//! - [`ends`]: where the line starts and ends (the exit and entry points, or the floating end on the perimeter of the shape);
//! - [`route`]: the polyline between them (Shale's own simple router) and the commands for it (rounded, curved);
//! - [`heads`]: the arrow heads as paths;
//! - [`labels`]: the label on the route.

pub mod ends;
pub mod heads;
pub mod labels;
pub mod route;

use super::paint;
use super::Scene;
use crate::geom::{bounds_of, direction, fin};
use crate::model::{CellKind, Point};
use ends::{EndInput, Terminal};
use shale_source_protocol::{Color, DisplayItem, EdgeEnd, EdgeEnds, ItemKind, Paint, PathCmd, PathShape, Stroke, ThemeRole, MAX_ITEM_PARTS};

/// Every coordinate of the commands, control points included.
fn points_of(cmds: &[PathCmd]) -> Vec<Point> {
    let mut out = Vec::new();
    for c in cmds {
        match *c {
            PathCmd::Move(x, y) | PathCmd::Line(x, y) => out.push(Point { x, y }),
            PathCmd::Quad(a, b, x, y) => out.extend([Point { x: a, y: b }, Point { x, y }]),
            PathCmd::Cubic(a, b, c2, d, x, y) => out.extend([Point { x: a, y: b }, Point { x: c2, y: d }, Point { x, y }]),
            PathCmd::Close => {}
        }
    }
    out
}

/// The paths of a head: solid ones are filled with the paint of the line, `surface` ones with the surface.
fn head_paths(head: &heads::Head, line: &Stroke) -> Vec<PathShape> {
    head.paths
        .iter()
        .map(|h| {
            let fill = if h.solid {
                Some(line.paint.clone())
            } else if h.surface {
                Some(Paint::Solid(Color::Role(ThemeRole::Surface)))
            } else {
                None
            };
            PathShape { cmds: h.cmds.clone(), fill, stroke: Some(Stroke { paint: line.paint.clone(), width: line.width, dash: Vec::new() }) }
        })
        .collect()
}

/// The inputs of the two ends of the edge `i` (their shapes and free points).
fn terminals(sc: &Scene, i: usize) -> (Option<Terminal>, Option<Terminal>) {
    let cell = &sc.page.cells[i];
    let make = |c: Option<usize>| {
        let j = c.filter(|&j| sc.page.cells[j].kind == CellKind::Vertex)?;
        sc.layout.rects[j].map(|r| Terminal::new(r, &sc.styles[j]))
    };
    (make(cell.source_cell), make(cell.target_cell))
}

/// The route of the edge `i`, or none when an end has neither a shape nor a free point.
fn route_of(sc: &Scene, i: usize) -> Option<Vec<Point>> {
    let cell = &sc.page.cells[i];
    let style = &sc.styles[i];
    let origin = sc.origin_of(i);
    let shift = |q: &Point| Point { x: q.x + origin.x, y: q.y + origin.y };
    let geometry = cell.geometry.as_ref();
    let via: Vec<Point> = geometry.map(|g| g.points.iter().map(shift).take(MAX_ITEM_PARTS).collect()).unwrap_or_default();
    let (ts, tt) = terminals(sc, i);
    if cell.source_cell.is_some() && cell.source_cell == cell.target_cell && via.is_empty() {
        if let Some(t) = &ts {
            return Some(route::loop_route(&t.rect));
        }
    }
    let spacing = |key: &str| style.number(key, -10_000.0, 10_000.0).unwrap_or(0.0);
    let source = EndInput { terminal: ts.as_ref(), free: geometry.and_then(|g| g.source_point.as_ref().map(shift)), prefix: "exit", spacing: spacing("sourcePerimeterSpacing") };
    let target = EndInput { terminal: tt.as_ref(), free: geometry.and_then(|g| g.target_point.as_ref().map(shift)), prefix: "entry", spacing: spacing("targetPerimeterSpacing") };
    let (s, t) = ends::resolve(style, &source, &target, &via)?;
    Some(route::route(route::kind_of(style), &s, &t, &via, style.number("segment", 0.0, 10_000.0).unwrap_or(30.0)))
}

/// The head at one end of the line: `from` is the point before the end, `end` the end. `at_end` is the target end (`endArrow`, classic when
/// missing), else the source end (`startArrow`, none when missing).
fn head_at(style: &crate::style::Style, at_end: bool, end: Point, from: Point, width: f64) -> Option<heads::Head> {
    let (key, size_key, fill_key, default) = if at_end { ("endArrow", "endSize", "endFill", "classic") } else { ("startArrow", "startSize", "startFill", "none") };
    let name = style.get(key).map(str::trim).unwrap_or(default);
    let size = style.number(size_key, 0.0, 1000.0).unwrap_or(6.0);
    let filled = style.boolean(fill_key) != Some(false);
    heads::make(name, filled, end, direction(from, end), size, width)
}

/// The item of the edge `i`; none when it is dangling (an end with no shape and no point). Its route is kept in `sc.routes` for the labels of
/// its children.
pub fn build(sc: &mut Scene, i: usize) -> Option<DisplayItem> {
    let route = route_of(sc, i)?;
    sc.routes[i] = Some(route.clone());
    let cell = &sc.page.cells[i];
    let style = &sc.styles[i];
    let look = paint::edge_look_of(style);
    let n = route.len();
    let width = look.stroke.as_ref().map_or(0.0, |s| s.width);
    let mut line = route.clone();
    let mut shapes: Vec<PathShape> = Vec::new();
    if let (Some(stroke), true) = (look.stroke.as_ref(), n >= 2) {
        let end = head_at(style, true, route[n - 1], route[n - 2], width);
        let start = head_at(style, false, route[0], route[1], width);
        if let Some(h) = &end {
            heads::shortened(&mut line, h.shorten);
        }
        if let Some(h) = &start {
            line.reverse();
            heads::shortened(&mut line, h.shorten);
            line.reverse();
        }
        let round = (style.boolean("rounded") == Some(true)).then(|| style.number("arcSize", 0.0, 1000.0).unwrap_or(20.0) / 2.0);
        shapes.push(PathShape { cmds: route::line_cmds(&line, round, style.boolean("curved") == Some(true)), fill: None, stroke: Some(stroke.clone()) });
        shapes.extend(start.iter().chain(end.iter()).flat_map(|h| head_paths(h, stroke)));
    }
    let mut all: Vec<Point> = shapes.iter().flat_map(|s| points_of(&s.cmds)).collect();
    if all.is_empty() {
        all = route.clone();
    }
    let b = bounds_of(&all)?;
    let mut item = DisplayItem::new(&cell.item_id, &sc.page.cells[cell.layer].item_id, ItemKind::Edge, [b.x, b.y, b.width, b.height]);
    item.opacity = look.opacity.clamp(0.0, 1.0);
    item.paths = shapes;
    item.texts = labels::text_of(sc, i, &route).into_iter().collect();
    let on_page = |c: Option<usize>| c.filter(|&j| sc.page.cells[j].kind == CellKind::Vertex && !sc.layout.hidden[j]).map(|j| EdgeEnd { item: sc.page.cells[j].item_id.clone(), port: None });
    let waypoints: Vec<[f64; 2]> = route.iter().skip(1).take(n.saturating_sub(2)).take(MAX_ITEM_PARTS).map(|q| [fin(q.x), fin(q.y)]).collect();
    item.edge = Some(EdgeEnds { from: on_page(cell.source_cell), to: on_page(cell.target_cell), waypoints, start_head: None, end_head: None });
    Some(item)
}
