//! The fold mark and the body of a callout as text (EDIT-159), without a window.

use super::model::{body, find, mark_in_line, set_mark};
use super::Fold;

// spec: EDIT-159
#[test]
fn edit_159_the_fold_mark_is_found_in_the_head_line_and_written_as_one_character() {
    assert_eq!(mark_in_line("> [!info]- Title"), Some(9));
    assert_eq!(mark_in_line("> > [!tip]+"), Some(10));
    assert_eq!(mark_in_line("> [!info] Title -"), None, "a dash in the title is no mark");
    assert_eq!(mark_in_line("> [!info]"), None);
    let mut text = "> [!info]- T\n> body -\n".to_string();
    assert!(set_mark(&mut text, 9, Fold::Open));
    assert_eq!(text, "> [!info]+ T\n> body -\n");
    assert!(!set_mark(&mut text, 9, Fold::Open), "already open: nothing changes");
    assert!(set_mark(&mut text, 9, Fold::Closed));
    assert_eq!(text, "> [!info]- T\n> body -\n");
    assert!(!set_mark(&mut text, 999, Fold::Open), "outside the text");
    // a dash that is not the mark of a callout's head line stays one
    // the break: in `set_mark` leave out the comparison with `mark_in_line`
    let mut text = "a - b\n> [!info] T - t\n- item [!x]-\n".to_string();
    for at in 0..text.len() {
        assert!(!set_mark(&mut text, at, Fold::Open), "{at}");
    }
}

// spec: EDIT-159
#[test]
fn edit_159_the_body_reads_as_note_text_and_its_offsets_go_back_to_the_note() {
    let text = "Intro\n> [!note] T\n> - [ ] task\n>   indented\n>\n> > [!tip]- Inner\n> > deep\nAfter\n";
    let found = find(text);
    let c = &found[0];
    let b = body(text, c);
    assert_eq!(b.text, "- [ ] task\n  indented\n\n> [!tip]- Inner\n> deep\n");
    let at = b.text.find("[ ]").unwrap() + 1;
    assert_eq!(&text[b.original(at)..b.original(at) + 1], " ", "the check of the task");
    let at = b.text.find("deep").unwrap();
    assert_eq!(&text[b.original(at)..b.original(at) + 4], "deep");
    let inner = find(&b.text);
    assert_eq!(inner.len(), 1, "the nested callout is the callout of the body");
    assert_eq!(inner[0].depth, 0);
    // a note with Windows line breaks: the break is not part of a line
    let crlf = "> [!note] T\r\n> a\r\n";
    assert_eq!(body(crlf, &find(crlf)[0]).text, "a\n");
}
