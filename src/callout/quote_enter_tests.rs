//! Enter and vim's `o` / `O` on quote lines (EDIT-500, EDIT-501), text in and text out. `|` is the cursor.

use super::quote_enter::{above, enter};

fn run(key: fn(&str, usize) -> Option<(String, usize)>, src: &str) -> Option<String> {
    let at = src.find('|').unwrap();
    let text = src.replacen('|', "", 1);
    key(&text, at).map(|(t, c)| format!("{}|{}", &t[..c], &t[c..]))
}

fn check(cases: &[(&str, &str)]) {
    for (src, want) in cases {
        assert_eq!(run(enter, src).as_deref(), Some(*want), "from {src:?}");
    }
}

// spec: EDIT-500
#[test]
fn edit_500_enter_in_a_quote_starts_the_next_line_with_the_same_marks() {
    // the break: `enter` returns None
    check(&[
        ("> a|", "> a\n> |"),
        ("> > a|", "> > a\n> > |"),
        (">a|", ">a\n>|"),
        (">> a|", ">> a\n>> |"),
        ("> [!note] T|", "> [!note] T\n> |"),
        ("> hel|lo", "> hel\n> |lo"),
        ("> grün| über alles", "> grün\n> |über alles"),
        ("> |text", "> \n> |text"),
        ("> a|\n> b\n", "> a\n> |\n> b\n"),
        ("> a|\r\n> b\r\n", "> a\r\n> |\r\n> b\r\n"),
    ]);
}

// spec: EDIT-500
#[test]
fn edit_500_enter_on_a_line_with_only_marks_takes_one_level_off() {
    // the break: take the `content.trim().is_empty()` branch out of `enter`
    check(&[("> a\n> |", "> a\n|"), ("> a\n>|", "> a\n|"), ("> > a\n> > |", "> > a\n> |"), (">> |", ">|"), ("> a\n> |\n> b", "> a\n|\n> b"), ("> a\r\n> |\r\nafter", "> a\r\n|\r\nafter")]);
}

// spec: EDIT-500
#[test]
fn edit_500_the_plain_break_stays_where_there_is_no_quote_or_the_cursor_is_in_the_marks() {
    // the break: drop the `col < q.marks` test or the front matter and fence tests of `line_at`
    for src in ["a|", "- a|", "|> a", ">| a", "> >| a", "```\n> a|\n```", "---\n  > a|\n---\n"] {
        assert_eq!(run(enter, src), None, "from {src:?}");
    }
}

// spec: EDIT-500
#[test]
fn edit_500_in_code_inside_a_quote_the_marks_go_on_and_no_list_or_end() {
    // the break: set `code` to false in `line_at`
    check(&[("> ```\n> - a|\n> ```", "> ```\n> - a\n> |\n> ```"), ("> ```\n> |\n> ```", "> ```\n> \n> |\n> ```")]);
}

// spec: EDIT-501
#[test]
fn edit_501_a_list_in_a_quote_goes_on_as_outside_one() {
    // the break: take the `list_prefix` branch out of `enter`
    check(&[
        ("> - a|", "> - a\n> - |"),
        ("> * a|", "> * a\n> * |"),
        ("> > - [x] a|", "> > - [x] a\n> > - [ ] |"),
        (">- a|", ">- a\n>- |"),
        ("> - one |two", "> - one \n> - |two"),
        ("> - für |übrig\n", "> - für \n> - |übrig\n"),
        ("> 1. a|\n> 2. b\nafter", "> 1. a\n> 2. |\n> 3. b\nafter"),
        ("> 1. a|\r\n> 2. b\r\n", "> 1. a\r\n> 2. |\r\n> 3. b\r\n"),
        ("> [!todo]\n> - [ ] a|", "> [!todo]\n> - [ ] a\n> - [ ] |"),
    ]);
}

// spec: EDIT-501
#[test]
fn edit_501_an_empty_item_goes_and_the_quote_stays() {
    // the break: take the `list_prefix` branch out of `enter`
    check(&[("> - a\n> - |", "> - a\n> |"), ("> - [ ] |\n> b", "> |\n> b"), ("> > 1. |", "> > |"), ("> - a\n>     - |", "> - a\n> - |"), ("> - a\r\n> - |\r\n", "> - a\r\n> |\r\n")]);
}

// spec: EDIT-474, EDIT-501
#[test]
fn edit_474_an_empty_tick_line_in_the_middle_of_a_box_stays_the_plain_break() {
    // the break: drop the `attendees::on_tick_line` test in `enter`
    assert_eq!(run(enter, "> [!attendees]\n> - [ ] |\n> - [ ] [[Ben]]"), None);
}

// spec: EDIT-500
#[test]
fn edit_500_o_above_writes_a_line_with_the_same_marks_and_keeps_a_callout_head_first() {
    // the break: `above` returns None; for the head lines, set `head` to false
    for (src, want) in [("> a|b", "> |\n> ab"), ("> - x|", "> |\n> - x"), ("> > a|\r\n", "> > |\r\n> > a\r\n"), ("> [!note] T|", "|\n> [!note] T"), ("> a\n> > [!tip]|", "> a\n> |\n> > [!tip]")] {
        assert_eq!(run(above, src).as_deref(), Some(want), "from {src:?}");
    }
    assert_eq!(run(above, "plain|"), None);
}

// spec: EDIT-500
#[test]
fn edit_500_enter_behind_the_marks_of_a_callout_head_writes_the_line_above_it() {
    // the break: take the `starts_callout` branch out of `enter`
    check(&[
        ("> |[!note] Title\n> a", "\n> |[!note] Title\n> a"),
        (">|[!note]", "\n>|[!note]"),
        (">  | [!note]-", "\n>  | [!note]-"),
        ("> a\n> > |[!tip]\n> > b", "> a\n> \n> > |[!tip]\n> > b"),
        ("x\r\n\r\n> |[!note] T\r\n> a\r\n", "x\r\n\r\n\r\n> |[!note] T\r\n> a\r\n"),
        ("> |[!attendees]\n> - [ ] [[Ben]]", "\n> |[!attendees]\n> - [ ] [[Ben]]"),
        // no head that starts its quote, or the cursor inside its text: the line is split as any other
        ("> a\n> |[!note]", "> a\n> \n> |[!note]"),
        ("> [!|note]", "> [!\n> |note]"),
    ]);
}
