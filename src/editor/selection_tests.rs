//! Keys in the order they came, a frame's bound, a far cursor and a far selection (EDIT-260 to EDIT-267, #399): two editors on the same note,
//! one that holds the whole note in its text box (the oracle: egui's own handling of the keys) and one that shows a window of it, get the
//! same events and must end with the same text and the same selection. No key may be lost, be done twice, or land elsewhere, and no edit
//! may touch text the user did not select.

use super::window_tests::{difference, generated_note, key, Duo, Solo, CMD, CTRL};
use super::*;
use egui::{os::OperatingSystem, Event, ImeEvent};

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
    // (on a Mac, Ctrl without Shift on the arrows, Home and End is the Emacs keys of the text box, which move nothing: the window does
    // as the box does there too, #1326)
    for os in [OperatingSystem::Nix, OperatingSystem::Mac] {
        for (name, events) in &cases {
            let mut duo = Duo::new("order", generated_note(25, 600), 360.0, false);
            duo.set_os(os);
            let total = chars_of(&duo);
            duo.place(total / 3);
            if let Some(d) = same_after(&mut duo, events.clone()) {
                panic!("{os:?}, {name}: {d}");
            }
        }
        // the second of the pair of the issue: the selection of the start of the note, then Shift with the end of the note is the whole
        // note, the end moving (Ctrl+Home and Ctrl+Shift+End; on a Mac Cmd+Up and Cmd+Shift+Down)
        let mut duo = Duo::new("order-sel", generated_note(25, 600), 360.0, false);
        duo.set_os(os);
        let total = chars_of(&duo);
        duo.place(total / 3);
        let (start, end) = if os == OperatingSystem::Mac { (key(Key::ArrowUp, CMD), key(Key::ArrowDown, CMD | Modifiers::SHIFT)) } else { (key(Key::Home, CTRL), key(Key::End, CTRL | Modifiers::SHIFT)) };
        assert_eq!(same_after(&mut duo, vec![start, end]), None, "{os:?}");
        assert_eq!(duo.selection(false), Some((total, 0)), "{os:?}");
    }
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
    for os in [OperatingSystem::Nix, OperatingSystem::Mac] {
        far_keys_on(os);
    }
}

/// EDIT-263 on one system: the app's keys are those of its keymap there (Save and Find are Cmd+S and Cmd+F on a Mac, where Ctrl+F is the
/// text box's Emacs key that moves the cursor, #1326).
fn far_keys_on(os: OperatingSystem) {
    let mut duo = Duo::new("farkeys", generated_note(23, 1500), 360.0, false);
    duo.set_os(os);
    duo.place(30);
    duo.wheel(9000.0);
    duo.settle();
    let base = duo.part.1.base;
    assert!(base.char > 100, "the view is far from the cursor: {base:?}");
    let mac = os == OperatingSystem::Mac;
    let keymap = crate::keys::Keymap::for_os(mac);
    let app_key = |a: crate::keys::Action| {
        let c = keymap.bindings(a)[0].0[0];
        (c.display(), key(c.key, c.event_modifiers(mac)))
    };
    // (the Page keys are not in the list: since EDIT-294 they move the cursor and scroll the view, so they act on a far cursor)
    let keys = [app_key(crate::keys::Action::Save), app_key(crate::keys::Action::NoteFind), ("F5".to_string(), key(Key::F5, Modifiers::NONE)), ("Ctrl+C with no selection".to_string(), Event::Copy)];
    for (name, e) in keys {
        duo.step(vec![e]);
        assert_eq!(duo.part.1.base, base, "{os:?}, {name} does not move the window");
        assert!(shows_text(&duo), "{os:?}, {name}: the view shows text");
        assert_eq!(duo.part.1.held_events(), 0, "{os:?}, {name} is not held");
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

// spec: EDIT-269
#[test]
fn edit_269_a_cell_edited_in_a_table_of_the_window_changes_that_table_and_not_the_first_one_of_the_slice() {
    let filler = |n: usize| (0..n).map(|i| format!("A line of text number {i} that is long enough to be a row of its own in the note.\n\n")).collect::<String>();
    // three tables with different headers, and three with the same text (the grid finds a table again by its source: the n-th of equal
    // sources must be the n-th table, not the first)
    for (name, heads) in [("different", ["first", "second", "third"]), ("equal", ["same", "same", "same"])] {
        let table = |t: &str| format!("| {t} | b |\n|---|---|\n| 1 | 2 |\n\n");
        let note = format!("{}{}{}{}{}{}", table(heads[0]), filler(300), table(heads[1]), filler(300), table(heads[2]), filler(1));
        let mut duo = Duo::new(&format!("table-window-{name}"), note.clone(), 360.0, false);
        let total = chars_of(&duo);
        duo.part.1.pending_cursor = Some(total);
        duo.whole.1.pending_cursor = Some(total);
        for _ in 0..41 {
            duo.step(vec![]);
        }
        let third = note.rfind(&format!("| {} |", heads[2])).expect("the third table");
        let second = note[..third].rfind(&format!("| {} |", heads[1])).expect("the second table");
        assert!(duo.part.1.base.char > note[..second].chars().count(), "{name}: the window starts after the second table: {:?}", duo.part.1.base);
        for whole in [true, false] {
            let (s, vault) = duo.side(whole);
            // a press on the painted text of the first cell of the header of the third table (the lowest of the cells of that text)
            let at =
                s.0.rects
                    .iter()
                    .filter(|(t, _)| t == heads[2])
                    .max_by(|a, b| a.1.center().y.total_cmp(&b.1.center().y))
                    .unwrap_or_else(|| panic!("the header of the third table is painted: {:?}", s.0.rects.iter().map(|r| r.0.clone()).collect::<Vec<_>>()))
                    .1
                    .center();
            for events in [vec![Event::PointerMoved(at), super::window_tests::press_with(at, true, Modifiers::NONE)], vec![Event::PointerMoved(at), super::window_tests::press_with(at, false, Modifiers::NONE)], vec![], vec![]] {
                s.0.frame(&mut s.1, &mut s.2, vault, events);
            }
            assert!(s.1.editing_cell().is_some(), "{name}, {}: a cell is edited after the press at {at:?}", if whole { "whole" } else { "window" });
            for events in [vec![Event::Text("Z".into())], vec![], vec![]] {
                s.0.frame(&mut s.1, &mut s.2, vault, events);
            }
        }
        duo.settle();
        for (who, text) in [("whole", &duo.whole.2), ("window", &duo.part.2)] {
            assert_eq!(text.matches('Z').count(), 1, "{name}, {who}: one change");
            assert!(text.find('Z').unwrap() > third, "{name}, {who}: the change is in the third table, not in an earlier one: at {} of {}", text.find('Z').unwrap(), third);
        }
        assert_eq!(difference(&duo), None);
    }
}

// spec: EDIT-260
#[test]
fn edit_260_what_one_frame_of_the_whole_note_editor_does_with_an_up_over_a_heading_is_what_two_frames_of_it_do_not() {
    // (seed 36, step 78 of the differential test: the oracle runs a batch in one frame, the window in the frames the edge keys cut it into)
    let none = Modifiers::NONE;
    let (c, s) = (CTRL, Modifiers::SHIFT);
    let t = |x: &str| Event::Text(x.into());
    let first: Vec<Event> = [vec![key(Key::A, c), key(Key::ArrowRight, none), t("word "), t("ö")], vec![key(Key::ArrowDown, none); 7], vec![key(Key::Backspace, none), Event::Copy, key(Key::ArrowUp, none), key(Key::Delete, none)]].concat();
    let second = vec![key(Key::Home, c | s), t("s"), key(Key::End, none), key(Key::ArrowRight, none)];
    let third = vec![key(Key::End, c | s), key(Key::ArrowRight, none), key(Key::Backspace, none), t("ö"), key(Key::Backspace, none)];
    let run = |whole: bool, frames: Vec<Vec<Event>>, gap: usize| {
        let mut solo = Solo::new("heading-up", "## s\n".to_string(), 360.0, whole);
        solo.ed.restore_selection_chars(&solo.rig.ctx.clone(), &solo.text.clone(), (5, 5));
        solo.ed.request_focus = true;
        solo.frames(6);
        let mut seen = Vec::new();
        for f in frames {
            solo.frame(f);
            seen.push(format!("{:?} {:?}", solo.text, solo.ed.selection_chars(&solo.rig.ctx)));
            for _ in 0..gap {
                solo.frame(vec![]);
                seen.push(format!("{:?} {:?}", solo.text, solo.ed.selection_chars(&solo.rig.ctx)));
            }
        }
        solo.frames(30);
        (solo.text, seen)
    };
    let one = run(true, vec![[first.clone(), second.clone(), third.clone()].concat()], 0);
    assert_eq!(one.0, "sword", "one frame of the whole-note editor");
    // The window does Ctrl+A before the frame lays the text out; the whole-note editor does it inside the frame, after the layout (in which
    // the lines near the cursor are raw, EDIT-017) was made. An Up in that frame lands in another column on the heading line. When Ctrl+A has
    // a frame of its own in the whole-note editor too, both agree: the keys are the same, only the layout the Up moves through differs.
    let rest = vec![key(Key::ArrowRight, none), t("word "), key(Key::ArrowUp, none), key(Key::Delete, none)];
    let whole_one_frame = run(true, vec![[vec![key(Key::A, c)], rest.clone()].concat()], 3).0;
    let whole_two_frames = run(true, vec![vec![key(Key::A, c)], rest.clone()], 3).0;
    let window_one_batch = run(false, vec![[vec![key(Key::A, c)], rest].concat()], 3).0;
    assert_ne!(whole_one_frame, whole_two_frames, "the layout of the frame the key came in is what the Up moves through");
    assert_eq!(whole_two_frames, window_one_batch, "the window does what the whole-note editor does when Ctrl+A has its own frame");
}

// spec: EDIT-262
#[test]
fn edit_270_a_click_in_the_window_moves_a_cursor_that_is_in_a_link_far_from_the_view() {
    // (seed 39 of the differential test: the cursor was in a `[[` link far below the view; the helper of the text box that lists the notes
    // got the cursor clamped to the slice's end, drew its list there, over the text the click was on, and the list took the click)
    let note = super::window_tests::generated_note_with(39, 1500, true);
    let mut duo = Duo::new("click-far", note, 360.0, false);
    let total = chars_of(&duo);
    let mut seen = Vec::new();
    for at in [700usize, 1500, 5000, total / 3] {
        duo.place(at);
        duo.settle();
        let c = duo.click(71848);
        seen.push((at, c, duo.selection(false), duo.selection(true)));
    }
    for (at, c, window, whole) in &seen {
        assert_eq!((c, window, whole), (&Some(714), &Some((714, 714)), &Some((714, 714))), "the cursor was at {at}: {seen:?}");
    }
}

// spec: EDIT-270
#[test]
fn edit_270_a_down_key_in_the_window_moves_a_cursor_that_is_after_an_unfinished_link_far_from_the_view() {
    // (seed 60 of the differential test: the cursor was after `[[Sta` far below the view; the whole-note editor lists the notes there, where
    // nobody sees the list, and the list takes the Down key. The window has no list for a cursor outside its slice: Down moves the cursor)
    let mut note = String::new();
    let mut at = 0;
    for i in 0..8000 {
        if i == 4000 {
            at = note.chars().count();
            note.push_str("see [[Sta\n\n");
        }
        note.push_str(&format!("line {i} of the note\n\n"));
    }
    let mut duo = Duo::new("down-far", note, 360.0, false);
    duo.place(at + "see [[Sta".chars().count());
    duo.wheel(-1.0e6);
    duo.settle();
    let base = duo.part.1.base;
    assert!(at + 9 < base.char || markdown::char_to_byte(&duo.whole.2, at + 9) > base.end, "the cursor is outside the slice the window shows: {base:?}");
    let from = duo.selection(false).expect("the window has a cursor").0;
    assert_eq!(from, at + 9, "the cursor stands after `[[Sta`");
    duo.step(vec![key(Key::ArrowDown, Modifiers::NONE)]);
    duo.settle();
    let to = duo.selection(false).expect("the window has a cursor").0;
    assert!(to > from, "the Down key moved the cursor from {from} to {to}");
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
