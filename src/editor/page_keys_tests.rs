//! Page Up and Page Down, and vim's Ctrl+F, Ctrl+B, Ctrl+D and Ctrl+U (EDIT-294, #1209), in the editor that holds the whole note and
//! in the windowed one. The tests count lines and chars and compare where things are on the screen with each other; none of them
//! reads a clock.

use super::window_tests::{key, Solo, CTRL};
use super::*;
use crate::vim::Mode;
use egui::Event;

/// The width of every line of the long note: 35 chars and the line break.
const WIDE: usize = 36;

/// A note of `n` lines that are all as wide, without a break at the end.
fn lines(n: usize) -> String {
    (0..n).map(|i| format!("line {i:03} abcdefghijklmnopqrstuvwxyz")).collect::<Vec<_>>().join("\n")
}

/// An editor of a screen of 300 points on `text`, laid out (a windowed one has measured all its blocks).
fn solo(tag: &str, text: String, whole: bool) -> Solo {
    let mut s = Solo::new(tag, text, 300.0, whole);
    s.frames(6);
    for _ in 0..4000 {
        if s.ed.win.blocks().all_measured() {
            break;
        }
        s.frame(vec![]);
    }
    s.frames(6);
    s
}

/// The cursor at the char `c`, with the keyboard.
fn place(s: &mut Solo, c: usize) {
    let (ctx, text) = (s.rig.ctx.clone(), s.text.clone());
    s.ed.restore_selection_chars(&ctx, &text, (c, c));
    s.ed.request_focus = true;
    s.frames(6);
}

/// A key and the frames that follow it, enough for the scroll to come to rest.
fn press(s: &mut Solo, k: Key, m: Modifiers) {
    s.frame(vec![key(k, m)]);
    s.frames(30);
}

fn cursor(s: &Solo) -> usize {
    if s.ed.vim_enabled && s.ed.vim.mode != Mode::Insert {
        s.ed.vim.cursor
    } else {
        s.ed.selection(&s.rig.ctx).expect("a selection").primary.index.0
    }
}

/// The line of the note a char is in.
fn line_of(text: &str, c: usize) -> usize {
    text.chars().take(c).filter(|ch| *ch == '\n').count()
}

/// The first char of a line.
fn line_start(text: &str, line: usize) -> usize {
    text.split('\n').take(line).map(|l| l.chars().count() + 1).sum()
}

fn at(s: &Solo) -> (usize, usize) {
    let c = cursor(s);
    let line = line_of(&s.text, c);
    (line, c - line_start(&s.text, line))
}

/// The lines one Page Down moves the cursor down by from the first line (a page is the height of the view less a row).
fn one_page(s: &mut Solo) -> usize {
    place(s, 5);
    press(s, Key::PageDown, Modifiers::NONE);
    at(s).0
}

// spec: EDIT-294
#[test]
fn edit_294_page_down_twice_and_page_up_once_land_on_the_expected_lines() {
    let mut pages = Vec::new();
    for whole in [true, false] {
        let mut s = solo(&format!("edit294-lines-{whole}"), lines(300), whole);
        let k = one_page(&mut s);
        assert!(k >= 3 && k < 40, "a page is some lines of a screen of 300 points, not {k} (whole: {whole})");
        assert_eq!(at(&s), (k, 5), "the column is the one it was (whole: {whole})");
        press(&mut s, Key::PageDown, Modifiers::NONE);
        assert_eq!(at(&s), (2 * k, 5), "Page Down twice (whole: {whole})");
        press(&mut s, Key::PageUp, Modifiers::NONE);
        assert_eq!(at(&s), (k, 5), "Page Up once (whole: {whole})");
        pages.push(k);
    }
    assert_eq!(pages[0], pages[1], "the windowed editor moves by the same page as the one that holds the note whole");
}

// spec: EDIT-294
#[test]
fn edit_294_the_cursor_stays_where_it_was_on_the_screen() {
    for whole in [true, false] {
        let mut s = solo(&format!("edit294-screen-{whole}"), lines(300), whole);
        place(&mut s, 5 + 10 * WIDE);
        let row = s.view().char_rect(cursor(&s)).expect("the cursor is laid out").height();
        let before = s.view().char_rect(cursor(&s)).unwrap().min.y;
        let offset = s.rig.offset;
        press(&mut s, Key::PageDown, Modifiers::NONE);
        let after = s.view().char_rect(cursor(&s)).expect("the cursor is laid out after it").min.y;
        assert!((after - before).abs() <= row, "the cursor is at {after} and was at {before} (whole: {whole})");
        assert!(s.rig.offset > offset + row, "the view scrolled down by the page (whole: {whole})");
    }
}

// spec: EDIT-294
#[test]
fn edit_294_shift_page_keys_extend_the_selection() {
    for whole in [true, false] {
        let mut s = solo(&format!("edit294-shift-{whole}"), lines(300), whole);
        let k = one_page(&mut s);
        place(&mut s, 5);
        press(&mut s, Key::PageDown, Modifiers::SHIFT);
        let r = s.ed.selection(&s.rig.ctx).expect("a selection");
        assert_eq!((r.secondary.index.0, line_of(&s.text, r.primary.index.0)), (5, k), "the selection runs from the cursor a page down (whole: {whole})");
        press(&mut s, Key::PageUp, Modifiers::SHIFT);
        let r = s.ed.selection(&s.rig.ctx).expect("a selection");
        assert_eq!((r.secondary.index.0, r.primary.index.0), (5, 5), "and back (whole: {whole})");
    }
}

// spec: EDIT-294
#[test]
fn edit_294_at_the_end_the_cursor_goes_to_the_last_line_and_at_the_start_to_the_first() {
    for whole in [true, false] {
        let mut s = solo(&format!("edit294-ends-{whole}"), lines(300), whole);
        place(&mut s, 5 + 280 * WIDE);
        for _ in 0..4 {
            press(&mut s, Key::PageDown, Modifiers::NONE);
        }
        assert_eq!(at(&s).0, 299, "Page Down at the end (whole: {whole})");
        for _ in 0..30 {
            press(&mut s, Key::PageUp, Modifiers::NONE);
        }
        assert_eq!(at(&s).0, 0, "Page Up at the start (whole: {whole})");
    }
}

// spec: EDIT-294
#[test]
fn edit_294_a_wrapped_line_counts_by_its_rows() {
    let paragraph = "word ".repeat(150);
    let text = (0..40).map(|_| paragraph.trim_end().to_string()).collect::<Vec<_>>().join("\n");
    for whole in [true, false] {
        let mut s = solo(&format!("edit294-wrap-{whole}"), text.clone(), whole);
        place(&mut s, 5);
        let row = s.view().char_rect(5).expect("laid out").height();
        let before = s.view().char_rect(5).unwrap().min.y;
        press(&mut s, Key::PageDown, Modifiers::NONE);
        let (line, _) = at(&s);
        assert!(cursor(&s) > 5 && line <= 3, "a page of a few paragraphs, not of lines: line {line} (whole: {whole})");
        let after = s.view().char_rect(cursor(&s)).expect("laid out").min.y;
        assert!((after - before).abs() <= row * 1.5, "the cursor is where it was on the screen: {before} -> {after} (whole: {whole})");
    }
}

// spec: EDIT-294
#[test]
fn edit_294_the_column_comes_back_after_a_short_line() {
    let mut s = solo("edit294-column", lines(300), true);
    let k = one_page(&mut s);
    // the line a page down is empty
    s.text = (0..300).map(|i| if i == k { String::new() } else { format!("line {i:03} abcdefghijklmnopqrstuvwxyz") }).collect::<Vec<_>>().join("\n");
    s.frames(6);
    place(&mut s, 5);
    press(&mut s, Key::PageDown, Modifiers::NONE);
    assert_eq!(at(&s), (k, 0), "the empty line has no column 5");
    press(&mut s, Key::PageDown, Modifiers::NONE);
    assert_eq!(at(&s), (2 * k, 5), "the column the cursor wanted comes back");
}

// spec: EDIT-294
#[test]
fn edit_294_vim_normal_mode_has_ctrl_f_ctrl_b_ctrl_d_ctrl_u_and_the_page_keys() {
    for whole in [true, false] {
        let mut s = solo(&format!("edit294-vim-{whole}"), lines(300), whole);
        let k = one_page(&mut s);
        s.ed.vim_enabled = true;
        place(&mut s, 5);
        press(&mut s, Key::F, CTRL);
        assert_eq!(at(&s), (k, 5), "Ctrl+F is a whole page (whole: {whole})");
        press(&mut s, Key::B, CTRL);
        assert_eq!(at(&s), (0, 5), "Ctrl+B is a whole page back (whole: {whole})");
        press(&mut s, Key::D, CTRL);
        let half = at(&s).0;
        assert!(half >= 1 && (2 * half).abs_diff(k) <= 1, "Ctrl+D is half a page: {half} of {k} (whole: {whole})");
        press(&mut s, Key::U, CTRL);
        assert_eq!(at(&s), (0, 5), "Ctrl+U is half a page back (whole: {whole})");
        press(&mut s, Key::PageDown, Modifiers::NONE);
        assert_eq!(at(&s), (k, 5), "the Page keys work in normal mode too (whole: {whole})");
        // insert mode: the keys are the page keys, and Ctrl+D and Ctrl+U are not
        place(&mut s, 5);
        s.frame(vec![Event::Text("i".into())]);
        s.frames(2);
        press(&mut s, Key::D, CTRL);
        assert_eq!(at(&s).0, 0, "Ctrl+D does not move in insert mode (whole: {whole})");
        press(&mut s, Key::PageDown, Modifiers::NONE);
        assert_eq!(at(&s).0, k, "Page Down does (whole: {whole})");
    }
}

// spec: EDIT-294, NAV-018
#[test]
fn edit_294_ctrl_page_down_is_the_tab_key_and_does_not_move_the_cursor() {
    let mut s = solo("edit294-tabs", lines(300), true);
    place(&mut s, 5);
    press(&mut s, Key::PageDown, CTRL);
    press(&mut s, Key::PageUp, CTRL);
    assert_eq!(at(&s), (0, 5));
}
