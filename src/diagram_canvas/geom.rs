//! Geometry for hit tests and rotated shapes, in the coordinates the caller uses.

use eframe::egui::{Pos2, Vec2};

/// `p` turned by `angle` radians about `c`.
pub fn rotate_about(p: Pos2, c: Pos2, angle: f32) -> Pos2 {
    if angle == 0.0 {
        return p;
    }
    let (s, co) = angle.sin_cos();
    let d = p - c;
    c + Vec2::new(d.x * co - d.y * s, d.x * s + d.y * co)
}

/// The distance from `p` to the segment `a`-`b`.
pub fn dist_to_segment(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let t = if ab.length_sq() > 0.0 { ((p - a).dot(ab) / ab.length_sq()).clamp(0.0, 1.0) } else { 0.0 };
    (a + ab * t - p).length()
}

/// Is `p` inside the polygon (even-odd rule)? A polygon of fewer than 3 points holds nothing.
pub fn point_in_poly(p: Pos2, poly: &[Pos2]) -> bool {
    let n = poly.len();
    if n < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = n - 1;
    for i in 0..n {
        let (a, b) = (poly[i], poly[j]);
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// Is `p` inside the closed outline `poly`, or less than `tol` from one of its edges?
pub fn hit_outline(p: Pos2, poly: &[Pos2], tol: f32) -> bool {
    point_in_poly(p, poly) || (0..poly.len()).any(|i| dist_to_segment(p, poly[i], poly[(i + 1) % poly.len()]) < tol)
}

/// Is `p` close to the open path `pts`: less than `tol` from the one point of a path of one point,
/// else less than `tol + width` from one of its segments (`width` is the thickness of the line)?
pub fn hit_path(p: Pos2, pts: &[Pos2], tol: f32, width: f32) -> bool {
    if pts.len() == 1 {
        return (pts[0] - p).length() < tol;
    }
    pts.windows(2).any(|w| dist_to_segment(p, w[0], w[1]) < tol + width)
}

/// The point at half the length of a polyline (where the label of a line sits); `None` for no points.
/// A polyline of zero length gives its first point.
pub fn path_midpoint(abs: &[Pos2]) -> Option<Pos2> {
    let total: f32 = abs.windows(2).map(|w| (w[1] - w[0]).length()).sum();
    if total <= 0.0 {
        return abs.first().copied();
    }
    let mut left = total / 2.0;
    for w in abs.windows(2) {
        let len = (w[1] - w[0]).length();
        if left <= len {
            return Some(if len > 0.0 { w[0] + (w[1] - w[0]) * (left / len) } else { w[0] });
        }
        left -= len;
    }
    abs.last().copied()
}
