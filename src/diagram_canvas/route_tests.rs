//! Lines of pieces across and down whose ends move (DRAW-053).

use super::move_square_ends;

const Z: [[f64; 2]; 4] = [[0.0, 0.0], [50.0, 0.0], [50.0, 80.0], [120.0, 80.0]];

// spec: DRAW-053
#[test]
fn draw_053_the_piece_beside_a_moved_end_stays_at_a_right_angle() {
    let moved = |pts: &[[f64; 2]], start, end| move_square_ends(pts, start, end, true);
    assert_eq!(moved(&Z, [0.0, 0.0], [120.0, 80.0]), Some(Z.to_vec()));
    assert_eq!(moved(&Z, [-10.0, 20.0], [120.0, 80.0]), Some(vec![[-10.0, 20.0], [50.0, 20.0], [50.0, 80.0], [120.0, 80.0]]));
    assert_eq!(moved(&Z, [0.0, 0.0], [200.0, -30.0]), Some(vec![[0.0, 0.0], [50.0, 0.0], [50.0, -30.0], [200.0, -30.0]]));
    // a corner of three points takes one coordinate from each end
    let corner = [[0.0, 0.0], [0.0, 60.0], [90.0, 60.0]];
    assert_eq!(moved(&corner, [5.0, 1.0], [90.0, 70.0]), Some(vec![[5.0, 1.0], [5.0, 70.0], [90.0, 70.0]]));
}

// spec: DRAW-053
#[test]
fn draw_053_a_single_piece_gets_a_step_and_loses_it_again_when_level() {
    let across = [[0.0, 0.0], [100.0, 0.0]];
    let step = move_square_ends(&across, [0.0, 0.0], [100.0, 40.0], true).unwrap();
    assert_eq!(step, vec![[0.0, 0.0], [50.0, 0.0], [50.0, 40.0], [100.0, 40.0]]);
    assert_eq!(move_square_ends(&step, [0.0, 0.0], [100.0, 0.0], true), Some(across.to_vec()));
    // with pieces placed by hand the points stay four
    assert_eq!(move_square_ends(&step, [0.0, 0.0], [100.0, 0.0], false), Some(vec![[0.0, 0.0], [50.0, 0.0], [50.0, 0.0], [100.0, 0.0]]));
    // a middle piece of no length still runs across, as its neighbours say
    let flat = [[0.0, 0.0], [50.0, 0.0], [50.0, 0.0], [100.0, 0.0]];
    assert_eq!(move_square_ends(&flat, [0.0, 0.0], [100.0, 40.0], false), Some(step.clone()));
    let down = [[0.0, 0.0], [0.0, 100.0]];
    let step = move_square_ends(&down, [30.0, 20.0], [0.0, 100.0], true).unwrap();
    assert_eq!(step, vec![[30.0, 20.0], [30.0, 60.0], [0.0, 60.0], [0.0, 100.0]]);
    assert_eq!(move_square_ends(&step, [0.0, 0.0], [0.0, 100.0], true), Some(down.to_vec()));
    // still level or one below the other: two points are enough
    assert_eq!(move_square_ends(&across, [0.0, 10.0], [100.0, 10.0], true), Some(vec![[0.0, 10.0], [100.0, 10.0]]));
}

// spec: DRAW-053
#[test]
fn draw_053_where_right_angles_cannot_be_kept_there_is_no_answer() {
    let none = |pts: &[[f64; 2]], start, end| assert_eq!(move_square_ends(pts, start, end, true), None, "{pts:?}");
    none(&[[0.0, 0.0], [50.0, 7.0], [120.0, 80.0]], [1.0, 0.0], [120.0, 80.0]);
    none(&[[0.0, 0.0], [0.0, 0.0]], [0.0, 0.0], [10.0, 10.0]);
    // straight through three points: the middle one cannot follow both ways
    none(&[[0.0, 0.0], [50.0, 0.0], [100.0, 0.0]], [0.0, 10.0], [100.0, 0.0]);
    none(&[[0.0, 0.0]], [1.0, 1.0], [2.0, 2.0]);
    none(&[], [1.0, 1.0], [2.0, 2.0]);
}
