//! The points of a line (DRAW-066) with real pointer and key events: what the file holds after each gesture, byte for byte after
//! undo. (A child module of `drawing::ui_tests`, which has the harness.)

use super::*;
use crate::draw_editor::Document as _;
use crate::i18n::tr;

const COMMON: &str =
    r##""strokeColor":"#1e1e1e","backgroundColor":"transparent","fillStyle":"solid","strokeWidth":2,"strokeStyle":"solid","roughness":0,"opacity":100,"seed":1,"version":1,"versionNonce":1,"isDeleted":false,"custom":{"kept":true}"##;

fn line(kind: &str, points: &str, more: &str) -> String {
    format!(r##"{{"id":"l","type":"{kind}","x":0,"y":0,"width":200,"height":0,"angle":0,"points":{points},{more}{COMMON}}}"##)
}

fn open(elements: &[String]) -> (H, DrawingDoc) {
    let scene = format!(r##"{{"type":"excalidraw","version":2,"source":"shale","elements":[{}],"appState":{{}},"files":{{}}}}"##, elements.join(","));
    let mut h = H::new();
    let mut d = DrawingDoc::new(PathBuf::from("ui.excalidraw"), &scene);
    h.settle(&mut d);
    (h, d)
}

/// A selected line of two pieces, the second point 100 below the straight line.
fn bent() -> (H, DrawingDoc) {
    let (mut h, mut d) = open(&[line("arrow", "[[0,0],[100,100],[200,0]]", "")]);
    d.ed.selection = vec!["l".into()];
    h.settle(&mut d);
    (h, d)
}

fn sp(d: &DrawingDoc, x: f32, y: f32) -> Pos2 {
    H::screen(d, Pos2::new(x, y))
}

fn drag(h: &mut H, d: &mut DrawingDoc, from: (f32, f32), by_way_of: &[(f32, f32)]) {
    let start = sp(d, from.0, from.1);
    let places: Vec<Pos2> = by_way_of.iter().map(|p| sp(d, p.0, p.1)).collect();
    h.frame(d, vec![Event::PointerMoved(start)]);
    h.frame(d, vec![H::button(start, PointerButton::Primary, true, h.mods)]);
    let mut at = start;
    for to in places {
        for k in 1..=4 {
            h.frame(d, vec![Event::PointerMoved(at + (to - at) * (k as f32 / 4.0))]);
        }
        at = to;
    }
    h.frame(d, vec![H::button(at, PointerButton::Primary, false, h.mods)]);
    h.settle(d);
}

/// The points in the coordinates of the drawing, to a whole unit.
fn places(d: &DrawingDoc) -> Vec<(i64, i64)> {
    let e = el(d, "l");
    assert_eq!(e.points[0], [0.0, 0.0], "the first point stays zero");
    e.points.iter().map(|p| ((e.x + p[0]).round() as i64, (e.y + p[1]).round() as i64)).collect()
}

fn text(d: &DrawingDoc) -> String {
    d.file_text().unwrap()
}

fn extent_is_kept(d: &DrawingDoc) {
    let e = el(d, "l");
    let b = e.points_box();
    assert!((e.width - f64::from(b.width())).abs() < 0.01 && (e.height - f64::from(b.height())).abs() < 0.01);
    assert_eq!(e.extra["custom"]["kept"], true, "a key of another program stays");
}

// spec: DRAW-066
#[test]
fn draw_066_a_point_is_dragged_and_a_new_one_pulled_out_of_a_piece_each_one_step() {
    let (mut h, mut d) = bent();
    let was = text(&d);
    drag(&mut h, &mut d, (100.0, 100.0), &[(120.0, 160.0)]);
    assert_eq!(places(&d), [(0, 0), (120, 160), (200, 0)]);
    extent_is_kept(&d);
    let moved = text(&d);
    drag(&mut h, &mut d, (60.0, 80.0), &[(20.0, 120.0)]);
    assert_eq!(places(&d), [(0, 0), (20, 120), (120, 160), (200, 0)]);
    d.undo();
    assert_eq!(text(&d), moved);
    d.undo();
    assert_eq!(text(&d), was);
}

// spec: DRAW-066
#[test]
fn draw_066_a_press_and_a_drag_that_ends_where_it_began_change_no_byte() {
    let (mut h, mut d) = bent();
    let was = text(&d);
    for at in [(100.0, 100.0), (50.0, 50.0)] {
        let p = sp(&d, at.0, at.1);
        h.click_at(&mut d, p);
        assert_eq!(text(&d), was, "a click on {at:?}");
    }
    drag(&mut h, &mut d, (100.0, 100.0), &[(150.0, 150.0), (100.0, 100.0)]);
    assert_eq!(text(&d), was);
    assert_eq!(d.history(), Some((false, false)));
}

// spec: DRAW-066
#[test]
fn draw_066_a_long_press_that_moves_nothing_begins_no_step() {
    for at in [(100.0, 100.0), (50.0, 50.0)] {
        let (mut h, mut d) = bent();
        let was = text(&d);
        let p = sp(&d, at.0, at.1);
        h.frame(&mut d, vec![Event::PointerMoved(p)]);
        h.frame(&mut d, vec![H::button(p, PointerButton::Primary, true, h.mods)]);
        // long enough that the press is no click any more
        for _ in 0..30 {
            h.frame(&mut d, vec![]);
        }
        assert_eq!((text(&d), d.history()), (was.clone(), Some((false, false))), "held at {at:?}");
        h.frame(&mut d, vec![H::button(p, PointerButton::Primary, false, h.mods)]);
        h.settle(&mut d);
        assert_eq!((text(&d), d.history()), (was, Some((false, false))), "let go at {at:?}");
    }
}

// spec: DRAW-066
#[test]
fn draw_066_a_point_let_go_on_the_straight_line_goes_away() {
    let (mut h, mut d) = bent();
    let was = text(&d);
    drag(&mut h, &mut d, (100.0, 100.0), &[(100.0, 1.0)]);
    assert_eq!(places(&d), [(0, 0), (200, 0)]);
    d.undo();
    assert_eq!(text(&d), was);
}

// spec: DRAW-066, UX-002
#[test]
fn draw_066_with_keys_alone_a_point_is_picked_moved_added_and_removed() {
    let (mut h, mut d) = open(&[line("arrow", "[[0,0],[100,100],[200,0]]", "")]);
    let over = sp(&d, 100.0, 40.0);
    h.frame(&mut d, vec![Event::PointerMoved(over)]);
    h.key(&mut d, Key::A, Modifiers::COMMAND);
    let was = text(&d);
    h.key(&mut d, Key::Period, Modifiers::NONE);
    h.key(&mut d, Key::Period, Modifiers::NONE);
    assert_eq!(d.ed.picked_point, Some(("l".into(), 1)));
    assert_eq!(text(&d), was, "picking changes nothing");
    h.key(&mut d, Key::ArrowRight, Modifiers::NONE);
    h.key(&mut d, Key::ArrowDown, Modifiers::SHIFT);
    assert_eq!(places(&d), [(0, 0), (101, 110), (200, 0)]);
    h.key(&mut d, Key::N, Modifiers::NONE);
    assert_eq!((places(&d).len(), d.ed.picked_point.clone()), (4, Some(("l".into(), 2))));
    h.key(&mut d, Key::Delete, Modifiers::NONE);
    assert_eq!(places(&d), [(0, 0), (101, 110), (200, 0)]);
    h.key(&mut d, Key::Comma, Modifiers::NONE);
    h.key(&mut d, Key::Escape, Modifiers::NONE);
    assert_eq!((d.ed.picked_point.clone(), d.ed.selection.len()), (None, 1), "the first Esc lets the point go, not the line");
    for _ in 0..4 {
        d.undo();
    }
    assert_eq!(text(&d), was);
}

// spec: DRAW-066
#[test]
fn draw_066_delete_never_leaves_less_than_two_points_and_does_not_delete_the_line() {
    let (mut h, mut d) = bent();
    let over = sp(&d, 100.0, 40.0);
    h.frame(&mut d, vec![Event::PointerMoved(over)]);
    h.key(&mut d, Key::Period, Modifiers::NONE);
    for _ in 0..3 {
        h.key(&mut d, Key::Delete, Modifiers::NONE);
    }
    assert_eq!((places(&d).len(), el(&d, "l").is_deleted), (2, false));
}

// spec: DRAW-066
#[test]
fn draw_066_a_turned_line_takes_its_turn_into_its_points_at_the_first_change() {
    let (mut h, mut d) = open(&[line("line", "[[0,0],[100,0],[200,0]]", "").replace(r##""angle":0"##, r##""angle":1.5707963267948966"##)]);
    d.ed.selection = vec!["l".into()];
    h.settle(&mut d);
    let was = text(&d);
    let p = sp(&d, 100.0, 0.0);
    h.click_at(&mut d, p);
    assert_eq!(text(&d), was);
    drag(&mut h, &mut d, (100.0, 0.0), &[(150.0, 0.0)]);
    assert_eq!(places(&d), [(100, -100), (150, 0), (100, 100)]);
    assert_eq!(el(&d, "l").angle, 0.0);
    d.undo();
    assert_eq!(text(&d), was);
}

// spec: DRAW-066
#[test]
fn draw_066_dragging_the_end_of_a_turned_line_leaves_the_other_points_where_they_are_drawn() {
    let (mut h, mut d) = open(&[line("line", "[[0,0],[100,0],[200,0]]", "").replace(r##""angle":0"##, r##""angle":1.5707963267948966"##)]);
    d.ed.selection = vec!["l".into()];
    h.settle(&mut d);
    let was = text(&d);
    drag(&mut h, &mut d, (100.0, 100.0), &[(150.0, 150.0)]);
    assert_eq!(places(&d), [(100, -100), (100, 0), (150, 150)]);
    assert_eq!(el(&d, "l").angle, 0.0);
    d.undo();
    assert_eq!(text(&d), was);
}

// spec: DRAW-066
#[test]
fn draw_066_a_closed_line_stays_closed() {
    let (mut h, mut d) = open(&[line("line", "[[0,0],[200,0],[200,200],[0,200],[0,0]]", "")]);
    d.ed.selection = vec!["l".into()];
    h.settle(&mut d);
    drag(&mut h, &mut d, (0.0, 0.0), &[(-40.0, -40.0)]);
    assert_eq!(places(&d), [(-40, -40), (200, 0), (200, 200), (0, 200), (-40, -40)]);
}

/// Two boxes and a cable with a bend between them.
fn cabled() -> (H, DrawingDoc) {
    let boxed = |id: &str, x: u32| format!(r##"{{"id":"{id}","type":"rectangle","x":{x},"y":0,"width":100,"height":60,"angle":0,"boundElements":[{{"id":"l","type":"arrow"}}],{COMMON}}}"##);
    let bind = |id: &str, fx: u32| format!(r##"{{"elementId":"{id}","fixedPoint":[{fx},0.5],"focus":0,"gap":1}}"##);
    let more = format!(r##""startBinding":{},"endBinding":{},"##, bind("a", 1), bind("b", 0));
    let cable = line("arrow", "[[0,0],[100,100],[200,0]]", &more).replace(r##""x":0,"y":0"##, r##""x":100,"y":30"##);
    open(&[boxed("a", 0), boxed("b", 300), cable])
}

// spec: DRAW-066
#[test]
fn draw_066_remove_bends_leaves_the_two_ends_bound_in_one_step() {
    let (mut h, mut d) = cabled();
    d.ed.selection = vec!["l".into()];
    h.settle(&mut d);
    let was = text(&d);
    assert_eq!(d.why_no_bends(), None);
    d.remove_bends();
    assert_eq!(places(&d), [(100, 30), (300, 30)]);
    assert!(el(&d, "l").extra["startBinding"].is_object() && el(&d, "l").extra["endBinding"].is_object());
    assert_eq!(d.why_no_bends(), Some(tr("draw-bends-none")));
    d.undo();
    assert_eq!(text(&d), was);
}

// spec: DRAW-066
#[test]
fn draw_066_moving_an_end_by_keys_lets_go_of_its_shape() {
    let (mut h, mut d) = cabled();
    d.ed.selection = vec!["l".into()];
    let over = sp(&d, 200.0, 100.0);
    h.frame(&mut d, vec![Event::PointerMoved(over)]);
    h.key(&mut d, Key::Period, Modifiers::NONE);
    h.key(&mut d, Key::ArrowDown, Modifiers::SHIFT);
    assert!(el(&d, "l").extra["startBinding"].is_null() && el(&d, "l").extra["endBinding"].is_object());
}

// spec: DRAW-066
#[test]
fn draw_066_an_elbow_arrow_and_a_file_that_is_only_shown_have_no_points_to_edit() {
    let (_, d) = open(&[line("arrow", "[[0,0],[100,0],[100,100]]", r##""elbowed":true,"##)]);
    assert!(d.line_points("l").is_none());
    let mut shown = DrawingDoc::new(PathBuf::from("a.canvas"), r#"{"nodes":[],"edges":[]}"#);
    shown.scene.elements = bent().1.scene.elements;
    assert!(shown.line_points("l").is_none());
}

// spec: DRAW-066
#[test]
fn draw_066_remove_point_in_the_menu_takes_the_point_that_was_right_clicked() {
    let (mut h, mut d) = bent();
    let was = text(&d);
    let p = sp(&d, 100.0, 100.0);
    h.frame(&mut d, vec![Event::PointerMoved(p)]);
    for pressed in [true, false] {
        h.frame(&mut d, vec![H::button(p, PointerButton::Secondary, pressed, Modifiers::NONE)]);
    }
    h.settle(&mut d);
    h.click(&mut d, "menu:RemovePoint");
    assert_eq!(places(&d), [(0, 0), (200, 0)]);
    d.undo();
    assert_eq!(text(&d), was);
}

// spec: DRAW-067
#[test]
fn draw_067_bends_go_along_when_both_shapes_move_and_stay_when_one_does() {
    let (mut h, mut d) = cabled();
    h.settle(&mut d);
    let was = text(&d);
    let mut moved = |d: &mut DrawingDoc, ids: &[&str]| {
        d.ed.selection = ids.iter().map(|s| s.to_string()).collect();
        assert!(d.hold(&d.ed.selection.clone()));
        d.begin_step();
        d.move_by(Vec2::new(50.0, 20.0));
        d.finish_change();
        h.settle(d);
    };
    moved(&mut d, &["a", "b"]);
    assert_eq!(places(&d), [(150, 50), (250, 150), (350, 50)]);
    d.undo();
    assert_eq!(text(&d), was);
    moved(&mut d, &["b"]);
    assert_eq!(places(&d), [(100, 30), (200, 130), (350, 50)]);
}

// spec: DRAW-067
#[test]
fn draw_067_a_slow_drag_of_one_device_leaves_the_bends_and_of_both_takes_them_the_whole_way() {
    let (mut h, mut d) = cabled();
    h.settle(&mut d);
    for ids in [&["a"][..], &["b"][..], &["a", "b"][..]] {
        let was = text(&d);
        d.ed.selection = ids.iter().map(|s| s.to_string()).collect();
        assert!(d.hold(&d.ed.selection.clone()));
        d.begin_step();
        // as many small frames as a drag that is slow, seen close up
        for _ in 0..500 {
            d.move_by(Vec2::new(0.2, 0.0));
            d.update_bindings();
        }
        if ids.len() == 1 {
            let l = el(&d, "l");
            assert_eq!((l.x + l.points[1][0], l.y + l.points[1][1]), (200.0, 130.0), "{ids:?}: the very numbers");
        } else {
            let (x, y) = places(&d)[1];
            assert!((x - 300).abs() <= 1 && y == 130, "{x} {y}");
        }
        d.finish_change();
        d.undo();
        assert_eq!(text(&d), was);
    }
}

// spec: DRAW-066
#[test]
fn draw_066_an_end_that_cannot_move_keeps_both_sides_of_its_binding() {
    let edge = 9_900_000;
    let shape = format!(r##"{{"id":"b","type":"rectangle","x":{edge},"y":0,"width":100,"height":60,"angle":0,"boundElements":[{{"id":"l","type":"arrow"}}],{COMMON}}}"##);
    let more = r##""endBinding":{"elementId":"b","fixedPoint":[0,0.5],"focus":0,"gap":1},"##;
    let cable = line("arrow", "[[0,0],[200,0]]", more).replace(r##""x":0,"y":0"##, &format!(r##""x":{},"y":30"##, edge - 200));
    let (mut h, mut d) = open(&[shape, cable]);
    d.ed.selection = vec!["l".into()];
    h.settle(&mut d);
    let was = text(&d);
    let over = sp(&d, edge as f32 - 100.0, 30.0);
    h.frame(&mut d, vec![Event::PointerMoved(over)]);
    h.key(&mut d, Key::Comma, Modifiers::NONE);
    h.key(&mut d, Key::ArrowRight, Modifiers::NONE);
    assert_eq!(text(&d), was);
    assert_eq!(d.history(), Some((false, false)));
}

// spec: DRAW-066
#[test]
fn draw_066_a_shape_that_an_end_lets_go_of_by_key_gets_a_new_version_and_a_drag_writes_as_before() {
    for by_keys in [true, false] {
        let (mut h, mut d) = cabled();
        d.ed.selection = vec!["l".into()];
        h.settle(&mut d);
        let was = text(&d);
        let versions = (el(&d, "a").version, el(&d, "b").version);
        if by_keys {
            let over = sp(&d, 200.0, 100.0);
            h.frame(&mut d, vec![Event::PointerMoved(over)]);
            h.key(&mut d, Key::Comma, Modifiers::NONE);
            h.key(&mut d, Key::ArrowDown, Modifiers::SHIFT);
        } else {
            drag(&mut h, &mut d, (300.0, 30.0), &[(250.0, 200.0)]);
        }
        assert!(el(&d, "b").extra["boundElements"].is_null(), "{by_keys}");
        // (the drag keeps the bytes it always wrote, DRAW-029)
        assert_eq!((el(&d, "a").version, el(&d, "b").version > versions.1), (versions.0, by_keys), "{by_keys}");
        d.undo();
        assert_eq!(text(&d), was, "{by_keys}");
    }
}

// spec: DRAW-066, UX-002
#[test]
fn draw_066_while_a_point_is_picked_the_delete_key_is_shown_once() {
    let (mut h, mut d) = bent();
    let p = sp(&d, 100.0, 100.0);
    h.frame(&mut d, vec![Event::PointerMoved(p)]);
    for pressed in [true, false] {
        h.frame(&mut d, vec![H::button(p, PointerButton::Secondary, pressed, Modifiers::NONE)]);
    }
    h.settle(&mut d);
    let key = h.ctx.format_shortcut(&egui::KeyboardShortcut::new(Modifiers::NONE, Key::Delete));
    let shown = h.texts.iter().filter(|t| **t == key).count();
    // (the word of the entry "Delete" may be the same as the name of the key)
    assert_eq!(shown, 1 + usize::from(key == tr("draw-menu-delete")), "{:?}", h.texts);
}

// spec: DRAW-066
#[test]
fn draw_066_a_file_that_cannot_store_points_says_so_for_remove_bends() {
    let mut d = DrawingDoc::new(PathBuf::from("a.canvas"), r#"{"nodes":[],"edges":[]}"#);
    assert_eq!(d.why_no_bends(), Some(tr("draw-bends-canvas")));
    crate::draw_editor::commands::Command::RemoveBends.run(&mut d, None);
    assert_eq!(d.ed.said, Some(tr("draw-bends-canvas")));
}
