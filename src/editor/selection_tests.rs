//! Keys in the order they came, a frame's bound, a far cursor and a far selection (EDIT-260 to EDIT-267, #399): two editors on the same note,
//! one that holds the whole note in its text box (the oracle: egui's own handling of the keys) and one that shows a window of it, get the
//! same events and must end with the same text and the same selection. No key may be lost, be done twice, or land elsewhere, and no edit
//! may touch text the user did not select.

use super::window_tests::{difference, generated_note, key, Duo, CTRL};
use super::*;
use egui::{Event, ImeEvent};

/// Whether the text box of the window editor shows some text in the view (a frame whose window is elsewhere shows blank space).
fn shows_text(duo: &Duo) -> bool {
    let v = duo.part.1.view.clone().expect("a frame was laid out");
    !v.visible_chars(Rect::from_min_size(Pos2::ZERO, Vec2::new(700.0, duo.part.0.height))).is_empty()
}

fn chars_of(duo: &Duo) -> usize {
    duo.whole.2.chars().count()
}

/// Run the events as one frame, let the keys that were held back come, and say what differs from the whole note's text box.
fn same_after(duo: &mut Duo, events: Vec<Event>) -> Option<String> {
    duo.step(events);
    duo.settle();
    difference(duo)
}

// spec: EDIT-262
#[test]
fn edit_262_a_click_with_shift_with_the_cursor_far_from_the_view_keeps_the_cursor_as_the_other_end() {
    let mut duo = Duo::new("shiftclick", generated_note(21, 1500), 360.0, false);
    duo.place(30);
    duo.wheel(9000.0);
    duo.settle();
    duo.click_with(37, Modifiers::SHIFT).expect("both editors show a char to click on");
    duo.settle();
    let whole = duo.selection(true).expect("a selection");
    assert_eq!(whole.1, 30, "the cursor stays one end of the selection in the text box that holds the whole note");
    assert_eq!(duo.selection(false), Some(whole), "the cursor far from the view stays the other end in the window");
    // typing replaces what is selected, and nothing else
    let before = chars_of(&duo);
    assert_eq!(same_after(&mut duo, vec![Event::Text("Q".into())]), None);
    let selected = whole.0.max(whole.1) - whole.0.min(whole.1);
    assert_eq!(chars_of(&duo), before - selected + 1, "the selected text and nothing else was replaced");
    assert_eq!(duo.part.2.chars().nth(whole.0.min(whole.1)), Some('Q'));
}

// spec: EDIT-260
#[test]
fn edit_260_events_of_one_frame_take_effect_in_the_order_they_came() {
    let cases: Vec<(&str, Vec<Event>)> = vec![
        ("text, then Ctrl+End", vec![Event::Text("Q".into()), key(Key::End, CTRL)]),
        ("Ctrl+Home, then Ctrl+Shift+End", vec![key(Key::Home, CTRL), key(Key::End, CTRL | Modifiers::SHIFT)]),
        ("Ctrl+End, then text", vec![key(Key::End, CTRL), Event::Text("Z".into())]),
        ("text, Ctrl+A, text", vec![Event::Text("a".into()), key(Key::A, CTRL), Event::Text("b".into())]),
        ("Down, Ctrl+End, Up, Ctrl+Up, Enter", vec![key(Key::ArrowDown, Modifiers::NONE), key(Key::End, CTRL), key(Key::ArrowUp, Modifiers::NONE), key(Key::ArrowUp, CTRL), key(Key::Enter, Modifiers::NONE)]),
        ("Ctrl+Home, Ctrl+End, Ctrl+Home, text", vec![key(Key::Home, CTRL), key(Key::End, CTRL), key(Key::Home, CTRL), Event::Text("x".into())]),
        ("Ctrl+A, Backspace, text", vec![key(Key::A, CTRL), key(Key::Backspace, Modifiers::NONE), Event::Text("n".into())]),
    ];
    for (name, events) in cases {
        let mut duo = Duo::new("order", generated_note(25, 600), 360.0, false);
        let total = chars_of(&duo);
        duo.place(total / 3);
        if let Some(d) = same_after(&mut duo, events) {
            panic!("{name}: {d}");
        }
    }
    // the second of the pair of the issue: the selection of Ctrl+Home, then Ctrl+Shift+End is the whole note, the end moving
    let mut duo = Duo::new("order-sel", generated_note(25, 600), 360.0, false);
    let total = chars_of(&duo);
    duo.place(total / 3);
    assert_eq!(same_after(&mut duo, vec![key(Key::Home, CTRL), key(Key::End, CTRL | Modifiers::SHIFT)]), None);
    assert_eq!(duo.selection(false), Some((total, 0)));
}

// spec: EDIT-261
#[test]
fn edit_261_a_frame_with_many_cursor_events_loses_none_of_them() {
    let many = |n: usize, e: Event| vec![e; n];
    let down = |n| many(n, key(Key::ArrowDown, Modifiers::NONE));
    let cases: Vec<(&str, Vec<Event>)> = vec![
        ("200 times Down", down(200)),
        ("200 times Backspace", many(200, key(Key::Backspace, Modifiers::NONE))),
        ("200 times Up", many(200, key(Key::ArrowUp, Modifiers::NONE))),
        ("150 times Shift+Down, then text", [many(150, key(Key::ArrowDown, Modifiers::SHIFT)), vec![Event::Text("x".into())]].concat()),
        ("60 times Ctrl+Right", many(60, key(Key::ArrowRight, CTRL))),
        ("300 times Right", many(300, key(Key::ArrowRight, Modifiers::NONE))),
        ("200 times Delete", many(200, key(Key::Delete, Modifiers::NONE))),
        ("Down and text mixed", (0..80).flat_map(|i| [key(Key::ArrowDown, Modifiers::NONE), Event::Text(format!("{i}"))]).collect()),
    ];
    for (name, events) in cases {
        let mut duo = Duo::new("bound", generated_note(27, 1500), 360.0, false);
        let total = chars_of(&duo);
        duo.place(total / 3);
        if let Some(d) = same_after(&mut duo, events) {
            panic!("{name}: {d}");
        }
    }
    // a note whose blocks are single long lines: a few events cross whole blocks
    let line = |i: usize| format!("{} ", (0..400).map(|j| format!("w{}", (i * 7 + j) % 97)).collect::<Vec<_>>().join(" "));
    let long: String = (0..60).map(|i| format!("{}\n\n", line(i).trim_end())).collect();
    for n in [30usize, 120] {
        let mut duo = Duo::new("bound-long", long.clone(), 360.0, false);
        let total = chars_of(&duo);
        duo.place(total / 2);
        if let Some(d) = same_after(&mut duo, down(n)) {
            panic!("{n} times Down in a note of long lines: {d}");
        }
    }
}

// spec: EDIT-263
#[test]
fn edit_263_a_key_that_does_nothing_to_the_cursor_leaves_the_window_and_one_that_acts_on_a_far_cursor_waits_for_the_view() {
    let mut duo = Duo::new("farkeys", generated_note(23, 1500), 360.0, false);
    duo.place(30);
    duo.wheel(9000.0);
    duo.settle();
    let base = duo.part.1.base;
    assert!(base.char > 100, "the view is far from the cursor: {base:?}");
    for (name, e) in [
        ("Ctrl+S", key(Key::S, CTRL)),
        ("Ctrl+F", key(Key::F, CTRL)),
        ("F5", key(Key::F5, Modifiers::NONE)),
        ("Ctrl+C with no selection", Event::Copy),
        ("PageDown", key(Key::PageDown, Modifiers::NONE)),
    ] {
        duo.step(vec![e]);
        assert_eq!(duo.part.1.base, base, "{name} does not move the window");
        assert!(shows_text(&duo), "{name}: the view shows text");
        assert_eq!(duo.part.1.held_events(), 0, "{name} is not held");
    }
    // typing with the cursor far away: no frame shows blank space, the text goes where the cursor is, nothing is typed twice
    duo.step(vec![Event::Text("Q".into())]);
    assert!(shows_text(&duo), "the frame of the key shows text, not blank space");
    let mut blank = 0;
    for _ in 0..40 {
        duo.step(vec![]);
        blank += usize::from(!shows_text(&duo));
    }
    assert_eq!(blank, 0, "no frame between the key and the end of the jump shows blank space");
    assert_eq!(difference(&duo), None);
    assert_eq!(duo.part.2.chars().filter(|c| *c == 'Q').count(), duo.whole.2.chars().filter(|c| *c == 'Q').count());
    assert_eq!(duo.part.2.chars().nth(30), Some('Q'), "typed at the cursor");
}

// spec: EDIT-260
#[test]
fn edit_260_select_all_takes_the_view_to_the_end_of_the_note_as_the_whole_note_does() {
    let mut duo = Duo::new("selall", generated_note(29, 800), 360.0, false);
    duo.place(30);
    assert_eq!(same_after(&mut duo, vec![key(Key::A, CTRL)]), None);
    let total = chars_of(&duo);
    assert_eq!(duo.selection(false), Some((total, 0)));
    let screen = |h: f32| Rect::from_min_size(Pos2::ZERO, Vec2::new(700.0, h));
    let (a, b) = (duo.whole.1.view.clone().unwrap().visible_chars(screen(360.0)), duo.part.1.view.clone().unwrap().visible_chars(screen(360.0)));
    assert!(a.end > total * 8 / 10, "the text box that holds the whole note shows the end of the note after select all: {a:?} of {total}");
    assert!(b.end > total * 8 / 10, "so does the window: {b:?}, the whole note {a:?}");
}

fn preedit(t: &str) -> Event {
    Event::Ime(ImeEvent::Preedit { text: t.into(), active_range_chars: None })
}

fn commit(t: &str) -> Event {
    Event::Ime(ImeEvent::Commit(t.into()))
}

/// The frames of one composition: the input method shows candidates, commits, and a plain key goes on typing.
fn compose(duo: &mut Duo, what: &str) {
    for events in [vec![preedit("k")], vec![preedit("ka")], vec![commit("か")], vec![Event::Text("x".into())]] {
        if let Some(d) = same_after(duo, events.clone()) {
            panic!("{what}: after {events:?}: {d}");
        }
    }
}

// spec: EDIT-265
#[test]
fn edit_265_an_input_method_composes_and_commits_at_the_edge_of_a_block_with_a_far_cursor_and_over_a_selection() {
    let note = generated_note(31, 1200);
    let starts: Vec<usize> = {
        let duo = Duo::new("ime-probe", note.clone(), 360.0, false);
        (1..4).filter_map(|i| duo.part.1.win.blocks().block(i).map(|h| h.char)).collect()
    };
    assert!(starts.len() >= 2, "the note has blocks: {starts:?}");
    // at the edge of a block: at its start, and at the end of the one before
    for at in starts.iter().flat_map(|c| [*c, c - 1]) {
        let mut duo = Duo::new("ime-edge", note.clone(), 360.0, false);
        duo.place(at);
        compose(&mut duo, &format!("at the block edge {at}"));
    }
    // with a far cursor
    let mut duo = Duo::new("ime-far", note.clone(), 360.0, false);
    duo.place(30);
    duo.wheel(9000.0);
    duo.settle();
    compose(&mut duo, "with a far cursor");
    // over a selection (a near one and a far one)
    let mut duo = Duo::new("ime-sel", note.clone(), 360.0, false);
    duo.place(30);
    assert_eq!(same_after(&mut duo, vec![key(Key::ArrowRight, Modifiers::SHIFT); 6]), None);
    compose(&mut duo, "over a selection");
    let mut duo = Duo::new("ime-far-sel", note, 360.0, false);
    duo.place(30);
    assert_eq!(same_after(&mut duo, vec![key(Key::A, CTRL)]), None);
    compose(&mut duo, "over the whole note selected");
}
