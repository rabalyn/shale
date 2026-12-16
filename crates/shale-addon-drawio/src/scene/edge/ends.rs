//! The ends of an edge (DIO-081). An end is one of three things.
//!
//! - **A point of the shape**: `exitX`, `exitY`, `exitDx`, `exitDy` (and the `entry` ones). The point is read in the shape's own axes and turned
//!   with it by `direction` (`anchorPointDirection=0` leaves it out), mirrored by `flipH` and `flipV`, and, unless `exitPerimeter=0` (`entryPerimeter`),
//!   projected on the perimeter along the ray from the centre; then the `rotation` turns it.
//! - **A floating end**. For a straight edge (and for a rotated shape) it is where the line from the centre towards the next point leaves the
//!   perimeter. For a right-angled edge (orthogonal, elbow, entity relation, segment) it is the orthogonal projection of the next point: straight
//!   up or down at its x when that is within the width of the shape, straight sideways at its y when that is within the height, else the middle of the
//!   side that faces the other shape (the larger gap of the two boxes decides the axis); when the two boxes overlap along the other axis and both ends
//!   float, one straight line through the middle of the overlap. An entity relation always leaves by the middle of the left or right side. The
//!   perimeter is the shape's own (rectangle, ellipse, rhombus, triangle, hexagon, parallelogram, trapezoid, step; a lifeline is its centre line from
//!   the end of its box down; the others use their bounds). `perimeterSpacing` of the shape and `sourcePerimeterSpacing`, `targetPerimeterSpacing` of
//!   the edge move the end outwards.
//! - **A free end**: `sourcePoint` or `targetPoint`. An end with none of these is dangling (the caller leaves the edge out).

use super::route::{self, Kind};
use crate::geom::{centre, direction, dist, rotate};
use crate::model::{Point, Rect};
use crate::scene::shapes::{self, Args, Resolved, Xf};
use crate::style::Style;

/// A side of a shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    North,
    East,
    South,
    West,
}

impl Side {
    pub fn horizontal(self) -> bool {
        matches!(self, Side::East | Side::West)
    }

    /// `+1` for east and south, `-1` for west and north: the way along its axis that leaves the shape.
    pub fn sign(self) -> f64 {
        if matches!(self, Side::East | Side::South) {
            1.0
        } else {
            -1.0
        }
    }

    /// Turned clockwise by `quarters` quarter turns.
    pub fn turn(self, quarters: i32) -> Side {
        let order = [Side::North, Side::East, Side::South, Side::West];
        let at = order.iter().position(|s| *s == self).unwrap_or(0) as i32;
        order[(at + quarters).rem_euclid(4) as usize]
    }
}

/// The outline an edge ends at.
#[derive(Clone, Debug, PartialEq)]
pub enum Perimeter {
    Rect,
    Ellipse,
    /// A convex or star-shaped polygon in page coordinates, before the rotation.
    Poly(Vec<Point>),
    /// A lifeline: the centre line from the bottom of the box (its height in pixels) down.
    Lifeline(f64),
}

/// A shape an edge is attached to.
#[derive(Clone, Debug, PartialEq)]
pub struct Terminal {
    pub rect: Rect,
    pub rotation: f64,
    pub perimeter: Perimeter,
    /// `perimeterSpacing` of the shape.
    pub spacing: f64,
    /// The quarter turns of `direction` and the flips, for the points that name a place of the shape.
    pub turns: u8,
    pub flip_h: bool,
    pub flip_v: bool,
}

/// One end of an edge: the point and the side it leaves the shape by, when that is known.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct End {
    pub p: Point,
    pub side: Option<Side>,
}

/// The name of the outline a style asks for: `perimeter` first, else the shape.
fn outline_name(style: &Style) -> String {
    let by_key = match style.get("perimeter").map(str::trim) {
        Some("ellipsePerimeter") => Some("ellipse"),
        Some("rhombusPerimeter") => Some("rhombus"),
        Some("trianglePerimeter") => Some("triangle"),
        Some("hexagonPerimeter2" | "hexagonPerimeter") => Some("hexagon"),
        Some("parallelogramPerimeter") => Some("parallelogram"),
        Some("trapezoidPerimeter") => Some("trapezoid"),
        Some("stepPerimeter") => Some("step"),
        Some("lifelinePerimeter") => Some("lifeline"),
        Some("rectanglePerimeter") => Some("rectangle"),
        _ => None,
    };
    if let Some(name) = by_key {
        return name.to_string();
    }
    match shapes::resolve(style) {
        Resolved::Shape(s) => s.name.to_string(),
        Resolved::Unsupported(_) => "rectangle".to_string(),
    }
}

impl Terminal {
    /// The terminal of a shape with these bounds and this style.
    pub fn new(rect: Rect, style: &Style) -> Terminal {
        let name = outline_name(style);
        let xf = Xf::of(rect, style);
        let (w, h) = xf.args_size();
        let perimeter = if matches!(name.as_str(), "ellipse" | "doubleEllipse" | "orEllipse" | "sumEllipse") {
            Perimeter::Ellipse
        } else if matches!(name.as_str(), "lifeline" | "umlLifeline") {
            Perimeter::Lifeline(style.number("size", 0.0, 1.0e6).unwrap_or(40.0))
        } else {
            match shapes::outline(&name, &Args::new(style, w, h)) {
                Some(unit) => Perimeter::Poly(
                    unit.iter()
                        .map(|(u, v)| {
                            let p = xf.point(*u, *v);
                            Point { x: p.0, y: p.1 }
                        })
                        .collect(),
                ),
                None => Perimeter::Rect,
            }
        };
        Terminal { rect, rotation: crate::scene::place::rotation_of(style), perimeter, spacing: style.number("perimeterSpacing", -10_000.0, 10_000.0).unwrap_or(0.0), turns: xf.turns, flip_h: xf.flip_h, flip_v: xf.flip_v }
    }

    pub fn centre(&self) -> Point {
        centre(&self.rect)
    }

    /// Where the ray from the centre through `q` leaves the perimeter, in the frame of the shape before its rotation.
    fn hit(&self, q: Point) -> Point {
        let c = self.centre();
        match &self.perimeter {
            Perimeter::Rect => rect_hit(&self.rect, c, q),
            Perimeter::Ellipse => ellipse_hit(&self.rect, c, q),
            Perimeter::Poly(points) => poly_hit(points, c, q).unwrap_or_else(|| rect_hit(&self.rect, c, q)),
            Perimeter::Lifeline(size) => {
                let top = self.rect.y + size.min(self.rect.height);
                Point { x: c.x, y: q.y.max(top).min(self.rect.y + self.rect.height) }
            }
        }
    }

    /// Where the line from the centre towards `toward` leaves the perimeter.
    pub fn edge_point(&self, toward: Point) -> Point {
        let c = self.centre();
        rotate(self.hit(rotate(toward, c, -self.rotation)), c, self.rotation)
    }

    /// The point `fx`, `fy` (fractions of the bounds) plus `dx`, `dy` pixels. With `anchor` it is read in the shape's own axes and turned with
    /// `direction` (the bounds are first turned by a quarter for north and south, so the pixels turn too); the flips mirror it; with `project` it
    /// is moved along the ray from the centre onto the perimeter (a point in the centre stays); the rotation turns it last.
    pub fn constraint(&self, fx: f64, fy: f64, dx: f64, dy: f64, project: bool, anchor: bool) -> Point {
        let c = self.centre();
        let (bw, bh) = if anchor && self.turns % 2 == 1 { (self.rect.height, self.rect.width) } else { (self.rect.width, self.rect.height) };
        let own = Point { x: c.x - bw / 2.0 + fx * bw + dx, y: c.y - bh / 2.0 + fy * bh + dy };
        let q = if anchor { rotate(own, c, 90.0 * f64::from(self.turns)) } else { own };
        let q = Point { x: if self.flip_h { 2.0 * c.x - q.x } else { q.x }, y: if self.flip_v { 2.0 * c.y - q.y } else { q.y } };
        let p = if project && dist(q, c) > 1.0e-9 { self.hit(q) } else { q };
        rotate(p, c, self.rotation)
    }

    /// The side of the shape the point `p` (on or near its perimeter) is on.
    pub fn side_of(&self, p: Point) -> Side {
        let c = self.centre();
        let q = rotate(p, c, -self.rotation);
        let nx = (q.x - c.x) / (self.rect.width / 2.0).max(1.0e-9);
        let ny = (q.y - c.y) / (self.rect.height / 2.0).max(1.0e-9);
        let side = if nx.abs() >= ny.abs() {
            if nx >= 0.0 {
                Side::East
            } else {
                Side::West
            }
        } else if ny >= 0.0 {
            Side::South
        } else {
            Side::North
        };
        side.turn((self.rotation / 90.0).round() as i32)
    }

    /// Where the vertical line `x = coord` (or the horizontal line `y = coord`) meets the perimeter on the side of larger (`positive`) or smaller
    /// coordinates, in the frame before the rotation; none when the line misses the shape.
    fn axis_hit(&self, vertical: bool, coord: f64, positive: bool) -> Option<Point> {
        let (r, c) = (&self.rect, self.centre());
        let ((lo, len), (olo, olen), given_centre) = if vertical { ((r.x, r.width), (r.y, r.height), c.x) } else { ((r.y, r.height), (r.x, r.width), c.y) };
        if coord < lo - 1.0e-9 || coord > lo + len + 1.0e-9 {
            return None;
        }
        let found = match &self.perimeter {
            Perimeter::Ellipse if len > 1.0e-9 && olen > 1.0e-9 => {
                let n = (coord - given_centre) / (len / 2.0);
                let k = olen / 2.0 * (1.0 - n * n).max(0.0).sqrt();
                if positive {
                    olo + olen / 2.0 + k
                } else {
                    olo + olen / 2.0 - k
                }
            }
            Perimeter::Poly(points) => poly_axis(points, vertical, coord, positive)?,
            _ if positive => olo + olen,
            _ => olo,
        };
        Some(if vertical { Point { x: coord, y: found } } else { Point { x: found, y: coord } })
    }
}

fn rect_hit(r: &Rect, c: Point, q: Point) -> Point {
    let (dx, dy) = (q.x - c.x, q.y - c.y);
    if dx.abs() < 1.0e-9 && dy.abs() < 1.0e-9 {
        return Point { x: r.x + r.width, y: c.y };
    }
    let sx = if dx.abs() > 1.0e-12 { r.width / 2.0 / dx.abs() } else { f64::INFINITY };
    let sy = if dy.abs() > 1.0e-12 { r.height / 2.0 / dy.abs() } else { f64::INFINITY };
    let s = sx.min(sy);
    Point { x: c.x + dx * s, y: c.y + dy * s }
}

fn ellipse_hit(r: &Rect, c: Point, q: Point) -> Point {
    let (dx, dy) = (q.x - c.x, q.y - c.y);
    let (rx, ry) = (r.width / 2.0, r.height / 2.0);
    if rx < 1.0e-9 || ry < 1.0e-9 || (dx.abs() < 1.0e-9 && dy.abs() < 1.0e-9) {
        return rect_hit(r, c, q);
    }
    let k = (dx / rx).powi(2) + (dy / ry).powi(2);
    let s = 1.0 / k.sqrt();
    Point { x: c.x + dx * s, y: c.y + dy * s }
}

/// The farthest point where the ray from `c` through `q` crosses the polygon.
fn poly_hit(points: &[Point], c: Point, q: Point) -> Option<Point> {
    let (dx, dy) = (q.x - c.x, q.y - c.y);
    if dx.abs() < 1.0e-9 && dy.abs() < 1.0e-9 {
        return None;
    }
    let mut best: Option<f64> = None;
    for (k, p0) in points.iter().enumerate() {
        let p1 = points[(k + 1) % points.len()];
        let (ex, ey) = (p1.x - p0.x, p1.y - p0.y);
        let denom = dx * ey - dy * ex;
        if denom.abs() < 1.0e-12 {
            continue;
        }
        let (wx, wy) = (p0.x - c.x, p0.y - c.y);
        let s = (wx * ey - wy * ex) / denom;
        let u = (wx * dy - wy * dx) / denom;
        if s >= 0.0 && (-1.0e-9..=1.0 + 1.0e-9).contains(&u) && best.map_or(true, |b| s > b) {
            best = Some(s);
        }
    }
    best.map(|s| Point { x: c.x + dx * s, y: c.y + dy * s })
}

/// Where the line `x = coord` (vertical) or `y = coord` crosses the polygon: the largest (`positive`) or smallest other coordinate.
fn poly_axis(points: &[Point], vertical: bool, coord: f64, positive: bool) -> Option<f64> {
    let get = |p: &Point| if vertical { (p.x, p.y) } else { (p.y, p.x) };
    let mut best: Option<f64> = None;
    for (k, p0) in points.iter().enumerate() {
        let ((a0, b0), (a1, b1)) = (get(p0), get(&points[(k + 1) % points.len()]));
        if (a1 - a0).abs() < 1.0e-12 {
            continue;
        }
        let t = (coord - a0) / (a1 - a0);
        if !(-1.0e-9..=1.0 + 1.0e-9).contains(&t) {
            continue;
        }
        let b = b0 + (b1 - b0) * t;
        best = Some(best.map_or(b, |o| if positive { o.max(b) } else { o.min(b) }));
    }
    best
}

/// What one end is made from.
pub struct EndInput<'a> {
    pub terminal: Option<&'a Terminal>,
    /// `sourcePoint` or `targetPoint`, on the page.
    pub free: Option<Point>,
    /// `source` or `target`: the prefix of `exit` or `entry` keys.
    pub prefix: &'static str,
    /// `sourcePerimeterSpacing` or `targetPerimeterSpacing` of the edge.
    pub spacing: f64,
}

/// The end at a point of the shape named by the `exit` or `entry` keys; none when the style names none.
fn fixed(style: &Style, input: &EndInput) -> Option<End> {
    let term = input.terminal?;
    let (fx, fy) = (style.number(&format!("{}X", input.prefix), -100.0, 100.0), style.number(&format!("{}Y", input.prefix), -100.0, 100.0));
    if fx.is_none() && fy.is_none() {
        return None;
    }
    let d = |axis: &str| style.number(&format!("{}D{axis}", input.prefix), -1.0e6, 1.0e6).unwrap_or(0.0);
    let project = style.boolean(&format!("{}Perimeter", input.prefix)) != Some(false);
    let anchor = style.boolean("anchorPointDirection") != Some(false);
    let p = term.constraint(fx.unwrap_or(0.5), fy.unwrap_or(0.5), d("x"), d("y"), project, anchor);
    Some(End { p, side: Some(term.side_of(p)) })
}

/// The end at `p` on the perimeter of a terminal, pushed outwards by the spacing: along `side` when the end was found on the axis of that side (so the
/// line stays axis aligned), else along the direction from the centre; the side is derived from the point when it is not given.
fn finish(term: &Terminal, p: Point, side: Option<Side>, extra: f64) -> End {
    let spacing = term.spacing + extra;
    let v = match side {
        Some(Side::East) => Point { x: 1.0, y: 0.0 },
        Some(Side::West) => Point { x: -1.0, y: 0.0 },
        Some(Side::South) => Point { x: 0.0, y: 1.0 },
        Some(Side::North) => Point { x: 0.0, y: -1.0 },
        None => direction(term.centre(), p),
    };
    let p = if spacing != 0.0 { Point { x: p.x + v.x * spacing, y: p.y + v.y * spacing } } else { p };
    End { p, side: Some(side.unwrap_or_else(|| term.side_of(p))) }
}

/// East or west of a shape by where a point is.
fn side_towards(term: &Terminal, n: Point) -> Side {
    if n.x > term.centre().x {
        Side::East
    } else {
        Side::West
    }
}

/// What is at the other end of the edge.
enum Other {
    Box(Rect),
    Point(Point),
}

/// How far two boxes are apart along x and along y (negative when they overlap along that axis).
fn gaps(a: &Rect, b: &Rect) -> (f64, f64) {
    ((b.x - (a.x + a.width)).max(a.x - (b.x + b.width)), (b.y - (a.y + a.height)).max(a.y - (b.y + b.height)))
}

/// The end on the horizontal line `y = y` towards larger (`positive`) or smaller x, with its side.
fn sideways(term: &Terminal, y: f64, positive: bool) -> Option<(Point, Side)> {
    term.axis_hit(false, y, positive).map(|p| (p, if positive { Side::East } else { Side::West }))
}

/// The end on the vertical line `x = x` towards larger (`positive`) or smaller y, with its side.
fn upright(term: &Terminal, x: f64, positive: bool) -> Option<(Point, Side)> {
    term.axis_hit(true, x, positive).map(|p| (p, if positive { Side::South } else { Side::North }))
}

/// The end for a point `n`: the orthogonal projection when `n` is within the width (straight up or down) or within the height (straight sideways),
/// else the middle of the side that faces it (the larger gap between the point and the box decides the axis).
fn towards_point(term: &Terminal, n: Point) -> Option<(Point, Side)> {
    let (r, c) = (&term.rect, term.centre());
    if (r.x..=r.x + r.width).contains(&n.x) {
        upright(term, n.x, n.y > c.y)
    } else if (r.y..=r.y + r.height).contains(&n.y) {
        sideways(term, n.y, n.x > c.x)
    } else if (r.x - n.x).max(n.x - (r.x + r.width)) >= (r.y - n.y).max(n.y - (r.y + r.height)) {
        sideways(term, c.y, n.x > c.x)
    } else {
        upright(term, c.x, n.y > c.y)
    }
}

/// The floating end of a right-angled edge on a shape that is not rotated, with its side: see the module doc. None when the shape is missed.
fn orthogonal_end(term: &Terminal, entity: bool, next: Option<Point>, other: &Other) -> Option<(Point, Side)> {
    let c = term.centre();
    let target = next.or(match other {
        Other::Point(p) => Some(*p),
        Other::Box(_) => None,
    });
    if let Some(n) = target {
        return if entity { sideways(term, c.y, n.x > c.x) } else { towards_point(term, n) };
    }
    let Other::Box(b) = other else { return None };
    let (gx, gy) = gaps(&term.rect, b);
    let oc = centre(b);
    if entity || gx >= gy {
        let y = if !entity && gy < 0.0 { (term.rect.y.max(b.y) + (term.rect.y + term.rect.height).min(b.y + b.height)) / 2.0 } else { c.y };
        sideways(term, y, oc.x > c.x)
    } else {
        let x = if gx < 0.0 { (term.rect.x.max(b.x) + (term.rect.x + term.rect.width).min(b.x + b.width)) / 2.0 } else { c.x };
        upright(term, x, oc.y > c.y)
    }
}

/// How an edge treats its ends.
struct Mode {
    orthogonal: bool,
    entity: bool,
}

/// One end: the fixed point when the style names one, else the floating end of the terminal, else the free point.
fn end_of(input: &EndInput, fixed: Option<End>, toward: Option<Point>, next: Option<Point>, other: Option<Other>, mode: &Mode) -> Option<End> {
    if fixed.is_some() {
        return fixed;
    }
    match (input.terminal, input.free) {
        (Some(term), _) => {
            let straight = mode.orthogonal && term.rotation.abs() < 1.0e-9 && !matches!(term.perimeter, Perimeter::Lifeline(_));
            if let (true, Some(o)) = (straight, other) {
                if let Some((p, side)) = orthogonal_end(term, mode.entity, next, &o) {
                    return Some(finish(term, p, Some(side), input.spacing));
                }
            }
            let c = term.centre();
            let at = toward.unwrap_or(Point { x: c.x + 1.0, y: c.y });
            let side = matches!(term.perimeter, Perimeter::Lifeline(_)).then(|| side_towards(term, at));
            Some(finish(term, term.edge_point(at), side, input.spacing))
        }
        (None, Some(p)) => Some(End { p, side: None }),
        (None, None) => None,
    }
}

/// A lifeline is left sideways, by where the next point or the other end is, whatever the end (a fixed one too).
fn lifeline_side(input: &EndInput, end: End, toward: Option<Point>) -> End {
    match (input.terminal, toward) {
        (Some(term), Some(n)) if matches!(term.perimeter, Perimeter::Lifeline(_)) => End { p: end.p, side: Some(side_towards(term, n)) },
        _ => end,
    }
}

/// Both ends of an edge; none when one of them has neither a shape nor a free point. `via` are the waypoints on the page.
pub fn resolve(style: &Style, source: &EndInput, target: &EndInput, via: &[Point]) -> Option<(End, End)> {
    let (s_fixed, t_fixed) = (fixed(style, source), fixed(style, target));
    let centre_of = |i: &EndInput| i.terminal.map(Terminal::centre).or(i.free);
    let (s_centre, t_centre) = (centre_of(source), centre_of(target));
    let toward_s = via.first().copied().or_else(|| t_fixed.map(|e| e.p)).or(t_centre);
    let toward_t = via.last().copied().or_else(|| s_fixed.map(|e| e.p)).or(s_centre);
    let kind = route::kind_of(style);
    let mode = Mode { orthogonal: kind != Kind::Straight, entity: kind == Kind::EntityRelation };
    let other_of = |i: &EndInput, f: Option<End>| match (f, i.terminal, i.free) {
        (Some(e), _, _) => Some(Other::Point(e.p)),
        (None, Some(t), _) => Some(Other::Box(t.rect)),
        (None, None, Some(p)) => Some(Other::Point(p)),
        _ => None,
    };
    let s = end_of(source, s_fixed, toward_s, via.first().copied(), other_of(target, t_fixed), &mode)?;
    let t = end_of(target, t_fixed, toward_t, via.last().copied(), other_of(source, s_fixed), &mode)?;
    Some((lifeline_side(source, s, toward_s), lifeline_side(target, t, toward_t)))
}
