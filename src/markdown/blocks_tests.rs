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

// spec: LINK-009
#[test]
fn link_009_the_blocks_without_an_id_are_the_paragraphs_and_list_items_that_can_get_one() {
    let text = "---\nk: v\n---\n# Head\nfirst line\nsecond line\n\n- item a\n  continued\n- item b ^has\n\n> quote\n\n| t |\n\n```\ncode\n```\n\n%% hidden %%\n\nnamed ^n1\n\nabove\n\n^own\n\nlast\n";
    let got: Vec<(usize, String)> = super::blocks::without_id(text).into_iter().map(|c| (c.line, c.text)).collect();
    assert_eq!(got, [(5, "second line".to_string()), (7, "- item a".into()), (27, "last".into())]);
}

// spec: LINK-009
#[test]
fn link_009_a_new_id_is_six_letters_and_digits_stable_and_not_one_the_note_has() {
    let text = "para\n\nother\n";
    let id = super::blocks::new_id(text, 0);
    assert!(id.len() == 6 && super::blocks::is_id(&id) && id == id.to_lowercase(), "{id}");
    assert_eq!(id, super::blocks::new_id(text, 0), "the same each time");
    assert_ne!(id, super::blocks::new_id(text, 2));
    let taken = format!("para ^{id}\n");
    assert_ne!(super::blocks::new_id(&taken, 0), id, "a taken one is not made again");
}

// spec: LINK-009
#[test]
fn link_009_an_id_is_added_at_the_end_of_the_line_only_when_the_line_is_as_listed() {
    let text = "one  \ntwo\n";
    assert_eq!(super::blocks::add_id(text, 0, "one", "abc123").unwrap(), "one ^abc123  \ntwo\n");
    assert_eq!(super::blocks::add_id(text, 1, "other", "abc123"), None, "the line changed");
    assert_eq!(super::blocks::add_id(text, 5, "x", "abc123"), None);
    assert_eq!(super::blocks::add_id("two ^x\n", 0, "two ^x", "abc123"), None, "it has one");
    assert_eq!(super::blocks::add_id(text, 0, "one", "bad id"), None);
}
