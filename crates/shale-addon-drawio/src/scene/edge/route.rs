//! Routes (DIO-082): the polyline of an edge from its two ends and its waypoints. This is **Shale's own simple router**, deterministic and
//! linear in the points: it keeps the waypoints and the sides the ends leave by, but it does not equal draw.io's router bend for bend.
//!
//! - *No `edgeStyle`*: straight through the waypoints.
//! - *`orthogonalEdgeStyle`*: right-angled segments. With no waypoint: a Z (or an L, or a C or U around the shapes when the sides face away) from
//!   the sides of the ends. With waypoints: segments that alternate between horizontal and vertical through each waypoint, the last one entering
//!   the end by its side.
//! - *`elbowEdgeStyle`* (with `elbow=vertical` for a vertical middle part): three segments, the middle one at the waypoint or half way.
//! - *`entityRelationEdgeStyle`*: a stub of `segment` (30) pixels at each end and a straight line between the stubs.
//! - *`segmentEdgeStyle`*: like orthogonal with waypoints; with none, like an elbow.
//! - *a loop* (source and target are one shape, no waypoint): out of the right side, up and back into the top.
//!
//! `rounded=1` rounds the corners (the radius is half of `arcSize`, 20, so 10), `curved=1` draws smooth curves through the points, `jumpStyle` is ignored.

use super::ends::End;
use crate::geom::{dist, lerp};
use crate::model::{Point, Rect};
use crate::style::Style;
use shale_source_protocol::PathCmd;

/// How far an orthogonal route leaves a shape before it turns, in pixels.
const STUB: f64 = 20.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Straight,
    Orthogonal,
    Elbow { vertical: bool },
    EntityRelation,
    Segment,
}

/// The kind of route a style asks for.
pub fn kind_of(style: &Style) -> Kind {
    match style.get("edgeStyle").map(str::trim) {
        Some("orthogonalEdgeStyle" | "loopEdgeStyle") => Kind::Orthogonal,
        Some("elbowEdgeStyle") => Kind::Elbow { vertical: style.get("elbow").map(str::trim) == Some("vertical") },
        Some("entityRelationEdgeStyle") => Kind::EntityRelation,
        Some("segmentEdgeStyle") => Kind::Segment,
        _ => Kind::Straight,
    }
}

fn p(x: f64, y: f64) -> Point {
    Point { x, y }
}

fn transpose(a: Point) -> Point {
    p(a.y, a.x)
}

/// Drops repeated points and the points in the middle of a straight run.
pub fn simplify(points: Vec<Point>) -> Vec<Point> {
    let mut out: Vec<Point> = Vec::with_capacity(points.len());
    for q in points {
        if out.last().is_some_and(|l| dist(*l, q) < 1.0e-9) {
            continue;
        }
        while out.len() >= 2 {
            let (a, b) = (out[out.len() - 2], out[out.len() - 1]);
            let cross = (b.x - a.x) * (q.y - b.y) - (b.y - a.y) * (q.x - b.x);
            let dot = (b.x - a.x) * (q.x - b.x) + (b.y - a.y) * (q.y - b.y);
            if cross.abs() < 1.0e-9 && dot > 0.0 {
                out.pop();
            } else {
                break;
            }
        }
        out.push(q);
    }
    out
}

/// A route with both ends along the horizontal axis: `a` is the way `s` leaves its shape (+1 right, -1 left), `b` the side of `t` it arrives at.
fn horizontal_route(s: Point, t: Point, a: f64, b: f64) -> Vec<Point> {
    if (a * b) < 0.0 {
        if (t.x - s.x) * a > 0.0 {
            let mx = (s.x + t.x) / 2.0;
            return vec![s, p(mx, s.y), p(mx, t.y), t];
        }
        let ym = if (s.y - t.y).abs() < 1.0 { s.y + 2.0 * STUB } else { (s.y + t.y) / 2.0 };
        return vec![s, p(s.x + a * STUB, s.y), p(s.x + a * STUB, ym), p(t.x + b * STUB, ym), p(t.x + b * STUB, t.y), t];
    }
    let far = if a > 0.0 { s.x.max(t.x) + STUB } else { s.x.min(t.x) - STUB };
    vec![s, p(far, s.y), p(far, t.y), t]
}

/// The route of an orthogonal edge with no waypoint.
fn orthogonal(s: &End, t: &End) -> Vec<Point> {
    let (dx, dy) = (t.p.x - s.p.x, t.p.y - s.p.y);
    let horizontal = match (s.side, t.side) {
        (Some(side), _) => side.horizontal(),
        (None, Some(side)) => side.horizontal(),
        _ => dx.abs() >= dy.abs(),
    };
    let other = |side: Option<super::ends::Side>| side.is_some_and(|x| x.horizontal() != horizontal);
    if other(t.side) {
        return if horizontal { vec![s.p, p(t.p.x, s.p.y), t.p] } else { vec![s.p, p(s.p.x, t.p.y), t.p] };
    }
    let along = |d: f64| if d >= 0.0 { 1.0 } else { -1.0 };
    let (a, b) = if horizontal {
        let a = s.side.map_or(along(dx), |x| x.sign());
        (a, t.side.map_or(-a, |x| x.sign()))
    } else {
        let a = s.side.map_or(along(dy), |x| x.sign());
        (a, t.side.map_or(-a, |x| x.sign()))
    };
    if horizontal {
        horizontal_route(s.p, t.p, a, b)
    } else {
        horizontal_route(transpose(s.p), transpose(t.p), a, b).into_iter().map(transpose).collect()
    }
}

/// Right-angled segments through the waypoints: they alternate, and the last one enters the end by its side.
fn through(s: &End, t: &End, via: &[Point]) -> Vec<Point> {
    let first = via.first().copied().unwrap_or(t.p);
    let mut horizontal = s.side.map_or((first.x - s.p.x).abs() >= (first.y - s.p.y).abs(), |x| x.horizontal());
    let mut out = vec![s.p];
    let mut targets: Vec<Point> = via.to_vec();
    targets.push(t.p);
    let count = targets.len();
    for (k, q) in targets.into_iter().enumerate() {
        let c = out[out.len() - 1];
        let aligned = (c.x - q.x).abs() < 1.0e-9 || (c.y - q.y).abs() < 1.0e-9;
        if k + 1 == count && !aligned {
            if let Some(side) = t.side {
                horizontal = !side.horizontal();
            }
        }
        let corner = if horizontal { p(q.x, c.y) } else { p(c.x, q.y) };
        if !aligned {
            out.push(corner);
        }
        out.push(q);
        let last_horizontal = if aligned { (c.y - q.y).abs() < 1.0e-9 } else { !horizontal };
        horizontal = !last_horizontal;
    }
    simplify(out)
}

/// An elbow: three segments with the middle one at the waypoint, or half way.
fn elbow(s: Point, t: Point, via: &[Point], vertical: bool) -> Vec<Point> {
    if vertical {
        let my = via.first().map_or((s.y + t.y) / 2.0, |v| v.y);
        simplify(vec![s, p(s.x, my), p(t.x, my), t])
    } else {
        let mx = via.first().map_or((s.x + t.x) / 2.0, |v| v.x);
        simplify(vec![s, p(mx, s.y), p(mx, t.y), t])
    }
}

/// The route of an edge of this kind from `s` to `t` through `via`; `segment` is the length of the stubs of an entity relation.
pub fn route(kind: Kind, s: &End, t: &End, via: &[Point], segment: f64) -> Vec<Point> {
    match kind {
        Kind::Straight => {
            let mut out = vec![s.p];
            out.extend_from_slice(via);
            out.push(t.p);
            out
        }
        Kind::Orthogonal if via.is_empty() => simplify(orthogonal(s, t)),
        Kind::Orthogonal => through(s, t, via),
        Kind::Segment if via.is_empty() => elbow(s.p, t.p, via, false),
        Kind::Segment => through(s, t, via),
        Kind::Elbow { vertical } => elbow(s.p, t.p, via, vertical),
        Kind::EntityRelation => {
            let d = if t.p.x >= s.p.x { 1.0 } else { -1.0 };
            let seg = segment.max(0.0);
            simplify(vec![s.p, p(s.p.x + d * seg, s.p.y), p(t.p.x - d * seg, t.p.y), t.p])
        }
    }
}

/// The route of an edge from a shape to itself with no waypoint: out of the right side, up and back into the top.
pub fn loop_route(r: &Rect) -> Vec<Point> {
    let (x1, y_out) = (r.x + r.width, r.y + r.height * 0.3);
    let top = r.y - STUB;
    let x_in = r.x + r.width * 0.7;
    vec![p(x1, y_out), p(x1 + STUB, y_out), p(x1 + STUB, top), p(x_in, top), p(x_in, r.y)]
}

/// The commands of a polyline: straight, with rounded corners (radius `round`) or as curves through the points (`curved`).
pub fn line_cmds(points: &[Point], round: Option<f64>, curved: bool) -> Vec<PathCmd> {
    let Some(first) = points.first() else { return Vec::new() };
    let mut cmds = vec![PathCmd::Move(first.x, first.y)];
    let n = points.len();
    if n < 2 {
        return cmds;
    }
    if curved && n > 2 {
        for i in 0..n - 1 {
            let (p0, p1, p2, p3) = (points[i.saturating_sub(1)], points[i], points[i + 1], points[(i + 2).min(n - 1)]);
            cmds.push(PathCmd::Cubic(p1.x + (p2.x - p0.x) / 6.0, p1.y + (p2.y - p0.y) / 6.0, p2.x - (p3.x - p1.x) / 6.0, p2.y - (p3.y - p1.y) / 6.0, p2.x, p2.y));
        }
        return cmds;
    }
    for i in 1..n {
        let (v, prev) = (points[i], points[i - 1]);
        match (round, points.get(i + 1)) {
            (Some(radius), Some(next)) if radius > 0.0 => {
                let r = radius.min(dist(prev, v) / 2.0).min(dist(v, *next) / 2.0);
                let (a, b) = (lerp(v, prev, if dist(v, prev) > 0.0 { r / dist(v, prev) } else { 0.0 }), lerp(v, *next, if dist(v, *next) > 0.0 { r / dist(v, *next) } else { 0.0 }));
                cmds.push(PathCmd::Line(a.x, a.y));
                cmds.push(PathCmd::Quad(v.x, v.y, b.x, b.y));
            }
            _ => cmds.push(PathCmd::Line(v.x, v.y)),
        }
    }
    cmds
}
