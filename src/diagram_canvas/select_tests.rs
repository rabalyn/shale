use super::select::{box_scale, min_scale};
use super::{far_corner, marquee_rect, resize_corners, resize_factors, selection_box};
use eframe::egui::{Pos2, Rect, Vec2};

fn b() -> Rect {
    Rect::from_min_max(Pos2::new(10.0, 20.0), Pos2::new(110.0, 70.0))
}

// spec: DRAW-022, DRAW-019
#[test]
fn draw_022_corner_anchors_are_the_opposite_corners() {
    let be = selection_box(b(), 2.0);
    assert_eq!(be, b().expand(2.0), "4 screen pixels at zoom 2");
    let c = resize_corners(b(), 2.0);
    assert_eq!(c[0], (be.left_top(), b().right_bottom()));
    assert_eq!(c[1], (be.right_top(), b().left_bottom()));
    assert_eq!(c[2], (be.left_bottom(), b().right_top()));
    assert_eq!(c[3], (be.right_bottom(), b().left_top()));
}

// spec: DRAW-022, DRAW-020
#[test]
fn draw_022_the_far_corner_is_across_the_box_from_the_anchor() {
    assert_eq!(far_corner(b(), b().right_bottom()), b().left_top());
    assert_eq!(far_corner(b(), b().left_top()), b().right_bottom());
    assert_eq!(far_corner(b(), b().right_top()), b().left_bottom());
}

// spec: DRAW-022
#[test]
fn draw_022_the_marquee_spans_two_points_in_any_direction() {
    let r = marquee_rect(Pos2::new(50.0, 40.0), Pos2::new(10.0, 90.0));
    assert_eq!((r.min, r.max), (Pos2::new(10.0, 40.0), Pos2::new(50.0, 90.0)));
}

// spec: DRAW-022, DRAW-020
#[test]
fn draw_022_box_scale_and_min_scale() {
    assert_eq!(box_scale(30.0, 60.0), 0.5);
    assert_eq!(box_scale(-30.0, 60.0), -0.5, "negative past the fixed corner");
    assert_eq!(box_scale(30.0, 0.2), 1.0, "a flat box does not scale");
    assert_eq!(min_scale(0.01, 100.0), 0.04, "at least 4 wide");
    assert_eq!(min_scale(-0.01, 100.0), -0.04, "keeping the direction");
    assert_eq!(min_scale(0.5, 100.0), 0.5);
    assert_eq!(min_scale(0.01, 0.2), 0.01, "a flat box is left alone");
}

// spec: DRAW-054
#[test]
fn draw_054_the_factors_of_a_resize_keep_the_proportions_and_stop_at_the_least() {
    let was = Vec2::new(200.0, 100.0);
    let f = |x: f32, y: f32, keep: bool, least: f32| resize_factors(Vec2::new(x, y), was, keep, least);
    assert_eq!(f(300.0, 50.0, false, 0.0), Vec2::new(1.5, 0.5), "free");
    assert_eq!(f(300.0, 50.0, true, 0.0), Vec2::new(1.5, 1.5), "the axis on which the pointer went farther");
    assert_eq!(f(100.0, 200.0, true, 0.0), Vec2::new(2.0, 2.0));
    assert_eq!(f(-300.0, 50.0, true, 0.0), Vec2::new(-1.5, 1.5), "past the opposite side a picture is mirrored");
    assert_eq!(f(-300.0, -200.0, false, 0.25), Vec2::new(0.25, 0.25), "what has a least factor is never mirrored");
    assert_eq!(f(-300.0, 50.0, true, 0.25), Vec2::new(0.5, 0.5));
    assert_eq!(f(1.0, 1.0, true, 0.0), Vec2::new(0.04, 0.04), "at least 4 points on both axes");
    let flat = resize_factors(Vec2::new(400.0, 30.0), Vec2::new(200.0, 0.0), true, 0.0);
    assert_eq!(flat, Vec2::new(2.0, 2.0), "an axis without a size has no say");
}
