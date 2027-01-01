//! Arranging keeps a device in one piece (DRAW-038). (A child module of `drawing::arrange`; the devices are built as in the tests of
//! the bound ends.)

use super::super::follow::tests::{add, arrow, as_value, binding, device, device_with, element, ends, open, Built};
use super::super::*;

fn corner(d: &DrawingDoc, id: &str) -> Vec2 {
    let e = element(d, id);
    Vec2::new(e.x as f32, e.y as f32)
}

fn corners(d: &DrawingDoc, ids: &[String]) -> Vec<Vec2> {
    ids.iter().map(|id| corner(d, id)).collect()
}

/// The one offset every part of the device has moved by since `before`.
fn moved_whole(d: &DrawingDoc, dev: &Built, before: &[Vec2]) -> Vec2 {
    let by: Vec<Vec2> = corners(d, &dev.all).iter().zip(before).map(|(now, then)| *now - *then).collect();
    assert!(by.iter().all(|v| (*v - by[0]).length() < 0.01), "the device came apart: {by:?}");
    by[0]
}

/// The end of a cable is where Shale puts an end on that port, and bound to it.
fn on_port(d: &DrawingDoc, cable: &str, start: bool, port: &str) {
    let key = if start { "startBinding" } else { "endBinding" };
    assert_eq!(element(d, cable).extra[key]["elementId"], json!(port));
    let at = if start { ends(d, cable).0 } else { ends(d, cable).1 };
    let want = d.port_end(element(d, port)).unwrap().1;
    assert!((at - want).length() < 0.01, "{at:?} {want:?}");
}

/// A device with a cable from its right port to a box at `at`.
fn device_and_box(d: &mut DrawingDoc, at: (f32, f32)) -> (Built, String, String) {
    let dev = device(d, (0.0, 0.0), "g1");
    let other = add(d, "rectangle", at, (100.0, 60.0));
    let cable = arrow(d, &[(206.0, 50.0), (at.0, at.1 + 30.0)], binding(0, &dev.ports[1], [1.0, 0.5]), binding(0, &other, [0.0, 0.5]));
    d.update_bindings();
    (dev, other, cable)
}

// spec: DRAW-038, DRAW-004
#[test]
fn draw_038_spread_and_pull_together_move_a_device_as_one_and_undo_in_one_step() {
    for factor in [1.5, 0.8] {
        let mut d = open("a.excalidraw", "");
        let (dev, other, cable) = device_and_box(&mut d, (500.0, 20.0));
        let all = [dev.all.clone(), vec![other.clone(), cable.clone()]].concat();
        let values = |d: &DrawingDoc| all.iter().map(|id| as_value(d, id)).collect::<Vec<_>>();
        let (before, parts, box_before) = (values(&d), corners(&d, &dev.all), corner(&d, &other));
        d.spread_shapes(factor);
        let by = moved_whole(&d, &dev, &parts);
        assert!((by.x - (corner(&d, &other) - box_before).x).abs() > 1.0, "{:?}", d.ed.layout_msg);
        on_port(&d, &cable, true, &dev.ports[1]);
        assert!(d.ed.layout_msg.as_deref().unwrap().contains("2 shapes"), "{:?}", d.ed.layout_msg);
        d.undo();
        assert_eq!(values(&d), before, "one step");
    }
}

// spec: DRAW-038, DRAW-004
#[test]
fn draw_038_auto_arrange_keeps_a_device_whole_and_its_cable_on_the_port() {
    let mut d = open("a.excalidraw", "");
    let (dev, _, cable) = device_and_box(&mut d, (600.0, 300.0));
    let parts = corners(&d, &dev.all);
    d.auto_arrange();
    assert!(d.ed.layout_msg.as_deref().unwrap().starts_with("Arranged 2 shapes"), "{:?}", d.ed.layout_msg);
    moved_whole(&d, &dev, &parts);
    on_port(&d, &cable, true, &dev.ports[1]);
    assert_eq!(ends(&d, &cable).0.y, ends(&d, &cable).1.y, "side by side");
}

// spec: DRAW-038, DRAW-004
#[test]
fn draw_038_a_layout_that_leads_a_cable_through_its_device_is_not_taken() {
    let mut d = open("a.excalidraw", "");
    let dev = device(&mut d, (0.0, 0.0), "g1");
    let other = add(&mut d, "rectangle", (-400.0, 20.0), (100.0, 60.0));
    // from the left port: every layout puts the box right of or below the device
    let cable = arrow(&mut d, &[(-6.0, 50.0), (-300.0, 50.0)], binding(0, &dev.ports[0], [0.0, 0.5]), binding(0, &other, [1.0, 0.5]));
    d.update_bindings();
    let values = |d: &DrawingDoc| d.scene.elements.iter().map(|e| serde_json::to_value(e).unwrap()).collect::<Vec<_>>();
    let before = values(&d);
    d.auto_arrange();
    assert!(d.ed.layout_msg.as_deref().unwrap().starts_with("Kept the current layout"), "{:?}", d.ed.layout_msg);
    assert_eq!(values(&d), before);
    assert!(!d.history.can_undo() && !d.dirty);
    assert_eq!(ends(&d, &cable).0, Pos2::new(-6.0, 50.0));
}

// spec: DRAW-038
#[test]
fn draw_038_two_devices_and_a_box_stay_whole_in_a_nested_group_too() {
    let mut d = open("a.excalidraw", "");
    let first = device(&mut d, (0.0, 0.0), "g1");
    let second = device(&mut d, (400.0, 0.0), "g2");
    let plain = add(&mut d, "rectangle", (800.0, 300.0), (100.0, 60.0));
    // the first device and a plain box are grouped once more
    let grouped = add(&mut d, "rectangle", (0.0, 300.0), (100.0, 60.0));
    for id in first.all.iter().chain([&grouped]) {
        let e = d.scene.elements.iter_mut().find(|e| &e.id == id).unwrap();
        let mut groups = e.extra.get("groupIds").and_then(Value::as_array).cloned().unwrap_or_default();
        groups.push(json!("outer"));
        e.extra.insert("groupIds".into(), Value::Array(groups));
    }
    let cable = arrow(&mut d, &[(206.0, 50.0), (394.0, 50.0)], binding(0, &first.ports[1], [1.0, 0.5]), binding(0, &second.ports[0], [0.0, 0.5]));
    let to_box = arrow(&mut d, &[(606.0, 50.0), (800.0, 330.0)], binding(0, &second.ports[1], [1.0, 0.5]), binding(0, &plain, [0.0, 0.5]));
    // a bent line from one port of a device to another goes along whole
    let inner = arrow(&mut d, &[(-6.0, 50.0), (100.0, 80.0), (206.0, 50.0)], binding(0, &first.ports[0], [0.0, 0.5]), binding(0, &first.ports[1], [1.0, 0.5]));
    d.update_bindings();
    let bend = |d: &DrawingDoc| corner(d, &inner) + Vec2::new(element(d, &inner).points[1][0] as f32, element(d, &inner).points[1][1] as f32);
    let (one, two, mid) = (corners(&d, &first.all), corners(&d, &second.all), bend(&d));
    d.spread_shapes(1.5);
    assert!(d.ed.layout_msg.as_deref().unwrap().contains("4 shapes"), "two devices and two boxes: {:?}", d.ed.layout_msg);
    let by = moved_whole(&d, &first, &one);
    moved_whole(&d, &second, &two);
    assert!(by.length() > 1.0);
    assert!((bend(&d) - (mid + by)).length() < 0.01);
    on_port(&d, &cable, true, &first.ports[1]);
    on_port(&d, &cable, false, &second.ports[0]);
    on_port(&d, &to_box, true, &second.ports[1]);
}

// spec: DRAW-038
#[test]
fn draw_038_any_selected_part_stands_for_its_device() {
    let mut d = open("a.excalidraw", "");
    let (dev, other, _) = device_and_box(&mut d, (500.0, 20.0));
    let third = add(&mut d, "rectangle", (0.0, 500.0), (100.0, 60.0));
    let (parts, rest) = (corners(&d, &dev.all), corner(&d, &third));
    d.ed.selection = vec![dev.ports[0].clone(), other];
    d.spread_shapes(1.5);
    assert!(d.ed.layout_msg.as_deref().unwrap().contains("2 shapes"), "{:?}", d.ed.layout_msg);
    assert!(moved_whole(&d, &dev, &parts).length() > 1.0);
    assert_eq!(corner(&d, &third), rest);
}

/// Two devices with their ports at the sides and along the bottom, a rounded box between them, and three cables.
fn wired(d: &mut DrawingDoc) -> ([Built; 2], String, [String; 3]) {
    let left = device_with(d, (0.0, 0.0), (576.0, 148.0), "g1", &[(0.0, 80.0), (0.0, 104.0), (576.0, 80.0), (89.0, 148.0), (214.0, 148.0), (326.0, 148.0), (429.0, 148.0), (516.0, 148.0)]);
    let right = device_with(d, (560.0, 350.0), (455.0, 148.0), "g2", &[(455.0, 80.0), (455.0, 104.0), (89.0, 148.0), (214.0, 148.0), (309.0, 148.0), (396.0, 148.0)]);
    let plain = add(d, "rectangle", (638.0, -77.0), (200.0, 120.0));
    d.scene.elements.last_mut().unwrap().extra.insert("roundness".into(), json!({"type": 3}));
    let cable = |d: &mut DrawingDoc, points: [(f32, f32); 2], a: (&str, [f32; 2]), b: (&str, [f32; 2])| arrow(d, &points, binding(0, a.0, a.1), binding(0, b.0, b.1));
    let out = cable(d, [(582.0, 80.0), (638.0, -17.0)], (&left.ports[2], [1.0, 0.5]), (&plain, [0.0, 0.5]));
    let on = cable(d, [(838.0, -17.0), (649.0, 504.0)], (&plain, [1.0, 0.5]), (&right.ports[2], [0.5, 1.0]));
    let lan = cable(d, [(89.0, 154.0), (649.0, 504.0)], (&left.ports[3], [0.5, 1.0]), (&right.ports[2], [0.5, 1.0]));
    d.update_bindings();
    ([left, right], plain, [out, on, lan])
}

// spec: DRAW-038
#[test]
fn draw_038_a_cable_from_a_port_meets_a_box_in_the_middle_of_a_side() {
    let mut d = open("a.excalidraw", "");
    let (_, _, cables) = wired(&mut d);
    d.auto_arrange();
    for (cable, key) in [(&cables[0], "endBinding"), (&cables[1], "startBinding")] {
        let fixed: [f32; 2] = serde_json::from_value(element(&d, cable).extra[key]["fixedPoint"].clone()).unwrap();
        assert!([[0.5, 0.0], [1.0, 0.5], [0.5, 1.0], [0.0, 0.5]].contains(&fixed), "{fixed:?}");
    }
}

// spec: DRAW-038, DRAW-004
#[test]
fn draw_038_a_line_over_another_port_of_its_device_counts_as_a_fault() {
    let mut d = open("a.excalidraw", "");
    let dev = device_with(&mut d, (0.0, 0.0), (400.0, 100.0), "g1", &[(50.0, 100.0), (200.0, 100.0)]);
    // below and to the right: a line from the first bottom port to it runs along the bottom edge, over the second
    let other = add(&mut d, "rectangle", (600.0, 76.0), (100.0, 60.0));
    let cable = arrow(&mut d, &[(50.0, 106.0), (600.0, 106.0)], binding(0, &dev.ports[0], [0.5, 1.0]), binding(0, &other, [0.0, 0.5]));
    d.update_bindings();
    let plan = d.layout_input();
    let rects: Vec<Rect> = plan.nodes.iter().map(|n| n.1).collect();
    assert_eq!(ends(&d, &cable).0.y, ends(&d, &cable).1.y, "along the edge");
    assert_eq!(d.measure(&plan, &rects).0, 1);
    // the second port out of the way: nothing to count
    d.scene.elements.iter_mut().find(|e| e.id == dev.ports[1]).unwrap().y -= 40.0;
    assert_eq!(d.measure(&plan, &rects).0, 0);
}
