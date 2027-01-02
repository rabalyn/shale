//! The key of the shape picker and what is typed after it in the same frame (DRAW-074).

use super::*;

fn event(key: Key, pressed: bool) -> Event {
    Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE }
}

/// The panel offered, a box selected and the canvas with the keyboard.
fn selected() -> H {
    let mut h = H::new("a.excalidraw", "");
    let mut e = h.d.new_element("rectangle", Pos2::new(0.0, 0.0));
    e.id = "a".to_string();
    e.width = 100.0;
    e.height = 60.0;
    h.d.scene.elements.push(e);
    h.d.changed();
    h.settle();
    let at = h.d.ed.canvas.center() + Vec2::new(0.0, 200.0);
    h.click_at(at);
    h.d.ed.selection = vec!["a".to_string()];
    h.settle();
    h
}

fn at_once(h: &mut H, events: Vec<Event>) {
    h.frame(events);
    h.settle();
    h.settle();
}

// spec: DRAW-074, SHAPE-020
#[test]
fn draw_074_backspace_after_the_picker_key_does_not_reach_the_shape() {
    let mut h = selected();
    at_once(&mut h, vec![event(Key::I, true), event(Key::I, false), event(Key::Backspace, true), event(Key::Backspace, false)]);
    assert_eq!(h.d.scene.live().count(), 1, "the shape was deleted");
    assert!(h.find("picker-search").is_some(), "the picker is open");
}

// spec: DRAW-074, SHAPE-020
#[test]
fn draw_074_letters_after_the_picker_key_are_searched_for() {
    let mut h = selected();
    let mut events = vec![event(Key::I, true), event(Key::I, false)];
    for (key, typed) in [(Key::P, "p"), (Key::L, "l"), (Key::A, "a")] {
        events.extend([event(key, true), Event::Text(typed.into()), event(key, false)]);
    }
    at_once(&mut h, events);
    assert!(h.texts.iter().any(|t| t == "pla"), "{:?}", h.texts);
    assert_eq!(h.d.ed.tool, crate::draw_editor::Tool::Select, "no letter chose a tool");
}
