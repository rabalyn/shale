//! Placement (DIO-070): where each cell is on the page. The coordinates of a child are relative to the top left of its parent (of a swimlane too,
//! not of its content area); the points of an edge are relative to the edge's parent. A child with `relative="1"` of a vertex sits at the fraction
//! `x`, `y` of the parent plus `offset`, and only such a child is turned about the centre of a rotated parent (its position, not its own
//! rotation). A child with `relative="1"` of an edge is a label: `x` from -1 to 1 along the routed edge, `y` the distance across, plus `offset`.
//! A hidden cell and the children of a collapsed cell are left out. All of it is one pass in the order of the depth, so the work is linear.

use crate::geom::{bounds_of, centre, dist, lerp, norm, rotate};
use crate::model::{CellKind, Geometry, Page, Point, Rect};
use crate::style::Style;

const UNSET: usize = usize::MAX;

/// What is known before any edge is routed.
pub struct Layout {
    /// The children of each cell, in document order (the children of a layer are its cells).
    pub children: Vec<Vec<usize>>,
    /// Whether the cell is not shown: hidden itself, or below a hidden or collapsed cell.
    pub hidden: Vec<bool>,
    /// The bounds on the page, before the rotation of the cell. None for an edge, and for what is below an edge (placed when the edge is routed).
    pub rects: Vec<Option<Rect>>,
}

/// The depth of every cell (a layer is 0), by one walk up for each chain that is not known yet.
fn depths(page: &Page) -> Vec<usize> {
    let n = page.cells.len();
    let mut depth = vec![UNSET; n];
    let mut chain: Vec<usize> = Vec::new();
    for start in 0..n {
        if depth[start] != UNSET {
            continue;
        }
        chain.clear();
        let mut at = start;
        let mut base = 0;
        loop {
            if depth[at] != UNSET {
                base = depth[at] + 1;
                break;
            }
            chain.push(at);
            match page.cells[at].parent {
                Some(p) if chain.len() <= n => at = p,
                _ => break,
            }
        }
        for (k, &c) in chain.iter().rev().enumerate() {
            depth[c] = base + k;
        }
    }
    depth
}

/// The cells ordered by depth, parents before children (a counting sort).
fn by_depth(depth: &[usize]) -> Vec<usize> {
    let top = depth.iter().copied().max().unwrap_or(0);
    let mut buckets: Vec<Vec<usize>> = vec![Vec::new(); top + 1];
    for (i, d) in depth.iter().enumerate() {
        buckets[*d].push(i);
    }
    buckets.into_iter().flatten().collect()
}

/// The rotation of a style in degrees.
pub fn rotation_of(style: &Style) -> f64 {
    crate::geom::turn(style.number("rotation", -1.0e6, 1.0e6).unwrap_or(0.0))
}

/// The bounds of a child of `parent` from its geometry.
pub fn child_rect(parent: &Rect, parent_rotation: f64, parent_is_vertex: bool, geometry: Option<&Geometry>) -> Rect {
    let Some(g) = geometry else { return Rect { x: parent.x, y: parent.y, width: 0.0, height: 0.0 } };
    let relative = g.relative && parent_is_vertex;
    let (x, y) = if relative {
        let off = g.offset.unwrap_or(Point { x: 0.0, y: 0.0 });
        (parent.x + g.x * parent.width + off.x, parent.y + g.y * parent.height + off.y)
    } else {
        (parent.x + g.x, parent.y + g.y)
    };
    let r = norm(&Rect { x, y, width: g.width, height: g.height });
    if relative && parent_rotation != 0.0 {
        let c = rotate(centre(&r), centre(parent), parent_rotation);
        Rect { x: c.x - r.width / 2.0, y: c.y - r.height / 2.0, width: r.width, height: r.height }
    } else {
        r
    }
}

/// The layout of a page.
pub fn layout(page: &Page, styles: &[Style]) -> Layout {
    let n = page.cells.len();
    let depth = depths(page);
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (i, cell) in page.cells.iter().enumerate() {
        if let Some(p) = cell.parent {
            children[p].push(i);
        }
    }
    let mut hidden = vec![false; n];
    let mut rects: Vec<Option<Rect>> = vec![None; n];
    for i in by_depth(&depth) {
        let cell = &page.cells[i];
        let Some(p) = cell.parent else {
            rects[i] = Some(Rect { x: 0.0, y: 0.0, width: 0.0, height: 0.0 });
            continue;
        };
        let parent = &page.cells[p];
        hidden[i] = !cell.visible || (!parent.is_layer() && (hidden[p] || parent.collapsed));
        if cell.kind == CellKind::Edge || parent.kind == CellKind::Edge {
            continue;
        }
        if let Some(pr) = rects[p] {
            let is_vertex = parent.kind == CellKind::Vertex && !parent.is_layer();
            rects[i] = Some(child_rect(&pr, rotation_of(&styles[p]), is_vertex, cell.geometry.as_ref()));
        }
    }
    Layout { children, hidden, rects }
}

/// The point at `x` (-1 start, 0 middle, 1 end, along the length) and `y` (across, to the right of the way for a positive number, as seen on
/// the page with y down) of a route.
pub fn route_point(route: &[Point], x: f64, y: f64) -> Point {
    let Some(&first) = route.first() else { return Point { x: 0.0, y: 0.0 } };
    let total: f64 = route.windows(2).map(|w| dist(w[0], w[1])).sum();
    if route.len() < 2 || total < 1.0e-9 {
        return Point { x: first.x, y: first.y + y };
    }
    let target = (x.clamp(-1.0, 1.0) + 1.0) / 2.0 * total;
    let mut walked = 0.0;
    for w in route.windows(2) {
        let len = dist(w[0], w[1]);
        if len > 0.0 && walked + len >= target {
            let p = lerp(w[0], w[1], ((target - walked) / len).clamp(0.0, 1.0));
            let (dx, dy) = ((w[1].x - w[0].x) / len, (w[1].y - w[0].y) / len);
            return Point { x: p.x - dy * y, y: p.y + dx * y };
        }
        walked += len;
    }
    let last = route[route.len() - 1];
    Point { x: last.x, y: last.y + y }
}

/// The bounds of a child of an edge: the box of its size centred on the point of the label (`offset` added).
pub fn on_edge(route: &[Point], geometry: Option<&Geometry>) -> Rect {
    let Some(g) = geometry else { return bounds_of(route).map_or(Rect { x: 0.0, y: 0.0, width: 0.0, height: 0.0 }, |b| Rect { x: b.x, y: b.y, width: 0.0, height: 0.0 }) };
    let at = route_point(route, g.x, g.y);
    let off = g.offset.unwrap_or(Point { x: 0.0, y: 0.0 });
    let (w, h) = (g.width.abs(), g.height.abs());
    Rect { x: at.x + off.x - w / 2.0, y: at.y + off.y - h / 2.0, width: w, height: h }
}
