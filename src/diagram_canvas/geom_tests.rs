use super::geom::{dist_to_segment, point_in_poly};
use super::{hit_outline, hit_path, path_midpoint, rotate_about};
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

// spec: DRAW-021
#[test]
fn the_middle_of_a_path_is_at_half_its_length() {
    let p = Pos2::new;
    assert_eq!(path_midpoint(&[]), None);
    assert_eq!(path_midpoint(&[p(5.0, 6.0)]), Some(p(5.0, 6.0)));
    assert_eq!(path_midpoint(&[p(0.0, 0.0), p(100.0, 0.0)]), Some(p(50.0, 0.0)));
    // a bent arrow: 200 along, then 100 down: half of 300 is 150, on the first leg
    assert_eq!(path_midpoint(&[p(0.0, 0.0), p(200.0, 0.0), p(200.0, 100.0)]), Some(p(150.0, 0.0)));
    // 100 along, then 300 down: half of 400 is 200, 100 down the second leg
    let m = path_midpoint(&[p(0.0, 0.0), p(100.0, 0.0), p(100.0, 300.0)]).unwrap();
    assert!((m - p(100.0, 100.0)).length() < 0.01, "{m:?}");
    // zero length: the point itself
    assert_eq!(path_midpoint(&[p(7.0, 8.0), p(7.0, 8.0)]), Some(p(7.0, 8.0)));
}

// spec: DRAW-023
#[test]
fn draw_023_an_outline_is_hit_inside_and_near_its_edge_but_not_at_the_tolerance() {
    let poly = [Pos2::new(0.0, 0.0), Pos2::new(10.0, 0.0), Pos2::new(10.0, 10.0), Pos2::new(0.0, 10.0)];
    assert!(hit_outline(Pos2::new(5.0, 5.0), &poly, 4.0), "inside");
    assert!(hit_outline(Pos2::new(13.0, 5.0), &poly, 4.0), "3 from the edge, under the tolerance of 4");
    assert!(!hit_outline(Pos2::new(14.0, 5.0), &poly, 4.0), "4 from the edge is at the tolerance, not under it");
    assert!(!hit_outline(Pos2::new(30.0, 5.0), &poly, 4.0), "far away");
}

// spec: DRAW-023
#[test]
fn draw_023_a_path_is_hit_near_a_segment_with_the_width_added_and_a_single_point_by_the_tolerance_alone() {
    let path = [Pos2::new(0.0, 0.0), Pos2::new(100.0, 0.0), Pos2::new(100.0, 100.0)];
    assert!(hit_path(Pos2::new(50.0, 5.0), &path, 4.0, 2.0), "5 away, under 4 + 2");
    assert!(!hit_path(Pos2::new(50.0, 6.0), &path, 4.0, 2.0), "6 away is at 4 + 2, not under it");
    assert!(hit_path(Pos2::new(103.0, 50.0), &path, 4.0, 0.0), "near the second segment");
    assert!(!hit_path(Pos2::new(50.0, 50.0), &path, 4.0, 2.0), "inside the bend is not on the path");
    let one = [Pos2::new(10.0, 10.0)];
    assert!(hit_path(Pos2::new(13.0, 10.0), &one, 4.0, 50.0), "a single point: the tolerance alone");
    assert!(!hit_path(Pos2::new(14.0, 10.0), &one, 4.0, 50.0), "the width does not widen a single point");
    assert!(!hit_path(Pos2::new(10.0, 10.0), &[], 4.0, 2.0), "no points, no hit");
}
