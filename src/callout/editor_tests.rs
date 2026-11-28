//! What the editor hides of a folded callout and where a head line has its parts (EDIT-160), without a window.

use super::editor::{find, folded_at, head_parts, hidden};

// spec: EDIT-160
#[test]
fn edit_160_a_closed_callout_hides_its_body_but_the_first_line_which_keeps_its_row() {
    let text = "intro\n> [!note]- Title\n> one\n> two\n> three\nafter\n";
    let found = find(text);
    let h = hidden(&found);
    assert_eq!(h.hidden, vec![3..5], "two and three have no height");
    assert_eq!(h.veiled, vec![2], "one keeps its row for the dots");
    assert_eq!(folded_at(&found, 4).len(), 1);
    assert!(folded_at(&found, 1).is_empty() && folded_at(&found, 5).is_empty(), "the head and the lines after it are not hidden");
}

// spec: EDIT-160
#[test]
fn edit_160_an_open_callout_a_callout_with_no_mark_and_a_title_alone_hide_nothing() {
    for text in ["> [!note]+ T\n> a\n> b\n", "> [!note] T\n> a\n> b\n", "> [!note]- T\n"] {
        let h = hidden(&find(text));
        assert!(h.hidden.is_empty() && h.veiled.is_empty(), "{text:?}");
    }
    // a body of one line is only veiled
    let h = hidden(&find("> [!tip]- T\n> only\n"));
    assert_eq!((h.hidden, h.veiled), (vec![], vec![1]));
}

// spec: EDIT-160
#[test]
fn edit_160_a_callout_inside_a_folded_one_is_hidden_with_it_and_a_second_folded_one_hides_its_own() {
    let text = "> [!note]- Outer\n> a\n> > [!tip]- Inner\n> > deep\n\n> [!bug]- Next\n> b\n> c\n";
    let found = find(text);
    assert_eq!(found.len(), 3);
    let h = hidden(&found);
    assert_eq!(h.veiled, vec![1, 6], "the inner callout adds nothing to the outer one");
    assert_eq!(h.hidden, vec![2..4, 7..8]);
    assert_eq!(folded_at(&found, 3).len(), 2, "both hide the deepest line; outer first");
}

// spec: EDIT-160
#[test]
fn edit_160_a_carousel_that_shows_pictures_is_no_callout_of_the_editor_and_one_without_is() {
    assert!(find("> [!carousel]\n> ![[a.png]]\n> ![[b.png]]\n").is_empty());
    assert_eq!(find("> [!carousel]- T\n> just text\n").len(), 1);
}

// spec: EDIT-160
#[test]
fn edit_160_the_head_line_has_markup_up_to_the_title() {
    assert_eq!(head_parts("> [!info]- Here"), Some((0..11, 11)));
    assert_eq!(head_parts("> [!info]"), Some((0..9, 9)));
    assert_eq!(head_parts("> > [!tip]+   Spaced"), Some((0..14, 14)));
    assert_eq!(head_parts("> text"), None);
}
