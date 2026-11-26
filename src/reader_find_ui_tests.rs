//! The find bar over the reading view (EDIT-138, KEY-054) driven in the whole window with real keys.

use crate::find_bar_ui_tests::Fx;
use eframe::egui::{self, Key, Modifiers};

const CTRL: Modifiers = Modifiers { alt: false, ctrl: true, shift: false, mac_cmd: false, command: true };
const CTRL_SHIFT: Modifiers = Modifiers { alt: false, ctrl: true, shift: true, mac_cmd: false, command: true };

fn reading(fx: &mut Fx) {
    fx.press(Key::E, CTRL);
    assert!(fx.app.tabbar.tabs[fx.app.tabbar.active].reading);
    fx.frames(3);
}

fn painted(fx: &Fx, text: &str) -> bool {
    fx.hl.text.iter().any(|(t, _)| t == text)
}

fn rects_with(fx: &Fx, fill: egui::Color32) -> usize {
    fx.hl.rects.iter().filter(|(_, c)| *c == fill).count()
}

// spec: EDIT-138
#[test]
fn edit_138_ctrl_f_in_the_reading_view_counts_what_is_shown() {
    let text = "a **bold** word and [[Editor|bold link]] and [x](https://bold.example)\n\n`bold` code\n\n> bold quote\n\n| h | bold |\n|---|---|\n| bold | x |\n";
    let mut fx = Fx::new("reading-count", text);
    // the editor searches the source: the marker, the link target and all
    fx.select(0, 0);
    fx.find("bold");
    assert_eq!(fx.bar().matches().len(), 7);
    fx.press(Key::Escape, Modifiers::NONE);
    reading(&mut fx);
    fx.press(Key::F, CTRL);
    assert!(fx.bar().open && fx.bar().reading && fx.field_has_focus());
    assert_eq!(fx.bar().text, "bold", "the search of the editor is the one of the reading view");
    fx.frames(3);
    // what the reader shows: the word, the text of the link but not its target, code, quote, header cell and cell
    assert_eq!(fx.bar().reader_total, Some(6));
    assert!(painted(&fx, "1 of 6"), "{:?}", fx.hl.text.iter().map(|(t, _)| t.clone()).collect::<Vec<_>>());
    let p = crate::theme::palette();
    assert!(rects_with(&fx, p.find_match_bg) >= 5 && rects_with(&fx, p.find_current_bg) >= 1, "painted over the blocks");
    // no match, and a pattern that does not compile
    fx.type_text("zzz");
    assert!(painted(&fx, "No matches"));
    for _ in 0..3 {
        fx.press(Key::Backspace, Modifiers::NONE);
    }
    assert!(!painted(&fx, "No matches"), "nothing while the field is empty");
}

// spec: EDIT-138
#[test]
fn edit_138_the_current_match_is_scrolled_into_view_and_stronger() {
    let mut text = String::new();
    for i in 0..300 {
        text.push_str(&format!("line {i}\n\n"));
    }
    text.push_str("the needle is here\n\nand a needle again\n");
    let mut fx = Fx::new("reading-scroll", &text);
    reading(&mut fx);
    assert_eq!(fx.scroll(), 0.0);
    fx.press(Key::F, CTRL);
    fx.type_text("needle");
    fx.frames(4);
    assert_eq!(fx.bar().reader_total, Some(2));
    assert!(fx.scroll() > 100.0, "scrolled to the first match, which was not in view: {}", fx.scroll());
    let p = crate::theme::palette();
    assert_eq!(rects_with(&fx, p.find_current_bg), 1, "the current one stronger");
    fx.press(Key::Enter, Modifiers::NONE);
    fx.frames(3);
    assert_eq!(fx.bar().current, Some(1), "Enter goes to the next match");
    fx.press(Key::Enter, Modifiers::NONE);
    fx.frames(3);
    assert_eq!(fx.bar().current, Some(0), "and wraps");
    fx.press(Key::Enter, Modifiers::SHIFT);
    fx.frames(3);
    assert_eq!(fx.bar().current, Some(1), "Shift+Enter goes back, wrapping");
}

// spec: EDIT-138
#[test]
fn edit_138_the_search_carries_over_between_editor_and_reading_view() {
    let mut fx = Fx::new("reading-carry", "Cat cat\n\nCAT\n");
    fx.select(0, 0);
    fx.find("cat");
    fx.click_label("Aa");
    assert_eq!(fx.bar().matches().len(), 1, "match case in the editor");
    reading(&mut fx);
    assert!(fx.bar().open, "the bar stays open");
    fx.frames(3);
    assert_eq!(fx.bar().text, "cat");
    assert_eq!(fx.bar().reader_total, Some(1), "the options came along");
    assert!(crate::find_bar::Options::get(fx.hl.ctx()).match_case);
    // back in the editor: the same text, found again from the cursor
    fx.press(Key::E, CTRL);
    fx.frames(4);
    assert!(fx.bar().open && !fx.bar().reading);
    assert_eq!(fx.bar().text, "cat");
    assert_eq!(fx.bar().matches().len(), 1);
}

// spec: EDIT-138
#[test]
fn edit_138_a_match_cannot_span_two_blocks() {
    let mut fx = Fx::new("reading-span", "the end of one\nstart of two\n");
    fx.select(0, 0);
    fx.press(Key::F, CTRL);
    fx.click_label(".*");
    fx.press(Key::F, CTRL);
    fx.type_text("one\\nstart");
    assert_eq!(fx.bar().matches().len(), 1, "the source has the line break");
    fx.press(Key::Escape, Modifiers::NONE);
    reading(&mut fx);
    fx.press(Key::F, CTRL);
    fx.frames(3);
    assert_eq!(fx.bar().reader_total, Some(0), "two blocks of the reading view");
    assert!(painted(&fx, "No matches"));
}

// spec: EDIT-138
#[test]
fn edit_138_there_is_no_replace_row_and_ctrl_h_is_focus_sidebar() {
    let mut fx = Fx::new("reading-norepl", "one two\n");
    fx.select(0, 0);
    reading(&mut fx);
    fx.press(Key::F, CTRL);
    fx.type_text("one");
    assert!(!painted(&fx, "Replace all") && !fx.bar().replace_open);
    fx.press(Key::H, CTRL);
    assert!(fx.app.tree.sel.is_some() || fx.app.search.sel.is_some(), "Ctrl+H stays focus_sidebar, also with the field focused");
    assert_eq!(fx.text(), "one two\n");
    // Esc closes the bar and leaves the view where it is
    fx.press(Key::F, CTRL);
    fx.press(Key::Escape, Modifiers::NONE);
    assert!(!fx.bar().open);
    assert!(fx.app.tabbar.tabs[fx.app.tabbar.active].reading);
}

// spec: EDIT-138
#[test]
fn edit_138_the_content_of_a_fold_is_not_searched_but_the_line_it_starts_with_is() {
    let mut fx = Fx::new("reading-fold", "intro cat\n\n## Deep cat\nhidden cat\n\n## Next\nend cat\n");
    fx.select(0, 0);
    fx.press(Key::O, CTRL_SHIFT);
    fx.frames(3);
    fx.press(Key::F, CTRL);
    fx.type_text("cat");
    assert_eq!(fx.bar().matches().len(), 4, "the editor counts the source, folded or not");
    fx.press(Key::Escape, Modifiers::NONE);
    reading(&mut fx);
    fx.press(Key::F, CTRL);
    fx.frames(3);
    assert_eq!(fx.bar().reader_total, Some(2), "intro and the first line of the fold: what a fold hides is not drawn, so not counted");
}

// spec: KEY-054
#[test]
fn key_054_ctrl_f_and_f3_work_in_the_reading_view() {
    let mut fx = Fx::new("reading-keys", "a one\n\na two\n\na three\n");
    fx.select(0, 0);
    reading(&mut fx);
    fx.press(Key::F, CTRL);
    assert!(fx.bar().open && fx.field_has_focus());
    fx.type_text("a");
    fx.frames(3);
    assert_eq!(fx.bar().reader_total, Some(3));
    let first = fx.bar().current;
    fx.press(Key::F3, Modifiers::NONE);
    fx.frames(2);
    assert_ne!(fx.bar().current, first, "F3 steps in the reading view");
    fx.press(Key::F3, Modifiers::SHIFT);
    fx.frames(2);
    assert_eq!(fx.bar().current, first, "Shift+F3 steps back");
    fx.press(Key::Escape, Modifiers::NONE);
    assert!(!fx.bar().open);
    // F3 with the bar closed and a remembered search opens it and goes on
    fx.press(Key::F3, Modifiers::NONE);
    fx.frames(2);
    assert!(fx.bar().open && fx.bar().reading);
    assert_ne!(fx.bar().current, first);
}
