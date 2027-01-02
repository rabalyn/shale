//! The switch of the coloured cables (DRAW-051): which lines get a colour, and that the file is not touched.

use super::super::follow::tests::{add, arrow, binding, device, element, open, Built};
use super::super::ui_tests::H;
use super::super::*;
use super::line_colour;

fn cable(d: &mut DrawingDoc, from: &Built, to: &Built, y: f32) -> String {
    arrow(d, &[(206.0, y), (394.0, y)], binding(0, &from.ports[1], [1.0, 0.5]), binding(0, &to.ports[0], [0.0, 0.5]))
}

fn two_devices() -> (DrawingDoc, Built, Built) {
    let mut d = open("a.excalidraw", "");
    let first = device(&mut d, (0.0, 0.0), "g1");
    let second = device(&mut d, (400.0, 0.0), "g2");
    (d, first, second)
}

// spec: DRAW-051
#[test]
fn draw_051_only_cables_get_a_colour_and_the_file_stays_as_it_is() {
    let (mut d, first, second) = two_devices();
    let one = cable(&mut d, &first, &second, 50.0);
    let by_hand = cable(&mut d, &first, &second, 60.0);
    d.scene.elements.iter_mut().find(|e| e.id == by_hand).unwrap().stroke_color = "#ff0000".into();
    let free = arrow(&mut d, &[(0.0, 300.0), (100.0, 300.0)], Value::Null, Value::Null);
    let before = (d.file_text().unwrap(), d.dirty);
    let history = crate::draw_editor::Document::history(&d);
    d.toggle_cable_colours();
    d.refresh_cable_colours();
    assert!(d.scene.cable_colours.contains_key(&one));
    assert_eq!(d.scene.cable_colours.len(), 1, "not the one coloured by hand, not the free arrow {free}");
    assert_eq!((d.file_text().unwrap(), d.dirty), before);
    assert_eq!(crate::draw_editor::Document::history(&d), history);
    d.toggle_cable_colours();
    d.refresh_cable_colours();
    assert!(d.scene.cable_colours.is_empty());
}

// spec: DRAW-051
#[test]
fn draw_051_colours_are_assigned_only_when_there_is_a_new_cable() {
    let (mut d, first, second) = two_devices();
    let one = cable(&mut d, &first, &second, 50.0);
    d.toggle_cable_colours();
    d.refresh_cable_colours();
    let shown = d.scene.cable_colours[&one];
    d.scene.elements.iter_mut().find(|e| e.id == one).unwrap().y += 5.0;
    d.lines_changed();
    d.refresh_cable_colours();
    assert_eq!(d.cables.assigned, 1, "a move changes no colour");
    let two = cable(&mut d, &first, &second, 60.0);
    add(&mut d, "rectangle", (0.0, 500.0), (10.0, 10.0));
    // the helpers write into the scene by hand, so say so, as every change of the program does
    d.changed();
    d.refresh_cable_colours();
    assert_eq!(d.cables.assigned, 2);
    assert_eq!(d.scene.cable_colours[&one], shown);
    assert_ne!(d.scene.cable_colours[&two], shown);
}

// spec: DRAW-051
#[test]
fn draw_051_a_cable_is_shown_in_the_colour_of_its_canvas_and_an_export_takes_it_along() {
    let (mut d, first, second) = two_devices();
    let one = cable(&mut d, &first, &second, 50.0);
    d.toggle_cable_colours();
    d.refresh_cable_colours();
    let place = d.scene.cable_colours.get(&one).copied();
    let of = |dark, place| line_colour(element(&d, &one), dark, place).unwrap();
    assert_ne!(of(false, place), of(false, None));
    assert_ne!(of(false, place), of(true, place));
    assert_eq!(d.scene_as_closed().cable_colours, d.scene.cable_colours);
}

// spec: DRAW-051
#[test]
fn draw_051_a_cable_that_comes_back_by_undo_has_its_colour_again_and_uses_none_while_it_is_gone() {
    let (mut d, first, second) = two_devices();
    let one = cable(&mut d, &first, &second, 50.0);
    let two = cable(&mut d, &first, &second, 60.0);
    d.toggle_cable_colours();
    d.refresh_cable_colours();
    let (of_one, of_two) = (d.scene.cable_colours[&one], d.scene.cable_colours[&two]);
    d.ed.selection = vec![two.clone()];
    d.delete_selection();
    d.refresh_cable_colours();
    assert!(!d.scene.cable_colours.contains_key(&two));
    d.undo();
    d.refresh_cable_colours();
    assert_eq!((d.scene.cable_colours[&one], d.scene.cable_colours[&two]), (of_one, of_two));
    assert_eq!(d.cables.assigned, 1, "nothing was given anew");
    d.ed.selection = vec![two.clone()];
    d.delete_selection();
    let three = cable(&mut d, &first, &second, 70.0);
    d.refresh_cable_colours();
    assert_eq!(d.scene.cable_colours[&three], of_two, "a cable that is gone uses no colour");
    d.toggle_cable_colours();
    assert!(d.cables.kept.is_empty(), "off forgets them");
}

// spec: DRAW-051
#[test]
fn draw_051_the_button_switches_the_colours_and_leaves_the_drawing_as_it_is() {
    let (mut d, first, second) = two_devices();
    let one = cable(&mut d, &first, &second, 50.0);
    let mut h = H::new();
    h.settle(&mut d);
    let before = (d.file_text().unwrap(), d.dirty, crate::draw_editor::Document::history(&d));
    h.click(&mut d, "cable-colours");
    h.settle(&mut d);
    assert!(d.cables.on && d.scene.cable_colours.contains_key(&one));
    assert_eq!((d.file_text().unwrap(), d.dirty, crate::draw_editor::Document::history(&d)), before);
    h.click(&mut d, "cable-colours");
    h.settle(&mut d);
    assert!(!d.cables.on && d.scene.cable_colours.is_empty());
    assert_eq!((d.file_text().unwrap(), d.dirty, crate::draw_editor::Document::history(&d)), before);
}

// spec: DRAW-051
#[test]
fn draw_051_a_read_only_drawing_has_the_button_too() {
    let (mut d, first, second) = two_devices();
    let one = cable(&mut d, &first, &second, 50.0);
    d.read_only = Some("read-only".into());
    d.decorated = true;
    let mut h = H::new();
    h.settle(&mut d);
    let before = (d.scene.to_json(), d.dirty);
    h.click(&mut d, "cable-colours");
    h.settle(&mut d);
    assert!(d.cables.on && d.scene.cable_colours.contains_key(&one));
    assert_eq!((d.scene.to_json(), d.dirty), before);
}
