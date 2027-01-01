//! Tests of vim-lite (EDIT-010 to EDIT-021, EDIT-043, EDIT-134, EDIT-300 to EDIT-304).

use super::*;

/// Run keys (typed characters; `<esc>`, `<cr>`, `<bs>`, `<c-r>` for the others) from `cursor`.
fn run(text: &str, cursor: usize, keys: &str) -> (Vim, String, Effects) {
    run_esc(text, cursor, keys, EscCursor::default())
}

fn run_esc(text: &str, cursor: usize, keys: &str, esc: EscCursor) -> (Vim, String, Effects) {
    let mut v = Vim::default();
    let mut t = text.to_string();
    v.reset(&t, cursor);
    let mut fx = Effects::default();
    let mut hist = History::default();
    let mut rest = keys;
    while !rest.is_empty() {
        let (k, n) = if let Some(r) = rest.strip_prefix("<esc>") {
            (VimKey::Esc, rest.len() - r.len())
        } else if let Some(r) = rest.strip_prefix("<cr>") {
            (VimKey::Enter, rest.len() - r.len())
        } else if let Some(r) = rest.strip_prefix("<c-r>") {
            (VimKey::Redo, rest.len() - r.len())
        } else if let Some(r) = rest.strip_prefix("<c-o>") {
            (VimKey::JumpBack, rest.len() - r.len())
        } else if let Some(r) = rest.strip_prefix("<c-i>") {
            (VimKey::JumpForward, rest.len() - r.len())
        } else if let Some(r) = rest.strip_prefix("<bs>") {
            (VimKey::Backspace, rest.len() - r.len())
        } else if let Some(r) = rest.strip_prefix("<home>") {
            (VimKey::Home, rest.len() - r.len())
        } else if let Some(r) = rest.strip_prefix("<end>") {
            (VimKey::End, rest.len() - r.len())
        } else if let Some(r) = rest.strip_prefix("<c-home>") {
            (VimKey::NoteStart, rest.len() - r.len())
        } else if let Some(r) = rest.strip_prefix("<c-end>") {
            (VimKey::NoteEnd, rest.len() - r.len())
        } else {
            let ch = rest.chars().next().unwrap();
            (VimKey::Char(ch), ch.len_utf8())
        };
        if v.mode == Mode::Insert {
            // in insert mode the text box types; only Esc comes back here
            if k == VimKey::Esc {
                let c = v.cursor;
                v.leave_insert(&t, c, esc);
            } else if let VimKey::Char(ch) = k {
                replace_chars(&mut t, v.cursor, v.cursor, &ch.to_string());
                v.cursor += 1;
            }
        } else {
            v.key(k, &mut t, &mut hist, &mut fx);
        }
        rest = &rest[n..];
    }
    (v, t, fx)
}

fn at(text: &str, cursor: usize, keys: &str) -> usize {
    run(text, cursor, keys).0.cursor
}

const T: &str = "one two.three  four\n\n  indented line\nlast";

// spec: EDIT-011
#[test]
fn motions_move_like_vim() {
    assert_eq!(at(T, 0, "l"), 1);
    assert_eq!(at(T, 0, "h"), 0, "h stops at the line start");
    assert_eq!(at(T, 0, "$"), 18, "$ goes to the last character, not the break");
    assert_eq!(at(T, 18, "l"), 18, "l stops at the line end");
    assert_eq!(at(T, 5, "0"), 0);
    // words: punctuation is its own word, W only splits at blanks
    assert_eq!(at(T, 0, "w"), 4);
    assert_eq!(at(T, 4, "w"), 7, "two|.");
    assert_eq!(at(T, 7, "w"), 8, ".|three");
    assert_eq!(at(T, 4, "W"), 15, "two.three is one WORD");
    assert_eq!(at(T, 15, "w"), 20, "the empty line is a stop");
    assert_eq!(at(T, 15, "b"), 8);
    assert_eq!(at(T, 15, "B"), 4);
    assert_eq!(at(T, 0, "b"), 0);
    // j / k keep the column, also across the empty line
    assert_eq!(at(T, 5, "j"), 20, "empty line");
    assert_eq!(at(T, 5, "jj"), 26, "column 5 again");
    assert_eq!(at(T, 5, "jjj"), 40, "last line is shorter: its last character");
    assert_eq!(at(T, 5, "jjjk"), 26);
    assert_eq!(at(T, 0, "G"), 37);
    assert_eq!(at(T, 30, "gg"), 0);
    assert_eq!(at("é ü ß", 0, "ll$"), 4, "characters, not bytes");
}

// spec: EDIT-023
#[test]
fn gt_asks_to_follow_the_link_and_gg_still_goes_to_the_top() {
    let (v, _, fx) = run(T, 5, "gt");
    assert!(fx.follow_link);
    assert_eq!((v.cursor, v.status().as_str()), (5, "NORMAL"), "gt does not move and leaves no pending g");
    assert!(!run(T, 5, "t").2.follow_link, "t alone does nothing");
    assert!(!run(T, 5, "g<esc>t").2.follow_link, "a cancelled g does not make a gt");
    assert!(!run(T, 5, "gvt").2.follow_link);
    assert!(!run(T, 5, "vgt").2.follow_link, "not in visual mode");
    assert!(!run(T, 5, "gg").2.follow_link);
    assert_eq!(at(T, 30, "gg"), 0);
    assert_eq!(at(T, 30, "gtgg"), 0, "gt then gg");
}

// spec: EDIT-078
#[test]
fn z_commands_ask_for_folds_and_leave_the_text_and_the_cursor_alone() {
    use crate::fold::FoldCmd;
    for (keys, cmd) in [("za", FoldCmd::Toggle), ("zc", FoldCmd::Fold), ("zo", FoldCmd::Unfold), ("zM", FoldCmd::FoldAll), ("zR", FoldCmd::UnfoldAll)] {
        let (v, t, fx) = run(T, 5, keys);
        assert_eq!(fx.fold, Some(cmd), "{keys}");
        assert_eq!((v.cursor, t.as_str(), v.status().as_str()), (5, T, "NORMAL"), "{keys} changes nothing else and leaves no pending z");
    }
    assert_eq!(run(T, 5, "z").0.status(), "NORMAL  z", "a z waits for its command");
    // another key cancels the z with itself: not an append (a) or a delete (x)
    let (v, t, fx) = run(T, 5, "zx");
    assert_eq!((fx.fold, t.as_str(), v.status().as_str()), (None, T, "NORMAL"));
    assert_eq!(run(T, 5, "z<esc>a").0.mode, Mode::Insert, "after Esc the a appends again");
    assert_eq!(run(T, 5, "a").2.fold, None);
    assert_eq!(run(T, 5, "vza").2.fold, None, "not in visual mode");
}

// spec: EDIT-012, EDIT-134
#[test]
fn colon_line_numbers_and_slash_search() {
    assert_eq!(at(T, 0, ":3<cr>"), 21);
    assert_eq!(at(T, 0, ":99<cr>"), 37, "clamped to the last line");
    assert_eq!(at(T, 0, ":4<bs>3<cr>"), 21, "backspace edits the command");
    assert_eq!(at(T, 0, ":3<esc>"), 0, "Esc cancels");
    let (v, _, _) = run(T, 0, ":3");
    assert_eq!(v.status(), ":3");
    // search ignores case, n / N go on and wrap around
    let text = "Apple pie\napple tree\nno APPLE";
    assert_eq!(at(text, 0, "/apple<cr>"), 10);
    assert_eq!(at(text, 0, "/apple<cr>n"), 24);
    let (v, _, _) = run(text, 0, "/apple<cr>nn");
    assert_eq!((v.cursor, v.message.as_deref()), (0, Some("search hit BOTTOM, continuing at TOP")));
    assert_eq!(at(text, 0, "/apple<cr>N"), 0);
    let (v, _, _) = run(text, 0, "/pear<cr>");
    assert_eq!((v.cursor, v.message.as_deref()), (0, Some("Pattern not found: pear")));
    assert_eq!(at("Straße STRAẞE", 0, "/straße<cr>"), 7);
}

// spec: EDIT-134
#[test]
fn edit_134_slash_n_and_capital_n_give_what_they_gave_before_on_the_engine() {
    let text = "Apple pie\napple tree\nno APPLE";
    assert_eq!(at(text, 0, "/apple<cr>"), 10);
    assert_eq!(at(text, 0, "/apple<cr>n"), 24);
    assert_eq!(at(text, 0, "/apple<cr>nN"), 10);
    assert_eq!(at("äpfel äpfel", 0, "/ÄPFEL<cr>"), 6, "multibyte text: a character cursor, not bytes");
    assert_eq!(at("abc a.c", 0, "/a.c<cr>"), 4, "the search is literal: the dot is a dot");
}

// spec: EDIT-134
#[test]
fn edit_134_the_search_ignores_case_wraps_and_reports_no_match() {
    let text = "x Foo\nfoo";
    let (v, _, _) = run(text, 0, "/foo<cr>");
    assert_eq!((v.cursor, v.message.as_deref()), (2, None));
    let (v, _, _) = run(text, 0, "/foo<cr>nn");
    assert_eq!((v.cursor, v.message.as_deref()), (2, Some("search hit BOTTOM, continuing at TOP")));
    let (v, _, _) = run(text, 0, "/foo<cr>N");
    assert_eq!((v.cursor, v.message.as_deref()), (6, Some("search hit TOP, continuing at BOTTOM")));
    let (v, _, _) = run(text, 0, "/bar<cr>");
    assert_eq!((v.cursor, v.message.as_deref()), (0, Some("Pattern not found: bar")));
    let (v, _, _) = run(text, 0, "n");
    assert_eq!(v.message.as_deref(), Some("No previous search"));
}

// spec: EDIT-043
#[test]
fn esc_leaves_the_cursor_on_the_character_after_the_typing_or_steps_back() {
    // mid-line: "a" + "XY" typed at 1 leaves the insert cursor at 3, before "b"
    let (v, _, _) = run("abc", 1, "iXY<esc>");
    assert_eq!((v.mode, v.cursor), (Mode::Normal, 3), "stay is the default: on the b");
    let (v, t, _) = run_esc("abc", 1, "iXY<esc>", EscCursor::StepBack);
    assert_eq!((v.cursor, t.as_str()), (2, "aXYbc"), "step back: on the Y");
    // end of line: the cursor is clamped onto the last character either way
    let (v, _, _) = run_esc("abc\nd", 0, "AX<esc>", EscCursor::Stay);
    assert_eq!(v.cursor, 3);
    let (v, _, _) = run_esc("abc\nd", 0, "AX<esc>", EscCursor::StepBack);
    assert_eq!(v.cursor, 3);
    // nothing typed at the line start: it cannot step back over the line break
    assert_eq!(run_esc("ab\ncd", 3, "i<esc>", EscCursor::StepBack).0.cursor, 3);
    assert_eq!(run_esc("ab\ncd", 3, "i<esc>", EscCursor::Stay).0.cursor, 3);
    // an empty line
    assert_eq!(run_esc("a\n\nb", 2, "i<esc>", EscCursor::Stay).0.cursor, 2);
    // the default is stay
    assert_eq!(EscCursor::default(), EscCursor::Stay);
}

// spec: EDIT-013
#[test]
fn entering_and_leaving_insert_mode() {
    assert_eq!(run("abc", 1, "iX<esc>").1, "aXbc");
    assert_eq!(run("abc", 1, "aX<esc>").1, "abXc");
    assert_eq!(run("  abc", 4, "IX<esc>").1, "  Xabc");
    assert_eq!(run("abc\nd", 0, "AX<esc>").1, "abcX\nd");
    assert_eq!(run("abc\nd", 0, "oX<esc>").1, "abc\nX\nd");
    assert_eq!(run("abc\nd", 4, "OX<esc>").1, "abc\nX\nd");
    let (v, _, _) = run("abc", 0, "AX<esc>");
    assert_eq!((v.mode, v.cursor), (Mode::Normal, 3), "at the line end the cursor is on the typed X");
    assert_eq!(run("abc", 1, "x").1, "ac");
    assert_eq!(run("abc", 2, "x").0.cursor, 1, "x at the line end keeps the cursor on the line");
    assert_eq!(run("\nabc", 0, "x").1, "\nabc", "x on an empty line does nothing");
    assert_eq!(run("abc", 0, "jkd").1, "abc", "keys without meaning change nothing");
}

// spec: EDIT-014
#[test]
fn visual_mode_deletes_and_copies() {
    // v + motion + d: the selection goes to the clipboard
    let (v, t, fx) = run("one two three", 4, "vwd");
    assert_eq!(t, "one hree");
    assert_eq!(fx.copy.as_deref(), Some("two t"));
    assert_eq!((v.mode, v.cursor), (Mode::Normal, 4));
    let (_, t, fx) = run("one two three", 8, "v$y");
    assert_eq!((t.as_str(), fx.copy.as_deref()), ("one two three", Some("three")), "y copies and changes nothing");
    // backwards selection
    let (_, t, fx) = run("one two three", 8, "vbd");
    assert_eq!((t.as_str(), fx.copy.as_deref()), ("one hree", Some("two t")));
    // V: whole lines, with their line break
    let (v, t, fx) = run("a\nb\nc\nd", 2, "Vjd");
    assert_eq!((t.as_str(), fx.copy.as_deref()), ("a\nd", Some("b\nc\n")));
    assert_eq!(v.cursor, 2);
    let (_, t, fx) = run("a\nb\nc", 4, "Vd");
    assert_eq!((t.as_str(), fx.copy.as_deref()), ("a\nb", Some("c\n")), "the last line takes the break before it");
    let (v, _, _) = run("a\nb", 0, "vj");
    assert_eq!((v.mode, v.selection("a\nb")), (Mode::Visual, (0, 3)));
    let (v, _, _) = run("a\nb", 0, "v<esc>");
    assert_eq!(v.mode, Mode::Normal);
    assert_eq!(run("a\nb", 0, "Vv").0.mode, Mode::Visual, "V then v switches to character-wise");
}

// spec: EDIT-014
#[test]
fn p_pastes_the_clipboard() {
    let mut v = Vim::default();
    let mut t = "abc\ndef".to_string();
    v.reset(&t, 1);
    let mut fx = Effects::default();
    v.key(VimKey::Char('p'), &mut t, &mut History::default(), &mut fx);
    assert!(fx.request_paste && v.paste_pending, "p asks the window for the clipboard");
    v.paste("XY", &mut t, &mut fx);
    assert_eq!((t.as_str(), v.cursor), ("abXYc\ndef", 3), "after the cursor, on the last pasted character");
    assert!(!v.paste_pending);
    // whole lines go below the current line
    v.paste("new line\n", &mut t, &mut fx);
    assert_eq!(t, "abXYc\nnew line\ndef");
    assert_eq!(v.cursor, 6);
    let mut t = "last".to_string();
    v.reset(&t, 0);
    v.paste("below\n", &mut t, &mut fx);
    assert_eq!(t, "last\nbelow");
    let mut t = String::new();
    v.reset(&t, 0);
    v.paste("x", &mut t, &mut fx);
    assert_eq!(t, "x");
}

// spec: EDIT-020
#[test]
fn dd_deletes_the_line_and_copies_it() {
    // middle line: the cursor goes to the first non-blank of the line that took its place
    let (v, t, fx) = run("a\nb\n  c\nd", 2, "dd");
    assert_eq!((t.as_str(), fx.copy.as_deref(), v.cursor), ("a\n  c\nd", Some("b\n"), 4));
    assert!(fx.changed);
    // first line
    let (v, t, fx) = run("one\ntwo", 1, "dd");
    assert_eq!((t.as_str(), fx.copy.as_deref(), v.cursor), ("two", Some("one\n"), 0));
    // last line takes the break before it; the cursor stands on the line before
    let (v, t, fx) = run("a\n  b\nc", 6, "dd");
    assert_eq!((t.as_str(), fx.copy.as_deref(), v.cursor), ("a\n  b", Some("c\n"), 4));
    // the only line is emptied; an empty line is a line
    let (v, t, fx) = run("only", 2, "dd");
    assert_eq!((t.as_str(), fx.copy.as_deref(), v.cursor), ("", Some("only\n"), 0));
    let (_, t, fx) = run("a\n\nb", 2, "dd");
    assert_eq!((t.as_str(), fx.copy.as_deref()), ("a\nb", Some("\n")));
    // multibyte text
    let (v, t, _) = run("é\nüß\nx", 2, "dd");
    assert_eq!((t.as_str(), v.cursor), ("é\nx", 2));
    assert_eq!(run("a\nb", 0, "d").0.status(), "NORMAL  d", "a d waits");
}

// spec: EDIT-020, EDIT-301
#[test]
fn a_d_waits_for_its_motion_and_a_key_no_operator_takes_cancels_it() {
    let (v, t, fx) = run("ab\ncd", 0, "dl");
    assert_eq!((t.as_str(), v.cursor, v.status().as_str(), fx.copy.as_deref()), ("b\ncd", 0, "NORMAL", Some("a")), "d then l: the operator takes the motion");
    let (_, t, _) = run("ab\ncd", 0, "dxd");
    assert_eq!(t, "b\ncd", "d then x: no operator takes x, which deletes as usual; the last d starts a new wait");
    let (_, t, _) = run("ab\ncd", 0, "d<esc>d");
    assert_eq!(t, "ab\ncd", "Esc cancels; the next d starts again");
    let (_, t, _) = run("ab\ncd", 0, "d<esc>dd");
    assert_eq!(t, "cd");
    let (_, t, _) = run("ab\ncd", 0, "gdd");
    assert_eq!(t, "cd", "g is cancelled by d, which then waits");
}

// spec: EDIT-020
#[test]
fn dd_then_p_puts_the_line_back_below() {
    let mut v = Vim::default();
    let mut t = "a\nb\nc".to_string();
    v.reset(&t, 0);
    let mut fx = Effects::default();
    let mut hist = History::default();
    v.key(VimKey::Char('d'), &mut t, &mut hist, &mut fx);
    v.key(VimKey::Char('d'), &mut t, &mut hist, &mut fx);
    let clip = fx.copy.take().unwrap();
    v.paste(&clip, &mut t, &mut fx);
    assert_eq!(t, "b\na\nc");
}

// spec: EDIT-021
#[test]
fn u_and_ctrl_r_undo_and_redo_commands() {
    let (v, t, _) = run("abc", 1, "xu");
    assert_eq!((t.as_str(), v.cursor), ("abc", 1), "x undone");
    let (v, t, _) = run("abc", 1, "xu<c-r>");
    assert_eq!((t.as_str(), v.cursor), ("ac", 1));
    let (_, t, _) = run("a\nb\nc", 2, "ddu");
    assert_eq!(t, "a\nb\nc", "dd undone");
    let (v, t, _) = run("a\nb\nc", 4, "ddu");
    assert_eq!((t.as_str(), v.cursor), ("a\nb\nc", 4), "the last line comes back with the cursor on it");
    let (_, t, _) = run("a\nb\nc", 2, "ddu<c-r>");
    assert_eq!(t, "a\nc");
    let (_, t, _) = run("one two three", 4, "vwdu");
    assert_eq!(t, "one two three", "visual d undone");
    let (_, t, _) = run("abc", 0, "xxu");
    assert_eq!(t, "bc", "each x is a step");
    let (_, t, _) = run("ab", 0, "xu<c-r>u");
    assert_eq!(t, "ab", "undo, redo, undo");
    let (_, t, _) = run("é ü", 0, "xuu");
    assert_eq!(t, "é ü", "multibyte");
}

// spec: EDIT-021
#[test]
fn an_insert_session_is_one_step() {
    let (v, t, _) = run("abc\nd", 0, "oHi<esc>ju");
    assert_eq!(t, "abc\nd", "o, the typing and Esc undone together");
    assert_eq!(v.cursor, 2, "on the line above, where the o was typed");
    let (_, t, _) = run("abc", 0, "iXY<esc>AZ<esc>u");
    assert_eq!(t, "XYabc", "only the second session");
    let (_, t, _) = run("abc", 0, "iXY<esc>AZ<esc>uu");
    assert_eq!(t, "abc");
    let (_, t, _) = run("abc", 0, "iXY<esc>AZ<esc>uu<c-r><c-r>");
    assert_eq!(t, "XYabcZ");
}

// spec: EDIT-021
#[test]
fn a_new_change_after_undo_drops_redo_and_nothing_to_do_says_so() {
    let (v, t, _) = run("abc", 0, "xux<c-r>");
    assert_eq!((t.as_str(), v.message.as_deref()), ("bc", Some("Already at newest change")));
    let (v, _, _) = run("abc", 0, "u");
    assert_eq!(v.message.as_deref(), Some("Already at oldest change"));
    assert_eq!(v.status(), "Already at oldest change");
}

// spec: EDIT-021
#[test]
fn paste_and_outside_changes_are_steps() {
    let mut v = Vim::default();
    let mut t = "abc".to_string();
    v.reset(&t, 0);
    let (mut fx, mut hist) = (Effects::default(), History::default());
    v.key(VimKey::Char('l'), &mut t, &mut hist, &mut fx);
    v.paste("XY", &mut t, &mut fx);
    assert_eq!(t, "abXYc");
    v.key(VimKey::Char('h'), &mut t, &mut hist, &mut fx);
    // a change from outside vim-lite (Alt+Up, another tab) comes before the next command
    t = "ABXYc".to_string();
    v.key(VimKey::Char('u'), &mut t, &mut hist, &mut fx);
    assert_eq!(t, "abXYc", "the outside change is undone first");
    v.key(VimKey::Char('u'), &mut t, &mut hist, &mut fx);
    assert_eq!(t, "abc", "then the paste");
    v.key(VimKey::Char('u'), &mut t, &mut hist, &mut fx);
    assert_eq!(v.message.as_deref(), Some("Already at oldest change"));
}

// spec: EDIT-010
#[test]
fn status_shows_the_mode() {
    assert_eq!(run("a", 0, "").0.status(), "NORMAL");
    assert_eq!(run("a", 0, "v").0.status(), "VISUAL");
    assert_eq!(run("a", 0, "V").0.status(), "V-LINE");
    assert_eq!(run("a", 0, "i").0.status(), "INSERT");
    assert_eq!(run("a", 0, "/ab").0.status(), "/ab");
}

/// A text with known places: line 1 is 13 chars (0..13), line 2 starts at 14, line 3 at 23, line 4 at 29.
const W: &str = "a b c d e f g\nline two\nthree\nfour";

// spec: EDIT-300
#[test]
fn edit_300_a_count_repeats_a_motion() {
    assert_eq!(at(W, 0, "3w"), 6);
    assert_eq!(at(W, 12, "3b"), 6);
    assert_eq!(at(W, 0, "e"), 2);
    assert_eq!(at(W, 0, "2e"), 4);
    assert_eq!(at(W, 6, "3l"), 9);
    assert_eq!(at(W, 6, "20h"), 0, "stops at the line start");
    assert_eq!(at(W, 5, "10l"), 12, "stops at the line end");
    assert_eq!(at(W, 0, "2j"), 23);
    assert_eq!(at(W, 29, "2k"), 14);
    assert_eq!(at(W, 0, "99j"), 29, "as far as there are lines");
    assert_eq!(at(W, 0, "3G"), 23, "NG is line N");
    assert_eq!(at(W, 30, "2gg"), 14, "Ngg is line N");
    assert_eq!(at(W, 0, "9G"), 29, "clamped to the last line");
    assert_eq!(at(W, 0, "10l"), 10, "10 is a count of ten, the 0 belongs to it");
    assert_eq!(at(W, 6, "0"), 0, "a 0 without a count is the line start");
    assert_eq!(at(W, 0, "2$"), 21, "2$ goes to the end of the next line");
    assert_eq!(at(W, 0, "2<esc>l"), 1, "Esc drops the count");
}

// spec: EDIT-300
#[test]
fn edit_300_a_count_before_a_change_repeats_it() {
    let (v, t, _) = run("abcdef", 1, "3x");
    assert_eq!((t.as_str(), v.cursor), ("aef", 1));
    assert_eq!(run("abc", 1, "9x").1, "a", "as many as the line has");
    assert_eq!(run("é ü ß", 0, "2x").1, "ü ß", "characters, not bytes");
    let (_, t, fx) = run("a\nb\nc\nd", 0, "2dd");
    assert_eq!((t.as_str(), fx.copy.as_deref()), ("c\nd", Some("a\nb\n")));
    let (_, t, fx) = run("a\nb", 0, "5dd");
    assert_eq!((t.as_str(), fx.copy.as_deref()), ("", Some("a\nb\n")), "as many lines as there are");
    let (v, t, fx) = run("a\nb\nc\nd", 2, "3dd");
    assert_eq!((t.as_str(), fx.copy.as_deref(), v.cursor), ("a", Some("b\nc\nd\n"), 0));
    assert_eq!(run("one two three four", 0, "d2w").1, "three four");
    assert_eq!(run("one two three four", 0, "2dw").1, "three four");
    assert_eq!(run("a b c d e f g h", 0, "2d3w").1, "g h", "the counts multiply");
    assert_eq!(run("abc", 0, "3u").1, "abc", "nothing to undo, nothing breaks");
    assert_eq!(run("abcd", 0, "xxx3u").1, "abcd", "3u undoes three steps");
}

// spec: EDIT-300
#[test]
fn edit_300_a_count_before_p_puts_the_text_that_many_times() {
    let mut v = Vim::default();
    let mut t = "abc\ndef".to_string();
    v.reset(&t, 1);
    let (mut fx, mut hist) = (Effects::default(), History::default());
    v.key(VimKey::Char('2'), &mut t, &mut hist, &mut fx);
    v.key(VimKey::Char('p'), &mut t, &mut hist, &mut fx);
    assert!(fx.request_paste && v.paste_pending);
    v.paste("XY", &mut t, &mut fx);
    assert_eq!((t.as_str(), v.cursor), ("abXYXYc\ndef", 5));
    v.key(VimKey::Char('p'), &mut t, &mut hist, &mut fx);
    v.paste("Z", &mut t, &mut fx);
    assert_eq!(t, "abXYXYZc\ndef", "the count is used up: a p without one puts it once");
    let mut t = "a\nb".to_string();
    v.reset(&t, 0);
    v.key(VimKey::Char('2'), &mut t, &mut hist, &mut fx);
    v.key(VimKey::Char('p'), &mut t, &mut hist, &mut fx);
    v.paste("x\n", &mut t, &mut fx);
    assert_eq!(t, "a\nx\nx\nb", "whole lines too");
}

// spec: EDIT-300
#[test]
fn edit_300_the_status_bar_shows_the_count_and_the_operator_typed_so_far() {
    assert_eq!(run("a", 0, "2").0.status(), "NORMAL  2");
    assert_eq!(run("a", 0, "12").0.status(), "NORMAL  12");
    assert_eq!(run("a", 0, "2d").0.status(), "NORMAL  2d");
    assert_eq!(run("a", 0, "2d3").0.status(), "NORMAL  2d3");
    assert_eq!(run("a", 0, "d2i").0.status(), "NORMAL  d2i");
    assert_eq!(run("a", 0, "ci").0.status(), "NORMAL  ci");
    assert_eq!(run("a", 0, "3g").0.status(), "NORMAL  3g");
    assert_eq!(run("a b c d", 0, "2d3w").0.status(), "NORMAL", "done: nothing pending");
    assert!(run("a", 0, "3").0.pending(), "a count waits for its command");
    assert!(!run("a", 0, "3<esc>").0.pending());
    assert_eq!(run("a", 0, "v3").0.status(), "VISUAL  3");
}

// spec: EDIT-301
#[test]
fn edit_301_d_takes_a_motion_and_puts_it_on_the_clipboard() {
    let (v, t, fx) = run("foo bar baz", 0, "dw");
    assert_eq!((t.as_str(), fx.copy.as_deref(), v.cursor), ("bar baz", Some("foo "), 0));
    // the last word of a line does not take the line break
    let (v, t, fx) = run("foo bar\nbaz", 4, "dw");
    assert_eq!((t.as_str(), fx.copy.as_deref(), v.cursor), ("foo \nbaz", Some("bar"), 3));
    assert_eq!(run("foo bar", 4, "dw").1, "foo ", "the last word of the text");
    assert_eq!(run("foo\n\nbar", 0, "dw").1, "\n\nbar", "the empty line after it stays");
    assert_eq!(run("foo bar\nbaz qux", 4, "d2w").1, "foo qux", "d2w from the last word goes on into the next line");
    assert_eq!(run("foo bar", 0, "de").1, " bar");
    assert_eq!(run("foo bar", 4, "d$").1, "foo ");
    assert_eq!(run("foo bar", 4, "D").1, "foo ");
    assert_eq!(run("ab\ncd\nef", 0, "2D").1, "\nef", "D with a count takes the lines after it too");
    assert_eq!(run("foo bar", 4, "d0").1, "bar");
    assert_eq!(run("  foo bar", 6, "d^").1, "  bar");
    assert_eq!(run("abc", 2, "dh").1, "ac");
    assert_eq!(run("abc", 0, "dl").1, "bc");
    assert_eq!(run("abc", 0, "d$").1, "");
    assert_eq!(run("a\n\nb", 2, "d$").1, "a\n\nb", "an empty line has nothing to delete");
    assert_eq!(run("a\nb", 0, "dB").1, "a\nb", "nothing before the start");
}

// spec: EDIT-301
#[test]
fn edit_301_d_takes_lines_for_vertical_motions() {
    let (_, t, fx) = run("a\nb\nc", 0, "dj");
    assert_eq!((t.as_str(), fx.copy.as_deref()), ("c", Some("a\nb\n")));
    assert_eq!(run("a\nb\nc", 2, "dk").1, "c");
    assert_eq!(run("a\nb", 0, "dk").1, "a\nb", "no line above: nothing happens");
    assert_eq!(run("a\nb", 2, "dj").1, "a\nb", "no line below: nothing happens");
    assert_eq!(run("a\nb\nc", 2, "dG").1, "a");
    assert_eq!(run("a\nb\nc", 2, "dgg").1, "c");
    assert_eq!(run("a\nb\nc\nd", 0, "d3G").1, "d", "d3G: up to line 3");
    assert_eq!(run("a\nb\nc\nd", 0, "d2j").1, "d");
}

// spec: EDIT-301
#[test]
fn edit_301_y_copies_and_moves_the_cursor_to_the_start() {
    let (v, t, fx) = run("foo bar", 4, "yb");
    assert_eq!((t.as_str(), fx.copy.as_deref(), v.cursor, fx.changed), ("foo bar", Some("foo "), 0, false));
    let (v, _, fx) = run("foo bar", 0, "yw");
    assert_eq!((fx.copy.as_deref(), v.cursor), (Some("foo "), 0));
    let (v, t, fx) = run("a\nb\nc", 2, "yy");
    assert_eq!((t.as_str(), fx.copy.as_deref(), v.cursor), ("a\nb\nc", Some("b\n"), 2));
    assert_eq!(run("a\nb\nc", 2, "Y").2.copy.as_deref(), Some("b\n"));
    assert_eq!(run("a\nb\nc", 0, "2yy").2.copy.as_deref(), Some("a\nb\n"));
    assert_eq!(run("a\nbcd", 3, "yk").0.cursor, 0, "yk goes up to the first line, in its column");
    assert_eq!(run("a\nb", 0, "yj").2.copy.as_deref(), Some("a\nb\n"));
    assert_eq!(run("a b", 0, "y$").2.copy.as_deref(), Some("a b"));
}

// spec: EDIT-301
#[test]
fn edit_301_c_deletes_and_goes_on_in_insert_mode() {
    let (v, t, fx) = run("foo bar", 0, "cw");
    assert_eq!((t.as_str(), v.mode, v.cursor, fx.copy.as_deref()), (" bar", Mode::Insert, 0, Some("foo")), "cw does not take the blank after the word");
    assert_eq!(run("foo bar", 0, "cwX<esc>").1, "X bar");
    assert_eq!(run("foo bar", 2, "cwX<esc>").1, "foX bar", "on the last character of a word only that is changed");
    assert_eq!(run("a b c d", 0, "c2wX<esc>").1, "X c d");
    assert_eq!(run("foo bar", 0, "cWX<esc>").1, "X bar");
    assert_eq!(run("foo bar", 0, "ceX<esc>").1, "X bar");
    assert_eq!(run("foo bar", 0, "cbX<esc>").1, "Xfoo bar", "nothing before: only the insert");
    assert_eq!(run("foo bar", 4, "C X<esc>").1, "foo  X");
    assert_eq!(run("foo bar", 4, "CX<esc>").1, "foo X");
    assert_eq!(run("ab\n  cd\nef", 4, "ccX<esc>").1, "ab\nX\nef", "cc leaves one line");
    assert_eq!(run("ab\ncd\nef", 0, "2ccX<esc>").1, "X\nef");
    assert_eq!(run("ab\ncd\nef", 0, "cjX<esc>").1, "X\nef");
    assert_eq!(run("a\nb", 0, "c$X<esc>").1, "X\nb");
    assert_eq!(run("a\n\nb", 2, "c$X<esc>").1, "a\nX\nb", "c$ on an empty line goes into insert mode");
}

// spec: EDIT-301, EDIT-021
#[test]
fn edit_301_an_operator_is_one_undo_step() {
    assert_eq!(run("foo bar", 0, "cwX<esc>u").1, "foo bar", "the delete and the typing are one step");
    assert_eq!(run("foo bar baz", 0, "d2wu").1, "foo bar baz");
    assert_eq!(run("a\nb\nc", 0, "2ddu").1, "a\nb\nc");
    assert_eq!(run("say \"hi\"", 5, "ci\"X<esc>u").1, "say \"hi\"");
    assert_eq!(run("foo bar", 0, "dwu<c-r>").1, "bar");
}

// spec: EDIT-301
#[test]
fn edit_301_a_key_no_operator_takes_cancels_it_and_works_as_usual() {
    assert_eq!(run("ab", 0, "dq").1, "ab", "q does nothing");
    assert_eq!(run("ab", 0, "dix").1, "ab", "no such object");
    assert_eq!(run("abc", 0, "dxx").1, "c", "d dropped, x and x delete");
    assert_eq!(run("abc", 0, "dcw").1, "", "dc: the c starts a new operator (cw on the word)");
    assert_eq!(run("ab\ncd", 0, "d/b<cr>").0.cursor, 1, "the search after d is a search");
}

// spec: EDIT-302
#[test]
fn edit_302_word_objects() {
    assert_eq!(run("foo bar baz", 5, "diw").1, "foo  baz");
    assert_eq!(run("foo bar baz", 5, "daw").1, "foo baz", "aw takes the blanks after the word");
    assert_eq!(run("foo bar", 5, "daw").1, "foo", "the last word takes the blanks before it");
    assert_eq!(run("foo bar baz", 5, "ciwX<esc>").1, "foo X baz");
    assert_eq!(run("a.b c", 1, "diW").1, " c", "a WORD goes to the blanks");
    assert_eq!(run("a.b c", 1, "diw").1, "ab c", "a word is one kind of character");
    assert_eq!(run("foo  bar", 3, "diw").1, "foobar", "iw on blanks: the blanks");
    assert_eq!(run("foo  bar", 3, "daw").1, "foo", "aw on blanks: the blanks and the word after them");
    assert_eq!(run("foo\n\nbar", 4, "diw").1, "foo\n\nbar", "no word on an empty line");
    assert_eq!(run("foo bar", 0, "yiw").2.copy.as_deref(), Some("foo"));
    assert_eq!(run("éé üü", 4, "diw").1, "éé ", "characters, not bytes");
    assert_eq!(run("a\nfoo bar\nb", 3, "diw").1, "a\n bar\nb", "within the line");
}

// spec: EDIT-302
#[test]
fn edit_302_quote_objects_work_on_the_cursor_line() {
    let t = "say \"hello world\" now";
    assert_eq!(run(t, 8, "ci\"X<esc>").1, "say \"X\" now");
    assert_eq!(run(t, 4, "ci\"X<esc>").1, "say \"X\" now", "the cursor on the opening quote");
    assert_eq!(run(t, 16, "ci\"X<esc>").1, "say \"X\" now", "the cursor on the closing quote");
    assert_eq!(run(t, 0, "ci\"X<esc>").1, "say \"X\" now", "before the first quote: the next string");
    assert_eq!(run(t, 8, "da\"").1, "say now", "a\" takes the blank after it");
    assert_eq!(run(t, 8, "yi\"").2.copy.as_deref(), Some("hello world"));
    assert_eq!(run(t, 19, "ci\"X<esc>").1, t, "after the last string: nothing");
    assert_eq!(run("no quotes", 3, "ci\"X<esc>").1, "no quotes");
    assert_eq!(run("one \" only", 5, "di\"").1, "one \" only", "one quote is no string");
    // the quotes pair up from the line start
    let two = "a \"x\" and \"y\" b";
    assert_eq!(run(two, 10, "ci\"Z<esc>").1, "a \"x\" and \"Z\" b", "the opening quote of the second string");
    assert_eq!(run(two, 7, "ci\"Z<esc>").1, "a \"x\" and \"Z\" b", "between the strings: the next one");
    assert_eq!(run(two, 3, "ci\"Z<esc>").1, "a \"Z\" and \"y\" b");
    // an escaped quote belongs to the string
    assert_eq!(run("a \"b\\\"c\" d", 3, "ci\"X<esc>").1, "a \"X\" d");
    // another line has no say
    assert_eq!(run("a \"b\nc\" d", 2, "ci\"X<esc>").1, "a \"b\nc\" d");
    assert_eq!(run("a 'x' b", 3, "ci'X<esc>").1, "a 'X' b");
    assert_eq!(run("a `code` b", 4, "ci`X<esc>").1, "a `X` b");
    assert_eq!(run("a `code` b", 4, "da`").1, "a b");
}

// spec: EDIT-302
#[test]
fn edit_302_bracket_objects_are_nesting_aware_and_cross_lines() {
    let t = "f(a, (b), c) x";
    assert_eq!(run(t, 2, "ci(X<esc>").1, "f(X) x");
    assert_eq!(run(t, 6, "ci(X<esc>").1, "f(a, (X), c) x", "the innermost pair");
    assert_eq!(run(t, 5, "ci(X<esc>").1, "f(a, (X), c) x", "the cursor on the opening bracket");
    assert_eq!(run(t, 7, "ci(X<esc>").1, "f(a, (X), c) x", "the cursor on the closing bracket");
    assert_eq!(run(t, 11, "ci(X<esc>").1, "f(X) x", "the closing bracket of the outer pair");
    assert_eq!(run(t, 1, "ci(X<esc>").1, "f(X) x", "the opening bracket of the outer pair");
    assert_eq!(run(t, 2, "da(").1, "f x");
    assert_eq!(run(t, 2, "dab").1, "f x", "b is (");
    assert_eq!(run(t, 2, "dib").1, "f() x");
    assert_eq!(run(t, 0, "ci(X<esc>").1, t, "outside any pair: nothing");
    assert_eq!(run("a (b c", 3, "di(").1, "a (b c", "no closing bracket: nothing");
    assert_eq!(run("a b) c", 2, "di(").1, "a b) c", "no opening bracket: nothing");
    assert_eq!(run("f()", 1, "ci(X<esc>").1, "f(X)", "an empty pair");
    assert_eq!(run("x [a [b] c] y", 6, "di[").1, "x [a [] c] y");
    assert_eq!(run("x [a [b] c] y", 3, "da]").1, "x  y");
    assert_eq!(run("x {a} y", 3, "ci{X<esc>").1, "x {X} y");
    assert_eq!(run("x {a} y", 3, "ciBX<esc>").1, "x {X} y");
    assert_eq!(run("a <b> c", 4, "da<").1, "a  c");
    assert_eq!(run("a <b> c", 4, "di>").1, "a <> c", "the closing key works as well");
    // markdown links
    assert_eq!(run("see [the text](http://x.y) now", 6, "ci[X<esc>").1, "see [X](http://x.y) now");
    assert_eq!(run("see [the text](http://x.y) now", 18, "ci(X<esc>").1, "see [the text](X) now");
    // across lines
    let multi = "x {\n  a\n  b\n}\ny";
    assert_eq!(run(multi, 6, "di{").1, "x {\n}\ny", "the lines between braces on lines of their own");
    assert_eq!(run("x {\n  a\n  }\ny", 6, "di{").1, "x {\n  }\ny", "the closing line keeps its indent");
    assert_eq!(run(multi, 6, "da{").1, "x \ny");
    assert_eq!(run("(a\nb)", 1, "di(").1, "()", "across a line break without lines of their own");
    assert_eq!(run("((a)\n(b))", 5, "di(").1, "((a)\n())", "nested across lines");
}

// spec: EDIT-302
#[test]
fn edit_302_objects_select_in_visual_mode() {
    let (v, t, _) = run("foo bar baz", 5, "viw");
    assert_eq!((v.mode, v.selection(&t)), (Mode::Visual, (4, 7)));
    let (_, _, fx) = run("foo bar baz", 5, "viwy");
    assert_eq!(fx.copy.as_deref(), Some("bar"));
    assert_eq!(run("say \"hi there\" ok", 6, "vi\"d").1, "say \"\" ok");
    assert_eq!(run("f(a, b)", 3, "va(d").1, "f");
    assert_eq!(run("f(a, b)", 3, "vi(c<esc>").1, "f()");
    let (v, _, _) = run("foo bar", 5, "vi%");
    assert_eq!(v.mode, Mode::Visual, "no such object: the selection stays");
}

// spec: EDIT-014, EDIT-305
#[test]
fn c_in_visual_mode_changes_the_selection() {
    let (v, t, fx) = run("one two three", 4, "vec");
    assert_eq!((t.as_str(), fx.copy.as_deref(), v.mode, v.cursor), ("one  three", Some("two"), Mode::Insert, 4));
    assert_eq!(run("a\nb\nc", 2, "VcX<esc>").1, "a\nX\nc", "line-wise: the line stays, empty");
}

// spec: EDIT-011, EDIT-305
#[test]
fn e_and_caret_are_motions() {
    assert_eq!(at(T, 0, "e"), 2);
    assert_eq!(at(T, 2, "e"), 6, "from a word's end to the next word's end");
    assert_eq!(at(T, 0, "E"), 2);
    assert_eq!(at(T, 4, "E"), 12, "two.three is one WORD");
    assert_eq!(at(T, 5, "^"), 0);
    assert_eq!(at(T, 24, "^"), 23, "the first non-blank, not the line start");
    assert_eq!(at("ab", 1, "e"), 1, "at the end of the text");
}

fn lines5() -> &'static str {
    "l1\nl2\nl3\nl4\nl5"
}

// spec: EDIT-303
#[test]
fn edit_303_ctrl_o_goes_back_and_ctrl_i_forward() {
    let t = lines5();
    assert_eq!(at(t, 0, "G<c-o>"), 0);
    assert_eq!(at(t, 0, "G<c-o><c-i>"), 12);
    assert_eq!(at(t, 6, "gg<c-o>"), 6);
    assert_eq!(at(t, 0, "3G5G<c-o>"), 6);
    assert_eq!(at(t, 0, "3G5G<c-o><c-o>"), 0);
    assert_eq!(at(t, 0, "3G5G<c-o><c-o><c-o>"), 0, "nothing before the first");
    assert_eq!(at(t, 0, "3G5G<c-o><c-o><c-i>"), 6);
    assert_eq!(at(t, 0, "3G5G<c-o><c-o><c-i><c-i>"), 12);
    assert_eq!(at(t, 0, "3G5G<c-o><c-o><c-i><c-i><c-i>"), 12, "nothing after the last");
    assert_eq!(at(t, 3, "<c-o>"), 3, "no jump yet");
    assert_eq!(at(t, 3, "<c-i>"), 3);
    let (v, _, fx) = run(t, 0, "G<c-o>");
    assert!(fx.jumped && fx.moved);
    assert_eq!(v.status(), "NORMAL");
}

// spec: EDIT-303
#[test]
fn edit_303_a_new_jump_after_going_back_drops_the_places_forward() {
    let t = lines5();
    assert_eq!(at(t, 0, "3G5G<c-o><c-o>4G<c-i>"), 9, "Ctrl+I has nothing forward of the new jump");
    assert_eq!(at(t, 0, "3G5G<c-o><c-o>4G<c-o>"), 0);
    assert_eq!(at(t, 0, "3G5G<c-o><c-o>4G<c-o><c-i>"), 9);
}

// spec: EDIT-303
#[test]
fn edit_303_search_and_colon_jumps_are_recorded() {
    let t = "ab\nab\nab";
    assert_eq!(at(t, 0, "/ab<cr><c-o>"), 0);
    assert_eq!(at(t, 0, "/ab<cr>n<c-o>"), 3);
    assert_eq!(at(t, 0, "/ab<cr>n<c-o><c-o>"), 0);
    assert_eq!(at(t, 0, "/ab<cr>n<c-o><c-o><c-i><c-i>"), 6);
    assert_eq!(at(t, 0, "/ab<cr>N<c-o>"), 3, "N jumps too");
    assert_eq!(at(lines5(), 0, ":3<cr><c-o>"), 0);
    assert_eq!(at(lines5(), 0, ":3<cr>:5<cr><c-o>"), 6);
    assert_eq!(at(lines5(), 0, ":1<cr><c-o>"), 0, "a jump that stays is no jump");
    assert_eq!(at(lines5(), 0, "/zzz<cr><c-o>"), 0, "a search with no match is no jump");
}

// spec: EDIT-334, EDIT-012
#[test]
fn edit_334_a_line_number_is_counted_from_the_first_line_after_the_front_matter() {
    let t = "---\na: x\n---\none\ntwo\nthree";
    let at_line = |word: &str| t.find(word).unwrap();
    for keys in [":2<cr>", "2G", "2gg"] {
        assert_eq!(at(t, 0, keys), at_line("two"), "{keys}");
    }
    assert_eq!(at(t, at_line("three"), ":1<cr>"), at_line("one"));
    assert_eq!(at(t, at_line("three"), "1G"), at_line("one"));
    assert_eq!(at(t, at_line("three"), ":0<cr>"), at_line("one"), "there is no number for the front matter");
    assert_eq!(at(t, at_line("three"), "gg"), 0, "without a count gg is the first line of the file");
    assert_eq!(at(t, 0, "G"), at_line("three"));
    // a front matter that is not closed is text
    assert_eq!(at("---\na\nb", 0, ":2<cr>"), 4);
}

// spec: EDIT-303
#[test]
fn edit_303_one_place_per_line_and_at_most_100() {
    let t = lines5();
    let (v, _, _) = run(t, 0, "GggG");
    assert_eq!(v.jumps.len(), 2, "the places of line 1 are one");
    let many = (1..=150).map(|n| format!("line {n}")).collect::<Vec<_>>().join("\n");
    let keys: String = (2..=150).map(|n| format!(":{n}<cr>")).collect();
    let (v, _, _) = run(&many, 0, &keys);
    assert_eq!(v.jumps.len(), jumps::MAX_JUMPS);
    let (v, _, _) = run(&many, 0, &format!("{keys}{}", "<c-o>".repeat(99)));
    let c: Vec<char> = many.chars().collect();
    assert_eq!(line_start(&c, v.cursor), line_n(&c, 50), "the 99th jump back: the oldest 50 jumps were dropped");
}

// spec: EDIT-303
#[test]
fn edit_303_ctrl_o_is_for_normal_mode_and_the_list_survives_a_reset() {
    let t = lines5();
    let (v, _, _) = run(t, 0, "Gv<c-o>");
    assert_eq!((v.mode, v.cursor), (Mode::Visual, 12), "no jump in visual mode");
    let (mut v, _, _) = run(t, 0, "G");
    v.reset(t, 12);
    let (mut fx, mut hist, mut text) = (Effects::default(), History::default(), t.to_string());
    v.key(VimKey::JumpBack, &mut text, &mut hist, &mut fx);
    assert_eq!(v.cursor, 0, "the keyboard went away and came back: the list is still there");
    v.clear_jumps();
    v.key(VimKey::JumpForward, &mut text, &mut hist, &mut fx);
    assert_eq!(v.cursor, 0, "a cleared list has nothing");
    assert_eq!(run(t, 0, "d<c-o>").0.status(), "NORMAL", "Ctrl+O drops a pending operator");
}

// spec: EDIT-304
#[test]
fn edit_304_last_command_is_the_command_in_vim_notation() {
    let last = |text: &str, cursor: usize, keys: &str| run(text, cursor, keys).0.last_command().map(str::to_string);
    assert_eq!(last("a b c d", 0, "d2w").as_deref(), Some("d2w"));
    assert_eq!(last("a b c d e f g h", 0, "2d3w").as_deref(), Some("2d3w"));
    assert_eq!(last("say \"hi\"", 5, "ci\"").as_deref(), Some("ci\""));
    assert_eq!(last("a\nb", 0, "dd").as_deref(), Some("dd"));
    assert_eq!(last("a\nb\nc", 0, "3j").as_deref(), Some("3j"));
    assert_eq!(last("a\nb\nc", 0, "gg").as_deref(), Some("gg"));
    assert_eq!(last("a\nb\nc", 0, "G<c-o>").as_deref(), Some("<C-o>"));
    assert_eq!(last("a\nb\nc", 0, "G<c-o><c-i>").as_deref(), Some("<C-i>"));
    assert_eq!(last("a\nb\nc", 0, ":2<cr>").as_deref(), Some(":2<CR>"));
    assert_eq!(last("a\nb\nc", 0, "/b<cr>").as_deref(), Some("/b<CR>"));
    assert_eq!(last("abc", 0, "x").as_deref(), Some("x"));
    assert_eq!(last("abc", 0, "xu").as_deref(), Some("u"));
    assert_eq!(last("abc", 0, "xu<c-r>").as_deref(), Some("<C-r>"));
    assert_eq!(last("abc", 0, "v").as_deref(), Some("v"));
    assert_eq!(last("abc", 0, "q").as_deref(), None, "a key that does nothing is no command");
    assert_eq!(last("abc", 0, "zx").as_deref(), None);
    assert_eq!(last("abc", 0, "za").as_deref(), Some("za"));
    assert_eq!(last("a b", 0, "2dw<esc>").as_deref(), None, "cleared by the next key");
    assert_eq!(last("a b", 0, "dwj").as_deref(), Some("j"), "the next key makes its own");
}

// spec: EDIT-304
#[test]
fn edit_304_last_command_is_none_while_a_command_is_pending() {
    for keys in ["d", "2", "d2", "ci", "g", "z", ":", ":2", "/a", "2d3", "di"] {
        assert_eq!(run("a b c", 0, keys).0.last_command(), None, "{keys}");
    }
    assert_eq!(run("a b c", 0, "d<esc>").0.last_command(), None, "a cancelled command");
    assert_eq!(run("a b c", 0, ":2<esc>").0.last_command(), None);
    assert_eq!(run("a b c", 0, "ci\"").0.last_command(), None, "no such object: nothing was done");
}

// spec: EDIT-011
#[test]
fn edit_011_home_and_end_move_like_0_and_dollar_and_home_is_no_digit_of_a_count() {
    let t = "alpha beta\n  gamma\n\ndelta";
    assert_eq!(at(t, 7, "<home>"), 0);
    assert_eq!(at(t, 2, "<end>"), 9, "the last character, not the break");
    assert_eq!(at(t, 2, "3<home>"), 0, "a count is not 30");
    assert_eq!(run(t, 2, "3<home>l").0.cursor, 1, "nor does it stay for the next key");
    assert_eq!(at(t, 2, "2<end>"), 17);
    assert_eq!(at(t, 2, "3<end>"), 19, "the end of the second line below, an empty one");
    assert_eq!(at(t, 19, "<home>"), 19, "an empty line");
    assert_eq!(at(t, 19, "<end>"), 19);
}

// spec: EDIT-011
#[test]
fn edit_011_after_end_and_dollar_j_and_k_stay_at_the_line_ends() {
    let t = "ab\nlong line\nxy";
    for key in ["<end>", "$"] {
        assert_eq!(at(t, 0, &format!("{key}j")), 11, "{key}");
        assert_eq!(at(t, 0, &format!("{key}jj")), 14, "{key}");
        assert_eq!(at(t, 0, &format!("{key}jjk")), 11, "{key}");
        assert_eq!(at(t, 0, &format!("{key}hj")), 3, "{key}: another motion ends it");
    }
}

// spec: EDIT-011, EDIT-301
#[test]
fn edit_011_home_and_end_work_with_operators_and_in_the_visual_modes() {
    assert_eq!(run("alpha beta\nx", 6, "d<end>").1, "alpha \nx");
    assert_eq!(run("alpha beta\nx", 6, "d<home>").1, "beta\nx");
    assert_eq!(run("alpha beta\nx", 6, "v<home>d").1, "eta\nx");
    assert_eq!(run("alpha beta\nx", 6, "v<end>d").1, "alpha \nx");
    assert_eq!(run("a\nb\nc", 2, "d<c-home>").1, "c", "linewise, as dgg");
    assert_eq!(run("one\ntwo\nsix", 5, "d<c-end>").1, "one\nt", "up to and with the last character");
    assert_eq!(run("one\ntwo\nsix", 5, "v<c-end>d").1, "one\nt");
}

// spec: EDIT-011, EDIT-303
#[test]
fn edit_011_ctrl_home_and_ctrl_end_go_to_the_ends_of_the_note_and_are_jumps() {
    let t = "  one\ntwo\nsix";
    assert_eq!(at(t, 8, "<c-home>"), 0, "the first character");
    assert_eq!(at(t, 0, "<c-end>"), 12, "the last one");
    assert_eq!(at(t, 0, "2<c-end>"), 8, "the last character of the line with that number");
    assert_eq!(at(t, 8, "<c-home><c-o>"), 8);
    assert_eq!(at("", 0, "<c-end>"), 0);
    assert_eq!(run("", 0, "d<c-end>").1, "");
}

// spec: EDIT-011
#[test]
fn edit_011_in_a_command_line_home_and_end_change_neither_the_note_nor_what_is_typed() {
    let (v, text, _) = run("one\ntwo", 5, "/o<home><end><c-home><c-end>n");
    assert_eq!(text, "one\ntwo");
    assert_eq!(v.cursor, 5, "still being typed");
}
