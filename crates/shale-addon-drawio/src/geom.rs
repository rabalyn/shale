//! Small plane geometry for the display list (DIO-070): points, boxes and quarter turns, with every result finite. Nothing here panics or
//! divides by zero; a number that is not finite becomes 0 and one that is too far is held at the limit of the protocol.

use crate::model::{Point, Rect};
use shale_source_protocol::MAX_DISPLAY_COORD;

/// A finite number within the limit of the protocol (`NaN` is 0).
pub fn fin(v: f64) -> f64 {
    if v.is_finite() {
        v.clamp(-MAX_DISPLAY_COORD, MAX_DISPLAY_COORD)
    } else {
        0.0
    }
}

/// Whether the number is finite and within the limit of the protocol.
pub fn in_range(v: f64) -> bool {
    v.is_finite() && v.abs() <= MAX_DISPLAY_COORD
}

/// `p` turned clockwise (y points down) by `deg` degrees about `c`.
pub fn rotate(p: Point, c: Point, deg: f64) -> Point {
    if deg == 0.0 {
        return p;
    }
    let (s, co) = deg.to_radians().sin_cos();
    let (dx, dy) = (p.x - c.x, p.y - c.y);
    Point { x: c.x + dx * co - dy * s, y: c.y + dx * s + dy * co }
}

/// The distance of two points.
pub fn dist(a: Point, b: Point) -> f64 {
    (a.x - b.x).hypot(a.y - b.y)
}

/// The point at `t` (0 to 1) from `a` to `b`.
pub fn lerp(a: Point, b: Point, t: f64) -> Point {
    Point { x: a.x + (b.x - a.x) * t, y: a.y + (b.y - a.y) * t }
}

/// The centre of a box.
pub fn centre(r: &Rect) -> Point {
    Point { x: r.x + r.width / 2.0, y: r.y + r.height / 2.0 }
}

/// The box with a width and a height that are not negative (a negative size moves the origin).
pub fn norm(r: &Rect) -> Rect {
    let (x, w) = if r.width < 0.0 { (r.x + r.width, -r.width) } else { (r.x, r.width) };
    let (y, h) = if r.height < 0.0 { (r.y + r.height, -r.height) } else { (r.y, r.height) };
    Rect { x, y, width: w, height: h }
}

/// The box round all points; none for no points.
pub fn bounds_of(points: &[Point]) -> Option<Rect> {
    let first = points.first()?;
    let (mut x0, mut y0, mut x1, mut y1) = (first.x, first.y, first.x, first.y);
    for p in points {
        x0 = x0.min(p.x);
        y0 = y0.min(p.y);
        x1 = x1.max(p.x);
        y1 = y1.max(p.y);
    }
    Some(Rect { x: x0, y: y0, width: x1 - x0, height: y1 - y0 })
}

/// `[x, y, w, h]` of a box.
pub fn arr(r: &Rect) -> [f64; 4] {
    [r.x, r.y, r.width, r.height]
}

/// The rotation of a style in degrees, held between 0 and 360.
pub fn turn(deg: f64) -> f64 {
    let d = deg % 360.0;
    if d < 0.0 {
        d + 360.0
    } else {
        d
    }
}

/// The unit vector from `a` to `b`; `(1, 0)` when they are the same point.
pub fn direction(a: Point, b: Point) -> Point {
    let d = dist(a, b);
    if d < 1.0e-9 {
        Point { x: 1.0, y: 0.0 }
    } else {
        Point { x: (b.x - a.x) / d, y: (b.y - a.y) / d }
    }
}
