//! Shift and Ctrl (Cmd on macOS) add to the selection (DRAW-058), and how a link opens now (DRAW-015), with real pointer events.
//! (A child module of `drawing::ui_tests`, which has the harness.)

use super::*;
use crate::diagram_canvas::resize_corners;
use crate::draw_editor::Tool;
use crate::drawing::follow::tests::{device, Built};
use crate::editor::EditorAction;

const KEYS: [Modifiers; 2] = [Modifiers::COMMAND, Modifiers::SHIFT];

/// Two devices "a" and "b", a person's group of "g" and "h", a single box "s".
struct Board {
    h: H,
    d: DrawingDoc,
    a: Built,
    b: Built,
}

fn add_box(d: &mut DrawingDoc, id: &str, at: (f32, f32)) {
    let mut e = d.new_element("rectangle", Pos2::new(at.0, at.1));
    (e.id, e.width, e.height, e.background_color) = (id.into(), 100.0, 60.0, "#a5d8ff".into());
    d.scene.elements.push(e);
}

fn board() -> Board {
    let mut d = DrawingDoc::new(PathBuf::from("add.excalidraw"), "");
    let (a, b) = (device(&mut d, (0.0, 0.0), "da"), device(&mut d, (300.0, 0.0), "db"));
    for body in [&a.body, &b.body] {
        d.scene.elements.iter_mut().find(|e| e.id == *body).unwrap().background_color = "#ffec99".into();
    }
    for (id, at) in [("g", (0.0, 200.0)), ("h", (150.0, 200.0)), ("s", (400.0, 200.0))] {
        add_box(&mut d, id, at);
    }
    d.ed.selection = vec!["g".into(), "h".into()];
    d.group_selection();
    d.ed.selection.clear();
    d.history = Default::default();
    let mut h = H::new();
    h.settle(&mut d);
    Board { h, d, a, b }
}

/// A point on each thing: device "a", device "b", the group and the single box.
const A: (f32, f32) = (50.0, 70.0);
const B: (f32, f32) = (350.0, 70.0);
const G: (f32, f32) = (50.0, 230.0);
const S: (f32, f32) = (450.0, 230.0);
const NOTHING: (f32, f32) = (300.0, 180.0);

fn at(d: &DrawingDoc, p: (f32, f32)) -> Pos2 {
    H::screen(d, Pos2::new(p.0, p.1))
}

/// One click, apart in time from the one before it, with `keys` held.
fn click(h: &mut H, d: &mut DrawingDoc, p: (f32, f32), keys: Modifiers) {
    for _ in 0..8 {
        h.frame(d, vec![]);
    }
    let p = at(d, p);
    h.mods = keys;
    h.click_at(d, p);
    h.mods = Modifiers::NONE;
}

/// A second click right after the first, both with `keys` held.
fn quick_clicks(h: &mut H, d: &mut DrawingDoc, first: (f32, f32), second: (f32, f32), keys: Modifiers) {
    for _ in 0..8 {
        h.frame(d, vec![]);
    }
    h.mods = keys;
    for p in [first, second] {
        let p = at(d, p);
        h.frame(d, vec![Event::PointerMoved(p)]);
        for pressed in [true, false] {
            h.frame(d, vec![H::button(p, PointerButton::Primary, pressed, keys)]);
        }
    }
    h.settle(d);
    h.mods = Modifiers::NONE;
}

fn drag(h: &mut H, d: &mut DrawingDoc, from: (f32, f32), to: (f32, f32), keys: Modifiers) {
    for _ in 0..8 {
        h.frame(d, vec![]);
    }
    let (from, to) = (at(d, from), at(d, to));
    h.mods = keys;
    h.drag(d, from, to);
    h.mods = Modifiers::NONE;
}

fn sorted(ids: &[&[String]]) -> Vec<String> {
    let mut all: Vec<String> = ids.concat();
    all.sort_unstable();
    all
}

fn selected(d: &DrawingDoc) -> Vec<String> {
    sorted(&[&d.ed.selection])
}

fn ids(ids: &[&str]) -> Vec<String> {
    ids.iter().map(|s| s.to_string()).collect()
}

// spec: DRAW-058
#[test]
fn draw_058_a_click_with_ctrl_or_shift_adds_and_takes_away_devices_groups_and_shapes() {
    for keys in KEYS {
        let Board { mut h, mut d, a, .. } = board();
        click(&mut h, &mut d, A, keys);
        click(&mut h, &mut d, G, keys);
        click(&mut h, &mut d, S, keys);
        assert_eq!(selected(&d), sorted(&[&a.all, &ids(&["g", "h", "s"])]), "{keys:?}: whole device, whole group, shape");
        click(&mut h, &mut d, NOTHING, keys);
        assert_eq!(d.ed.selection.len(), a.all.len() + 3, "{keys:?}: the empty canvas keeps the selection");
        click(&mut h, &mut d, A, keys);
        assert_eq!(selected(&d), ids(&["g", "h", "s"]), "{keys:?}: the device is taken out whole");
        click(&mut h, &mut d, G, keys);
        assert_eq!(selected(&d), ids(&["s"]), "{keys:?}: the group is taken out whole");
        click(&mut h, &mut d, NOTHING, Modifiers::NONE);
        assert!(d.ed.selection.is_empty(), "without a key the empty canvas clears");
    }
}

// spec: DRAW-058
#[test]
fn draw_058_move_copy_and_delete_act_on_all_that_was_added() {
    let Board { mut h, mut d, a, .. } = board();
    for p in [A, G, S] {
        click(&mut h, &mut d, p, Modifiers::COMMAND);
    }
    let all = sorted(&[&a.all, &ids(&["g", "h", "s"])]);
    let places = |d: &DrawingDoc| all.iter().map(|id| (el(d, id).x, el(d, id).y)).collect::<Vec<_>>();
    let was = places(&d);
    // Ctrl on a selected one drags them all
    drag(&mut h, &mut d, S, (S.0, S.1 + 40.0), Modifiers::COMMAND);
    assert_eq!(places(&d), was.iter().map(|p| (p.0, p.1 + 40.0)).collect::<Vec<_>>());
    let count = d.scene.live().count();
    h.frame(&mut d, vec![Event::Copy]);
    h.settle(&mut d);
    let text = crate::draw_editor::test_board(|b| b.text.clone().unwrap_or_default());
    h.frame(&mut d, vec![Event::Paste(text)]);
    h.settle(&mut d);
    assert_eq!(d.scene.live().count(), count + all.len(), "all of them are copied");
    d.undo();
    d.ed.selection = all.clone();
    h.key(&mut d, Key::Delete, Modifiers::NONE);
    assert_eq!(d.scene.live().count(), count - all.len());
}

// spec: DRAW-058
#[test]
fn draw_058_a_frame_drawn_with_ctrl_or_shift_adds() {
    for keys in KEYS {
        let Board { mut h, mut d, a, .. } = board();
        click(&mut h, &mut d, S, Modifiers::NONE);
        drag(&mut h, &mut d, (-40.0, -40.0), (240.0, 140.0), keys);
        assert_eq!(selected(&d), sorted(&[&a.all, &ids(&["s"])]), "{keys:?}");
        drag(&mut h, &mut d, (-40.0, -40.0), (240.0, 140.0), Modifiers::NONE);
        assert_eq!(selected(&d), sorted(&[&a.all]), "without a key the frame replaces");
    }
}

// spec: DRAW-058
#[test]
fn draw_058_a_quick_second_click_with_a_key_goes_into_nothing() {
    for keys in KEYS {
        let Board { mut h, mut d, a, b } = board();
        quick_clicks(&mut h, &mut d, A, A, keys);
        assert_eq!(d.ed.selection, Vec::<String>::new(), "{keys:?}: on and off again");
        quick_clicks(&mut h, &mut d, A, B, keys);
        assert_eq!(selected(&d), sorted(&[&a.all, &b.all]), "{keys:?}: two devices");
        quick_clicks(&mut h, &mut d, B, B, keys);
        assert_eq!(selected(&d), sorted(&[&a.all, &b.all]), "{keys:?}: off and on again");
    }
}

// spec: DRAW-058
#[test]
fn draw_058_ctrl_changes_neither_a_resize_nor_the_angle_of_a_line() {
    for (keys, kept) in [(Modifiers::COMMAND, false), (Modifiers::SHIFT, true)] {
        let Board { mut h, mut d, .. } = board();
        click(&mut h, &mut d, S, Modifiers::NONE);
        let bounds = d.selection_bounds().unwrap();
        let corner = resize_corners(bounds, d.ed.camera.zoom).map(|c| c.0).into_iter().max_by(|a, b| (a.x + a.y).total_cmp(&(b.x + b.y))).unwrap();
        drag(&mut h, &mut d, (corner.x, corner.y), (corner.x + 100.0, corner.y), keys);
        let box_s = el(&d, "s");
        assert!((box_s.width - 200.0).abs() < 8.0, "{keys:?}: {}", box_s.width);
        assert_eq!((box_s.height - 60.0).abs() > 30.0, kept, "{keys:?}: height {}", box_s.height);

        d.ed.tool = Tool::Line;
        let count = d.scene.elements.len();
        drag(&mut h, &mut d, (0.0, 350.0), (100.0, 370.0), keys);
        let line = &d.scene.elements[count];
        assert_eq!(line.points[1][1].abs() < 0.5, kept, "{keys:?}: {:?}", line.points);
    }
}

fn opened(h: &H) -> Vec<String> {
    h.actions
        .iter()
        .filter_map(|a| match a {
            DrawingAction::Editor(EditorAction::OpenLink { target, .. }) => Some(target.clone()),
            _ => None,
        })
        .collect()
}

fn right_click(h: &mut H, d: &mut DrawingDoc, p: (f32, f32)) {
    for _ in 0..8 {
        h.frame(d, vec![]);
    }
    let p = at(d, p);
    h.frame(d, vec![Event::PointerMoved(p)]);
    for pressed in [true, false] {
        h.frame(d, vec![H::button(p, PointerButton::Secondary, pressed, Modifiers::NONE)]);
    }
    h.settle(d);
}

fn has_open_link(d: &DrawingDoc) -> bool {
    d.ed.ui_rects.iter().any(|(k, _)| k == "menu:OpenLink")
}

/// The board with a link to a note that is not there on the single box.
fn linked() -> (H, DrawingDoc) {
    let Board { h, mut d, .. } = board();
    d.scene.elements.iter_mut().find(|e| e.id == "s").unwrap().extra.insert("link".into(), serde_json::json!("[[Nowhere]]"));
    (h, d)
}

// spec: DRAW-015, DRAW-058
#[test]
fn draw_015_ctrl_or_shift_on_a_shape_with_a_link_selects_and_the_mark_opens() {
    for keys in KEYS {
        let (mut h, mut d) = linked();
        click(&mut h, &mut d, S, keys);
        assert_eq!(selected(&d), ids(&["s"]), "{keys:?}");
        assert!(opened(&h).is_empty(), "{keys:?}: a click on the shape opens nothing");
        h.settle(&mut d);
        let view = View { origin: H::rect(&d, "canvas").min, offset: d.ed.camera.offset, zoom: d.ed.camera.zoom };
        let mark = d.links_on_screen(&view).into_iter().find(|l| l.0 == "s").unwrap().2.center();
        h.mods = keys;
        h.click_at(&mut d, mark);
        h.mods = Modifiers::NONE;
        assert_eq!(opened(&h), ["Nowhere"], "{keys:?}");
        assert!(matches!(h.actions.as_slice(), [DrawingAction::Editor(EditorAction::OpenLink { new_tab, .. })] if *new_tab == keys.shift), "Shift opens a new tab");
    }
}

// spec: DRAW-015, DRAW-040
#[test]
fn draw_015_open_link_stands_in_the_menu_of_a_shape_with_a_link_only() {
    let (mut h, mut d) = linked();
    right_click(&mut h, &mut d, A);
    assert!(!has_open_link(&d), "no link, no entry");
    h.key(&mut d, Key::Escape, Modifiers::NONE);
    right_click(&mut h, &mut d, S);
    assert!(has_open_link(&d));
    h.click(&mut d, "menu:OpenLink");
    assert_eq!(opened(&h), ["Nowhere"]);
    // the menu key opens it at the selection, once the keys no longer wait for what the link opens (DRAW-074)
    h.actions.clear();
    h.settle(&mut d);
    h.settle(&mut d);
    h.key(&mut d, Key::F10, Modifiers::SHIFT);
    h.settle(&mut d);
    assert!(has_open_link(&d));
    h.click(&mut d, "menu:OpenLink");
    assert_eq!(opened(&h), ["Nowhere"]);
}
