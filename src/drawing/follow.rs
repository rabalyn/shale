//! A bound end of a line or arrow follows its shape (DRAW-003), in every form of a binding: with a `fixedPoint` and `focus`/`gap`
//! (Shale, older excalidraw.com), with a `mode` and a `fixedPoint` (the Obsidian plugin) and with `focus`/`gap` alone
//! (Excalidraw 0.18.1). Where an end stands on its shape is remembered before an edit; the end is placed from that, so a gesture of
//! many steps does not drift, and an end whose shape did not change is never moved. A `fixedPoint` is only trusted for an end that
//! stands on it. (A child module of `drawing`.)

use super::*;
use std::collections::HashMap;

/// An end as it stood: the shape it is bound to, that shape's box and the end's place.
struct Base {
    shape: String,
    rect: Rect,
    point: Pos2,
}

/// By line id and whether it is the start. `None`: just bound by Shale, the end goes onto its `fixedPoint`.
#[derive(Default)]
pub(super) struct Followed(HashMap<(String, bool), Option<Base>>);

/// One coordinate of an end that was at `p` beside or inside the span `from`, for the span `to`: a gap outside keeps its length, a
/// place inside keeps its share.
fn along(p: f32, from: (f32, f32), to: (f32, f32)) -> f32 {
    if p < from.0 {
        to.0 + (p - from.0)
    } else if p > from.1 {
        to.1 + (p - from.1)
    } else {
        let share = if from.1 - from.0 > 0.001 { (p - from.0) / (from.1 - from.0) } else { 0.5 };
        to.0 + share * (to.1 - to.0)
    }
}

/// Where an end that stood as `base` belongs now that its shape's box is `rect`.
fn moved_with(base: &Base, fixed: Option<[f32; 2]>, rect: Rect) -> Pos2 {
    if let Some(fp) = fixed.filter(|fp| (base.point - anchor_point(base.rect, *fp)).length() <= 0.01) {
        return anchor_point(rect, fp);
    }
    if rect == base.rect {
        return base.point;
    }
    let x = along(base.point.x, (base.rect.min.x, base.rect.max.x), (rect.min.x, rect.max.x));
    let y = along(base.point.y, (base.rect.min.y, base.rect.max.y), (rect.min.y, rect.max.y));
    Pos2::new(x, y)
}

impl Followed {
    /// Remember every bound end as it stands: called before an edit.
    pub(super) fn capture(&mut self, scene: &Scene) {
        self.0.clear();
        let rects: HashMap<&str, Rect> = scene.shown().filter(|e| is_bindable(e)).map(|e| (e.id.as_str(), e.bounds())).collect();
        for e in scene.shown().filter(|e| is_connector(e) && e.points.len() >= 2) {
            for (key, p, start) in [("startBinding", e.points[0], true), ("endBinding", e.points[e.points.len() - 1], false)] {
                let Some((shape, _)) = binding_of(e, key) else { continue };
                let Some(&rect) = rects.get(shape.as_str()) else { continue };
                let point = Pos2::new((e.x + p[0]) as f32, (e.y + p[1]) as f32);
                self.0.insert((e.id.clone(), start), Some(Base { shape, rect, point }));
            }
        }
    }

    pub(super) fn clear(&mut self) {
        self.0.clear();
    }

    /// Shale bound (or freed) this end itself.
    pub(super) fn bound(&mut self, line: &str, start: bool, attached: bool) {
        let key = (line.to_string(), start);
        if attached {
            self.0.insert(key, None);
        } else {
            self.0.remove(&key);
        }
    }

    /// Where the end at `point`, bound to `shape` with the box `rect`, belongs. An end seen for the first time (a file just opened,
    /// after an undo) is remembered where it is. `None` when there is no sensible place (a made-up file with huge numbers).
    pub(super) fn place(&mut self, (line, start): (&str, bool), shape: &str, fixed: Option<[f32; 2]>, rect: Rect, point: Pos2) -> Option<Pos2> {
        let entry = self.0.entry((line.to_string(), start)).or_insert_with(|| Some(Base { shape: shape.to_string(), rect, point }));
        let to = match entry {
            Some(base) if base.shape == shape => moved_with(base, fixed, rect),
            // just bound, or bound to another shape without Shale's doing
            _ => {
                let to = fixed.map_or(point, |fp| anchor_point(rect, fp));
                *entry = Some(Base { shape: shape.to_string(), rect, point: to });
                to
            }
        };
        to.is_finite().then_some(to)
    }

    /// The shape of this end is not there: whether it was there before, so that it was removed.
    pub(super) fn gone(&mut self, (line, start): (&str, bool), shape: &str) -> bool {
        self.0.remove(&(line.to_string(), start)).is_some_and(|base| base.is_none_or(|b| b.shape == shape))
    }
}

#[cfg(test)]
#[path = "follow_tests.rs"]
pub(super) mod tests;
