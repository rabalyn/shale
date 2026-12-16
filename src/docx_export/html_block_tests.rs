//! DOCX-027: a picture in place of an `<img>` tag ends the raw HTML block that the tag stood in.

use super::{place, split, Place};

/// The range of the first `<img …>` tag of `text`.
fn tag(text: &str) -> std::ops::Range<usize> {
    let start = text.find("<img").expect("a tag");
    start..start + text[start..].find('>').unwrap() + 1
}

/// `text` with its first tag written as `![](x)` by `split`.
fn splitted(text: &str) -> String {
    let (range, new) = split(text, tag(text), "![](x)");
    let mut out = text.to_string();
    out.replace_range(range, &new);
    out
}

fn place_of(text: &str) -> Place {
    place(text, tag(text).start)
}

// spec: DOCX-027
#[test]
fn docx_027_a_tag_alone_on_its_line_starts_a_block_a_tag_in_a_line_or_in_a_paragraph_does_not() {
    assert_eq!(place_of("<img src=\"a.png\">\nthe next line\n"), Place::Open);
    assert_eq!(place_of("  <img src=\"a.png\" width=\"30\">\n"), Place::Open);
    assert_eq!(place_of("# Heading\n<img src=\"a.png\">\ntext\n"), Place::Open);
    assert_eq!(place_of("text <img src=\"a.png\"> more\n"), Place::Free);
    assert_eq!(place_of("<img src=\"a.png\"> and text\n"), Place::Free);
    assert_eq!(place_of("a paragraph\n<img src=\"a.png\">\nmore\n"), Place::Free, "type 7 does not interrupt a paragraph");
    assert_eq!(place_of("first\n\n<img src=\"a.png\">\nmore\n"), Place::Open, "after a blank line it does");
    assert_eq!(place_of("    <img src=\"a.png\">\n"), Place::Free, "four columns are code");
}

// spec: DOCX-027
#[test]
fn docx_027_a_tag_in_a_block_of_type_6_or_between_other_tags_is_in_the_block() {
    assert_eq!(place_of("<p align=\"center\">\n<img src=\"a.png\">\n</p>\n"), Place::Open);
    assert_eq!(place_of("<p align=\"center\"><img src=\"a.png\"></p>\n"), Place::Open);
    assert_eq!(place_of("<div>\n  <img src=\"a.png\"> text\n</div>\n"), Place::Open);
    assert_eq!(place_of("text\n<table><tr><td><img src=\"a.png\"></td></tr></table>\n"), Place::Open, "type 6 interrupts a paragraph");
    assert_eq!(place_of("<picture>\n<img src=\"a.png\">\n  </picture>\n"), Place::Open);
    assert_eq!(place_of("<span>\n<img src=\"a.png\">\n"), Place::Open, "a tag alone on its line starts a block, `<span>` first");
    assert_eq!(place_of("<span>x</span> <img src=\"a.png\">\n"), Place::Free);
}

// spec: DOCX-027
#[test]
fn docx_027_pre_script_style_and_textarea_are_left_alone_and_a_block_after_them_is_not() {
    assert_eq!(place_of("<pre>\n<img src=\"a.png\">\n</pre>\n"), Place::Verbatim);
    assert_eq!(place_of("<pre><img src=\"a.png\"></pre>\n"), Place::Verbatim);
    assert_eq!(place_of("<pre>\nx\n<img src=\"a.png\"></pre>\n"), Place::Verbatim);
    assert_eq!(place_of("<STYLE>\n<img src=\"a.png\">\n"), Place::Verbatim);
    assert_eq!(place_of("<textarea>\n<img src=\"a.png\">\n"), Place::Verbatim);
    assert_eq!(place_of("<script>\nx\n</script>\n<img src=\"a.png\">\nmore\n"), Place::Open, "after the closing tag a new block starts");
}

// spec: DOCX-027
#[test]
fn docx_027_a_tag_in_a_list_or_a_quote_that_starts_a_block_there_is_a_container() {
    assert_eq!(place_of("- <div><img src=\"a.png\"></div>\n"), Place::Container);
    assert_eq!(place_of("> <p><img src=\"a.png\"></p>\n"), Place::Container);
    assert_eq!(place_of("1. <table><img src=\"a.png\"></table>\n"), Place::Container);
    assert_eq!(place_of("- <img src=\"a.png\">\n"), Place::Free, "written as a Markdown picture it is no block");
    assert_eq!(place_of("- text <img src=\"a.png\">\n"), Place::Free);
}

// spec: DOCX-027
#[test]
fn docx_027_the_split_puts_blank_lines_around_the_picture_and_keeps_the_text_below() {
    assert_eq!(splitted("<img src=\"a.png\">\nhello\n\nnext\n"), "\n\n![](x)\n\n\nhello\n\nnext\n");
    assert_eq!(splitted("<p align=\"center\"><img src=\"a.png\"> after</p>\nmore\n\nend"), "<p align=\"center\">\n\n![](x)\n\nafter</p>\nmore\n\nend");
    assert_eq!(splitted("<div><img src=\"a.png\"></div>\nbelow\n"), "<div>\n\n![](x)\n\n</div>\n\nbelow\n", "a closing tag would take the line below along");
}

// spec: DOCX-027
#[test]
fn docx_027_text_that_stood_in_the_rest_of_the_block_does_not_become_code() {
    let out = splitted("<picture>\n<img src=\"a.png\">\n    </picture>\n        after text\n\nrest");
    assert_eq!(out, "<picture>\n\n\n![](x)\n\n\n</picture>\n\nafter text\n\nrest");
    assert!(!out.lines().any(|l| l.starts_with("    ")), "{out:?}");
}
