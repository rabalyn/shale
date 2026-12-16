use super::{dist_to_segment, point_in_poly, rotate_about};
use eframe::egui::Pos2;

// spec: DRAW-022
#[test]
fn draw_022_rotate_about_turns_a_quarter() {
    let p = rotate_about(Pos2::new(2.0, 0.0), Pos2::new(1.0, 0.0), std::f32::consts::FRAC_PI_2);
    assert!((p - Pos2::new(1.0, 1.0)).length() < 1e-5, "{p:?}");
    assert_eq!(rotate_about(Pos2::new(5.0, 6.0), Pos2::ZERO, 0.0), Pos2::new(5.0, 6.0));
}

// spec: DRAW-022
#[test]
fn draw_022_distance_to_a_segment_stops_at_its_ends() {
    let (a, b) = (Pos2::new(0.0, 0.0), Pos2::new(10.0, 0.0));
    assert_eq!(dist_to_segment(Pos2::new(5.0, 3.0), a, b), 3.0);
    assert_eq!(dist_to_segment(Pos2::new(13.0, 4.0), a, b), 5.0);
    assert_eq!(dist_to_segment(Pos2::new(3.0, 4.0), a, a), 5.0, "a point is a segment of no length");
}

// spec: DRAW-022
#[test]
fn draw_022_point_in_poly() {
    let poly = [Pos2::new(0.0, 0.0), Pos2::new(10.0, 0.0), Pos2::new(10.0, 10.0), Pos2::new(0.0, 10.0)];
    assert!(point_in_poly(Pos2::new(5.0, 5.0), &poly));
    assert!(!point_in_poly(Pos2::new(15.0, 5.0), &poly));
    assert!(!point_in_poly(Pos2::new(1.0, 1.0), &poly[..2]), "fewer than 3 points hold nothing");
}
