//! Block IDs and block links (LINK-009).

use super::blocks::{find, find_block, mask, strip};
use super::export_prep::prepare_for_export;
use crate::page_break_ui_tests::read;

// spec: LINK-009
#[test]
fn link_009_an_id_ends_a_paragraph_or_a_list_item_or_stands_alone_after_a_block() {
    let text = "Para ^one\n\n- item ^two-2\n\n> quote\n> more\n\n^three\n\n| a | b |\n|---|---|\n| 1 | 2 |\n^Four\n\nx^no and [^note] and ^bad_id\n";
    let found = find(text);
    let ids: Vec<(&str, usize, usize)> = found.iter().map(|b| (b.id.as_str(), b.line, b.target)).collect();
    assert_eq!(ids, [("one", 0, 0), ("two-2", 2, 2), ("three", 7, 4), ("Four", 12, 9)]);
    assert_eq!(&text[found[0].range.clone()], "^one");
    assert!(found[2].own_line && !found[0].own_line);
}

// spec: LINK-009
#[test]
fn link_009_an_id_in_code_in_front_matter_or_in_a_comment_is_none() {
    let text = "---\nk: a ^front\n---\n```\ncode ^fence\n```\nreal ^yes\n%%\ncomment ^no\n%%\n";
    assert_eq!(find(text).into_iter().map(|b| b.id).collect::<Vec<_>>(), ["yes"]);
}

// spec: LINK-009
#[test]
fn link_009_a_block_is_found_by_its_id_ignoring_case_and_the_caret() {
    let text = "# T\n\nPara ^Abc\n";
    assert_eq!(find_block(text, "^abc"), Some(2));
    assert_eq!(find_block(text, "ABC"), Some(2));
    assert_eq!(find_block(text, "^nope"), None);
    // a heading link with `#^` is a block link
    assert_eq!(super::find_heading(text, "^abc"), Some(2));
    let l = super::find_links("[[Note#^abc]] [[#^abc]]");
    assert_eq!((l[0].target.as_str(), l[0].heading.as_deref()), ("Note", Some("^abc")));
    assert_eq!((l[1].target.as_str(), l[1].heading.as_deref()), ("", Some("^abc")));
}

// spec: LINK-009
#[test]
fn link_009_strip_and_mask_keep_every_line_and_the_export_pass_drops_the_marker_after_the_comments() {
    let text = "Para ^one\n- item ^two\n\n^three\n%% c ^four %%\nend\n";
    assert_eq!(strip(text), "Para\n- item\n\n\n%% c ^four %%\nend\n");
    let m = mask(text);
    assert_eq!(m.len(), text.len());
    assert_eq!(m.lines().count(), text.lines().count());
    assert!(!m.contains("^one") && !m.contains("^two") && !m.contains("^three"));
    assert_eq!(prepare_for_export(text), "Para\n- item\n\n\n\nend\n");
    assert_eq!(strip("nothing here"), "nothing here");
}

// spec: LINK-009
#[test]
fn link_009_a_rename_keeps_the_block_id_of_a_link() {
    let text = "see [[Old#^abc|shown]] and [[#^abc]]";
    let links = super::find_links(text);
    let r = links[0].target_range.clone();
    let renamed = format!("{}{}{}", &text[..r.start], super::replace_target(text, &links[0], "New"), &text[r.end..]);
    assert_eq!(renamed, "see [[New#^abc|shown]] and [[#^abc]]");
}

// spec: LINK-009
#[test]
fn link_009_the_reading_view_does_not_draw_the_id() {
    let shown = read("Para here ^SECRETID\n\n- item ^ITEMID\n\n^OWNID\n").0.into_iter().map(|(t, _)| t).collect::<Vec<_>>().join("|");
    assert!(!shown.contains("ID"), "{shown}");
    assert!(shown.contains("Para") && shown.contains("item"), "{shown}");
}
