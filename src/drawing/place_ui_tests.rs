//! New items by keyboard (DRAW-072), with real key and pointer events. (A child module of `drawing::ui_tests`, which has the
//! harness.)

use super::*;
use crate::draw_editor::{Document, Tool, LOOKED};
use crate::drawing::follow::tests::device;
use serde_json::Value;

const NONE: Modifiers = Modifiers::NONE;

/// A drawing with rectangles of 100 by 70 at these places, the ids `r0`, `r1`…, and the canvas with the keyboard.
fn boxes(places: &[(f32, f32)]) -> (H, DrawingDoc) {
    let mut d = DrawingDoc::new(PathBuf::from("place.excalidraw"), "");
    for (n, &(x, y)) in places.iter().enumerate() {
        let mut e = d.new_element("rectangle", Pos2::new(x, y));
        e.id = format!("r{n}");
        (e.width, e.height) = (100.0, 70.0);
        d.scene.elements.push(e);
    }
    let mut h = H::new();
    h.settle(&mut d);
    give_keyboard(&mut h, &mut d);
    (h, d)
}

fn give_keyboard(h: &mut H, d: &mut DrawingDoc) {
    let corner = H::rect(d, "canvas").max - Vec2::new(60.0, 60.0);
    h.click_at(d, corner);
    h.settle(d);
}

fn press(h: &mut H, d: &mut DrawingDoc, key: Key) {
    h.key(d, key, NONE);
    h.settle(d);
}

/// The newest element.
fn made(d: &DrawingDoc) -> &Element {
    d.scene.live().last().expect("an element")
}

fn count(d: &DrawingDoc) -> usize {
    d.scene.live().count()
}

/// The newest element without what is new every time, and its place beside it.
fn parts(d: &DrawingDoc) -> (Value, [f64; 2]) {
    let e = made(d);
    let mut value = serde_json::to_value(e).unwrap();
    let map = value.as_object_mut().unwrap();
    for key in ["id", "seed", "versionNonce", "updated", "x", "y"] {
        map.remove(key);
    }
    (value, [e.x, e.y])
}

fn near(a: [f64; 2], b: [f64; 2]) -> bool {
    (a[0] - b[0]).abs() < 0.01 && (a[1] - b[1]).abs() < 0.01
}

/// The place of the newest element, rounded to whole units.
fn at(d: &DrawingDoc) -> [f64; 2] {
    [made(d).x.round(), made(d).y.round()]
}

// spec: DRAW-072
#[test]
fn draw_072_enter_makes_the_element_of_a_click_and_one_undo_step() {
    for key in [Key::R, Key::D, Key::O, Key::A, Key::L] {
        let (mut h, mut d) = boxes(&[]);
        let before = d.scene.to_json();
        press(&mut h, &mut d, key);
        press(&mut h, &mut d, Key::Enter);
        assert_eq!(count(&d), 1, "{key:?}");
        assert_eq!(d.ed.selection, [made(&d).id.clone()]);
        assert_eq!(d.ed.ring.ringed().map(|r| r.0.to_string()), Some(made(&d).id.clone()));
        assert_eq!(d.ed.tool, Tool::Select);
        let (by_key, place) = parts(&d);
        d.undo();
        assert_eq!(d.scene.to_json(), before, "one step");
        h.settle(&mut d);
        // the click of the tool at the place the key chose
        press(&mut h, &mut d, key);
        let line = matches!(key, Key::A | Key::L);
        let off = if line { Vec2::ZERO } else { Vec2::new(50.0, 35.0) };
        let spot = H::screen(&d, Pos2::new(place[0] as f32, place[1] as f32) + off);
        h.click_at(&mut d, spot);
        h.settle(&mut d);
        let (by_click, clicked) = parts(&d);
        assert_eq!(by_key, by_click, "{key:?}");
        assert!(near(place, clicked), "{place:?} {clicked:?}");
    }
}

// spec: DRAW-072
#[test]
fn draw_072_a_text_is_typed_at_once_and_an_empty_one_changes_nothing() {
    let (mut h, mut d) = boxes(&[]);
    let before = (d.scene.to_json(), d.history());
    press(&mut h, &mut d, Key::T);
    press(&mut h, &mut d, Key::Enter);
    assert!(d.box_is_open());
    press(&mut h, &mut d, Key::Escape);
    assert!(!d.box_is_open());
    assert_eq!((d.scene.to_json(), d.history()), before);
    // the keyboard is on the canvas again
    press(&mut h, &mut d, Key::T);
    press(&mut h, &mut d, Key::Enter);
    h.type_text(&mut d, "hi");
    press(&mut h, &mut d, Key::Escape);
    assert_eq!(made(&d).text.as_deref(), Some("hi"));
    d.undo();
    assert_eq!(d.scene.to_json(), before.0, "one step");
}

// spec: DRAW-072
#[test]
fn draw_072_beside_the_selection_right_then_below_and_a_locked_tool_goes_on() {
    let (mut h, mut d) = boxes(&[(0.0, 0.0)]);
    d.ed.selection = vec!["r0".into()];
    d.ed.tool_locked = true;
    h.settle(&mut d);
    press(&mut h, &mut d, Key::R);
    press(&mut h, &mut d, Key::Enter);
    assert_eq!(at(&d), [113.0, 0.0]);
    press(&mut h, &mut d, Key::Enter);
    assert_eq!(at(&d), [226.0, 0.0], "beside the last, not on it");
    assert_eq!(d.ed.tool, Tool::Rectangle);

    let (mut h, mut d) = boxes(&[(0.0, 0.0), (113.0, 0.0)]);
    d.ed.selection = vec!["r0".into()];
    h.settle(&mut d);
    press(&mut h, &mut d, Key::R);
    press(&mut h, &mut d, Key::Enter);
    assert_eq!(at(&d), [0.0, 83.0]);
}

// spec: DRAW-072
#[test]
fn draw_072_without_a_selection_it_goes_beside_the_ringed_item() {
    let (mut h, mut d) = boxes(&[(0.0, 0.0)]);
    press(&mut h, &mut d, Key::ArrowRight);
    assert!(d.ed.selection.is_empty());
    press(&mut h, &mut d, Key::R);
    assert_eq!(d.ed.ring.ringed().map(|r| r.0), Some("r0"), "choosing a tool keeps the ring");
    press(&mut h, &mut d, Key::Enter);
    assert_eq!(at(&d), [113.0, 0.0]);
}

// spec: DRAW-072
#[test]
fn draw_072_a_held_key_puts_one_and_the_other_tools_keep_their_enter() {
    let (mut h, mut d) = boxes(&[(0.0, 0.0)]);
    press(&mut h, &mut d, Key::R);
    d.ed.tool_locked = true;
    let down = || Event::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: NONE };
    h.frame(&mut d, vec![down()]);
    h.frame(&mut d, vec![down()]);
    h.frame(&mut d, vec![Event::Key { key: Key::Enter, physical_key: None, pressed: false, repeat: false, modifiers: NONE }]);
    h.settle(&mut d);
    assert_eq!(count(&d), 2);
    for key in [Key::H, Key::V, Key::P, Key::E] {
        d.ed.selection.clear();
        h.settle(&mut d);
        press(&mut h, &mut d, key);
        press(&mut h, &mut d, Key::Enter);
        assert_eq!(count(&d), 2, "{key:?}");
    }

    let (mut h, mut d) = boxes(&[]);
    d.read_only = Some("shown only".to_string());
    press(&mut h, &mut d, Key::R);
    press(&mut h, &mut d, Key::Enter);
    assert_eq!(count(&d), 0, "only shown");
}

// spec: DRAW-072 DRAW-055
#[test]
fn draw_072_nothing_goes_into_a_device_that_is_entered() {
    let mut d = DrawingDoc::new(PathBuf::from("in.excalidraw"), "");
    let a = device(&mut d, (0.0, 0.0), "g1");
    let mut h = H::new();
    h.settle(&mut d);
    give_keyboard(&mut h, &mut d);
    d.ed.selection = a.all.clone();
    assert!(d.enter_group(&a.body));
    h.settle(&mut d);
    press(&mut h, &mut d, Key::R);
    let had = count(&d);
    press(&mut h, &mut d, Key::Enter);
    assert_eq!(count(&d), had + 1);
    assert!(made(&d).extra.get("groupIds").is_none_or(|g| g.as_array().is_none_or(Vec::is_empty)));
}

// spec: DRAW-072
#[test]
fn draw_072_the_line_says_what_enter_does() {
    let (mut h, mut d) = boxes(&[]);
    let says = |h: &H, words: &str| h.texts.iter().any(|t| t.contains(words));
    press(&mut h, &mut d, Key::R);
    assert!(says(&h, "Enter: put it on the drawing"), "{:?}", h.texts);
    press(&mut h, &mut d, Key::P);
    assert!(says(&h, "needs the pointer"), "{:?}", h.texts);
}

// spec: DRAW-072
#[test]
fn draw_072_the_free_room_is_found_with_work_that_grows_with_the_shapes() {
    let looked = |n: usize| {
        let mut places = vec![(0.0, 0.0), (113.0, 0.0)];
        places.extend((0..n).map(|i| (i as f32 * 120.0, 100_000.0)));
        let (mut h, mut d) = boxes(&places);
        d.ed.selection = vec!["r0".into()];
        h.settle(&mut d);
        press(&mut h, &mut d, Key::R);
        LOOKED.with(|c| c.set(0));
        press(&mut h, &mut d, Key::Enter);
        assert_eq!(at(&d), [0.0, 83.0]);
        LOOKED.with(std::cell::Cell::get)
    };
    let (one, two) = (looked(500), looked(1000));
    assert!(one >= 500 && two <= 2 * one + 8, "{one} {two}");
}
