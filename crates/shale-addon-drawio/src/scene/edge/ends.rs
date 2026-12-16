//! The ends of an edge (DIO-081): `exitX`, `exitY`, `exitDx`, `exitDy` and the `entry` ones put an end at a point of the shape; any other end is
//! **floating**: it is where the line from the centre of the shape towards the next point leaves the perimeter. The perimeter is the shape's own
//! (rectangle, ellipse, rhombus, triangle, hexagon, parallelogram, trapezoid, step; the others use their bounds), turned by the rotation and by
//! `direction`. `perimeterSpacing` of the shape and `sourcePerimeterSpacing`, `targetPerimeterSpacing` of the edge move the end outwards. A free end
//! is the `sourcePoint` or `targetPoint`; an end with none of these is dangling (the caller leaves the edge out).

use crate::geom::{centre, direction, rotate};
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
}

/// A shape an edge is attached to.
#[derive(Clone, Debug, PartialEq)]
pub struct Terminal {
    pub rect: Rect,
    pub rotation: f64,
    pub perimeter: Perimeter,
    /// `perimeterSpacing` of the shape.
    pub spacing: f64,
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
        Terminal { rect, rotation: crate::scene::place::rotation_of(style), perimeter, spacing: style.number("perimeterSpacing", -10_000.0, 10_000.0).unwrap_or(0.0) }
    }

    pub fn centre(&self) -> Point {
        centre(&self.rect)
    }

    /// Where the line from the centre towards `toward` leaves the perimeter.
    pub fn edge_point(&self, toward: Point) -> Point {
        let c = self.centre();
        let q = rotate(toward, c, -self.rotation);
        let hit = match &self.perimeter {
            Perimeter::Rect => rect_hit(&self.rect, c, q),
            Perimeter::Ellipse => ellipse_hit(&self.rect, c, q),
            Perimeter::Poly(points) => poly_hit(points, c, q).unwrap_or_else(|| rect_hit(&self.rect, c, q)),
        };
        rotate(hit, c, self.rotation)
    }

    /// The point `fx`, `fy` (fractions of the bounds) plus `dx`, `dy` pixels, turned with the shape.
    pub fn constraint(&self, fx: f64, fy: f64, dx: f64, dy: f64) -> Point {
        let p = Point { x: self.rect.x + fx * self.rect.width + dx, y: self.rect.y + fy * self.rect.height + dy };
        rotate(p, self.centre(), self.rotation)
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

/// The side a point at the fractions `fx`, `fy` of a shape is on.
fn side_of_fraction(fx: f64, fy: f64, rotation: f64) -> Side {
    let side = if fy <= 0.0 {
        Side::North
    } else if fy >= 1.0 {
        Side::South
    } else if fx <= 0.0 {
        Side::West
    } else if fx >= 1.0 {
        Side::East
    } else if (fx - 0.5).abs() >= (fy - 0.5).abs() {
        if fx >= 0.5 {
            Side::East
        } else {
            Side::West
        }
    } else if fy >= 0.5 {
        Side::South
    } else {
        Side::North
    };
    side.turn((rotation / 90.0).round() as i32)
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
    let (fx, fy) = (fx.unwrap_or(0.5), fy.unwrap_or(0.5));
    let d = |axis: &str| style.number(&format!("{}D{axis}", input.prefix), -1.0e6, 1.0e6).unwrap_or(0.0);
    Some(End { p: term.constraint(fx, fy, d("x"), d("y")), side: Some(side_of_fraction(fx, fy, term.rotation)) })
}

/// The floating end of a terminal towards a point.
fn floating(term: &Terminal, toward: Point, extra: f64) -> End {
    let p = term.edge_point(toward);
    let spacing = term.spacing + extra;
    let p = if spacing != 0.0 {
        let v = direction(term.centre(), p);
        Point { x: p.x + v.x * spacing, y: p.y + v.y * spacing }
    } else {
        p
    };
    End { p, side: Some(term.side_of(p)) }
}

/// Both ends of an edge; none when one of them has neither a shape nor a free point. `via` are the waypoints on the page.
pub fn resolve(style: &Style, source: &EndInput, target: &EndInput, via: &[Point]) -> Option<(End, End)> {
    let s_fixed = fixed(style, source);
    let t_fixed = fixed(style, target);
    let centre_of = |i: &EndInput| i.terminal.map(Terminal::centre).or(i.free);
    let (s_centre, t_centre) = (centre_of(source), centre_of(target));
    let toward_s = via.first().copied().or_else(|| t_fixed.map(|e| e.p)).or(t_centre);
    let toward_t = via.last().copied().or_else(|| s_fixed.map(|e| e.p)).or(s_centre);
    let make = |input: &EndInput, fixed: Option<End>, toward: Option<Point>| -> Option<End> {
        if let Some(e) = fixed {
            return Some(e);
        }
        match (input.terminal, input.free) {
            (Some(term), _) => {
                let c = term.centre();
                Some(floating(term, toward.unwrap_or(Point { x: c.x + 1.0, y: c.y }), input.spacing))
            }
            (None, Some(p)) => Some(End { p, side: None }),
            (None, None) => None,
        }
    };
    Some((make(source, s_fixed, toward_s)?, make(target, t_fixed, toward_t)?))
}
