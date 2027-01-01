//! The geometry of DRAW-059: what locks, what holds and what lets go, in places counted out by hand.

use super::*;
use eframe::egui::{pos2, vec2};

/// A cable from a port at the origin of the shape to `other`: its lines go through the move `other`.
fn to(x: f32, y: f32) -> Cable {
    Cable { end: Pos2::ZERO, other: pos2(x, y) }
}

/// The pointer at each free move in turn, Shift held all the way: where the shape is after each.
fn pull(cables: &[Cable], zoom: f32, path: &[(f32, f32)]) -> Vec<(f32, f32)> {
    let mut locks = Locks::default();
    path.iter()
        .map(|&(x, y)| {
            let (by, held) = straighten(cables, vec2(x, y), zoom, locks);
            locks = held;
            (by.x.round(), by.y.round())
        })
        .collect()
}

#[test]
fn draw_059_the_first_lock_holds_through_a_small_pull_and_lets_go_at_a_hard_one() {
    let one = [to(60.0, 0.0)];
    let path = [(0.0, 2.0), (30.0, 27.0), (58.0, 20.0), (58.0, 29.0), (58.0, 40.0)];
    assert_eq!(pull(&one, 1.0, &path), [(0.0, 0.0), (30.0, 0.0), (58.0, 0.0), (60.0, 29.0), (60.0, 40.0)]);
}

#[test]
fn draw_059_both_distances_are_of_the_screen_at_every_zoom() {
    let one = [to(60.0, 0.0)];
    // at 400 % the lock lets go after 7 of the drawing, at 25 % after 112
    assert_eq!(pull(&one, 4.0, &[(58.0, 0.5), (58.0, 6.9), (58.0, 7.1)]), [(58.0, 0.0), (58.0, 0.0), (60.0, 7.0)]);
    assert_eq!(pull(&one, 0.25, &[(58.0, 0.5), (58.0, 111.0), (58.0, 115.0)]), [(58.0, 0.0), (58.0, 0.0), (60.0, 115.0)]);
}

#[test]
fn draw_059_across_and_up_win_over_a_diagonal_that_is_about_as_near() {
    let one = [to(0.0, 50.0)];
    assert_eq!(pull(&one, 1.0, &[(20.0, 66.0)]), [(18.0, 68.0)], "the diagonal is much nearer");
    assert_eq!(pull(&one, 1.0, &[(12.0, 58.0)]), [(12.0, 50.0)], "the level line is about as near");
}

#[test]
fn draw_059_a_second_cable_locks_along_the_first_and_is_released_alone() {
    let two = [to(300.0, 10.0), to(40.0, 300.0)];
    let path = [(5.0, 12.0), (33.0, 12.0), (67.0, 12.0), (69.0, 12.0), (67.0, 12.0)];
    assert_eq!(pull(&two, 1.0, &path), [(5.0, 10.0), (40.0, 10.0), (40.0, 10.0), (69.0, 10.0), (67.0, 10.0)]);
}

#[test]
fn draw_059_a_pull_across_releases_the_first_lock_and_the_second_stays_on() {
    let two = [to(300.0, 10.0), to(40.0, 300.0)];
    assert_eq!(pull(&two, 1.0, &[(5.0, 12.0), (38.0, 12.0), (41.0, 60.0)]), [(5.0, 10.0), (40.0, 10.0), (40.0, 60.0)]);
}

#[test]
fn draw_059_parallel_cables_are_both_straight_only_where_one_place_does_it() {
    let unequal = [to(200.0, 50.0), to(200.0, 70.0)];
    assert_eq!(pull(&unequal, 1.0, &[(0.0, 52.0)]), [(0.0, 50.0)]);
    assert_eq!(straight_after(&unequal, vec2(0.0, 50.0)), [(0, 0)]);
    let equal = [to(200.0, 50.0), Cable { end: pos2(0.0, 20.0), other: pos2(200.0, 70.0) }];
    assert_eq!(pull(&equal, 1.0, &[(0.0, 52.0)]), [(0.0, 50.0)]);
    assert_eq!(straight_after(&equal, vec2(0.0, 50.0)), [(0, 0), (1, 0)]);
}

#[test]
fn draw_059_a_third_cable_that_is_straight_there_is_shown_too() {
    let three = [to(300.0, 10.0), to(40.0, 300.0), to(40.0, -300.0)];
    assert_eq!(pull(&three, 1.0, &[(5.0, 12.0), (38.0, 12.0)])[1], (40.0, 10.0));
    assert_eq!(straight_after(&three, vec2(40.0, 10.0)), [(0, 0), (1, 90), (2, 90)]);
}

#[test]
fn draw_059_two_cables_to_one_partner_never_lock_the_shape_onto_it() {
    // the ports are 40 apart, the partner is one point: the level line of one crosses the upright line of the other on it
    let two = [to(300.0, 100.0), Cable { end: pos2(0.0, 40.0), other: pos2(300.0, 100.0) }];
    let mut locks = Locks::default();
    let mut seconds = 0;
    for x in (270..=330).step_by(2) {
        for y in (30..=130).step_by(2) {
            let by;
            (by, locks) = straighten(&two, vec2(x as f32, y as f32), 1.0, locks);
            if locks.second.is_some() {
                seconds += 1;
                assert!(two.iter().all(|c| (c.other - c.end - by).length() > CATCH_PX), "locked at {by:?}, a cable of no length");
            }
        }
    }
    assert!(seconds > 0, "the sweep passes places where both lock");
    let by = straightest(&two, 1.0, None, &Room::default()).unwrap();
    assert!(two.iter().all(|c| (c.other - c.end - by).length() > CATCH_PX), "a cable of no length");
}

#[test]
fn draw_059_a_pointer_that_trembles_between_two_lines_does_not_move_the_shape_to_and_fro() {
    // without cables the lines go through the start; at 22.5 degrees and 200 from it, two are about as near and both let go
    let between = [(184.8, 76.5), (183.8, 77.5), (185.8, 75.5), (184.8, 76.5)];
    for first in [(100.0, 1.0), (100.0, 99.0)] {
        let path: Vec<(f32, f32)> = [first].into_iter().chain(between).collect();
        let angles: Vec<bool> = pull(&[], 1.0, &path).iter().map(|p| p.1 == 0.0).collect();
        assert!(angles.iter().all(|level| *level == angles[0]), "from {first:?}: {angles:?}");
    }
}

#[test]
fn draw_059_the_same_place_of_the_pointer_gives_the_same_place_and_a_fresh_shift_takes_the_nearest() {
    let two = [to(300.0, 10.0), to(40.0, 300.0)];
    let (by, locks) = straighten(&two, vec2(38.0, 12.0), 1.0, Locks::default());
    assert_eq!(straighten(&two, vec2(38.0, 12.0), 1.0, locks), (by, locks));
    let held = pull(&two, 1.0, &[(5.0, 12.0), (38.0, 12.0), (60.0, 12.0)]);
    assert_eq!(held[2], (40.0, 10.0));
    assert_eq!(pull(&two, 1.0, &[(60.0, 12.0)]), [(60.0, 10.0)], "Shift let go and pressed again holds nothing");
}

#[test]
fn draw_059_a_partner_on_the_port_itself_is_no_trouble() {
    let none = [to(0.0, 0.0)];
    let (by, _) = straighten(&none, vec2(3.0, 40.0), 1.0, Locks::default());
    assert_eq!((by.x, by.y), (0.0, 40.0));
    assert!(straight_after(&none, Vec2::ZERO).is_empty(), "a cable of no length has no angle");
}

#[test]
fn draw_059_the_command_takes_both_cables_when_that_place_is_near_and_else_one() {
    let near = [to(300.0, 4.0), to(10.0, 300.0)];
    assert_eq!(straightest(&near, 1.0, None, &Room::default()), Some(vec2(10.0, 4.0)));
    let far = [to(300.0, 4.0), to(90.0, 300.0)];
    assert_eq!(straightest(&far, 1.0, None, &Room::default()), Some(vec2(0.0, 4.0)));
    assert_eq!(straightest(&far, 1.0, Some(1), &Room::default()), Some(vec2(90.0, 4.0)), "the one asked for, and the other with it");
    assert_eq!(straightest(&[], 1.0, None, &Room::default()), None);
}

// spec: DRAW-059
#[test]
fn draw_059_many_cables_cost_no_more_than_their_number() {
    // each cable to a partner of its own, far from the others: only the first has lines near the start
    let many = |n: usize| (0..n).map(|i| to(1000.0 + 3000.0 * i as f32, 3.0 + 7000.0 * i as f32)).collect::<Vec<_>>();
    let work = |n: usize, f: &dyn Fn(&[Cable])| {
        let cables = many(n);
        WORK.with(|w| w.set((0, 0)));
        f(&cables);
        WORK.with(std::cell::Cell::get)
    };
    let command = |c: &[Cable]| assert_eq!(straightest(c, 1.0, None, &Room::default()), Some(vec2(0.0, 3.0)));
    let drag = |c: &[Cable]| assert_eq!(straighten(c, vec2(1.0, 2.0), 1.0, Locks::default()).0, vec2(1.0, 3.0));
    for f in [&command as &dyn Fn(&[Cable]), &drag] {
        let (once, twice) = (work(50, f), work(100, f));
        assert!(twice.0 <= 2 * once.0 + 8 && twice.1 <= once.1 + 4, "{once:?} {twice:?}");
    }
}

// spec: DRAW-059
#[test]
fn draw_059_the_command_slides_up_to_its_limit_on_the_screen_at_every_zoom() {
    let slid = |x: f32, zoom: f32| straightest(&[to(3000.0, 40.0), to(x, 3000.0)], zoom, None, &Room::default());
    for (zoom, limit) in [(1.0, 80.0), (0.25, 320.0)] {
        assert_eq!(slid(limit, zoom), Some(vec2(limit, 40.0)), "zoom {zoom}");
        assert_eq!(slid(limit + 1.0, zoom), Some(vec2(0.0, 40.0)), "zoom {zoom}");
    }
}

// spec: DRAW-059
#[test]
fn draw_059_the_command_slides_not_onto_another_shape() {
    let cables = [to(300.0, 4.0), to(-40.0, 300.0), to(70.0, 300.0)];
    let moved = [Rect::from_min_size(Pos2::ZERO, vec2(100.0, 60.0))];
    let slid = |x: f32| {
        let others = [Rect::from_min_size(pos2(x, 20.0), vec2(10.0, 10.0))];
        straightest(&cables, 1.0, None, &Room { moved: &moved, others: &others }).map(|p| p.x)
    };
    assert_eq!(slid(500.0), Some(-40.0));
    assert_eq!(slid(-30.0), Some(70.0), "the next farther pair");
    assert_eq!(slid(-40.0), Some(70.0));
    assert_eq!(slid(-50.0), Some(-40.0), "touching is no overlap");
    // under it already: a first cable at 45 degrees, so that the first place leaves the shape and the slide comes back to it
    let slanted = [to(200.0, 180.0), to(40.0, 3000.0)];
    for (y, place, why) in [(52.0, vec2(40.0, 20.0), "under it already"), (62.0, vec2(10.0, -10.0), "not under it before: no slide onto it")] {
        let others = [Rect::from_min_size(pos2(45.0, y), vec2(5.0, 6.0))];
        assert_eq!(straightest(&slanted, 1.0, None, &Room { moved: &moved, others: &others }), Some(place), "{why}");
    }
    assert_eq!(straightest(&cables[..2], 1.0, None, &Room { moved: &moved, others: &[Rect::from_min_size(pos2(-30.0, 20.0), vec2(10.0, 10.0))] }), Some(vec2(0.0, 4.0)));
}

/// The display and its two cables of the drawing the command was first tried on.
// spec: DRAW-059
#[test]
fn draw_059_the_command_slides_a_display_until_both_its_cables_are_straight() {
    let cables = [Cable { end: pos2(681.0, 22.0), other: pos2(307.0, 37.0) }, Cable { end: pos2(782.5, 126.0), other: pos2(824.5, 388.0) }];
    assert_eq!(straightest(&cables, 1.09, None, &Room::default()), Some(vec2(42.0, 15.0)));
}

// spec: DRAW-059
#[test]
fn draw_059_the_command_stays_where_a_second_cable_is_straight_already() {
    // at 45 degrees, with a third one that could be had by a slide; and two along the same line
    for second in [to(300.0, 304.0), to(-300.0, 4.0)] {
        let cables = [to(300.0, 4.0), second, to(40.0, 300.0)];
        assert_eq!(straightest(&cables, 1.0, None, &Room::default()), Some(vec2(0.0, 4.0)), "{second:?}");
    }
    // two at 45 degrees are straight now, and a third is nearer than a diagonal counts: nothing moves
    let now = [to(300.0, 300.0), to(-300.0, 300.0), to(4.0, 3000.0)];
    assert_eq!(straightest(&now, 1.0, None, &Room::default()), Some(Vec2::ZERO));
}

// spec: DRAW-059
#[test]
fn draw_059_the_command_a_second_time_moves_nothing() {
    for seed in [3_u32, 17, 4242] {
        let mut state = seed;
        let mut next = || {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            ((state >> 16) % 160) as f32 - 80.0
        };
        let mut cables: Vec<Cable> = (0..6).map(|_| to(next() * 5.0, next() * 5.0)).collect();
        let by = straightest(&cables, 1.0, None, &Room::default()).unwrap_or_default();
        cables.iter_mut().for_each(|c| c.end += by);
        let again = straightest(&cables, 1.0, None, &Room::default()).unwrap_or_default();
        assert!(again.length() < 0.01, "seed {seed}: {by:?} then {again:?}");
    }
}

// spec: DRAW-059
#[test]
fn draw_059_the_command_compares_only_shapes_in_reach_and_only_up_to_the_first_free_place() {
    let compared = |n: usize| {
        let mut cables = vec![to(3000.0, 40.0)];
        cables.extend((0..n).map(|i| to(10.0 + 60.0 * i as f32 / n as f32, 3000.0)));
        let moved = [Rect::from_min_size(Pos2::ZERO, vec2(100.0, 60.0))];
        let mut others: Vec<Rect> = (0..n).map(|i| Rect::from_min_size(pos2(0.0, 5000.0 + 100.0 * i as f32), vec2(10.0, 10.0))).collect();
        others.push(Rect::from_min_size(pos2(0.0, -30.0), vec2(10.0, 10.0)));
        COMPARED.with(|c| c.set(0));
        assert_eq!(straightest(&cables, 1.0, None, &Room { moved: &moved, others: &others }), Some(vec2(10.0, 40.0)));
        COMPARED.with(std::cell::Cell::get)
    };
    let (once, twice) = (compared(50), compared(100));
    assert!(once > 0 && twice <= once, "{once} {twice}");
    // many places along the first line, the nearest of them free: the others are not looked at
    let places = |n: usize| {
        let mut cables = vec![to(5.0, 3000.0)];
        cables.extend((0..n).map(|i| to(3000.0, 20.0 + 50.0 * i as f32 / n as f32)));
        let moved = [Rect::from_min_size(Pos2::ZERO, vec2(100.0, 60.0))];
        let others = [Rect::from_min_size(pos2(0.0, -30.0), vec2(10.0, 10.0))];
        COMPARED.with(|c| c.set(0));
        assert_eq!(straightest(&cables, 1.0, None, &Room { moved: &moved, others: &others }), Some(vec2(5.0, 20.0)));
        COMPARED.with(std::cell::Cell::get)
    };
    let (once, twice) = (places(50), places(100));
    assert!(once > 0 && twice <= once, "{once} {twice}");
}
