use super::edge::ends::{End, EndInput, Side, Terminal};
use super::edge::heads::{self, DIAMOND_TIP};
use super::edge::route::{self, Kind};
use crate::model::{CellKind, Point, Rect};
use crate::style::Style;
use crate::testkit::{edge, item, render, shape};
use shale_source_protocol::{ItemKind, PathCmd};

fn pt(x: f64, y: f64) -> Point {
    Point { x, y }
}

fn close(a: [f64; 4], b: [f64; 4]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1.0e-6)
}

fn near(a: Point, x: f64, y: f64) -> bool {
    (a.x - x).abs() < 1.0e-6 && (a.y - y).abs() < 1.0e-6
}

fn terminal(rect: [f64; 4], style: &str) -> Terminal {
    Terminal::new(Rect { x: rect[0], y: rect[1], width: rect[2], height: rect[3] }, &Style::parse(style).with_defaults(CellKind::Vertex))
}

/// The points of the first path of an edge item (the line, with its curve points).
fn line_of(r: &crate::scene::Rendered, id: &str) -> Vec<Point> {
    item(r, id).paths[0]
        .cmds
        .iter()
        .filter_map(|c| match *c {
            PathCmd::Move(x, y) | PathCmd::Line(x, y) => Some(pt(x, y)),
            _ => None,
        })
        .collect()
}

// spec: DIO-083, DIO-061, DIO-075
#[test]
fn dio_083_every_head_is_a_finite_path_behind_its_tip_and_a_hollow_one_shortens_the_line() {
    for name in heads::NAMES {
        for filled in [true, false] {
            let head = heads::make(name, filled, pt(100.0, 50.0), pt(1.0, 0.0), 6.0, 1.0).unwrap_or_else(|| panic!("{name} is a head"));
            assert!(!head.paths.is_empty(), "{name}");
            assert!(head.shorten >= 0.0 && head.shorten <= 20.0, "{name}");
            for path in &head.paths {
                assert!(matches!(path.cmds.first(), Some(PathCmd::Move(..))), "{name}");
                for c in &path.cmds {
                    let xs: Vec<f64> = match *c {
                        PathCmd::Move(x, y) | PathCmd::Line(x, y) => vec![x, y],
                        PathCmd::Quad(a, b, x, y) => vec![a, b, x, y],
                        PathCmd::Cubic(a, b, c2, d, x, y) => vec![a, b, c2, d, x, y],
                        PathCmd::Close => vec![],
                    };
                    assert!(xs.iter().all(|v| (70.0..=110.0).contains(v) || (20.0..=80.0).contains(v)), "{name}: {xs:?}");
                }
            }
        }
    }
    assert!(heads::make("none", true, pt(0.0, 0.0), pt(1.0, 0.0), 6.0, 1.0).is_none());
    for name in ["classic", "classicThin", "block", "blockThin", "open", "openThin", "oval", "diamond", "diamondThin", "circle", "circlePlus", "box", "async"] {
        for filled in [true, false] {
            assert!(heads::make(name, filled, pt(0.0, 0.0), pt(1.0, 0.0), 6.0, 1.0).is_some_and(|h| h.shorten > 0.0), "{name} {filled}: the line is pulled back for a filled and a hollow head");
        }
    }
    for name in ["ERone", "ERmandOne", "ERmany", "ERoneToMany", "ERzeroToOne", "ERzeroToMany", "dash", "cross"] {
        assert!(heads::make(name, true, pt(0.0, 0.0), pt(1.0, 0.0), 6.0, 1.0).is_some_and(|h| h.shorten == 0.0), "{name}");
    }
    let mut line = [pt(0.0, 0.0), pt(100.0, 0.0)];
    heads::shortened(&mut line, 7.0);
    assert!(near(line[1], 93.0, 0.0));
    let mut whole = [pt(0.0, 0.0), pt(100.0, 0.0)];
    heads::shortened(&mut whole, 1000.0);
    assert!(near(whole[1], 10.0, 0.0), "never the whole segment: {whole:?}");
}

// spec: DIO-083, DIO-061, DIO-075
#[test]
fn dio_083_the_sizes_and_the_pull_back_of_the_heads_are_those_of_drawio() {
    // size 10, stroke width 2: L = 12, the tip of classic, block and open is 1.118 * 2 behind the end point
    let at = |name: &str, filled: bool| heads::make(name, filled, pt(100.0, 50.0), pt(1.0, 0.0), 10.0, 2.0).unwrap();
    let point = |h: &heads::Head, n: usize| match h.paths[0].cmds[n] {
        PathCmd::Move(x, y) | PathCmd::Line(x, y) => pt(x, y),
        other => panic!("{other:?}"),
    };
    let t = 1.118 * 2.0;
    let classic = at("classic", true);
    assert!(near(point(&classic, 0), 100.0 - t, 50.0) && near(point(&classic, 1), 100.0 - t - 12.0, 56.0), "half width L / 2");
    assert!(near(point(&classic, 2), 100.0 - t - 9.0, 50.0), "the notch is at 0.75 L");
    assert!((classic.shorten - (9.0 + t)).abs() < 1.0e-9);
    assert!(near(point(&at("classicThin", true), 1), 100.0 - t - 12.0, 54.0), "thin is L / 3");
    assert!(near(point(&at("block", false), 1), 100.0 - t - 12.0, 56.0) && (at("block", false).shorten - (12.0 + t)).abs() < 1.0e-9);
    assert!(near(point(&at("blockThin", true), 1), 100.0 - t - 12.0, 54.0));
    assert!(near(point(&at("open", true), 0), 100.0 - t - 12.0, 56.0) && (at("open", true).shorten - 2.0 * t).abs() < 1.0e-9);
    assert!(near(point(&at("openThin", true), 0), 100.0 - t - 12.0, 54.0));
    // an oval is as wide as `size` (without the stroke width) and centred on the end point
    let oval = at("oval", true);
    assert!(near(point(&oval, 0), 105.0, 50.0) && (oval.shorten - 5.0).abs() < 1.0e-9);
    // a diamond is L long with the half width L / 2, thin L / 3.4, their tips 0.7071 and 0.9862 stroke widths back
    let diamond = at("diamond", true);
    assert!(near(point(&diamond, 0), 100.0 - DIAMOND_TIP * 2.0, 50.0) && near(point(&diamond, 2), 100.0 - DIAMOND_TIP * 2.0 - 12.0, 50.0) && near(point(&diamond, 1), 100.0 - DIAMOND_TIP * 2.0 - 6.0, 56.0));
    assert!((diamond.shorten - (12.0 + DIAMOND_TIP * 2.0)).abs() < 1.0e-9);
    let thin = at("diamondThin", false);
    assert!(near(point(&thin, 1), 100.0 - 0.9862 * 2.0 - 6.0, 50.0 + 12.0 / 3.4) && (thin.shorten - (12.0 + 0.9862 * 2.0)).abs() < 1.0e-9);
}

// spec: DIO-083, DIO-061, DIO-075
#[test]
fn dio_083_the_er_heads_have_their_marks() {
    let count = |name: &str| heads::make(name, true, pt(0.0, 0.0), pt(1.0, 0.0), 6.0, 1.0).map(|h| (h.paths.len(), h.paths.iter().filter(|p| p.surface).count()));
    assert_eq!(count("ERone"), Some((1, 0)));
    assert_eq!(count("ERmandOne"), Some((2, 0)));
    assert_eq!(count("ERmany"), Some((3, 0)));
    assert_eq!(count("ERoneToMany"), Some((4, 0)));
    assert_eq!(count("ERzeroToOne"), Some((2, 1)));
    assert_eq!(count("ERzeroToMany"), Some((4, 1)));
}

// spec: DIO-083, DIO-061, DIO-075
#[test]
fn dio_083_an_edge_has_its_own_heads_as_paths_and_none_of_the_hosts() {
    let cells = format!("{}{}{}", shape("a", "", 0.0, 0.0, 50.0, 50.0), shape("b", "", 200.0, 0.0, 50.0, 50.0), edge("e", "endArrow=block;endFill=0;startArrow=oval;endSize=10;", "a", "b", "", ""));
    let r = render(&cells);
    let e = item(&r, "e");
    assert_eq!(e.kind, ItemKind::Edge);
    assert_eq!(e.paths.len(), 3, "the line, the end head and the start head");
    let ends = e.edge.as_ref().unwrap();
    assert!(ends.start_head.is_none() && ends.end_head.is_none());
    let line = line_of(&r, "e");
    // the line is pulled back at the end by L + 1.118 (size 10 and the stroke width make 11) and at the start by the radius of the oval (3)
    assert!(near(line[1], 200.0 - 11.0 - 1.118, 25.0) && near(line[0], 53.0, 25.0), "{line:?}");
    assert!(matches!(e.paths[2].cmds[0], PathCmd::Move(x, y) if (x - 198.882).abs() < 1.0e-9 && y == 25.0), "the tip of the end head is 1.118 behind the end point: {:?}", e.paths[2].cmds[0]);
    assert!(e.paths[2].fill.is_none(), "a hollow head is not filled");
    assert!(e.paths[1].fill.is_some(), "a filled head (the start) takes the paint of the line");
}

// spec: DIO-081, DIO-061
#[test]
fn dio_081_the_source_and_the_target_are_named_when_they_are_on_the_page() {
    let hidden = "<mxCell id=\"c\" value=\"\" style=\"\" vertex=\"1\" parent=\"1\" visible=\"0\"><mxGeometry x=\"300\" y=\"0\" width=\"50\" height=\"50\" as=\"geometry\"/></mxCell>";
    let cells = format!("{}{}{}{}{}", shape("a", "", 0.0, 0.0, 50.0, 50.0), shape("b", "", 100.0, 0.0, 50.0, 50.0), hidden, edge("e", "", "a", "b", "", ""), edge("f", "", "a", "c", "", ""));
    let r = render(&cells);
    let e = item(&r, "e").edge.as_ref().unwrap();
    assert_eq!((e.from.as_ref().unwrap().item.as_str(), e.to.as_ref().unwrap().item.as_str()), ("a", "b"));
    let f = item(&r, "f").edge.as_ref().unwrap();
    assert!(f.from.is_some() && f.to.is_none(), "a hidden shape is not an end on the page");
}

// spec: DIO-081, DIO-061
#[test]
fn dio_081_a_floating_end_leaves_each_perimeter_where_the_line_from_the_centre_crosses_it() {
    // a rectangle
    let rect = terminal([0.0, 0.0, 100.0, 50.0], "");
    assert!(near(rect.edge_point(pt(300.0, 25.0)), 100.0, 25.0));
    let diagonal = rect.edge_point(pt(150.0, 100.0));
    assert!(near(diagonal, 50.0 + 100.0 / 3.0, 50.0), "{diagonal:?}");
    // an ellipse
    let ellipse = terminal([0.0, 0.0, 100.0, 100.0], "ellipse;");
    assert!(near(ellipse.edge_point(pt(250.0, 50.0)), 100.0, 50.0));
    let half = 50.0 * std::f64::consts::FRAC_1_SQRT_2;
    assert!(near(ellipse.edge_point(pt(150.0, 150.0)), 50.0 + half, 50.0 + half));
    // a rhombus
    let rhombus = terminal([0.0, 0.0, 100.0, 100.0], "rhombus;");
    assert!(near(rhombus.edge_point(pt(300.0, 50.0)), 100.0, 50.0));
    assert!(near(rhombus.edge_point(pt(150.0, 150.0)), 75.0, 75.0));
    // a triangle that points east, and one turned to the north
    let triangle = terminal([0.0, 0.0, 100.0, 100.0], "triangle;");
    assert!(near(triangle.edge_point(pt(300.0, 50.0)), 100.0, 50.0));
    assert!(near(triangle.edge_point(pt(-200.0, 50.0)), 0.0, 50.0));
    let north = terminal([0.0, 0.0, 100.0, 100.0], "triangle;direction=north;");
    assert!(near(north.edge_point(pt(50.0, -100.0)), 50.0, 0.0));
    // a hexagon and a parallelogram
    let hexagon = terminal([0.0, 0.0, 100.0, 100.0], "hexagon;");
    assert!(near(hexagon.edge_point(pt(300.0, 50.0)), 100.0, 50.0));
    assert!(near(hexagon.edge_point(pt(50.0, -100.0)), 50.0, 0.0));
    let parallelogram = terminal([0.0, 0.0, 100.0, 100.0], "shape=parallelogram;");
    assert!(near(parallelogram.edge_point(pt(300.0, 50.0)), 90.0, 50.0));
}

// spec: DIO-081, DIO-061
#[test]
fn dio_081_rotation_perimeter_spacing_and_a_box_with_no_size_are_honoured() {
    let turned = terminal([0.0, 0.0, 100.0, 50.0], "rotation=90;");
    assert!(near(turned.edge_point(pt(50.0, 200.0)), 50.0, 75.0), "{:?}", turned.edge_point(pt(50.0, 200.0)));
    let rotated_ellipse = terminal([0.0, 0.0, 100.0, 50.0], "ellipse;rotation=90;");
    assert!(near(rotated_ellipse.edge_point(pt(50.0, 200.0)), 50.0, 75.0));
    for rect in [[0.0, 0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 40.0], [0.0, 0.0, 40.0, 0.0]] {
        for style in ["", "ellipse;", "rhombus;", "hexagon;"] {
            let p = terminal(rect, style).edge_point(pt(100.0, 100.0));
            assert!(p.x.is_finite() && p.y.is_finite(), "{rect:?} {style}");
        }
    }
    let spaced = terminal([0.0, 0.0, 100.0, 50.0], "perimeterSpacing=10;");
    let source = EndInput { terminal: Some(&spaced), free: None, prefix: "exit", spacing: 5.0 };
    let target = EndInput { terminal: None, free: Some(pt(300.0, 25.0)), prefix: "entry", spacing: 0.0 };
    let (s, t) = super::edge::ends::resolve(&Style::parse(""), &source, &target, &[]).unwrap();
    assert!(near(s.p, 115.0, 25.0), "the spacing of the shape and the spacing of the edge add up: {:?}", s.p);
    assert_eq!(s.side, Some(Side::East));
    assert_eq!((t.p, t.side), (pt(300.0, 25.0), None));
    let none = EndInput { terminal: None, free: None, prefix: "entry", spacing: 0.0 };
    assert!(super::edge::ends::resolve(&Style::parse(""), &source, &none, &[]).is_none(), "an end with neither is dangling");
}

// spec: DIO-081, DIO-061
#[test]
fn dio_081_exit_and_entry_points_put_the_end_at_the_named_point_of_the_shape() {
    let cells = format!("{}{}{}", shape("a", "", 0.0, 0.0, 100.0, 50.0), shape("b", "rotation=180;", 200.0, 100.0, 100.0, 50.0), edge("e", "exitX=0.5;exitY=1;exitDy=4;entryX=0;entryY=0.5;endArrow=none;", "a", "b", "", ""));
    let r = render(&cells);
    let line = line_of(&r, "e");
    assert!(near(line[0], 50.0, 50.0), "projected on the perimeter, the 4 pixels are gone: {line:?}");
    assert!(near(*line.last().unwrap(), 300.0, 125.0), "the entry point is turned with the shape: {line:?}");
    let loose = format!("{}{}{}", shape("a", "", 0.0, 0.0, 100.0, 50.0), shape("b", "", 200.0, 100.0, 100.0, 50.0), edge("e", "exitX=0.5;exitY=1;exitDy=4;exitPerimeter=0;endArrow=none;", "a", "b", "", ""));
    assert!(near(line_of(&render(&loose), "e")[0], 50.0, 54.0), "exitPerimeter=0 keeps the point where it is");
}

fn end(x: f64, y: f64, side: Option<Side>) -> End {
    End { p: pt(x, y), side }
}

/// Whether the point is on one of the segments of the route.
fn on_route(route: &[Point], p: Point) -> bool {
    route.windows(2).any(|w| {
        let cross = (w[1].x - w[0].x) * (p.y - w[0].y) - (w[1].y - w[0].y) * (p.x - w[0].x);
        cross.abs() < 1.0e-6 && (w[0].x.min(w[1].x) - 1.0e-6..=w[0].x.max(w[1].x) + 1.0e-6).contains(&p.x) && (w[0].y.min(w[1].y) - 1.0e-6..=w[0].y.max(w[1].y) + 1.0e-6).contains(&p.y)
    })
}

fn axis_aligned(points: &[Point]) -> bool {
    points.windows(2).all(|w| (w[0].x - w[1].x).abs() < 1.0e-9 || (w[0].y - w[1].y).abs() < 1.0e-9)
}

// spec: DIO-082, DIO-061
#[test]
fn dio_082_a_straight_edge_goes_through_its_waypoints() {
    let s = end(0.0, 0.0, None);
    let t = end(100.0, 50.0, None);
    assert_eq!(route::route(Kind::Straight, &s, &t, &[], 30.0), vec![s.p, t.p]);
    let via = [pt(10.0, 40.0), pt(60.0, -5.0)];
    assert_eq!(route::route(Kind::Straight, &s, &t, &via, 30.0), vec![s.p, via[0], via[1], t.p]);
}

// spec: DIO-082, DIO-061
#[test]
fn dio_082_an_orthogonal_edge_with_no_waypoints_turns_at_right_angles_by_the_sides_of_its_ends() {
    // facing sides: a Z
    let z = route::route(Kind::Orthogonal, &end(100.0, 25.0, Some(Side::East)), &end(200.0, 125.0, Some(Side::West)), &[], 30.0);
    assert_eq!(z, vec![pt(100.0, 25.0), pt(150.0, 25.0), pt(150.0, 125.0), pt(200.0, 125.0)]);
    // the target is behind the source: a C round the shapes
    let c = route::route(Kind::Orthogonal, &end(100.0, 25.0, Some(Side::East)), &end(0.0, 125.0, Some(Side::West)), &[], 30.0);
    assert!(axis_aligned(&c) && c.len() == 6 && c[1].x > 100.0 && c[4].x < 0.0, "{c:?}");
    // both on the east side: a U
    let u = route::route(Kind::Orthogonal, &end(100.0, 25.0, Some(Side::East)), &end(100.0, 125.0, Some(Side::East)), &[], 30.0);
    assert!(axis_aligned(&u) && u.len() == 4 && u[1].x > 100.0, "{u:?}");
    // a vertical Z, and an L
    let v = route::route(Kind::Orthogonal, &end(50.0, 50.0, Some(Side::South)), &end(150.0, 150.0, Some(Side::North)), &[], 30.0);
    assert_eq!(v, vec![pt(50.0, 50.0), pt(50.0, 100.0), pt(150.0, 100.0), pt(150.0, 150.0)]);
    let l = route::route(Kind::Orthogonal, &end(100.0, 25.0, Some(Side::East)), &end(200.0, 125.0, Some(Side::North)), &[], 30.0);
    assert_eq!(l, vec![pt(100.0, 25.0), pt(200.0, 25.0), pt(200.0, 125.0)]);
    // no sides: by the larger distance
    let free = route::route(Kind::Orthogonal, &end(0.0, 0.0, None), &end(100.0, 40.0, None), &[], 30.0);
    assert_eq!(free, vec![pt(0.0, 0.0), pt(50.0, 0.0), pt(50.0, 40.0), pt(100.0, 40.0)]);
    // the same height: a straight line
    assert_eq!(route::route(Kind::Orthogonal, &end(0.0, 10.0, None), &end(100.0, 10.0, None), &[], 30.0), vec![pt(0.0, 10.0), pt(100.0, 10.0)]);
}

// spec: DIO-082, DIO-061
#[test]
fn dio_082_an_orthogonal_edge_with_waypoints_passes_through_them_in_right_angles() {
    let s = end(0.0, 0.0, Some(Side::East));
    let t = end(200.0, 100.0, Some(Side::West));
    let via = [pt(100.0, 60.0)];
    let r = route::route(Kind::Orthogonal, &s, &t, &via, 30.0);
    assert!(axis_aligned(&r), "{r:?}");
    assert!(on_route(&r, via[0]) && r[0] == s.p && *r.last().unwrap() == t.p, "{r:?}");
    let last = r[r.len() - 1];
    let before = r[r.len() - 2];
    assert!((last.y - before.y).abs() < 1.0e-9, "the last segment enters the west side horizontally: {r:?}");
    let many = route::route(Kind::Segment, &s, &t, &[pt(50.0, 20.0), pt(120.0, 80.0), pt(150.0, 10.0)], 30.0);
    assert!(axis_aligned(&many) && many[0] == s.p && *many.last().unwrap() == t.p, "{many:?}");
}

// spec: DIO-082, DIO-061
#[test]
fn dio_082_elbow_entity_relation_and_segment_routes() {
    let s = end(0.0, 0.0, None);
    let t = end(100.0, 60.0, None);
    assert_eq!(route::route(Kind::Elbow { vertical: false }, &s, &t, &[], 30.0), vec![pt(0.0, 0.0), pt(50.0, 0.0), pt(50.0, 60.0), pt(100.0, 60.0)]);
    assert_eq!(route::route(Kind::Elbow { vertical: true }, &s, &t, &[], 30.0), vec![pt(0.0, 0.0), pt(0.0, 30.0), pt(100.0, 30.0), pt(100.0, 60.0)]);
    assert_eq!(route::route(Kind::Elbow { vertical: false }, &s, &t, &[pt(20.0, 5.0)], 30.0), vec![pt(0.0, 0.0), pt(20.0, 0.0), pt(20.0, 60.0), pt(100.0, 60.0)]);
    assert_eq!(route::route(Kind::EntityRelation, &s, &t, &[], 30.0), vec![pt(0.0, 0.0), pt(30.0, 0.0), pt(70.0, 60.0), pt(100.0, 60.0)]);
    assert_eq!(route::route(Kind::EntityRelation, &t, &s, &[], 30.0)[1], pt(70.0, 60.0), "to the left when the target is on the left");
    assert_eq!(route::route(Kind::Segment, &s, &t, &[], 30.0).len(), 4, "with no waypoint a segment edge is an elbow");
    let styled = |text: &str| route::kind_of(&Style::parse(text));
    assert_eq!(styled("edgeStyle=orthogonalEdgeStyle;"), Kind::Orthogonal);
    assert_eq!(styled("edgeStyle=elbowEdgeStyle;elbow=vertical;"), Kind::Elbow { vertical: true });
    assert_eq!(styled("edgeStyle=entityRelationEdgeStyle;"), Kind::EntityRelation);
    assert_eq!(styled("edgeStyle=segmentEdgeStyle;"), Kind::Segment);
    assert_eq!(styled(""), Kind::Straight);
    assert_eq!(styled("edgeStyle=somethingElse;"), Kind::Straight);
}

// spec: DIO-082, DIO-061
#[test]
fn dio_082_a_loop_leaves_the_right_side_and_comes_back_into_the_top() {
    let cells = format!("{}{}", shape("a", "", 100.0, 100.0, 100.0, 50.0), edge("e", "edgeStyle=orthogonalEdgeStyle;endArrow=none;", "a", "a", "", ""));
    let r = render(&cells);
    let line = line_of(&r, "e");
    assert_eq!(line.len(), 5, "{line:?}");
    assert!(near(line[0], 200.0, 115.0) && near(line[4], 170.0, 100.0), "{line:?}");
    assert!(line.iter().all(|p| p.x >= 100.0 && p.y <= 150.0));
    let ends = item(&r, "e").edge.as_ref().unwrap();
    assert_eq!(ends.from, ends.to);
}

// spec: DIO-082, DIO-061
#[test]
fn dio_082_rounded_corners_and_curves_are_made_from_the_route() {
    let points = [pt(0.0, 0.0), pt(100.0, 0.0), pt(100.0, 100.0)];
    let plain = route::line_cmds(&points, None, false);
    assert_eq!(plain, vec![PathCmd::Move(0.0, 0.0), PathCmd::Line(100.0, 0.0), PathCmd::Line(100.0, 100.0)]);
    let rounded = route::line_cmds(&points, Some(20.0), false);
    assert_eq!(rounded, vec![PathCmd::Move(0.0, 0.0), PathCmd::Line(80.0, 0.0), PathCmd::Quad(100.0, 0.0, 100.0, 20.0), PathCmd::Line(100.0, 100.0)]);
    let tight = route::line_cmds(&[pt(0.0, 0.0), pt(10.0, 0.0), pt(10.0, 10.0)], Some(20.0), false);
    assert_eq!(tight[1], PathCmd::Line(5.0, 0.0), "the radius is held to half the shorter side");
    let curved = route::line_cmds(&points, None, true);
    assert_eq!(curved.len(), 3);
    assert!(curved[1..].iter().all(|c| matches!(c, PathCmd::Cubic(..))));
    assert_eq!(route::line_cmds(&points[..2], None, true).len(), 2, "two points are a straight line");
    assert!(route::line_cmds(&[], Some(5.0), true).is_empty());
    assert_eq!(route::line_cmds(&[pt(1.0, 2.0)], None, false), vec![PathCmd::Move(1.0, 2.0)]);
    let cells = format!("{}{}{}", shape("a", "", 0.0, 0.0, 50.0, 50.0), shape("b", "", 200.0, 100.0, 50.0, 50.0), edge("e", "edgeStyle=orthogonalEdgeStyle;rounded=1;endArrow=none;", "a", "b", "", ""));
    assert!(item(&render(&cells), "e").paths[0].cmds.iter().any(|c| matches!(c, PathCmd::Quad(..))));
    let curvy = format!("{}{}{}", shape("a", "", 0.0, 0.0, 50.0, 50.0), shape("b", "", 200.0, 100.0, 50.0, 50.0), edge("e", "edgeStyle=orthogonalEdgeStyle;curved=1;endArrow=none;", "a", "b", "", ""));
    assert!(item(&render(&curvy), "e").paths[0].cmds.iter().any(|c| matches!(c, PathCmd::Cubic(..))));
}

fn labelled_edge(id: &str, label_geometry: &str) -> String {
    format!(
        "<mxCell id=\"{id}\" value=\"L\" style=\"endArrow=none;\" edge=\"1\" parent=\"1\"><mxGeometry relative=\"1\" {label_geometry} as=\"geometry\"><mxPoint x=\"0\" y=\"0\" as=\"sourcePoint\"/><mxPoint x=\"100\" y=\"0\" as=\"targetPoint\"/><mxPoint x=\"4\" y=\"10\" as=\"offset\"/></mxGeometry></mxCell>"
    )
}

// spec: DIO-084, DIO-061
#[test]
fn dio_084_the_label_of_an_edge_is_at_minus_one_zero_and_one_along_the_edge_plus_the_offset() {
    let r = render(&format!("{}{}{}", labelled_edge("s", "x=\"-1\""), labelled_edge("m", ""), labelled_edge("t", "x=\"1\"")));
    let at = |id: &str| {
        let text = &item(&r, id).texts[0];
        assert_eq!((text.rect[2], text.rect[3]), (0.0, 0.0), "the text is centred on a point");
        (text.rect[0], text.rect[1])
    };
    assert_eq!(at("s"), (4.0, 10.0));
    assert_eq!(at("m"), (54.0, 10.0));
    assert_eq!(at("t"), (104.0, 10.0));
    let across = render(&labelled_edge("a", "x=\"0\" y=\"-20\""));
    assert_eq!(across.page.items[0].texts[0].rect[1], 30.0, "y is the distance across (up on an edge that goes right), plus the offset, which is not turned");
    assert_eq!(item(&r, "m").texts[0].runs[0].size, 11.0, "the text of an edge is 11");
}

// spec: DIO-084, DIO-061
#[test]
fn dio_084_a_vertex_that_is_a_relative_child_of_an_edge_is_a_label_on_it() {
    let child =
        "<mxCell id=\"lab\" value=\"mid\" style=\"text;\" vertex=\"1\" parent=\"e\"><mxGeometry x=\"0.5\" y=\"0\" width=\"20\" height=\"10\" relative=\"1\" as=\"geometry\"><mxPoint x=\"0\" y=\"-6\" as=\"offset\"/></mxGeometry></mxCell>";
    let r = render(&format!("{}{}", labelled_edge("e", ""), child));
    // x 0.5 is three quarters along the edge: 75; the TOP LEFT of the child is there, plus the offset
    assert!(close(item(&r, "lab").bounds, [75.0, -6.0, 20.0, 10.0]), "{:?}", item(&r, "lab").bounds);
    assert_eq!(item(&r, "lab").parent.as_deref(), Some("e"));
    let ids: Vec<&str> = r.page.items.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(ids, ["e", "lab"]);
}

// spec: DIO-084, DIO-061
#[test]
fn dio_084_a_child_with_no_size_is_a_point_and_a_label_that_is_not_relative_is_in_the_middle_of_the_ends() {
    let child = "<mxCell id=\"lab\" value=\"mid\" style=\"\" vertex=\"1\" parent=\"e\"><mxGeometry x=\"-1\" relative=\"1\" as=\"geometry\"/></mxCell>";
    let r = render(&format!("{}{}", labelled_edge("e", ""), child));
    assert_eq!(item(&r, "lab").bounds, [0.0, 0.0, 0.0, 0.0]);
    let bent = "<mxCell id=\"n\" value=\"L\" style=\"endArrow=none;\" edge=\"1\" parent=\"1\"><mxGeometry as=\"geometry\"><mxPoint x=\"0\" y=\"0\" as=\"sourcePoint\"/><mxPoint x=\"100\" y=\"0\" as=\"targetPoint\"/><Array as=\"points\"><mxPoint x=\"50\" y=\"50\"/></Array><mxPoint x=\"3\" y=\"4\" as=\"offset\"/></mxGeometry></mxCell>";
    assert_eq!(item(&render(bent), "n").texts[0].rect, [53.0, 4.0, 0.0, 0.0], "the middle of the first and the last point, not of the length");
}

// spec: DIO-081, DIO-061
#[test]
fn dio_081_an_edge_with_an_end_that_is_nowhere_is_left_out_with_a_note_and_so_are_its_labels() {
    let child = "<mxCell id=\"lab\" value=\"mid\" style=\"\" vertex=\"1\" parent=\"d\"><mxGeometry relative=\"1\" width=\"4\" height=\"4\" as=\"geometry\"/></mxCell>";
    let cells = format!("{}{}{}{}", shape("a", "", 0.0, 0.0, 50.0, 50.0), edge("d", "", "a", "", "", ""), child, edge("ok", "", "a", "", "", "<mxPoint x=\"200\" y=\"0\" as=\"targetPoint\"/>"));
    let r = render(&cells);
    let ids: Vec<&str> = r.page.items.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(ids, ["a", "ok"]);
    assert!(r.notes.iter().any(|n| n.starts_with("1 connector with an end that is attached to nothing")), "{:?}", r.notes);
}

/// The points of the line of an edge between two boxes, no head.
fn between(a: &str, b: &str, edge_style: &str, extra: &str) -> Vec<Point> {
    let cells = format!("{}{}{}", shape("a", a, 0.0, 0.0, 100.0, 50.0), shape("b", b, 200.0, 100.0, 100.0, 50.0), edge("e", &format!("{edge_style}endArrow=none;"), "a", "b", "", extra));
    line_of(&render(&cells), "e")
}

// spec: DIO-081, DIO-061
#[test]
fn dio_081_a_right_angled_edge_between_boxes_that_are_offset_starts_in_the_middle_of_the_facing_sides() {
    let r = between("", "", "edgeStyle=orthogonalEdgeStyle;", "");
    assert_eq!(r, vec![pt(100.0, 25.0), pt(150.0, 25.0), pt(150.0, 125.0), pt(200.0, 125.0)]);
    let vertical = format!("{}{}{}", shape("a", "", 0.0, 0.0, 100.0, 50.0), shape("b", "", 30.0, 200.0, 100.0, 50.0), edge("e", "edgeStyle=orthogonalEdgeStyle;endArrow=none;", "a", "b", "", ""));
    let line = line_of(&render(&vertical), "e");
    assert!(near(line[0], 65.0, 50.0) && near(*line.last().unwrap(), 65.0, 200.0), "the larger gap is vertical, the boxes overlap along x: {line:?}");
}

// spec: DIO-081, DIO-061
#[test]
fn dio_081_boxes_that_overlap_along_the_other_axis_get_one_straight_line_through_the_middle_of_the_overlap() {
    let cells = format!("{}{}{}", shape("a", "", 0.0, 0.0, 100.0, 50.0), shape("b", "", 200.0, 25.0, 100.0, 50.0), edge("e", "edgeStyle=orthogonalEdgeStyle;endArrow=none;", "a", "b", "", ""));
    assert_eq!(line_of(&render(&cells), "e"), vec![pt(100.0, 37.5), pt(200.0, 37.5)]);
    let fixed = format!("{}{}{}", shape("a", "", 0.0, 0.0, 100.0, 50.0), shape("b", "", 200.0, 25.0, 100.0, 50.0), edge("e", "edgeStyle=orthogonalEdgeStyle;exitX=1;exitY=0.2;endArrow=none;", "a", "b", "", ""));
    let line = line_of(&render(&fixed), "e");
    assert!(near(line[0], 100.0, 10.0) && (line.last().unwrap().x - 200.0).abs() < 1.0e-9, "one fixed end: the other leaves the facing side: {line:?}");
}

// spec: DIO-081, DIO-061
#[test]
fn dio_081_a_waypoint_level_with_the_box_gives_a_sideways_end_and_an_ellipse_is_met_where_the_line_crosses_it() {
    let cells = format!(
        "{}{}{}",
        shape("a", "", 0.0, 0.0, 100.0, 50.0),
        shape("b", "", 300.0, 200.0, 100.0, 50.0),
        edge("e", "edgeStyle=orthogonalEdgeStyle;endArrow=none;", "a", "b", "", "<Array as=\"points\"><mxPoint x=\"150\" y=\"10\"/></Array>")
    );
    assert!(near(line_of(&render(&cells), "e")[0], 100.0, 10.0), "level with the box: straight sideways at the height of the waypoint");
    let (ellipse, other) = (terminal([0.0, 0.0, 100.0, 100.0], "ellipse;"), terminal([300.0, 0.0, 100.0, 100.0], ""));
    let style = Style::parse("edgeStyle=orthogonalEdgeStyle;");
    let ends = |via: &[Point]| {
        let s = EndInput { terminal: Some(&ellipse), free: None, prefix: "exit", spacing: 0.0 };
        let t = EndInput { terminal: Some(&other), free: None, prefix: "entry", spacing: 0.0 };
        super::edge::ends::resolve(&style, &s, &t, via).unwrap().0.p
    };
    assert!(near(ends(&[pt(50.0, -100.0)]), 50.0, 0.0), "straight up at its x");
    assert!(near(ends(&[pt(80.0, 300.0)]), 80.0, 90.0), "down to the ellipse at x 80");
    assert!(near(ends(&[pt(-50.0, 50.0)]), 0.0, 50.0), "sideways at its y");
    assert!(near(ends(&[]), 100.0, 50.0), "the boxes overlap along y: the middle of the overlap");
}

// spec: DIO-081, DIO-061
#[test]
fn dio_081_one_fixed_and_one_floating_end_and_the_entity_relation_edge() {
    let (a, b) = (terminal([0.0, 0.0, 100.0, 50.0], ""), terminal([200.0, 0.0, 100.0, 100.0], ""));
    let style = Style::parse("edgeStyle=orthogonalEdgeStyle;exitX=1;exitY=0.25;");
    let s = EndInput { terminal: Some(&a), free: None, prefix: "exit", spacing: 0.0 };
    let t = EndInput { terminal: Some(&b), free: None, prefix: "entry", spacing: 0.0 };
    let (start, end) = super::edge::ends::resolve(&style, &s, &t, &[]).unwrap();
    assert!(near(start.p, 100.0, 12.5) && near(end.p, 200.0, 12.5), "the floating end is the projection of the fixed point: {end:?}");
    let entity = format!("{}{}{}", shape("a", "", 0.0, 0.0, 100.0, 50.0), shape("b", "", 200.0, 100.0, 100.0, 50.0), edge("e", "edgeStyle=entityRelationEdgeStyle;endArrow=none;", "a", "b", "", ""));
    assert_eq!(line_of(&render(&entity), "e"), vec![pt(100.0, 25.0), pt(130.0, 25.0), pt(170.0, 125.0), pt(200.0, 125.0)]);
}

// spec: DIO-081, DIO-061
#[test]
fn dio_081_an_exit_point_is_projected_on_the_perimeter_turned_with_direction_and_mirrored_by_flips() {
    let ellipse = terminal([0.0, 0.0, 100.0, 100.0], "ellipse;");
    let p = ellipse.constraint(0.85, 0.85, 0.0, 0.0, true, true);
    assert!((((p.x - 50.0) / 50.0).powi(2) + ((p.y - 50.0) / 50.0).powi(2) - 1.0).abs() < 1.0e-9, "on the ellipse: {p:?}");
    assert!(near(ellipse.constraint(0.85, 0.85, 0.0, 0.0, false, true), 85.0, 85.0));
    assert!(near(ellipse.constraint(0.5, 0.5, 0.0, 0.0, true, true), 50.0, 50.0), "a point in the centre stays");
    let south = terminal([0.0, 0.0, 100.0, 50.0], "direction=south;");
    assert!(near(south.constraint(1.0, 0.5, 0.0, 0.0, true, true), 50.0, 50.0), "the east of the shape's own axes is the south");
    assert!(near(south.constraint(1.0, 0.5, 10.0, 0.0, false, true), 50.0, 60.0), "the pixels turn too");
    assert!(near(south.constraint(1.0, 0.5, 0.0, 0.0, true, false), 100.0, 25.0), "anchorPointDirection=0 leaves the turn out");
    let flipped = terminal([0.0, 0.0, 100.0, 50.0], "flipH=1;");
    assert!(near(flipped.constraint(0.75, 0.5, 0.0, 0.0, false, true), 25.0, 25.0));
}

// spec: DIO-081, DIO-061
#[test]
fn dio_081_a_lifeline_is_met_on_its_centre_line_at_the_height_of_the_next_point() {
    let lifeline = terminal([100.0, 60.0, 100.0, 260.0], "shape=umlLifeline;size=40;");
    assert!(near(lifeline.edge_point(pt(500.0, 150.0)), 150.0, 150.0));
    assert!(near(lifeline.edge_point(pt(-50.0, 70.0)), 150.0, 100.0), "not above the end of its box");
    assert!(near(lifeline.edge_point(pt(500.0, 900.0)), 150.0, 320.0), "not under its bottom");
    let by_key = terminal([100.0, 60.0, 100.0, 260.0], "perimeter=lifelinePerimeter;");
    assert!(near(by_key.edge_point(pt(500.0, 150.0)), 150.0, 150.0));
}

fn ends_of(style: &str, a: &Terminal, b: &Terminal, via: &[Point]) -> (End, End) {
    let s = EndInput { terminal: Some(a), free: None, prefix: "exit", spacing: 0.0 };
    let t = EndInput { terminal: Some(b), free: None, prefix: "entry", spacing: 0.0 };
    super::edge::ends::resolve(&Style::parse(style), &s, &t, via).unwrap()
}

// spec: DIO-081, DIO-061
#[test]
fn dio_081_a_point_that_is_neither_within_the_width_nor_the_height_gets_the_middle_of_the_facing_side() {
    let a = terminal([0.0, 0.0, 100.0, 50.0], "");
    // one end fixed, the other floating, boxes offset diagonally
    let b = terminal([200.0, 100.0, 100.0, 50.0], "");
    let (s, t) = ends_of("edgeStyle=orthogonalEdgeStyle;exitX=1;exitY=0.5;", &a, &b, &[]);
    assert!(near(s.p, 100.0, 25.0) && near(t.p, 200.0, 125.0) && t.side == Some(Side::West), "{s:?} {t:?}");
    // a diagonal waypoint
    let (s, _) = ends_of("edgeStyle=orthogonalEdgeStyle;", &a, &b, &[pt(300.0, 200.0)]);
    assert!(near(s.p, 100.0, 25.0) && s.side == Some(Side::East), "{s:?}");
    let (s, _) = ends_of("edgeStyle=orthogonalEdgeStyle;", &a, &b, &[pt(30.0, 400.0)]);
    assert!(near(s.p, 30.0, 50.0) && s.side == Some(Side::South), "within the width: straight down: {s:?}");
    // a free point
    let from_a = EndInput { terminal: Some(&a), free: None, prefix: "exit", spacing: 0.0 };
    let free = EndInput { terminal: None, free: Some(pt(300.0, 200.0)), prefix: "entry", spacing: 0.0 };
    let (s, t) = super::edge::ends::resolve(&Style::parse("edgeStyle=orthogonalEdgeStyle;"), &from_a, &free, &[]).unwrap();
    assert!(near(s.p, 100.0, 25.0) && t.p == pt(300.0, 200.0));
}

// spec: DIO-081, DIO-061
#[test]
fn dio_081_the_side_of_a_right_angled_end_is_the_axis_it_was_found_on_and_the_spacing_keeps_the_line_straight() {
    let a = terminal([0.0, 0.0, 100.0, 100.0], "ellipse;");
    let b = terminal([150.0, 30.0, 100.0, 100.0], "ellipse;");
    let (s, t) = ends_of("edgeStyle=orthogonalEdgeStyle;", &a, &b, &[]);
    assert!((s.p.y - 65.0).abs() < 1.0e-9 && (t.p.y - 65.0).abs() < 1.0e-9, "the middle of the overlap: {s:?} {t:?}");
    assert_eq!((s.side, t.side), (Some(Side::East), Some(Side::West)));
    assert_eq!(route::route(Kind::Orthogonal, &s, &t, &[], 30.0).len(), 2, "one straight line");
    let (a_in, b_in) = (EndInput { terminal: Some(&a), free: None, prefix: "exit", spacing: 5.0 }, EndInput { terminal: Some(&b), free: None, prefix: "entry", spacing: 5.0 });
    let (s2, t2) = super::edge::ends::resolve(&Style::parse("edgeStyle=orthogonalEdgeStyle;"), &a_in, &b_in, &[]).unwrap();
    assert!((s2.p.y - 65.0).abs() < 1.0e-9 && (t2.p.y - 65.0).abs() < 1.0e-9 && (s2.p.x - s.p.x - 5.0).abs() < 1.0e-9 && (t.p.x - t2.p.x - 5.0).abs() < 1.0e-9, "{s2:?} {t2:?}");
}

// spec: DIO-081, DIO-061
#[test]
fn dio_081_a_message_between_two_lifelines_leaves_sideways_also_with_a_fixed_end() {
    let a = terminal([100.0, 60.0, 100.0, 260.0], "shape=umlLifeline;");
    let b = terminal([300.0, 60.0, 100.0, 260.0], "shape=umlLifeline;");
    let (s, t) = ends_of("edgeStyle=orthogonalEdgeStyle;", &a, &b, &[]);
    assert_eq!((s.side, t.side), (Some(Side::East), Some(Side::West)));
    assert_eq!(route::route(Kind::Orthogonal, &s, &t, &[], 30.0), vec![s.p, t.p], "one straight horizontal line");
    assert!((s.p.y - t.p.y).abs() < 1.0e-9);
    let (s, _) = ends_of("edgeStyle=orthogonalEdgeStyle;exitX=0.5;exitY=0.5;", &a, &b, &[]);
    assert_eq!(s.side, Some(Side::East), "a fixed end too");
    let (_, t) = ends_of("edgeStyle=orthogonalEdgeStyle;", &a, &b, &[pt(500.0, 150.0)]);
    assert_eq!(t.side, Some(Side::East), "by where the next point is");
}
