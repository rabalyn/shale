//! The right-click menu of the canvas (DRAW-040, DRAW-041) and the click into a selected group (DRAW-042), with real pointer and
//! key events. (A child module of `drawing::ui_tests`, which has the harness.)

use super::*;
use crate::drawing::follow::tests::{arrow, as_value, binding, device, Built};
use crate::i18n::tr;

const NONE: Modifiers = Modifiers::NONE;

/// Three filled boxes of 100 by 60 at x 0, 200 and 400: "a", "b" and "c".
fn boxes() -> (H, DrawingDoc) {
    let mut d = DrawingDoc::new(PathBuf::from("menu.excalidraw"), "");
    for (i, id) in ["a", "b", "c"].iter().enumerate() {
        let mut e = d.new_element("rectangle", Pos2::new(200.0 * i as f32, 0.0));
        e.id = id.to_string();
        e.width = 100.0;
        e.height = 60.0;
        e.background_color = "#a5d8ff".into();
        d.scene.elements.push(e);
    }
    let mut h = H::new();
    h.settle(&mut d);
    (h, d)
}

/// The point in the middle of the box with this place in the row.
fn middle(d: &DrawingDoc, n: usize) -> Pos2 {
    H::screen(d, Pos2::new(200.0 * n as f32 + 50.0, 30.0))
}

/// A point of the board with nothing on it.
fn nothing(d: &DrawingDoc) -> Pos2 {
    H::screen(d, Pos2::new(150.0, 200.0))
}

fn button(h: &mut H, d: &mut DrawingDoc, p: Pos2, b: PointerButton, pressed: bool) {
    h.frame(d, vec![Event::PointerButton { pos: p, button: b, pressed, modifiers: NONE }]);
}

fn right_click(h: &mut H, d: &mut DrawingDoc, p: Pos2) {
    h.frame(d, vec![Event::PointerMoved(p)]);
    button(h, d, p, PointerButton::Secondary, true);
    button(h, d, p, PointerButton::Secondary, false);
    h.settle(d);
}

/// One click of the left button, apart in time from the one before it.
fn click(h: &mut H, d: &mut DrawingDoc, p: Pos2) {
    for _ in 0..8 {
        h.frame(d, vec![]);
    }
    h.click_at(d, p);
}

/// The names of the entries on screen, as `ui_rects` records them.
fn entries(d: &DrawingDoc) -> Vec<String> {
    let mut all: Vec<String> = d.ed.ui_rects.iter().filter_map(|(k, _)| k.strip_prefix("menu:").map(str::to_string)).collect();
    all.dedup();
    all
}

fn selected(d: &DrawingDoc) -> Vec<&str> {
    let mut ids: Vec<&str> = d.ed.selection.iter().map(String::as_str).collect();
    ids.sort_unstable();
    ids
}

fn group(d: &mut DrawingDoc, ids: &[&str]) {
    d.ed.selection = ids.iter().map(|s| s.to_string()).collect();
    d.group_selection();
    d.ed.selection.clear();
}

fn live(d: &DrawingDoc) -> usize {
    d.scene.live().count()
}

// spec: DRAW-040
#[test]
fn draw_040_a_right_click_selects_what_is_under_it_and_its_entries_work() {
    let (mut h, mut d) = boxes();
    group(&mut d, &["a", "b"]);
    let at = middle(&d, 0);
    right_click(&mut h, &mut d, at);
    assert_eq!(selected(&d), ["a", "b"], "the group of what was clicked");
    assert_eq!(entries(&d), ["Cut", "Copy", "Paste", "Duplicate", "Delete", "Group", "Ungroup", "SelectOnly", "ToFront", "ToBack", "Style", "EditText", "Connect", "UpdateShapes"]);
    h.click(&mut d, "menu:Delete");
    assert_eq!(live(&d), 1);
    h.settle(&mut d);
    assert!(entries(&d).is_empty(), "a choice closes the menu");
}

// spec: DRAW-040
#[test]
fn draw_040_a_right_click_inside_the_selection_keeps_it_and_one_outside_clears_it() {
    let (mut h, mut d) = boxes();
    d.ed.selection = vec!["a".into(), "c".into()];
    let between = H::screen(&d, Pos2::new(250.0, 30.0));
    d.scene.elements.retain(|e| e.id != "b");
    h.settle(&mut d);
    right_click(&mut h, &mut d, between);
    assert_eq!(selected(&d), ["a", "c"]);
    h.key(&mut d, Key::Escape, NONE);
    h.settle(&mut d);
    let at = nothing(&d);
    right_click(&mut h, &mut d, at);
    assert!(d.ed.selection.is_empty());
    assert_eq!(entries(&d), ["Paste", "SelectAll", "Fit", "CablesOff", "CablesOwn", "CablesByKind", "SignalTints", "UpdateShapes", "Undo", "Redo"]);
    h.click(&mut d, "menu:SelectAll");
    assert_eq!(selected(&d), ["a", "c"]);
}

// spec: DRAW-040
#[test]
fn draw_040_a_drag_with_the_right_button_neither_moves_nor_draws() {
    let (mut h, mut d) = boxes();
    let (from, to) = (middle(&d, 0), nothing(&d));
    let before = (d.scene.elements[0].x, d.scene.elements[0].y);
    for tool in [Tool::Select, Tool::Rectangle] {
        d.ed.tool = tool;
        h.frame(&mut d, vec![Event::PointerMoved(from)]);
        button(&mut h, &mut d, from, PointerButton::Secondary, true);
        for k in 1..=6 {
            h.frame(&mut d, vec![Event::PointerMoved(from + (to - from) * (k as f32 / 6.0))]);
        }
        button(&mut h, &mut d, to, PointerButton::Secondary, false);
        h.settle(&mut d);
        assert_eq!((d.scene.elements[0].x, d.scene.elements[0].y), before);
        assert_eq!(live(&d), 3);
    }
}

// spec: DRAW-040
#[test]
fn draw_040_the_menu_takes_the_keys_and_closes_on_escape_and_when_the_drawing_changes() {
    let (mut h, mut d) = boxes();
    let at = middle(&d, 0);
    right_click(&mut h, &mut d, at);
    h.key(&mut d, Key::Delete, NONE);
    assert_eq!(live(&d), 3, "the keys of the canvas wait while the menu is open");
    h.key(&mut d, Key::Escape, NONE);
    h.settle(&mut d);
    assert!(entries(&d).is_empty());
    assert_eq!(selected(&d), ["a"], "Escape closed the menu and left the selection");
    right_click(&mut h, &mut d, at);
    assert!(!entries(&d).is_empty());
    d.reorder_selection(true);
    h.settle(&mut d);
    assert!(entries(&d).is_empty(), "the drawing changed under it");
}

// spec: DRAW-040
#[test]
fn draw_040_shift_f10_and_the_menu_key_open_it_at_the_selection() {
    let (mut h, mut d) = boxes();
    d.ed.selection = vec!["b".into()];
    let at = middle(&d, 1);
    h.frame(&mut d, vec![Event::PointerMoved(at)]);
    for (key, mods) in [(Key::F10, Modifiers::SHIFT), (Key::Menu, NONE)] {
        h.key(&mut d, key, mods);
        h.settle(&mut d);
        assert!(entries(&d).contains(&"Duplicate".to_string()), "{key:?}");
        h.key(&mut d, Key::Escape, NONE);
        h.settle(&mut d);
        assert!(entries(&d).is_empty(), "{key:?}");
    }
}

// spec: DRAW-040, UX-002
#[test]
fn ux_002_the_menu_key_of_the_app_opens_the_canvas_menu_and_esc_gives_the_keyboard_back() {
    let (mut h, mut d) = boxes();
    let canvas = d.ed.ui_rects.iter().find(|(k, _)| k == "canvas").expect("the canvas").1;
    let at_canvas = |h: &H| h.ctx.memory(|m| m.focused()).and_then(|id| h.ctx.read_response(id)).is_some_and(|r| r.rect == canvas);
    for _ in 0..100 {
        if at_canvas(&h) {
            break;
        }
        h.key(&mut d, Key::Tab, NONE);
    }
    assert!(at_canvas(&h), "Tab reaches the canvas");
    // the app takes its menu key before the views and only says that it was pressed
    crate::clickable::menu_key::frame(&h.ctx, true);
    h.frame(&mut d, vec![]);
    h.settle(&mut d);
    assert!(entries(&d).contains(&"SelectAll".to_string()), "{:?}", entries(&d));
    h.key(&mut d, Key::Escape, NONE);
    h.settle(&mut d);
    assert!(entries(&d).is_empty());
    assert!(at_canvas(&h), "the keyboard is back");
}

// spec: DRAW-040
#[test]
fn draw_040_one_line_has_its_two_ends_in_the_menu() {
    let (mut h, mut d) = boxes();
    let mut line = d.new_element("arrow", Pos2::new(0.0, 200.0));
    line.id = "l".into();
    line.points = vec![[0.0, 0.0], [200.0, 0.0]];
    line.width = 200.0;
    d.scene.elements.push(line);
    h.settle(&mut d);
    let at = H::screen(&d, Pos2::new(100.0, 200.0));
    right_click(&mut h, &mut d, at);
    assert!(entries(&d).contains(&"start".to_string()));
    h.click(&mut d, "menu:end");
    h.settle(&mut d);
    h.click(&mut d, "menu:end:bar");
    let l = d.scene.elements.iter().find(|e| e.id == "l").expect("the line");
    assert_eq!(l.arrowhead("endArrowhead").as_deref(), Some("bar"));
}

// spec: DRAW-040
#[test]
fn draw_040_select_only_this_one_takes_one_of_a_group_and_edit_text_opens_a_text() {
    let (mut h, mut d) = boxes();
    group(&mut d, &["a", "b"]);
    let at = middle(&d, 1);
    right_click(&mut h, &mut d, at);
    h.click(&mut d, "menu:SelectOnly");
    assert_eq!(selected(&d), ["b"]);
    h.settle(&mut d);
    right_click(&mut h, &mut d, at);
    h.click(&mut d, "menu:EditText");
    h.settle(&mut d);
    assert!(d.ed.editing_text.is_some());
}

// spec: DRAW-040
#[test]
fn draw_040_a_read_only_canvas_offers_to_fit_the_view_and_nothing_that_changes_it() {
    let text = r#"{"nodes":[{"id":"n","type":"text","text":"x","x":0,"y":0,"width":200,"height":100}],"edges":[]}"#;
    let mut d = DrawingDoc::new(PathBuf::from("m.canvas"), text);
    let mut h = H::new();
    h.settle(&mut d);
    let at = H::screen(&d, Pos2::new(100.0, 50.0));
    right_click(&mut h, &mut d, at);
    assert_eq!(entries(&d), ["Fit", "CablesOff", "CablesOwn", "CablesByKind", "SignalTints"]);
    d.ed.camera.zoom = 0.2;
    h.click(&mut d, "menu:Fit");
    h.settle(&mut d);
    assert!(d.ed.camera.zoom > 0.9, "the view is fitted again: {}", d.ed.camera.zoom);
    // spec: DRAW-051
    use crate::draw_editor::{commands::Command, LineColouring};
    for (command, way) in [(Command::CablesOwn, LineColouring::Own), (Command::CablesByKind, LineColouring::ByKind), (Command::CablesOff, LineColouring::Off)] {
        right_click(&mut h, &mut d, at);
        h.click(&mut d, &format!("menu:{command:?}"));
        h.settle(&mut d);
        assert_eq!((d.cable_colouring(), command.checked(&d)), (way, true));
    }
}

// spec: DRAW-042
#[test]
fn draw_042_each_click_on_a_selected_group_goes_one_level_in_and_a_click_outside_goes_back() {
    let (mut h, mut d) = boxes();
    group(&mut d, &["a", "b"]);
    group(&mut d, &["a", "b", "c"]);
    let at = middle(&d, 0);
    for want in [vec!["a", "b", "c"], vec!["a", "b"], vec!["a"], vec!["a"]] {
        click(&mut h, &mut d, at);
        assert_eq!(selected(&d), want);
    }
    assert!(d.entered_bounds().is_some(), "the box of the group is shown around what is inside");
    let out = nothing(&d);
    click(&mut h, &mut d, out);
    assert!(d.ed.selection.is_empty() && d.entered_bounds().is_none());
    click(&mut h, &mut d, at);
    assert_eq!(selected(&d), ["a", "b", "c"]);
}

// spec: DRAW-042
#[test]
fn draw_042_a_drag_from_a_selected_group_still_moves_all_of_it() {
    let (mut h, mut d) = boxes();
    group(&mut d, &["a", "b", "c"]);
    let at = middle(&d, 0);
    click(&mut h, &mut d, at);
    let before: Vec<f64> = d.scene.elements.iter().map(|e| e.y).collect();
    h.drag(&mut d, at, at + Vec2::new(0.0, 80.0));
    assert_eq!(selected(&d), ["a", "b", "c"]);
    assert!(d.scene.elements.iter().zip(before).all(|(e, y)| e.y > y + 50.0));
}

// spec: DRAW-042, DRAW-024
#[test]
fn draw_042_a_double_click_counts_from_what_was_selected_before_its_first_click() {
    let (mut h, mut d) = boxes();
    group(&mut d, &["a", "b"]);
    group(&mut d, &["a", "b", "c"]);
    let at = middle(&d, 0);
    h.double_click_at(&mut d, at);
    assert_eq!(selected(&d), ["a", "b"], "from nothing selected: one level");
    h.double_click_at(&mut d, at);
    assert_eq!(selected(&d), ["a"], "from the inner group selected: one level");
    let other = middle(&d, 2);
    click(&mut h, &mut d, other);
    click(&mut h, &mut d, other);
    assert_eq!(selected(&d), ["c"]);
    h.double_click_at(&mut d, other);
    assert!(d.ed.editing_text.is_some(), "a lone thing still opens its text");
}

/// Two devices beside each other, the right port of the first cabled to the left port of the second; the id of the cable.
fn devices() -> (H, DrawingDoc, Built, Built, String) {
    let mut d = DrawingDoc::new(PathBuf::from("menu.excalidraw"), "");
    let first = device(&mut d, (0.0, 0.0), "g1");
    let second = device(&mut d, (400.0, 0.0), "g2");
    let cable = arrow(&mut d, &[(206.0, 50.0), (394.0, 50.0)], binding(0, &first.ports[1], [1.0, 0.5]), binding(0, &second.ports[0], [0.0, 0.5]));
    let mut h = H::new();
    h.settle(&mut d);
    (h, d, first, second, cable)
}

/// The left edge of the left port of the first device: a part of it that no cable is on.
fn port(d: &DrawingDoc) -> Pos2 {
    H::screen(d, Pos2::new(-6.0, 50.0))
}

fn all_of(devices: &[&Built]) -> Vec<String> {
    let mut all: Vec<String> = devices.iter().flat_map(|b| b.all.clone()).collect();
    all.sort_unstable();
    all
}

fn places(d: &DrawingDoc, ids: &[String]) -> Vec<(f64, f64)> {
    ids.iter().map(|id| d.scene.elements.iter().find(|e| &e.id == id).map(|e| (e.x, e.y)).expect("the part")).collect()
}

/// Drags from `from` 80 down and says that the whole of `moved` went by the same way and `still` stayed.
fn drags_the_whole(h: &mut H, d: &mut DrawingDoc, from: Pos2, moved: &Built, still: &Built) {
    let (before, other) = (places(d, &moved.all), places(d, &still.all));
    h.drag(d, from, from + Vec2::new(0.0, 80.0));
    h.settle(d);
    let by: Vec<(f64, f64)> = places(d, &moved.all).iter().zip(before).map(|(now, was)| (now.0 - was.0, now.1 - was.1)).collect();
    assert!(by[0].1 > 10.0, "it moved: {by:?}");
    assert!(by.iter().all(|p| (p.0 - by[0].0).abs() < 1e-3 && (p.1 - by[0].1).abs() < 1e-3), "every part by the same way: {by:?}");
    assert_eq!(places(d, &still.all), other);
}

/// What belongs to which device, without the places: a drag changes those.
fn owned(d: &DrawingDoc) -> Vec<(String, Vec<String>)> {
    let found = crate::drawing::board::read_board(&d.scene);
    let ids = |device: &crate::shapes::board::Device| {
        let parts = device.ports.iter().map(|p| &p.handle).chain(device.slots.iter().map(|s| &s.handle));
        std::iter::once(&device.handle).chain(parts).map(|h| h.raw().to_string()).collect::<Vec<_>>()
    };
    found.page().devices.iter().zip(&found.parts).map(|(device, own)| (own.group.clone(), ids(device).into_iter().chain(own.texts.iter().map(|t| t.1.clone())).collect())).collect()
}

// spec: DRAW-042
#[test]
fn draw_042_clicks_never_go_into_a_device_and_a_drag_moves_all_of_it() {
    let (mut h, mut d, first, second, cable) = devices();
    let at = port(&d);
    for _ in 0..2 {
        click(&mut h, &mut d, at);
        assert_eq!(selected(&d), all_of(&[&first]));
    }
    let ends = |d: &DrawingDoc| ["startBinding", "endBinding"].map(|key| as_value(d, &cable)[key]["elementId"].clone());
    let (bound, found) = (ends(&d), owned(&d));
    drags_the_whole(&mut h, &mut d, at, &first, &second);
    assert_eq!(ends(&d), bound, "the cable is still on its ports");
    assert_eq!(owned(&d), found, "the labels still belong to the device");
}

// spec: DRAW-042
#[test]
fn draw_042_a_double_click_goes_into_a_device_and_a_click_elsewhere_leaves_it_whole_again() {
    let (mut h, mut d, first, second, _) = devices();
    let at = port(&d);
    h.double_click_at(&mut d, at);
    assert_eq!(selected(&d), [first.ports[0].as_str()]);
    let out = H::screen(&d, Pos2::new(300.0, 200.0));
    click(&mut h, &mut d, out);
    click(&mut h, &mut d, at);
    assert_eq!(selected(&d), all_of(&[&first]));
    drags_the_whole(&mut h, &mut d, at, &first, &second);
}

// spec: DRAW-042
#[test]
fn draw_042_in_a_group_of_devices_the_second_click_takes_one_whole_device() {
    let (mut h, mut d, first, second, _) = devices();
    let both = all_of(&[&first, &second]);
    group(&mut d, &both.iter().map(String::as_str).collect::<Vec<_>>());
    let at = port(&d);
    click(&mut h, &mut d, at);
    assert_eq!(selected(&d), both);
    for _ in 0..2 {
        click(&mut h, &mut d, at);
        assert_eq!(selected(&d), all_of(&[&first]));
    }
}

// spec: DRAW-042, DRAW-040
#[test]
fn draw_042_select_only_this_one_takes_a_device_and_edit_text_the_text_it_was_opened_at() {
    let (mut h, mut d, first, second, _) = devices();
    d.ed.selection = all_of(&[&first, &second]);
    let at = port(&d);
    right_click(&mut h, &mut d, at);
    h.click(&mut d, "menu:SelectOnly");
    assert_eq!(selected(&d), all_of(&[&first]), "the device, not its port");
    h.settle(&mut d);
    right_click(&mut h, &mut d, at);
    h.click(&mut d, "menu:SelectOnly");
    assert_eq!(selected(&d), all_of(&[&first]), "it is off: there is nothing more to take");
    assert!(!crate::draw_editor::commands::Command::SelectOnly.enabled(&d, Some(Pos2::new(-6.0, 50.0))), "the entry is off for the one device");
    h.key(&mut d, Key::Escape, NONE);
    h.settle(&mut d);
    d.ed.selection = all_of(&[&first]);
    let text = H::screen(&d, Pos2::new(100.0, 20.0));
    right_click(&mut h, &mut d, text);
    h.click(&mut d, "menu:EditText");
    h.settle(&mut d);
    assert_eq!(d.ed.editing_text.as_deref(), Some(first.text.as_str()));
}

/// Frames with nothing to do, 0.05 s each by the harness's clock: far longer than a tooltip waits.
const REST: usize = 60;

// spec: DRAW-055
#[test]
fn draw_055_the_reason_of_a_greyed_entry_is_shown_where_the_pointer_rests() {
    let (mut h, mut d) = boxes();
    let ctx = h.ctx.clone();
    let catalogue = crate::shapes::shipped();
    let (set, shape) = catalogue.sets.iter().flat_map(|set| set.families.iter().flat_map(move |f| f.shapes.iter().map(move |s| (set, s)))).find(|(_, s)| s.id.ends_with("/switch-8")).expect("a shipped shape");
    d.scene.elements.clear();
    d.insert_shape(&ctx, shape, &crate::drawing::shape_insert::SetRef { origin: &set.origin, version: &set.version }, None, Pos2::new(200.0, 100.0)).unwrap();
    h.settle(&mut d);
    let key = |d: &DrawingDoc, name: &str| H::rect(d, name).center();
    for (name, why) in [("menu:Ungroup", tr("draw-part-fixed")), ("menu:Group", tr("draw-group-device"))] {
        let over = H::screen(&d, Pos2::new(0.0, 400.0));
        h.frame(&mut d, vec![Event::PointerMoved(over)]);
        h.key(&mut d, Key::F10, Modifiers::SHIFT);
        h.settle(&mut d);
        let at = key(&d, name);
        h.frame(&mut d, vec![Event::PointerMoved(at)]);
        for _ in 0..REST {
            h.frame(&mut d, vec![]);
        }
        assert!(h.texts.contains(&why), "{name}: {:?}", h.texts);
        // the menu still closes: a press elsewhere
        let elsewhere = H::rect(&d, "canvas").min + Vec2::new(5.0, 600.0);
        click(&mut h, &mut d, elsewhere);
        h.settle(&mut d);
        assert!(entries(&d).is_empty(), "{name}: a press elsewhere closes the menu");
        d.ed.selection = d.scene.live().map(|e| e.id.clone()).collect();
    }
    h.key(&mut d, Key::F10, Modifiers::SHIFT);
    h.frame(&mut d, vec![Event::WindowFocused(false)]);
    h.settle(&mut d);
    assert!(entries(&d).is_empty(), "the lost focus closes the menu");
}
