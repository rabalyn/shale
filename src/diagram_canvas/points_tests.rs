use super::points::{carry_bends, mark_at, marks, LinePoints, Mark, PointEdit, Run, MOST_EDITED};
use super::{Locks, REACH};
use eframe::egui::{Pos2, Vec2};

fn p(x: f32, y: f32) -> Pos2 {
    Pos2::new(x, y)
}

fn run(points: &[[f64; 2]]) -> Run {
    Run { origin: [10.0, 20.0], points: points.to_vec() }
}

// spec: DRAW-066
#[test]
fn draw_066_points_are_moved_added_and_removed_and_the_first_stays_zero() {
    let mut r = run(&[[0.0, 0.0], [100.0, 0.0], [100.0, 80.0]]);
    assert!(r.edit(PointEdit::Move(1, p(60.0, 50.0)), false));
    assert_eq!((r.origin, r.points.clone()), ([10.0, 20.0], vec![[0.0, 0.0], [50.0, 30.0], [100.0, 80.0]]));
    assert!(r.edit(PointEdit::Move(0, p(0.0, 0.0)), false));
    assert_eq!((r.origin, r.points.clone()), ([0.0, 0.0], vec![[0.0, 0.0], [60.0, 50.0], [110.0, 100.0]]));
    assert!(r.edit(PointEdit::Insert(1, p(90.0, 20.0)), false));
    assert_eq!(r.points[2], [90.0, 20.0]);
    assert!(r.edit(PointEdit::Remove(0), false));
    assert_eq!((r.origin, r.points[0], r.points.len()), ([60.0, 50.0], [0.0, 0.0], 3));
    assert_eq!(r.extent(), [50.0, 80.0]);
    assert!(r.edit(PointEdit::Remove(1), false));
    let two = r.clone();
    assert!(!r.edit(PointEdit::Remove(1), false), "never below two");
    assert_eq!(r, two);
}

// spec: DRAW-066
#[test]
fn draw_066_a_closed_line_keeps_its_end_on_its_start_and_three_corners() {
    let mut r = Run { origin: [10.0, 20.0], points: vec![[0.0, 0.0], [100.0, 0.0], [100.0, 100.0], [0.0, 100.0], [0.0, 0.0]] };
    assert!(r.edit(PointEdit::Move(4, p(0.0, 0.0)), true));
    assert_eq!((r.origin, r.points[0], r.points[4], r.points[1]), ([0.0, 0.0], [0.0, 0.0], [0.0, 0.0], [110.0, 20.0]));
    assert!(r.edit(PointEdit::Remove(0), true));
    assert_eq!((r.points.len(), r.points[0], r.points[3], r.origin), (4, [0.0, 0.0], [0.0, 0.0], [110.0, 20.0]));
    assert!(!r.edit(PointEdit::Remove(1), true));
}

// spec: DRAW-066
#[test]
fn draw_066_numbers_out_of_reach_and_too_many_points_are_refused() {
    let mut r = run(&[[0.0, 0.0], [100.0, 0.0]]);
    let was = r.clone();
    for to in [p(f32::NAN, 0.0), p(0.0, f32::INFINITY), p(REACH * 2.0, 0.0)] {
        assert!(!r.edit(PointEdit::Move(1, to), false), "{to:?}");
        assert!(!r.edit(PointEdit::Insert(0, to), false), "{to:?}");
    }
    assert!(!r.edit(PointEdit::Move(2, p(0.0, 0.0)), false) && !r.edit(PointEdit::Insert(1, p(0.0, 0.0)), false));
    assert_eq!(r, was);
    assert!(!run(&vec![[0.0, 0.0]; MOST_EDITED]).edit(PointEdit::Insert(0, p(1.0, 1.0)), false));
    assert!(!run(&vec![[0.0, 0.0]; MOST_EDITED + 1]).edit(PointEdit::Move(1, p(1.0, 1.0)), false));
}

// spec: DRAW-066
#[test]
fn draw_066_a_turned_line_holds_its_turn_in_its_points() {
    let mut r = run(&[[0.0, 0.0], [100.0, 0.0]]);
    r.turned(std::f64::consts::FRAC_PI_2, [60.0, 20.0]);
    assert!((r.origin[0] - 60.0).abs() < 1e-9 && (r.origin[1] + 30.0).abs() < 1e-9, "{:?}", r.origin);
    assert!(r.points[1][0].abs() < 1e-9 && (r.points[1][1] - 100.0).abs() < 1e-9, "{:?}", r.points);
}

// spec: DRAW-066
#[test]
fn draw_066_marks_that_would_cover_each_other_are_left_out_and_points_come_before_middles() {
    let points = [p(0.0, 0.0), p(100.0, 0.0), p(105.0, 0.0), p(200.0, 0.0)];
    let middles = [p(50.0, 0.0), p(102.5, 0.0), p(152.5, 0.0)];
    let all = marks(&points, &middles, None);
    let shown: Vec<Mark> = all.iter().map(|m| m.0).collect();
    assert_eq!(shown, [Mark::Point(0), Mark::Middle(0), Mark::Point(1), Mark::Middle(2), Mark::Point(3)]);
    assert!(marks(&points, &middles, Some(2)).iter().any(|m| m.0 == Mark::Point(2)), "the picked point stays");
    assert_eq!(mark_at(&all, p(97.0, 3.0)), Some(Mark::Point(1)));
    assert_eq!(mark_at(&all, p(50.0, 7.0)), Some(Mark::Middle(0)));
    assert_eq!(mark_at(&all, p(50.0, 9.0)), None);
    // zoomed far out only the ends are left
    let small: Vec<Pos2> = points.iter().map(|q| p(q.x / 100.0, q.y)).collect();
    assert_eq!(marks(&small, &[], None).len(), 2);
}

// spec: DRAW-066
#[test]
fn draw_066_the_marks_of_a_line_grow_with_its_points() {
    let line = |n: usize| (0..n).map(|i| p(i as f32 * 40.0, 0.0)).collect::<Vec<_>>();
    let count = |n: usize| marks(&line(n), &crate::diagram_canvas::curve::middles(&line(n), false), None).len();
    assert_eq!((count(100), count(200)), (199, 399));
}

// spec: DRAW-066
#[test]
fn draw_066_a_point_on_the_line_of_its_neighbours_is_straight_and_shift_keeps_a_piece_at_45() {
    let line = LinePoints { points: vec![p(0.0, 0.0), p(100.0, 4.0), p(200.0, 0.0)], middles: Vec::new(), closed: false };
    assert!(line.is_straight_at(1, 1.0));
    assert!(!line.is_straight_at(1, 2.0), "nearer seen, it is a bend");
    assert!(!line.is_straight_at(0, 1.0), "an end has one neighbour");
    let (to, _) = line.straightened(1, line.points[1], Vec2::new(3.0, 90.0), 1.0, Locks::default());
    let eighth = |n: Pos2| ((to - n).angle() / std::f32::consts::FRAC_PI_4).fract().abs();
    let off = |n: Pos2| eighth(n).min(1.0 - eighth(n));
    assert!(off(line.points[0]).min(off(line.points[2])) < 1e-3, "{to:?}");
}

// spec: DRAW-067
#[test]
fn draw_067_bends_go_along_only_when_both_ends_moved_the_same_way() {
    let old = [p(0.0, 0.0), p(50.0, 40.0), p(100.0, 0.0)];
    let mut both = [p(10.0, 5.0), old[1], p(110.0, 5.0)];
    carry_bends(&old, &mut both);
    assert_eq!(both[1], p(60.0, 45.0));
    let mut one = [old[0], old[1], p(110.0, 5.0)];
    carry_bends(&old, &mut one);
    assert_eq!(one[1], old[1]);
    let mut apart = [p(10.0, 5.0), old[1], p(120.0, 5.0)];
    carry_bends(&old, &mut apart);
    assert_eq!(apart[1], old[1]);
    // one frame of a slow drag: the end that stayed did not go along, however small the step of the other one
    for step in [0.2, 0.004] {
        for mut slow in [[p(step, 0.0), old[1], old[2]], [old[0], old[1], p(100.0 + step, 0.0)]] {
            carry_bends(&old, &mut slow);
            assert_eq!(slow[1], old[1], "{step}");
        }
    }
    let mut together = [p(0.2, 0.0), old[1], p(100.2, 0.0)];
    carry_bends(&old, &mut together);
    assert!((together[1] - p(50.2, 40.0)).length() < 1e-3, "{:?}", together[1]);
}
