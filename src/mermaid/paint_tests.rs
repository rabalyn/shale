use super::*;

// spec: MERM-023
#[test]
fn merm_023_a_paint_list_is_plain_data_that_survives_json() {
    let list = PaintList {
        width: 100.0,
        height: 50.0,
        items: vec![
            Item::Rect { x: 1.0, y: 2.0, w: 3.0, h: 4.0, radius: 3.0, fill: Some(Rgba::opaque(1, 2, 3)), stroke: Some(Stroke { color: Rgba::opaque(9, 9, 9), width: 1.0, dash: Some([4.0, 2.0]) }) },
            Item::Text { x: 5.0, y: 6.0, text: "A".into(), size: 14.0, bold: true, italic: false, mono: false, color: Rgba::opaque(0, 0, 0), align: Align::Center, clip: Some(40.0) },
        ],
    };
    let json = serde_json::to_string(&list).unwrap();
    assert_eq!(serde_json::from_str::<PaintList>(&json).unwrap(), list);
    assert_eq!(list.texts(), vec!["A"]);
    assert!(!list.is_empty() && PaintList::default().is_empty());
}

// spec: MERM-023
#[test]
fn merm_023_rounding_a_corner_keeps_the_ends_and_cuts_the_corner() {
    let line = [[0.0, 0.0], [100.0, 0.0], [100.0, 100.0]];
    let rounded = round_corners(&line, 10.0);
    assert_eq!(rounded.first(), Some(&[0.0, 0.0]));
    assert_eq!(rounded.last(), Some(&[100.0, 100.0]));
    assert!(!rounded.contains(&[100.0, 0.0]), "the corner point itself is cut off");
    assert!(rounded.iter().all(|p| p[0] <= 100.0 + 1e-3 && p[1] >= -1e-3), "the curve stays inside the corner");
    // a short segment is never taken whole: the corner takes at most half of it
    let short = round_corners(&[[0.0, 0.0], [4.0, 0.0], [4.0, 4.0]], 10.0);
    assert!(short.iter().all(|p| (0.0..=4.0).contains(&p[0]) && (0.0..=4.0).contains(&p[1])));
    // a straight line and a radius of 0 are left alone
    assert_eq!(round_corners(&[[0.0, 0.0], [5.0, 5.0]], 8.0), vec![[0.0, 0.0], [5.0, 5.0]]);
    assert_eq!(round_corners(&line, 0.0), line.to_vec());
}

// spec: MERM-023
#[test]
fn merm_023_an_arrowhead_has_its_tip_at_the_end_of_the_edge() {
    let head = arrow_triangle([0.0, 0.0], [10.0, 0.0], 6.0, 4.0);
    assert_eq!(head[0], [10.0, 0.0]);
    assert!((head[1][0] - 4.0).abs() < 1e-4 && (head[2][0] - 4.0).abs() < 1e-4);
    assert!((head[1][1] + head[2][1]).abs() < 1e-4 && (head[1][1] - head[2][1]).abs() > 3.9);
}

// spec: MERM-023
#[test]
fn merm_023_colours_know_their_hex_and_brightness() {
    assert_eq!(Rgba::opaque(255, 0, 16).hex(), "#ff0010");
    assert!(Rgba::opaque(255, 255, 255).luma() > 0.99 && Rgba::opaque(0, 0, 0).luma() < 0.01);
    assert_eq!(Rgba([1, 2, 3, 77]).alpha(), 77);
}

// spec: MERM-023
#[test]
fn merm_023_an_arc_runs_from_its_start_to_its_end_angle() {
    let arc = arc_points(0.0, 0.0, 10.0, 10.0, 0.0, std::f32::consts::FRAC_PI_2, 4);
    assert_eq!(arc.len(), 5);
    assert!((arc[0][0] - 10.0).abs() < 1e-4 && arc[0][1].abs() < 1e-4);
    assert!(arc[4][0].abs() < 1e-3 && (arc[4][1] - 10.0).abs() < 1e-3);
    assert_eq!(flatten_quad([0.0, 0.0], [5.0, 0.0], [10.0, 0.0], 3).len(), 3);
}

// spec: MERM-010
#[test]
fn merm_010_a_rounded_rect_is_a_polygon_inside_its_box_and_a_square_one_is_four_corners() {
    assert_eq!(rounded_rect_points(10.0, 20.0, 30.0, 40.0, 0.0), vec![[10.0, 20.0], [40.0, 20.0], [40.0, 60.0], [10.0, 60.0]]);
    let round = rounded_rect_points(10.0, 20.0, 30.0, 40.0, 8.0);
    assert!(round.len() > 8);
    assert!(round.iter().all(|p| (10.0 - 1e-3..=40.0 + 1e-3).contains(&p[0]) && (20.0 - 1e-3..=60.0 + 1e-3).contains(&p[1])));
    assert!(!round.contains(&[10.0, 20.0]), "the corner itself is cut off");
    // a radius over half of the short side is limited to it
    let capped = rounded_rect_points(0.0, 0.0, 10.0, 100.0, 50.0);
    assert!(capped.iter().all(|p| (-1e-3..=10.0 + 1e-3).contains(&p[0])));
}
