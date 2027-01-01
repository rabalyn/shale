//! The outlines of a drawing and of a canvas, and what is marked with a selection (DRAW-049, DRAW-050).

use super::super::follow::tests::{add, arrow, binding, device, open};
use super::super::*;
use super::outline_of;

fn frame_of(points: &[Pos2]) -> Rect {
    let mut r = Rect::NOTHING;
    for p in points {
        r.extend_with(*p);
    }
    r
}

// spec: DRAW-049
#[test]
fn draw_049_the_outline_follows_the_kind_of_the_element() {
    let mut d = open("a.excalidraw", "");
    let round = add(&mut d, "ellipse", (0.0, 0.0), (100.0, 60.0));
    let text = add(&mut d, "text", (200.0, 0.0), (80.0, 20.0));
    let line = arrow(&mut d, &[(0.0, 200.0), (50.0, 260.0), (120.0, 200.0)], Value::Null, Value::Null);
    let of = |d: &DrawingDoc, id: &str| outline_of(d.scene.elements.iter().find(|e| e.id == id).unwrap());
    let ellipse = of(&d, &round);
    assert!(ellipse.closed && ellipse.points.len() == 48, "round, not its frame");
    let frame = frame_of(&ellipse.points);
    assert!(frame.min.distance(Pos2::ZERO) < 0.01 && frame.max.distance(Pos2::new(100.0, 60.0)) < 0.01, "{frame:?}");
    // round edges: the outline runs along the curve (DRAW-065)
    let curve = of(&d, &line);
    assert!(!curve.closed && curve.points.len() > 3, "{:?}", curve.points);
    assert_eq!((curve.points.first(), curve.points.last()), (Some(&Pos2::new(0.0, 200.0)), Some(&Pos2::new(120.0, 200.0))));
    assert!(curve.points.contains(&Pos2::new(50.0, 260.0)), "through the middle point: {:?}", curve.points);
    // sharp edges: along the straight pieces
    d.scene.elements.iter_mut().find(|e| e.id == line).unwrap().extra.insert("roundness".into(), Value::Null);
    let path = of(&d, &line);
    assert_eq!(path.points, [Pos2::new(0.0, 200.0), Pos2::new(50.0, 260.0), Pos2::new(120.0, 200.0)]);
    assert!(!path.closed);
    assert_eq!(of(&d, &text).points.len(), 4);
    // a turned text is framed as it is turned
    d.scene.elements.iter_mut().find(|e| e.id == text).unwrap().angle = std::f64::consts::FRAC_PI_2;
    let turned = frame_of(&of(&d, &text).points);
    assert!((turned.width() - 20.0).abs() < 0.01 && (turned.height() - 80.0).abs() < 0.01, "{turned:?}");
}

// spec: DRAW-049
#[test]
fn draw_049_a_canvas_card_has_the_outline_of_its_box() {
    let d = open("a.canvas", r#"{"nodes":[{"id":"n","type":"text","text":"","x":10,"y":20,"width":200,"height":100}],"edges":[]}"#);
    let outlines = d.outlines_of(&["n".to_string()]);
    let outline = &outlines["n"];
    assert!(outline.closed);
    assert_eq!(frame_of(&outline.points), Rect::from_min_max(Pos2::new(10.0, 20.0), Pos2::new(210.0, 120.0)));
}

// spec: DRAW-049
#[test]
fn draw_049_a_group_is_one_unit_until_one_goes_into_it() {
    let mut d = open("a.excalidraw", "");
    let dev = device(&mut d, (0.0, 0.0), "g1");
    let other = add(&mut d, "rectangle", (400.0, 0.0), (50.0, 50.0));
    let mut all = dev.all.clone();
    all.push(other);
    d.ed.selection = all;
    assert_eq!(d.selection_units().iter().map(Vec::len).collect::<Vec<_>>(), [dev.all.len(), 1]);
    assert!(d.enter_group(&dev.body));
    assert_eq!(d.selection_units(), [vec![dev.body.clone()]]);
}

// spec: DRAW-050
#[test]
fn draw_050_a_selected_cable_marks_its_two_ends_and_comes_on_top() {
    let mut d = open("a.excalidraw", "");
    let first = device(&mut d, (0.0, 0.0), "g1");
    let second = device(&mut d, (400.0, 0.0), "g2");
    let cable = arrow(&mut d, &[(206.0, 50.0), (394.0, 50.0)], binding(0, &first.ports[1], [1.0, 0.5]), binding(0, &second.ports[0], [0.0, 0.5]));
    d.ed.selection = vec![cable.clone()];
    let found = d.highlight_of_selection();
    assert_eq!(found.ends.len(), 2);
    assert_eq!(found.on_top, std::slice::from_ref(&cable));
    assert!(found.related.is_empty());
    // a selected device: its cables, weaker, and nothing on top
    d.pick(&second.body, false);
    let found = d.highlight_of_selection();
    assert_eq!(found.units.len(), 1);
    assert_eq!(found.related, [cable]);
    assert!(found.ends.is_empty() && found.on_top.is_empty());
}
