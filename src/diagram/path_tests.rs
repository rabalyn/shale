use super::path::{cmds_extent, flatten, page_detail, rotated_bbox, Spin, MAX_CURVE_SEGMENTS, MAX_PAGE_POINTS};
use super::test_pages::{filled_rect, page, rgb, shape};
use eframe::egui::{Pos2, Rect};
use shale_source_protocol::PathCmd::{Close, Cubic, Line, Move, Quad};

// spec: EXT-370
#[test]
fn ext_370_a_curve_ends_exactly_where_its_command_says_and_has_more_pieces_when_zoomed_in() {
    let q = flatten(&[Move(0.0, 0.0), Quad(25.0, 50.0, 50.0, 0.0)], 1.0, MAX_CURVE_SEGMENTS);
    assert_eq!(q.len(), 1);
    assert_eq!(q[0].pts.first(), Some(&Pos2::new(0.0, 0.0)));
    assert_eq!(q[0].pts.last(), Some(&Pos2::new(50.0, 0.0)), "the end point is the number of the command");
    let c = flatten(&[Move(1.5, 2.5), Cubic(10.0, 80.0, 90.0, 80.0, 100.25, 3.75)], 1.0, MAX_CURVE_SEGMENTS);
    assert_eq!(c[0].pts.last(), Some(&Pos2::new(100.25, 3.75)));
    let near = flatten(&[Move(0.0, 0.0), Quad(25.0, 50.0, 50.0, 0.0)], 8.0, MAX_CURVE_SEGMENTS)[0].pts.len();
    assert!(near > q[0].pts.len(), "zoomed in the curve is smoother: {near} against {}", q[0].pts.len());
    assert!(near <= MAX_CURVE_SEGMENTS + 1, "and never more than the cap of a curve");
    // the middle of the quadratic curve is the point the formula gives: (25, 25)
    let mid = q[0].pts.iter().min_by(|a, b| (a.x - 25.0).abs().total_cmp(&(b.x - 25.0).abs())).copied().expect("a point");
    assert!((mid.y - 25.0).abs() < 1.0, "{mid:?}");
}

// spec: EXT-370
#[test]
fn ext_370_a_curve_has_at_least_two_and_at_most_the_detail_pieces() {
    let tiny = flatten(&[Move(0.0, 0.0), Quad(1.0, 1.0, 2.0, 0.0)], 1.0, 64);
    assert_eq!(tiny[0].pts.len(), 3, "two pieces of a small curve");
    let coarse = flatten(&[Move(0.0, 0.0), Cubic(0.0, 500.0, 500.0, 500.0, 500.0, 0.0)], 4.0, 1);
    assert_eq!(coarse[0].pts.len(), 2, "a detail of 1 is the chord");
}

// spec: EXT-370
#[test]
fn ext_370_a_line_after_a_close_starts_at_the_start_of_the_closed_part_and_there_are_several_parts() {
    let parts = flatten(&[Move(0.0, 0.0), Line(10.0, 0.0), Line(10.0, 10.0), Close, Line(5.0, 5.0), Line(9.0, 5.0), Move(50.0, 50.0), Line(60.0, 50.0)], 1.0, 8);
    assert_eq!(parts.len(), 3);
    assert!(parts[0].closed && parts[0].pts.len() == 3);
    assert!(!parts[1].closed);
    assert_eq!(parts[1].pts, vec![Pos2::new(0.0, 0.0), Pos2::new(5.0, 5.0), Pos2::new(9.0, 5.0)], "it goes on from the start of the closed part");
    assert_eq!(parts[2].pts[0], Pos2::new(50.0, 50.0));
    let back = flatten(&[Move(0.0, 0.0), Line(10.0, 0.0), Line(10.0, 10.0), Line(0.0, 0.0), Close], 1.0, 8);
    assert_eq!(back[0].pts.len(), 3, "a line back to the start before the close is not a second point");
}

// spec: EXT-370
#[test]
fn ext_370_a_path_that_does_not_start_with_a_move_or_is_empty_does_no_harm() {
    assert!(flatten(&[], 1.0, 8).is_empty());
    let parts = flatten(&[Line(3.0, 4.0)], 1.0, 8);
    assert_eq!(parts[0].pts, vec![Pos2::new(0.0, 0.0), Pos2::new(3.0, 4.0)]);
    assert!(flatten(&[Close], 1.0, 8).is_empty());
}

// spec: EXT-370
#[test]
fn ext_370_a_turn_is_clockwise_about_the_centre_and_undone_by_undo() {
    let spin = Spin::new(Pos2::new(50.0, 50.0), 90.0);
    let p = spin.apply(Pos2::new(100.0, 50.0));
    assert!((p.x - 50.0).abs() < 1e-3 && (p.y - 100.0).abs() < 1e-3, "the right of the centre goes to the bottom: {p:?}");
    let back = spin.undo(p);
    assert!((back.x - 100.0).abs() < 1e-3 && (back.y - 50.0).abs() < 1e-3);
    assert!(Spin::new(Pos2::ZERO, 360.0).is_none(), "a full turn is no turn");
    let bb = rotated_bbox(Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(100.0, 20.0)), &Spin::new(Pos2::new(50.0, 10.0), 90.0));
    assert!((bb.width() - 20.0).abs() < 1e-3 && (bb.height() - 100.0).abs() < 1e-3, "{bb:?}");
}

// spec: EXT-370
#[test]
fn ext_370_the_extent_holds_every_number_of_the_commands() {
    let r = cmds_extent(&[Move(10.0, 20.0), Cubic(0.0, 90.0, 5.0, 5.0, 30.0, 40.0), Close]).expect("an extent");
    assert_eq!((r.min, r.max), (Pos2::new(0.0, 5.0), Pos2::new(30.0, 90.0)));
    assert!(cmds_extent(&[Close]).is_none());
}

// spec: EXT-370
#[test]
fn ext_370_the_pieces_of_all_curves_of_a_page_are_capped_by_a_coarser_step() {
    let item = |n: usize| {
        let mut cmds = vec![Move(0.0, 0.0)];
        cmds.extend((0..n).map(|i| Cubic(0.0, i as f64, 1.0, i as f64, 2.0, 0.0)));
        shape("a", [0.0, 0.0, 10.0, 10.0], vec![super::test_pages::path(cmds, None, None)])
    };
    // a plain page (and one with a few curves) keeps the full detail
    assert_eq!(page_detail(&page(vec![filled_rect("r", [0.0, 0.0, 5.0, 5.0], rgb(1, 2, 3))])), MAX_CURVE_SEGMENTS);
    assert_eq!(page_detail(&page(vec![item(10)])), MAX_CURVE_SEGMENTS);
    // with 40,000 curves the cap of points, less the one point of the `Move`, is shared among them
    let many = page_detail(&page(vec![item(40_000)]));
    assert_eq!(many, (MAX_PAGE_POINTS - 1) / 40_000);
    assert!((1..MAX_CURVE_SEGMENTS).contains(&many));
}
