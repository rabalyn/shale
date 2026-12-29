//! The virtual selection (EDIT-262, EDIT-264, EDIT-266, EDIT-267, #399): a selection larger than the window, or one the view scrolled away from,
//! is the note's selection: the window does not grow for it, and every key that reads or replaces it works on the note. Vim-style editing
//! beyond the window answers as the whole note does.

use super::window_tests::{difference, generated_note, key, press_with, Duo, Solo, CTRL};
use super::*;
use egui::{Event, ImeEvent};

fn preedit(t: &str) -> Event {
    Event::Ime(ImeEvent::Preedit { text: t.into(), active_range_chars: None })
}

fn commit(t: &str) -> Event {
    Event::Ime(ImeEvent::Commit(t.into()))
}

fn same_after(duo: &mut Duo, events: Vec<Event>) -> Option<String> {
    duo.step(events);
    duo.settle();
    difference(duo)
}

// spec: EDIT-264
#[test]
fn edit_264_select_all_is_virtual_the_window_does_not_grow_and_every_key_that_reads_or_replaces_the_selection_works_on_the_note() {
    let note = generated_note(33, 1200);
    let none = Modifiers::NONE;
    let cases: Vec<(&str, Vec<Event>)> = vec![
        ("typing", vec![Event::Text("x".into())]),
        ("paste", vec![Event::Paste("pasted\nlines".into())]),
        ("Enter", vec![key(Key::Enter, none)]),
        ("Backspace", vec![key(Key::Backspace, none)]),
        ("Delete", vec![key(Key::Delete, none)]),
        ("Ctrl+Backspace", vec![key(Key::Backspace, CTRL)]),
        ("cut", vec![Event::Cut]),
        ("copy, then typing", vec![Event::Copy, Event::Text("y".into())]),
        ("copy only", vec![Event::Copy]),
        ("Left", vec![key(Key::ArrowLeft, none)]),
        ("Right, then typing", vec![key(Key::ArrowRight, none), Event::Text("z".into())]),
        ("input method", vec![preedit("k"), commit("か")]),
        ("Tab", vec![key(Key::Tab, none)]),
        ("Shift+Tab", vec![key(Key::Tab, Modifiers::SHIFT)]),
        ("Shift+Up, then cut", vec![key(Key::ArrowUp, Modifiers::SHIFT), Event::Cut]),
    ];
    for (name, events) in cases {
        let mut duo = Duo::new("virtual", note.clone(), 360.0, false);
        duo.place(30);
        assert_eq!(same_after(&mut duo, vec![key(Key::A, CTRL)]), None);
        let slice = duo.part.1.view.as_ref().expect("laid out").text().len();
        assert!(slice * 2 < note.len(), "{name}: select all did not make the window as large as the note: {slice} of {} bytes", note.len());
        // the text in view is painted as selected: the text box's own copy of the selection holds the whole slice
        let state = egui::text_edit::TextEditState::load(&duo.part.0.ctx, duo.part.1.id).and_then(|s| s.cursor.char_range()).expect("a state");
        assert_eq!((state.secondary.index.0, state.primary.index.0), (0, duo.part.1.view.as_ref().unwrap().index().len_chars()), "{name}: the slice is selected in the box");
        let (copied_w, copied_p) = (duo.whole.0.copied.len(), duo.part.0.copied.len());
        if let Some(d) = same_after(&mut duo, events) {
            panic!("{name}: {d}");
        }
        assert_eq!(duo.part.0.copied[copied_p..], duo.whole.0.copied[copied_w..], "{name}: what went to the clipboard");
        // typing, a paste, a cut and the rest are one step of the history: Ctrl+Z brings the note back
        if duo.part.2 != note {
            for _ in 0..30 {
                duo.step(vec![]);
            }
            assert_eq!(same_after(&mut duo, vec![key(Key::Z, CTRL)]), None, "{name}: undo");
            assert_eq!(duo.part.2, note, "{name}: one undo step brings the note back");
        }
    }
}

// spec: EDIT-264
#[test]
fn edit_264_a_selection_the_view_scrolled_away_from_is_copied_and_replaced_whole() {
    let mut duo = Duo::new("scrolled-sel", generated_note(35, 1500), 360.0, false);
    duo.place(30);
    assert_eq!(same_after(&mut duo, vec![key(Key::ArrowRight, Modifiers::SHIFT); 40]), None);
    duo.wheel(9000.0);
    duo.settle();
    assert_eq!(same_after(&mut duo, vec![Event::Copy]), None);
    assert_eq!(duo.part.0.copied, duo.whole.0.copied);
    assert_eq!(duo.part.0.copied.len(), 1);
    assert_eq!(same_after(&mut duo, vec![Event::Text("Q".into())]), None);
    assert_eq!(duo.part.2.chars().nth(30), Some('Q'));
}

/// A note of `lines` lines with the cursor at `focus`, its background measuring off: the tests count the work of the view alone (#1168).
fn solo_at(tag: &str, lines: usize, focus: usize) -> Solo {
    let mut solo = Solo::new(tag, generated_note(17, lines), 360.0, false);
    solo.ed.no_background = true;
    solo.ed.restore_selection_chars(&solo.rig.ctx.clone(), &solo.text.clone(), (focus, focus));
    solo.ed.request_focus = true;
    solo.frames(6);
    solo
}

// spec: EDIT-266
#[test]
fn edit_266_select_all_and_a_long_drag_format_and_lay_out_no_more_blocks_than_the_jump_to_the_same_place() {
    for lines in [1000usize, 100_000] {
        // select all: the view goes to the end of the note, which a jump there does too
        let mut a = solo_at(&format!("gate-all{lines}"), lines, 30);
        let w0 = a.work();
        a.frame(vec![key(Key::A, CTRL)]);
        a.frames(60);
        let all = (a.work().0 - w0.0, a.work().1 - w0.1);
        let mut j = solo_at(&format!("gate-jump{lines}"), lines, 30);
        let w1 = j.work();
        j.ed.pending_cursor = Some(j.text.chars().count());
        j.frames(60);
        let jump = (j.work().0 - w1.0, j.work().1 - w1.1);
        assert!(all.0 <= jump.0 + 4 && all.1 <= jump.1 + 4, "{lines} lines: select all formatted/laid out {all:?}, the jump {jump:?}");
        assert!(all.1 < 60, "{lines} lines: select all laid out {} blocks", all.1);
    }
    // a drag from the top through 50 000 lines: the anchor stays, the end is where the pointer is
    let mut s = solo_at("gate-drag", 50_000, 0);
    let w0 = s.work();
    let c = s.view().char_at(Pos2::new(100.0, 150.0));
    let p = s.view().char_rect(c).expect("in view").center();
    s.frame(vec![Event::PointerMoved(p)]);
    s.frame(vec![press_with(p, true, Modifiers::NONE)]);
    let q = Pos2::new(300.0, 100.0);
    s.wheel(900_000.0);
    s.frames(80);
    s.frame(vec![Event::PointerMoved(q)]);
    s.frame(vec![press_with(q, false, Modifiers::NONE)]);
    s.frames(10);
    let (primary, secondary) = s.ed.selection_chars(&s.rig.ctx).expect("a selection");
    let total = s.text.chars().count();
    assert_eq!(secondary, c, "the anchor of the drag stays where the press was");
    assert!(primary > total / 2, "the end of the drag is far down: {primary} of {total}");
    s.frame(vec![Event::Copy]);
    assert_eq!(s.rig.copied.last().map(|t| t.chars().count()), Some(primary - secondary), "copy reads the note's selection");
    let mut w = solo_at("gate-wheel", 50_000, 0);
    let w1 = w.work();
    w.wheel(900_000.0);
    w.frames(80);
    let (drag, wheel) = ((s.work().0 - w0.0, s.work().1 - w0.1), (w.work().0 - w1.0, w.work().1 - w1.1));
    assert!(drag.0 <= wheel.0 + 8 && drag.1 <= wheel.1 + 8, "the drag formatted/laid out {drag:?}, the wheel alone {wheel:?}");
}

// spec: EDIT-262
#[test]

fn edit_262_a_drag_while_the_view_scrolls_far_keeps_its_anchor_and_answers_as_the_whole_note_does() {
    let mut duo = Duo::new("edge-drag", generated_note(39, 1500), 360.0, false);
    duo.place(0);
    let c = duo.part.1.view.as_ref().expect("laid out").char_at(Pos2::new(100.0, 150.0));
    let p = duo.part.1.view.as_ref().and_then(|v| v.char_rect(c)).expect("in view").center();
    duo.step(vec![Event::PointerMoved(p)]);
    duo.step(vec![press_with(p, true, Modifiers::NONE)]);
    for _ in 0..6 {
        duo.wheel(1500.0);
        duo.settle();
        assert_eq!(duo.selection(false).map(|s| s.1), Some(c), "the anchor stays while the view scrolls");
    }
    let q = Pos2::new(200.0, 250.0);
    duo.step(vec![Event::PointerMoved(q)]);
    duo.step(vec![press_with(q, false, Modifiers::NONE)]);
    duo.settle();
    assert_eq!(difference(&duo), None);
    let (primary, secondary) = duo.selection(false).expect("a selection");
    assert_eq!(secondary, c);
    assert!(primary > c + 3000, "the drag went far: {primary}");
}

// spec: EDIT-267
#[test]
fn edit_267_vim_style_editing_over_more_than_the_window_answers_as_the_whole_note_does() {
    let none = Modifiers::NONE;
    let enter = || key(Key::Enter, none);
    let t = |s: &str| Event::Text(s.to_string());
    let cases: Vec<(&str, Vec<Vec<Event>>)> = vec![
        ("G and gg", vec![vec![t("G")], vec![t("gg")], vec![t("G")]]),
        ("V G d", vec![vec![t("V")], vec![t("G")], vec![t("d")]]),
        ("V G y, gg p", vec![vec![t("V")], vec![t("G")], vec![t("y")], vec![t("gg")], vec![t("p")]]),
        ("V G c and typing", vec![vec![t("V")], vec![t("G")], vec![t("c")], vec![t("new")], vec![key(Key::Escape, none)]]),
        ("v 5000j d", vec![vec![t("v")], vec![t("5000j")], vec![t("d")]]),
        ("search and n N", vec![vec![t("/beta")], vec![enter()], vec![t("n")], vec![t("n")], vec![t("N")]]),
        ("zz zt", vec![vec![t("G")], vec![t("zz")], vec![t("zt")], vec![t("gg")]]),
        ("5000j 900k", vec![vec![t("5000j")], vec![t("900k")], vec![t("x")]]),
        ("dG, u", vec![vec![t("dG")], vec![t("u")]]),
        ("dgg, u", vec![vec![t("j")], vec![t("dgg")], vec![t("u")]]),
        ("yG gg P", vec![vec![t("yG")], vec![t("gg")], vec![t("P")]]),
        ("G V gg d u", vec![vec![t("G")], vec![t("V")], vec![t("gg")], vec![t("d")], vec![t("u")]]),
    ];
    for (name, frames) in cases {
        let mut duo = Duo::new("vimfar", generated_note(37, 1500), 360.0, true);
        duo.place(duo.whole.2.chars().count() / 3);
        duo.settle();
        for (i, events) in frames.into_iter().enumerate() {
            duo.step(events);
            duo.settle();
            if let Some(d) = difference(&duo) {
                panic!("{name}, step {i}: {d}");
            }
            assert_eq!(duo.whole.1.vim.cursor, duo.part.1.vim.cursor, "{name}, step {i}: vim's cursor");
        }
    }
}
