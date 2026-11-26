//! Comments in the reading view (EDIT-155): the text of a comment is not drawn, whatever its shape.

use crate::page_break_ui_tests::read;

/// Everything the reading view painted of `text`, one text after the other.
fn painted(text: &str) -> String {
    read(text).0.into_iter().map(|(t, _)| t).collect::<Vec<_>>().join("|")
}

// spec: EDIT-155
#[test]
fn edit_155_the_reading_view_hides_inline_comments_and_comments_over_lines() {
    let shown = painted("Before %%INLINESECRET%% after\n\n%%\nBLOCKSECRET\n\nmore BLOCKSECRET\n%%\n\n- item %%LISTSECRET%% kept\n\n> quote %%QUOTESECRET%% end\n\n## Head %%HEADSECRET%%\n\nLast\n");
    assert!(!shown.contains("SECRET"), "{shown}");
    for text in ["Before", "after", "item", "kept", "quote", "end", "Head", "Last"] {
        assert!(shown.contains(text), "{text} is not drawn: {shown}");
    }
}

// spec: EDIT-155
#[test]
fn edit_155_the_reading_view_shows_a_percent_sign_in_code_and_one_that_is_not_closed() {
    let shown = painted("`%%CODESPAN%%` and\n\n```\n%%CODEFENCE%%\n```\n\nOpen %% UNCLOSED text\n");
    for text in ["%%CODESPAN%%", "%%CODEFENCE%%", "%% UNCLOSED"] {
        assert!(shown.contains(text), "{text} is not drawn: {shown}");
    }
}

// spec: EDIT-155
#[test]
fn edit_155_a_link_in_a_comment_is_not_drawn_and_one_next_to_it_is() {
    let shown = painted("%%[[Welcome]]%% and [[Welcome|Home]]\n");
    assert!(shown.contains("Home") && !shown.contains("[["), "{shown}");
}
