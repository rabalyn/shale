//! Keys of one frame act in the order they were pressed (DRAW-074), with every key of a test in ONE frame, as fast typing or a
//! stalled window brings them. (A child module of `drawing::ui_tests`, which has the harness.)

use super::*;
use crate::draw_editor::{test_board, Tool};

const NONE: Modifiers = Modifiers::NONE;
const CTRL: Modifiers = Modifiers::COMMAND;

fn down(key: Key, modifiers: Modifiers) -> Event {
    Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
}

fn up(key: Key) -> Event {
    Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers: NONE }
}

/// A key pressed and let go.
fn tap(key: Key) -> [Event; 2] {
    [down(key, NONE), up(key)]
}

/// A letter: its key and what it types.
fn letter(key: Key, typed: &str) -> [Event; 3] {
    [down(key, NONE), Event::Text(typed.into()), up(key)]
}

/// All of `events` in one frame, then the frames that what they opened needs.
fn at_once(h: &mut H, d: &mut DrawingDoc, events: Vec<Event>) {
    h.frame(d, events);
    h.settle(d);
    h.settle(d);
}

/// Two boxes "a" and "b", the canvas with the keyboard and `ids` selected.
fn boxes(ids: &[&str]) -> (H, DrawingDoc) {
    let mut d = DrawingDoc::new(PathBuf::from("order.excalidraw"), "");
    for (id, x) in [("a", 0.0), ("b", 200.0)] {
        let mut e = d.new_element("rectangle", Pos2::new(x, 0.0));
        e.id = id.to_string();
        e.width = 100.0;
        e.height = 60.0;
        d.scene.elements.push(e);
    }
    let mut h = H::new();
    h.settle(&mut d);
    let empty = H::screen(&d, Pos2::new(150.0, 250.0));
    h.click_at(&mut d, empty);
    d.ed.selection = ids.iter().map(|s| s.to_string()).collect();
    h.settle(&mut d);
    (h, d)
}

/// Nothing selected and the ring on "a".
fn ring_on_a() -> (H, DrawingDoc) {
    let (mut h, mut d) = boxes(&[]);
    for key in [Key::ArrowRight, Key::ArrowLeft] {
        at_once(&mut h, &mut d, tap(key).to_vec());
    }
    assert_eq!(ringed(&d), "a");
    (h, d)
}

fn ringed(d: &DrawingDoc) -> &str {
    d.ed.ring.ringed().map_or("", |r| r.0)
}

fn live(d: &DrawingDoc) -> usize {
    d.scene.live().count()
}

fn kept(d: &DrawingDoc) -> bool {
    !el(d, "a").is_deleted
}

// spec: DRAW-074
#[test]
fn draw_074_what_follows_enter_is_the_text_box_s() {
    for key in [Key::Backspace, Key::Delete] {
        let (mut h, mut d) = boxes(&["a"]);
        at_once(&mut h, &mut d, [tap(Key::Enter), tap(key)].concat());
        assert!(kept(&d), "Enter then {key:?} deleted the shape");
        assert!(d.ed.editing_text.is_some(), "Enter then {key:?}: the box is open");
    }
}

// spec: DRAW-074
#[test]
fn draw_074_letters_and_backspace_after_enter_are_typed_into_the_box() {
    let (mut h, mut d) = boxes(&["a"]);
    let events = [&tap(Key::Enter)[..], &letter(Key::X, "x"), &letter(Key::Y, "y"), &tap(Key::Backspace)].concat();
    at_once(&mut h, &mut d, events);
    assert_eq!(d.ed.text_buf, "x");
    assert!(kept(&d));
    assert_eq!(d.ed.tool, Tool::Select);
}

// spec: DRAW-074
#[test]
fn draw_074_delete_after_the_connect_key_does_not_reach_the_shape() {
    let (mut h, mut d) = boxes(&["a"]);
    at_once(&mut h, &mut d, [tap(Key::C), tap(Key::Delete)].concat());
    assert!(d.ed.ui_rects.iter().any(|r| r.0 == "connect-search"), "the list is open");
    assert!(kept(&d));
}

// spec: DRAW-074, DRAW-072
#[test]
fn draw_074_the_tool_is_chosen_before_enter_places_its_shape() {
    let (mut h, mut d) = boxes(&[]);
    at_once(&mut h, &mut d, [tap(Key::R), tap(Key::Enter)].concat());
    assert_eq!(live(&d), 3, "r then Enter places a rectangle");
    let (mut h, mut d) = boxes(&[]);
    at_once(&mut h, &mut d, [tap(Key::Enter), tap(Key::R)].concat());
    assert_eq!((live(&d), d.ed.tool), (2, Tool::Rectangle), "Enter then r places nothing");
}

// spec: DRAW-074
#[test]
fn draw_074_the_last_pressed_tool_is_the_tool() {
    let (mut h, mut d) = boxes(&[]);
    at_once(&mut h, &mut d, [tap(Key::O), tap(Key::R)].concat());
    assert_eq!(d.ed.tool, Tool::Rectangle);
}

// spec: DRAW-074
#[test]
fn draw_074_three_presses_of_one_key_act_three_times() {
    let (mut h, mut d) = boxes(&["a"]);
    // let go each time: a key that comes down again without that is a held one repeating, which is one press
    let press = [down(Key::D, CTRL), up(Key::D)];
    at_once(&mut h, &mut d, [&press[..]; 3].concat());
    assert_eq!(live(&d), 5);
    let (mut h, mut d) = boxes(&["a"]);
    at_once(&mut h, &mut d, [tap(Key::ArrowRight), tap(Key::ArrowRight), tap(Key::ArrowRight)].concat());
    assert_eq!(el(&d, "a").x, 3.0);
    for x in [2.0, 1.0, 0.0] {
        d.undo();
        assert_eq!(el(&d, "a").x, x, "a step for each press, as with a frame for each");
    }
}

// spec: DRAW-074, DRAW-070
#[test]
fn draw_074_an_arrow_and_delete_are_two_steps_in_that_order() {
    let (mut h, mut d) = boxes(&["a"]);
    at_once(&mut h, &mut d, [tap(Key::ArrowRight), tap(Key::Delete)].concat());
    assert!(!kept(&d));
    d.undo();
    assert!(kept(&d));
    assert_eq!(el(&d, "a").x, 1.0);
    d.undo();
    assert_eq!(el(&d, "a").x, 0.0);
}

// spec: DRAW-074, DRAW-070
#[test]
fn draw_074_another_key_ends_the_step_of_a_held_arrow_before_it_acts() {
    let (mut h, mut d) = boxes(&["a"]);
    // the arrow stays down, and repeats after the duplicate
    at_once(&mut h, &mut d, vec![down(Key::ArrowRight, NONE), down(Key::D, CTRL), down(Key::ArrowRight, NONE)]);
    assert_eq!(live(&d), 3);
    d.undo();
    assert_eq!(live(&d), 3, "the move of the copy is a step of its own");
    d.undo();
    assert_eq!((live(&d), el(&d, "a").x), (2, 1.0));
    d.undo();
    assert_eq!(el(&d, "a").x, 0.0);
}

// spec: DRAW-074
#[test]
fn draw_074_delete_after_ctrl_d_removes_only_the_copy() {
    let (mut h, mut d) = boxes(&["a"]);
    let [del, released] = tap(Key::Delete);
    at_once(&mut h, &mut d, vec![down(Key::D, CTRL), del, released]);
    assert_eq!(live(&d), 2);
    assert!(kept(&d));
}

// spec: DRAW-074, DRAW-043
#[test]
fn draw_074_copy_is_done_before_a_delete_that_follows_it() {
    test_board(|b| *b = Default::default());
    let (mut h, mut d) = boxes(&["a"]);
    let [del, released] = tap(Key::Delete);
    at_once(&mut h, &mut d, vec![Event::Copy, del, released]);
    assert!(!kept(&d));
    let copied = test_board(|b| b.text.clone()).expect("the copy was made");
    assert!(copied.contains("\"rectangle\""), "{copied}");
}

// spec: DRAW-074, DRAW-043
#[test]
fn draw_074_delete_after_paste_removes_what_was_pasted() {
    test_board(|b| *b = Default::default());
    let (mut h, mut d) = boxes(&["a"]);
    at_once(&mut h, &mut d, vec![Event::Copy]);
    let text = test_board(|b| b.text.clone()).expect("the copy was made");
    let [del, released] = tap(Key::Delete);
    at_once(&mut h, &mut d, vec![Event::Paste(text), del, released]);
    assert!(kept(&d), "the old selection was deleted");
    assert_eq!(live(&d), 2);
}

// spec: DRAW-074, DRAW-040
#[test]
fn draw_074_enter_after_the_menu_key_takes_the_first_entry() {
    test_board(|b| *b = Default::default());
    let (mut h, mut d) = boxes(&["a"]);
    let [enter, released] = tap(Key::Enter);
    at_once(&mut h, &mut d, vec![down(Key::F10, Modifiers::SHIFT), enter, released]);
    assert!(d.ed.editing_text.is_none(), "Enter acted on the drawing");
    assert!(!kept(&d), "the first entry is Cut");
    assert!(test_board(|b| b.text.is_some()));
}

// spec: DRAW-074, DRAW-069
#[test]
fn draw_074_space_after_an_arrow_takes_the_item_the_arrow_went_to() {
    let (mut h, mut d) = ring_on_a();
    at_once(&mut h, &mut d, [tap(Key::ArrowRight), tap(Key::Space)].concat());
    assert_eq!((d.ed.selection.as_slice(), ringed(&d)), (&["b".to_string()][..], "b"));
}

// spec: DRAW-074, DRAW-069
#[test]
fn draw_074_space_before_an_arrow_takes_the_item_that_was_ringed() {
    let (mut h, mut d) = ring_on_a();
    at_once(&mut h, &mut d, [tap(Key::Space), tap(Key::ArrowRight)].concat());
    assert_eq!(d.ed.selection, ["a"]);
    assert_eq!((el(&d, "a").x, el(&d, "b").x), (1.0, 200.0), "the arrow then moves what Space took");
}

// spec: DRAW-074, DRAW-069
#[test]
fn draw_074_space_twice_takes_the_item_and_lets_it_go() {
    let (mut h, mut d) = ring_on_a();
    at_once(&mut h, &mut d, [tap(Key::Space), tap(Key::Space)].concat());
    assert!(d.ed.selection.is_empty(), "{:?}", d.ed.selection);
    at_once(&mut h, &mut d, [tap(Key::Space), tap(Key::Space), tap(Key::Space)].concat());
    assert_eq!(d.ed.selection, ["a"]);
}

// spec: DRAW-074, DRAW-069
#[test]
fn draw_074_a_release_of_space_counts_for_its_own_press_only() {
    let (mut h, mut d) = ring_on_a();
    // a release with nothing held stands before the press: the press is still held
    at_once(&mut h, &mut d, vec![up(Key::Space), down(Key::Space, NONE), down(Key::ArrowRight, NONE), up(Key::ArrowRight)]);
    assert!(d.ed.selection.is_empty(), "{:?}", d.ed.selection);
    at_once(&mut h, &mut d, vec![up(Key::Space)]);
    assert_eq!(d.ed.selection, ["b"]);
}

// spec: DRAW-074, DRAW-073
#[test]
fn draw_074_a_key_right_after_the_style_entry_does_not_reach_the_shape() {
    let (mut h, mut d) = boxes(&["a"]);
    at_once(&mut h, &mut d, vec![down(Key::F10, Modifiers::SHIFT), up(Key::F10)]);
    let style = H::rect(&d, "menu:Style");
    for _ in 0..40 {
        let focused = h.ctx.memory(|m| m.focused()).and_then(|id| h.ctx.read_response(id));
        if focused.is_some_and(|r| r.rect == style) {
            break;
        }
        at_once(&mut h, &mut d, tap(Key::Tab).to_vec());
    }
    // the next frame, before the panel has the keyboard
    h.frame(&mut d, tap(Key::Enter).to_vec());
    at_once(&mut h, &mut d, tap(Key::Delete).to_vec());
    assert!(kept(&d), "Delete reached the shape while the style panel was opening");
}

// spec: DRAW-074, DRAW-069
#[test]
fn draw_074_a_release_after_the_only_press_counts_after_it() {
    for (release_first, taken) in [(false, "b"), (true, "a")] {
        let (mut h, mut d) = ring_on_a();
        at_once(&mut h, &mut d, vec![down(Key::Space, NONE)]);
        let right = down(Key::ArrowRight, NONE);
        let events = if release_first { vec![up(Key::Space), right] } else { vec![right, up(Key::Space)] };
        at_once(&mut h, &mut d, events);
        assert_eq!(d.ed.selection, [taken], "release first: {release_first}");
    }
}

// spec: DRAW-074, DRAW-014
#[test]
fn draw_074_an_esc_before_enter_does_not_close_the_box_that_enter_opens() {
    let (mut h, mut d) = boxes(&[]);
    // a tool that Esc leaves, so that the canvas keeps the keyboard
    d.ed.tool = Tool::Hand;
    h.settle(&mut d);
    at_once(&mut h, &mut d, [tap(Key::Escape), tap(Key::T), tap(Key::Enter)].concat());
    assert!(d.ed.editing_text.is_some(), "the older Esc closed the box");
    assert_eq!(live(&d), 3);
}

/// A canvas file, which is only shown: the keyboard on it and the pointer over an empty spot.
fn shown() -> (H, DrawingDoc) {
    let text = r#"{"nodes":[{"id":"a","type":"text","text":"a","x":0,"y":0,"width":100,"height":60}],"edges":[]}"#;
    let mut d = DrawingDoc::new(PathBuf::from("order.canvas"), text);
    let mut h = H::new();
    h.settle(&mut d);
    let empty = d.ed.canvas.left_top() + Vec2::new(30.0, 200.0);
    h.click_at(&mut d, empty);
    h.settle(&mut d);
    (h, d)
}

// spec: DRAW-074, DRAW-040
#[test]
fn draw_074_a_key_after_the_menu_key_acts_in_the_menu_of_a_shown_drawing() {
    for key in [Key::ArrowRight, Key::Enter] {
        let (mut h, mut d) = shown();
        d.ed.camera.offset = Vec2::splat(500.0);
        h.settle(&mut d);
        let before = d.file_text();
        let [press, released] = tap(key);
        at_once(&mut h, &mut d, vec![down(Key::F10, Modifiers::SHIFT), press, released]);
        assert_eq!(d.ed.ring.ringed(), None, "{key:?} went to the drawing behind the menu");
        assert_eq!(d.file_text(), before);
        if key == Key::Enter {
            assert_ne!(d.ed.camera.offset, Vec2::splat(500.0), "the first entry, Fit to view, was not taken");
        }
    }
}

/// One frame in which the app says that its menu key was pressed, as it does before it draws a view; then two more.
fn with_menu_key(h: &mut H, d: &mut DrawingDoc, events: Vec<Event>) {
    crate::clickable::menu_key::frame(&h.ctx, true);
    h.frame(d, events);
    crate::clickable::menu_key::frame(&h.ctx, false);
    h.settle(d);
    h.settle(d);
}

fn menu_open(d: &DrawingDoc) -> bool {
    d.ed.ui_rects.iter().any(|(k, _)| k.starts_with("menu:"))
}

// spec: DRAW-074, UX-002
#[test]
fn draw_074_the_presses_of_the_menu_key_s_frame_act_before_the_menu_opens() {
    let (mut h, mut d) = boxes(&["a"]);
    with_menu_key(&mut h, &mut d, [tap(Key::ArrowRight), tap(Key::Delete)].concat());
    assert_eq!(el(&d, "a").x, 1.0, "the arrow");
    assert!(!kept(&d), "Delete was typed before the menu key, not into the menu");
    assert!(menu_open(&d));
}

// spec: DRAW-074, UX-002
#[test]
fn draw_074_the_menu_key_after_a_press_that_opened_something_is_left_to_it() {
    let (mut h, mut d) = boxes(&["a"]);
    with_menu_key(&mut h, &mut d, tap(Key::Enter).to_vec());
    assert!(d.ed.editing_text.is_some());
    assert!(!menu_open(&d));
}

// spec: DRAW-074, UX-002
#[test]
fn draw_074_a_key_after_the_frame_of_the_menu_key_is_the_menu_s() {
    let (mut h, mut d) = boxes(&["a"]);
    with_menu_key(&mut h, &mut d, Vec::new());
    assert!(menu_open(&d));
    at_once(&mut h, &mut d, tap(Key::Delete).to_vec());
    assert!(kept(&d));
}
