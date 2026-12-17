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
