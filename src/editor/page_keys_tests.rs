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

/// A page key of the keymap (vim normal mode's Ctrl+F, Ctrl+B, Ctrl+D, Ctrl+U), as the app hands it to the editor.
fn vim_page(s: &mut Solo, down: bool, half: bool) {
    s.ed.request_page(down, half);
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
        assert!((3..40).contains(&k), "a page is some lines of a screen of 300 points, not {k} (whole: {whole})");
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
        vim_page(&mut s, true, false);
        assert_eq!(at(&s), (k, 5), "Ctrl+F is a whole page (whole: {whole})");
        vim_page(&mut s, false, false);
        assert_eq!(at(&s), (0, 5), "Ctrl+B is a whole page back (whole: {whole})");
        vim_page(&mut s, true, true);
        let half = at(&s).0;
        assert!(half >= 1 && (2 * half).abs_diff(k) <= 1, "Ctrl+D is half a page: {half} of {k} (whole: {whole})");
        vim_page(&mut s, false, true);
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

/// A note of `n` paragraphs of one line each: every other line is empty, and every block is short, so the window holds only some of them.
fn paragraphs(n: usize) -> String {
    (0..n).map(|i| format!("line {i:03} abcdefghijklmnopqrstuvwxyz")).collect::<Vec<_>>().join("\n\n")
}

/// The cursor is in column `col` of its line, or at the end of a line that is shorter.
fn assert_column(s: &Solo, col: usize, what: &str) {
    let (line, c) = at(s);
    let len = s.text.split('\n').nth(line).map_or(0, |l| l.chars().count());
    assert_eq!(c, col.min(len), "{what}: line {line}");
}

// spec: EDIT-294
#[test]
fn edit_294_page_down_past_the_end_of_the_slice_keeps_the_column_and_a_page_each_time() {
    let mut s = solo("edit294-far", paragraphs(400), false);
    let k = one_page(&mut s);
    assert!(k >= 3, "a page is some lines");
    let mut line = at(&s).0;
    for n in 0..14 {
        press(&mut s, Key::PageDown, Modifiers::NONE);
        let (now, _) = at(&s);
        assert!(now > line && (now - line) * 2 >= k && now - line <= 2 * k, "step {n}: from line {line} to {now}, a page is {k}");
        assert_column(&s, 5, &format!("step {n}"));
        line = now;
    }
    // several page keys in one frame: the later ones start from a cursor that the window has not loaded
    place(&mut s, 5);
    s.frame(vec![key(Key::PageDown, Modifiers::NONE); 6]);
    s.frames(80);
    let (now, _) = at(&s);
    assert!(now >= 4 * k && now <= 8 * k, "six pages from the start: line {now}, a page is {k}");
    assert_column(&s, 5, "after six pages in one frame");
    // and back
    s.frame(vec![key(Key::PageUp, Modifiers::NONE); 6]);
    s.frames(80);
    assert!(at(&s).0 <= k, "six pages back: line {}", at(&s).0);
}

/// A note with a fold in the middle whose body is longer than a page, with text above and below it.
fn fold_note() -> String {
    let part = |name: &str, n: usize| (0..n).map(|i| format!("{name} {i:03} abcdefghijklmnopqrstuvwxyz")).collect::<Vec<_>>().join("\n");
    format!("# Intro\n\n{}\n\n## Fold\n\n{}\n\n## After\n\n{}", part("intro", 30), part("body", 150), part("tail", 60))
}

/// How many folded blocks the editor has.
fn folded(s: &Solo) -> usize {
    s.ed.fold.snapshot().iter().map(|(_, keys)| keys.as_ref().map_or(0, |k| k.len())).sum()
}

fn line_number(s: &Solo, text: &str) -> usize {
    s.text.split('\n').position(|l| l == text).expect("the line is in the note")
}

// spec: EDIT-294, EDIT-075
#[test]
fn edit_294_a_page_over_a_folded_section_lands_on_visible_text_and_leaves_the_fold_closed() {
    for whole in [true, false] {
        let mut s = solo(&format!("edit294-fold-{whole}"), fold_note(), whole);
        s.ed.vim_enabled = true;
        let (head, after) = (line_number(&s, "## Fold"), line_number(&s, "## After"));
        let pos = line_start(&s.text, head);
        place(&mut s, pos);
        s.frame(vec![Event::Text("z".into())]);
        s.frame(vec![Event::Text("c".into())]);
        s.frames(10);
        assert_eq!(folded(&s), 1, "the section is folded (whole: {whole})");
        // the fold is a few rows below the cursor, or inside the step
        for start in [head - 6, head - 2] {
            let pos = line_start(&s.text, start) + 5;
            place(&mut s, pos);
            press(&mut s, Key::PageDown, Modifiers::NONE);
            let (line, _) = at(&s);
            assert!(line > start && (line <= head || line >= after), "Page Down from line {start} lands on line {line}: the head is {head}, the body ends before {after} (whole: {whole})");
            assert_eq!(folded(&s), 1, "the fold is still closed (whole: {whole}, from line {start})");
        }
        // the other way: from below the fold to above its head
        let pos = line_start(&s.text, after + 3) + 5;
        place(&mut s, pos);
        press(&mut s, Key::PageUp, Modifiers::NONE);
        let (line, _) = at(&s);
        assert!(line <= head, "Page Up from below the fold lands on line {line}, the head is {head} (whole: {whole})");
        assert_eq!(folded(&s), 1, "the fold is still closed (whole: {whole})");
        // a page from the head itself goes over the body
        let pos = line_start(&s.text, head);
        place(&mut s, pos);
        press(&mut s, Key::PageDown, Modifiers::NONE);
        assert!(at(&s).0 >= after, "Page Down from the head: line {} (whole: {whole})", at(&s).0);
        assert_eq!(folded(&s), 1, "the fold is still closed (whole: {whole})");
    }
}
