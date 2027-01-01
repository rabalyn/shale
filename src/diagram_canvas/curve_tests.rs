use super::curve::{head_from, label_point, rounded, smooth, MOST_CURVED};
use eframe::egui::Pos2;

fn p(x: f32, y: f32) -> Pos2 {
    Pos2::new(x, y)
}

fn near(a: Pos2, b: Pos2) -> bool {
    (a - b).length() < 0.01
}

const BENT: [Pos2; 3] = [Pos2::new(0.0, 0.0), Pos2::new(60.0, 0.0), Pos2::new(60.0, 60.0)];

// spec: DRAW-065
#[test]
fn draw_065_the_curve_goes_through_the_points_and_bends_between_them() {
    let path = smooth(&BENT);
    assert_eq!(path.len(), 33);
    assert_eq!((path[0], path[16], path[32]), (BENT[0], BENT[1], BENT[2]));
    assert!(near(path[8], p(30.0, -3.75)), "{:?}", path[8]);
    assert!(near(path[24], p(63.75, 30.0)), "{:?}", path[24]);
    // two points are a straight line, and so is a line with more points than are curved
    assert_eq!(smooth(&BENT[..2]), BENT[..2].to_vec());
    let many: Vec<Pos2> = (0..=MOST_CURVED).map(|i| p(i as f32, (i % 2) as f32)).collect();
    assert_eq!(smooth(&many), many);
}

// spec: DRAW-065
#[test]
fn draw_065_corners_are_rounded_by_at_most_the_radius_and_half_a_piece() {
    let path = rounded(&[p(0.0, 0.0), p(100.0, 0.0), p(100.0, 100.0)], 16.0);
    assert_eq!((path[0], path[1], path[path.len() - 2], path[path.len() - 1]), (p(0.0, 0.0), p(84.0, 0.0), p(100.0, 16.0), p(100.0, 100.0)));
    assert!(path.iter().all(|q| q.x <= 100.0 && q.y >= 0.0), "the bend stays inside the corner");
    let short = rounded(&[p(0.0, 0.0), p(10.0, 0.0), p(10.0, 100.0)], 16.0);
    assert_eq!(short[1], p(5.0, 0.0));
    // a point twice makes no corner and no number that is none
    assert!(rounded(&[p(0.0, 0.0), p(0.0, 0.0), p(10.0, 0.0)], 16.0).iter().all(|q| q.is_finite()));
}

// spec: DRAW-065
#[test]
fn draw_065_the_label_sits_on_the_middle_point_or_half_way_along_the_middle_piece() {
    assert_eq!(label_point(&[]), None);
    assert_eq!(label_point(&BENT), Some(BENT[1]));
    assert_eq!(label_point(&[p(0.0, 0.0), p(80.0, 40.0)]), Some(p(40.0, 20.0)));
    let four = [p(0.0, 0.0), p(60.0, 0.0), p(60.0, 60.0), p(0.0, 60.0)];
    let at = label_point(&four).unwrap();
    assert!((at - p(67.5, 30.0)).length() < 0.1, "on the curve, not on the chord: {at:?}");
}

// spec: DRAW-065
#[test]
fn draw_065_an_arrow_head_points_along_the_end_of_the_curve() {
    let from = head_from(&BENT, true).unwrap();
    assert!(from.x > 61.0 && from.y < 60.0, "the curve arrives from the right of the chord: {from:?}");
    assert!(((from - BENT[2]).length() - 60.0).abs() < 0.01, "as far off as the neighbour");
    let start = head_from(&BENT, false).unwrap();
    assert!(start.y < -1.0, "{start:?}");
    assert_eq!(head_from(&BENT[..2], true), Some(BENT[0]));
    assert_eq!(head_from(&BENT[..1], true), None);
}
