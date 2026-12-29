//! An elbow arrow (`elbowed`, DRAW-053) runs only across and down. When an end moves, the piece beside it stays at a right angle
//! and the pieces that a person placed (`fixedSegments`: index of the piece's last point, its two points from the arrow's x,y)
//! go along; `startIsSpecial` and `endIsSpecial` stay as they are. (A child module of `drawing`.)

use super::*;
use crate::diagram_canvas::move_square_ends;

pub(super) fn is_elbow(e: &Element) -> bool {
    e.extra.get("elbowed") == Some(&Value::Bool(true))
}

/// The points (from the arrow's x,y) that put the ends where `abs` has them. `None`: the arrow cannot go there.
fn routed(e: &Element, abs: &[Pos2]) -> Option<Vec<[f64; 2]>> {
    if e.angle != 0.0 || e.points.len() < 2 || abs.len() != e.points.len() {
        return None;
    }
    // an end that did not move keeps its numbers as they are
    let end = |i: usize| {
        let p = e.points[i];
        let was = Pos2::new((e.x + p[0]) as f32, (e.y + p[1]) as f32);
        if was == abs[i] {
            p
        } else {
            [abs[i].x as f64 - e.x, abs[i].y as f64 - e.y]
        }
    };
    let placed = e.extra.get("fixedSegments").and_then(Value::as_array).is_some_and(|l| !l.is_empty());
    move_square_ends(&e.points, end(0), end(abs.len() - 1), !placed)
}

/// Put a line through `abs`; of an elbow arrow only the two ends are taken from it. False: it stays as it was, whole.
pub(super) fn set_path(e: &mut Element, abs: &[Pos2]) -> bool {
    if !is_elbow(e) {
        set_abs_points(e, abs);
        return true;
    }
    let Some(pts) = routed(e, abs) else { return false };
    if pts != e.points {
        let o = pts[0];
        (e.x, e.y) = (e.x + o[0], e.y + o[1]);
        e.points = pts.iter().map(|p| [p[0] - o[0], p[1] - o[1]]).collect();
        let b = e.bounds();
        (e.width, e.height) = (b.width() as f64, b.height() as f64);
        let placed = e.extra.get("fixedSegments").cloned();
        place_segments(e, placed.as_ref());
    }
    true
}

/// Whether an end of this line may be tied to a place: always, except for an elbow arrow that cannot reach it.
pub(super) fn reaches(e: &Element, start: bool, to: Option<Pos2>) -> bool {
    if !is_elbow(e) {
        return true;
    }
    let mut abs: Vec<Pos2> = e.points.iter().map(|p| Pos2::new((e.x + p[0]) as f32, (e.y + p[1]) as f32)).collect();
    let end = if start { abs.first_mut() } else { abs.last_mut() };
    match (end, to) {
        (Some(end), Some(to)) => *end = to,
        _ => return false,
    }
    routed(e, &abs).is_some()
}

/// Whether neither end of this line can ever move: an elbow arrow that cannot keep its right angles as it is.
pub(super) fn stuck(e: &Element) -> bool {
    e.points.last().is_some_and(|p| !reaches(e, false, Some(Pos2::new((e.x + p[0]) as f32 + 1.0, (e.y + p[1]) as f32 + 1.0))))
}

/// `fixedSegments` as `placed` has them, on the points that the arrow has now. An entry follows its piece; one that names no piece
/// a person can place (the first and the last cannot be) goes. Keys of an entry that are not known stay.
pub(super) fn place_segments(e: &mut Element, placed: Option<&Value>) {
    let Some(Value::Array(list)) = placed else { return };
    let inner = 2..e.points.len().saturating_sub(1);
    let same = |v: Option<&Value>, p: [f64; 2]| v.and_then(Value::as_array).is_some_and(|a| a.len() == 2 && a.iter().zip(p).all(|(a, p)| a.as_f64().is_some_and(|a| (a - p).abs() < 1e-6)));
    let kept: Vec<Value> = list
        .iter()
        .filter_map(|s| {
            let i = s.get("index").and_then(Value::as_u64).and_then(|i| usize::try_from(i).ok()).filter(|i| inner.contains(i))?;
            let mut s = s.clone();
            for (key, p) in [("start", e.points[i - 1]), ("end", e.points[i])] {
                if !same(s.get(key), p) {
                    s.as_object_mut()?.insert(key.into(), json!(p));
                }
            }
            Some(s)
        })
        .collect();
    let value = if kept.is_empty() && !list.is_empty() { Value::Null } else { Value::Array(kept) };
    if e.extra.get("fixedSegments") != Some(&value) {
        e.extra.insert("fixedSegments".into(), value);
    }
}
