//! Where the end of a connection goes while it is dragged (DRAW-003, DRAW-025): the anchor of a
//! shape near the pointer, or a direction in steps of 45 degrees.

use super::layout::{anchor_ratios, nearest_anchor};
use eframe::egui::{Pos2, Rect, Vec2};

/// How near the pointer must come to a shape for an end to attach to it, in screen points.
pub const SNAP_REACH_PX: f32 = 22.0;

/// A shape a connection can attach to.
pub struct SnapShape<'a> {
    pub id: &'a str,
    pub kind: &'a str,
    pub rect: Rect,
    /// Whether the pointer is on the shape itself (its outline may be smaller than its box).
    pub hit: bool,
}

/// Where an end would attach.
#[derive(Clone, Debug, PartialEq)]
pub struct Snap {
    pub id: String,
    pub ratio: [f32; 2],
    pub point: Pos2,
}

/// The attachment nearest to `p`. Of the shapes the pointer is inside, the closest anchor wins and
/// beats any shape it is outside of. `shapes` come in painting order.
pub fn snap<'a>(shapes: impl Iterator<Item = SnapShape<'a>>, p: Pos2, zoom: f32) -> Option<Snap> {
    let reach = SNAP_REACH_PX / zoom;
    let mut best: Option<(Snap, f32, bool)> = None;
    for s in shapes {
        if !s.rect.expand(reach).contains(p) {
            continue;
        }
        let inside = s.hit || s.rect.contains(p);
        let (i, q, d) = nearest_anchor(s.kind, s.rect, p);
        if !inside && d > reach * 1.5 {
            continue;
        }
        let better = match &best {
            None => true,
            Some((_, bd, binside)) => (inside && !binside) || (inside == *binside && d < *bd),
        };
        if better {
            best = Some((Snap { id: s.id.to_string(), ratio: anchor_ratios(s.kind)[i], point: q }, d, inside));
        }
    }
    best.map(|b| b.0)
}

/// `to` turned about `from` to the nearest step of 45 degrees, at the same distance.
pub fn lock_45(from: Pos2, to: Pos2) -> Pos2 {
    let d = to - from;
    let step = std::f32::consts::FRAC_PI_4;
    let a = (d.angle() / step).round() * step;
    from + Vec2::angled(a) * d.length()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape(id: &str, x: f32) -> SnapShape<'_> {
        SnapShape { id, kind: "rectangle", rect: Rect::from_min_size(Pos2::new(x, 0.0), Vec2::new(100.0, 60.0)), hit: false }
    }

    #[test]
    fn draw_025_an_end_snaps_to_the_anchor_of_the_shape_near_the_pointer_and_to_nothing_far_away() {
        let at = |p: Pos2, zoom: f32| snap([shape("a", 0.0), shape("b", 300.0)].into_iter(), p, zoom);
        let left = at(Pos2::new(-8.0, 30.0), 1.0).expect("near the left edge");
        assert_eq!((left.id.as_str(), left.point), ("a", Pos2::new(0.0, 30.0)));
        assert_eq!(at(Pos2::new(410.0, 30.0), 1.0).map(|s| s.id), Some("b".into()));
        assert_eq!(at(Pos2::new(200.0, 30.0), 1.0), None);
        // zoomed in, the same distance on screen is a smaller one in the drawing
        assert_eq!(at(Pos2::new(-20.0, 30.0), 4.0), None);
    }

    #[test]
    fn draw_025_shift_keeps_a_new_line_at_steps_of_45_degrees() {
        let near = lock_45(Pos2::ZERO, Pos2::new(100.0, 8.0));
        assert!(near.y.abs() < 0.01 && (near.x - Pos2::new(100.0, 8.0).to_vec2().length()).abs() < 0.01);
        let diagonal = lock_45(Pos2::ZERO, Pos2::new(50.0, 40.0));
        assert!((diagonal.x - diagonal.y).abs() < 0.01);
    }
}
