//! A line through points, as pure geometry (DRAW-065): the smooth curve through them, rounded corners, and where on it a label
//! and the direction of an end lie.

use super::path_midpoint;
use eframe::egui::{Pos2, Rect};

/// A line with more points than this is drawn with straight pieces.
pub const MOST_CURVED: usize = 2000;
/// The straight steps one bend is drawn with.
const STEPS: usize = 16;

/// Whether a line with these points has bends to draw: two points are a straight line.
fn bends(points: &[Pos2]) -> bool {
    points.len() > 2 && points.len() <= MOST_CURVED
}

/// The cubic from `points[i]` to `points[i + 1]`: its control points lie a sixth of the line from the point before to the point
/// after, the ends counted twice.
fn piece(points: &[Pos2], i: usize) -> [Pos2; 4] {
    let (a, b) = (points[i], points[i + 1]);
    let before = points[i.saturating_sub(1)];
    let after = points[(i + 2).min(points.len() - 1)];
    [a, a + (b - before) / 6.0, b - (after - a) / 6.0, b]
}

fn cubic([a, b, c, d]: [Pos2; 4], t: f32) -> Pos2 {
    let u = 1.0 - t;
    let (wa, wb, wc, wd) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
    Pos2::new(wa * a.x + wb * b.x + wc * c.x + wd * d.x, wa * a.y + wb * b.y + wc * c.y + wd * d.y)
}

/// The steps of one cubic after its start, the last one its end exactly.
fn steps(of: [Pos2; 4]) -> impl Iterator<Item = Pos2> {
    (1..=STEPS).map(move |k| if k == STEPS { of[3] } else { cubic(of, k as f32 / STEPS as f32) })
}

/// The path of the smooth curve through `points`.
pub fn smooth(points: &[Pos2]) -> Vec<Pos2> {
    if !bends(points) {
        return points.to_vec();
    }
    let mut path = vec![points[0]];
    path.extend((0..points.len() - 1).flat_map(|i| steps(piece(points, i))));
    path
}

/// The box of the smooth curve through `points`, which may reach beyond the box of the points. It comes from where each bend
/// turns back, not from drawing it, so it costs one pass over the points and holds every step of [`smooth`].
pub fn extent(points: &[Pos2]) -> Rect {
    let mut r = Rect::NOTHING;
    for p in points {
        r.extend_with(*p);
    }
    if !bends(points) {
        return r;
    }
    for i in 0..points.len() - 1 {
        let of = piece(points, i);
        for [a, b, c, d] in [of.map(|p| p.x), of.map(|p| p.y)] {
            for t in turns(a, b, c, d).into_iter().flatten() {
                r.extend_with(cubic(of, t));
            }
        }
    }
    r
}

/// Where in (0, 1) one axis of a cubic turns back: the roots of its derivative.
fn turns(a: f32, b: f32, c: f32, d: f32) -> [Option<f32>; 2] {
    let (qa, qb, qc) = (-a + 3.0 * b - 3.0 * c + d, 2.0 * (a - 2.0 * b + c), b - a);
    let inside = |t: f32| (t > 0.0 && t < 1.0).then_some(t);
    if qa.abs() < 1e-6 {
        return [(qb.abs() > 1e-6).then(|| -qc / qb).and_then(inside), None];
    }
    let under = qb * qb - 4.0 * qa * qc;
    if under < 0.0 {
        return [None, None];
    }
    let root = under.sqrt();
    [inside((-qb + root) / (2.0 * qa)), inside((-qb - root) / (2.0 * qa))]
}

/// The path through `points` with every corner rounded by at most `radius`, less where a piece is shorter than twice that.
pub fn rounded(points: &[Pos2], radius: f32) -> Vec<Pos2> {
    if !bends(points) {
        return points.to_vec();
    }
    let mut path = vec![points[0]];
    for w in points.windows(3) {
        let (before, at, after) = (w[0], w[1], w[2]);
        let cut = radius.min((before - at).length() / 2.0).min((after - at).length() / 2.0);
        if cut <= 0.0 {
            path.push(at);
            continue;
        }
        let into = at + (before - at).normalized() * cut;
        let out = at + (after - at).normalized() * cut;
        path.push(into);
        // the quadratic bend with its control point in the corner, written as a cubic
        path.extend(steps([into, into + (at - into) * (2.0 / 3.0), out + (at - out) * (2.0 / 3.0), out]));
    }
    path.push(points[points.len() - 1]);
    path
}

/// Where the label of a smooth line sits: on the middle point of an odd number of points, else half way along the middle piece.
/// `None` for no points.
pub fn label_point(points: &[Pos2]) -> Option<Pos2> {
    let n = points.len();
    if n % 2 == 1 {
        return Some(points[n / 2]);
    }
    let i = (n / 2).checked_sub(1)?;
    if !bends(points) {
        return path_midpoint(&points[i..i + 2]);
    }
    let of = piece(points, i);
    let path: Vec<Pos2> = std::iter::once(of[0]).chain(steps(of)).collect();
    path_midpoint(&path)
}

/// The middle of each piece of the path that is drawn through `points`: of a smooth line on its curve.
pub fn middles(points: &[Pos2], smooth_line: bool) -> Vec<Pos2> {
    let bent = smooth_line && bends(points);
    (0..points.len().saturating_sub(1)).map(|i| if bent { cubic(piece(points, i), 0.5) } else { points[i] + (points[i + 1] - points[i]) / 2.0 }).collect()
}

/// The point an arrow head at one end of the smooth line comes from: as far off as the neighbouring point, in the direction the
/// curve arrives there.
pub fn head_from(points: &[Pos2], at_end: bool) -> Option<Pos2> {
    let n = points.len();
    if n < 2 {
        return None;
    }
    let (tip, near, i, t) = if at_end { (points[n - 1], points[n - 2], n - 2, 0.7) } else { (points[0], points[1], 0, 0.3) };
    if !bends(points) {
        return Some(near);
    }
    let way = cubic(piece(points, i), t) - tip;
    Some(if way.length() > 0.0 { tip + way.normalized() * (near - tip).length() } else { near })
}
