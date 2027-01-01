//! The rules of arranging and tidying (DRAW-037, DRAW-038) on made-up nodes and lines. (A child module of `diagram_canvas::arrange`.)

use super::*;
use eframe::egui::Vec2;

fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, h))
}

fn p(x: f32, y: f32) -> Pos2 {
    Pos2::new(x, y)
}

/// A made-up diagram: a device (body as its box) and two boxes.
struct Made {
    nodes: Vec<(String, Rect)>,
    bodies: Vec<Option<Rect>>,
    ports: Vec<Vec<usize>>,
    edges: Vec<(usize, usize)>,
    on: Vec<[Option<usize>; 2]>,
}

impl Made {
    fn new(places: &[(f32, f32)], device: bool, edges: &[(usize, usize)]) -> Made {
        let nodes: Vec<(String, Rect)> = places.iter().map(|&(x, y)| ("rectangle".to_string(), rect(x, y, 100.0, 60.0))).collect();
        let mut bodies = vec![None; nodes.len()];
        bodies[0] = device.then(|| nodes[0].1);
        let ports = vec![Vec::new(); nodes.len()];
        Made { nodes, bodies, ports, edges: edges.to_vec(), on: vec![[None, None]; edges.len()] }
    }

    fn graph(&self) -> Graph<'_> {
        Graph { nodes: &self.nodes, bodies: &self.bodies, ports: &self.ports, edges: &self.edges, on: &self.on }
    }

    fn places(&self) -> Vec<Rect> {
        self.nodes.iter().map(|n| n.1).collect()
    }
}

fn drawn(lines: &[(Pos2, Pos2)]) -> Drawn {
    Drawn { lines: lines.to_vec(), ports: Vec::new() }
}

/// A line that runs through the body of the device at its start.
fn through(body: Rect) -> (Pos2, Pos2) {
    (body.center() - Vec2::new(80.0, 0.0), body.center() + Vec2::new(80.0, 0.0))
}

/// A line clear of everything, `length` long.
fn clear(length: f32) -> (Pos2, Pos2) {
    (p(5000.0, 5000.0), p(5000.0 + length, 5000.0))
}

// spec: DRAW-038, SHAPE-100
#[test]
fn draw_038_a_line_through_its_own_device_or_over_another_port_of_it_counts() {
    let mut made = Made::new(&[(0.0, 0.0), (300.0, 0.0)], true, &[(0, 1)]);
    let rects = made.places();
    assert_eq!(score(&made.graph(), &rects, &drawn(&[(p(100.0, 30.0), p(300.0, 30.0))])), (0, 200.0));
    assert_eq!(score(&made.graph(), &rects, &drawn(&[(p(0.0, 30.0), p(300.0, 30.0))])).0, 1, "through the body");
    // the body goes with the node
    let moved = [rects[0].translate(Vec2::new(0.0, 500.0)), rects[1]];
    assert_eq!(score(&made.graph(), &moved, &drawn(&[(p(0.0, 530.0), p(300.0, 530.0))])).0, 1);
    // along the bottom edge, from the first port over the second
    made.ports[0] = vec![0, 1];
    made.on[0] = [Some(0), None];
    let ports = vec![Some(rect(10.0, 60.0, 12.0, 12.0)), Some(rect(60.0, 60.0, 12.0, 12.0))];
    let along = Drawn { lines: vec![(p(16.0, 66.0), p(300.0, 66.0))], ports };
    assert_eq!(score(&made.graph(), &rects, &along).0, 1);
    made.on[0] = [Some(1), None];
    made.ports[0] = vec![1];
    assert_eq!(score(&made.graph(), &rects, &along).0, 0, "its own port is none it passes over");
}

// spec: DRAW-038, DRAW-004, SHAPE-100
#[test]
fn draw_038_auto_arrange_takes_the_better_layout_by_where_the_lines_run_or_none() {
    let made = Made::new(&[(0.0, 0.0), (500.0, 300.0)], true, &[(0, 1)]);
    let graph = made.graph();
    let body = |rects: &[Rect]| rects[0];
    // as it is: one fault. Both layouts are worse or equal only with none: the one to the right is shorter by more than 3 %
    let answer = |down: f32, right: f32| {
        let mut asked = 0;
        arrange(&graph, &mut |rects: Option<&[Rect]>| match rects {
            None => drawn(&[through(body(&made.places()))]),
            Some(_) => {
                asked += 1;
                drawn(&[clear(if asked == 1 { down } else { right })])
            }
        })
    };
    let [down, right] = lay::layouts(graph.nodes, graph.edges).unwrap().map(|l| l.0);
    for (lengths, want) in [((100.0, 96.0), &right), ((100.0, 98.0), &down)] {
        let Arranged::Moved { rects, before, after, .. } = answer(lengths.0, lengths.1) else { panic!("moved") };
        assert_eq!((&rects, before, after), (want, 1, 0), "{lengths:?}");
    }
    // every layout leads the cable through the device, which is clear as it is: nothing is taken
    let kept = arrange(&graph, &mut |rects: Option<&[Rect]>| match rects {
        None => drawn(&[clear(100.0)]),
        Some(rects) => drawn(&[through(body(rects))]),
    });
    assert!(matches!(kept, Arranged::Kept(0)));
    let alone = Made::new(&[(0.0, 0.0)], true, &[]);
    assert!(matches!(arrange(&alone.graph(), &mut |_: Option<&[Rect]>| drawn(&[])), Arranged::Nothing));
}

// spec: DRAW-038, DRAW-004, SHAPE-100
#[test]
fn draw_038_spreading_is_refused_when_the_cables_would_cross_more_and_only_devices_are_asked_about() {
    let made = Made::new(&[(0.0, 0.0), (400.0, 0.0)], true, &[(0, 1)]);
    for (factor, why) in [(1.5, "Spreading further would make connections cross"), (0.8, "Pulling together would make connections cross")] {
        let outcome = spread(&made.graph(), factor, &mut |rects: Option<&[Rect]>| match rects {
            None => drawn(&[clear(100.0)]),
            Some(rects) => drawn(&[through(rects[0])]),
        });
        assert!(matches!(outcome, SpreadOutcome::Blocked(msg) if msg == why));
    }
    let outcome = spread(&made.graph(), 1.5, &mut |_: Option<&[Rect]>| drawn(&[clear(100.0)]));
    assert!(matches!(outcome, SpreadOutcome::Moved(rects, f) if f == 1.5 && rects[1].min.x > 400.0));
    // without a device the layout alone decides: nobody is asked
    let plain = Made::new(&[(0.0, 0.0), (400.0, 0.0)], false, &[(0, 1)]);
    let mut asked = 0;
    let mut count = |_: Option<&[Rect]>| {
        asked += 1;
        drawn(&[])
    };
    assert!(matches!(spread(&plain.graph(), 1.5, &mut count), SpreadOutcome::Moved(..)));
    assert!(matches!(arrange(&plain.graph(), &mut count), Arranged::Moved { .. }));
    assert_eq!(asked, 0);
}

// spec: DRAW-038, SHAPE-100
#[test]
fn draw_038_an_arranged_line_keeps_its_port_and_meets_a_box_in_the_middle_of_a_side() {
    let shape = |r: Rect| LineEnd::Shape { kind: "rectangle", rect: r };
    let body = rect(0.0, 0.0, 100.0, 100.0);
    let port = || LineEnd::Port { at: p(100.0, 50.0), body };
    let other = rect(300.0, 20.0, 100.0, 60.0);
    assert_eq!(anchors(port(), shape(other)), [None, Some([0.0, 0.5])]);
    assert_eq!(anchors(shape(other), port()), [Some([0.0, 0.5]), None]);
    assert_eq!(anchors(port(), port()), [None, None]);
    assert_eq!(anchors(shape(body), shape(other)), [Some([1.0, 0.5]), Some([0.0, 0.5])]);
    // the nearest side is the left one, but the line to it would run through the body of the port: the top one is taken
    let small = rect(100.0, -20.0, 40.0, 40.0);
    let from = |body: Rect| LineEnd::Port { at: p(0.0, -40.0), body };
    assert_eq!(anchors(from(Rect::NOTHING), shape(small))[1], Some([0.0, 0.5]));
    assert_eq!(anchors(from(rect(40.0, -30.0, 20.0, 20.0)), shape(small))[1], Some([0.5, 0.0]));
}

// spec: DRAW-037, SHAPE-100
#[test]
fn draw_037_tidying_moves_only_ends_at_shapes_of_a_line_through_one_of_them() {
    let left = rect(0.0, 0.0, 100.0, 60.0);
    let right = rect(300.0, 0.0, 100.0, 60.0);
    let end = |r: Rect, ratio: [f32; 2]| tidy_end("rectangle", r, None, Some(ratio), anchor_point(r, ratio)).unwrap();
    // through both boxes: both take the sides that face each other
    let (one, two) = (end(left, [0.0, 0.5]), end(right, [1.0, 0.5]));
    assert_eq!(tidy(&one, &two), [Some([1.0, 0.5]), Some([0.0, 0.5])]);
    // clear of both: kept
    assert_eq!(tidy(&end(left, [1.0, 0.5]), &end(right, [0.0, 0.5])), [None, None]);
    // an end on a port stays, the other one is re-anchored
    let port = tidy_end("rectangle", rect(94.0, 24.0, 12.0, 12.0), Some(left), None, p(100.0, 30.0)).unwrap();
    assert_eq!(tidy(&port, &two), [None, Some([0.0, 0.5])]);
    assert_eq!(tidy(&two, &port), [Some([0.0, 0.5]), None]);
    // without an anchor, or standing off it: left alone altogether
    assert!(tidy_end("rectangle", left, None, None, p(0.0, 30.0)).is_none());
    assert!(tidy_end("rectangle", left, None, Some([0.0, 0.5]), p(0.0, 31.0)).is_none());
}
