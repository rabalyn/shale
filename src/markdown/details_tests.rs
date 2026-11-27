//! `<details>` blocks (EDIT-188): found in the text, the tags of a line, and the text as the exports print it.

use super::details::*;
use super::export_prep::prepare_for_export;
use std::ops::Range;

fn one(r: Range<usize>) -> Vec<Range<usize>> {
    vec![r]
}

// spec: EDIT-188
#[test]
fn edit_188_a_block_has_its_summary_its_body_and_whether_it_starts_open() {
    let text = "before\n\n<details>\n<summary>The *title*</summary>\n\nBody one\n\nBody two\n</details>\n\nafter\n";
    let found = find(text);
    assert_eq!(found.len(), 1, "{found:?}");
    let d = &found[0];
    assert_eq!((d.lines.clone(), d.head.clone(), d.body.clone(), d.depth), (2..9, 2..4, 4..8, 0));
    assert_eq!((d.summary.as_str(), d.open), ("The *title*", false));
    // the attribute `open` in any case and form, and the tags in any letter case
    for tag in ["<details open>", "<DETAILS OPEN>", "<details open=\"\">", "<details class=\"x\" open=\"open\">"] {
        let found = find(&format!("{tag}\n<summary>S</summary>\nx\n</details>\n"));
        assert!(found.len() == 1 && found[0].open, "{tag}");
    }
    assert!(!find("<details class=\"opened\">\n<summary>S</summary>\nx\n</details>\n")[0].open);
    // the summary on the line of the tag, none at all, and none for a block of code
    assert_eq!(find("<details><summary>One line</summary>\ntext\n</details>\n")[0].summary, "One line");
    assert_eq!(find("<details>\ntext\n</details>\n")[0].summary, DEFAULT_SUMMARY);
    assert_eq!(find("<details>\n<summary>S</summary>\n</details>\n")[0].body, 2..2, "an empty body");
}

// spec: EDIT-188
#[test]
fn edit_188_blocks_nest_and_what_is_not_a_block_is_text() {
    let nested = "<details>\n<summary>Outer</summary>\n<details>\n<summary>Inner</summary>\ntext\n</details>\n</details>\n";
    let found = find(nested);
    assert_eq!(found.iter().map(|d| (d.summary.as_str(), d.depth, d.lines.clone())).collect::<Vec<_>>(), [("Outer", 0, 0..7), ("Inner", 1, 2..6)]);
    // an unclosed block, a close with no opening, tags among text, code and the front matter are no blocks
    assert!(find("<details>\n<summary>S</summary>\nnever closed\n").is_empty());
    assert!(find("text\n</details>\n").is_empty());
    assert!(find("<details><summary>T</summary>body</details>\n").is_empty());
    assert!(find("a <details>\n<summary>S</summary>\nx\n</details>\n").is_empty());
    assert!(find("    <details>\n<summary>S</summary>\nx\n</details>\n").is_empty(), "indented as code");
    assert!(find("```html\n<details>\n<summary>S</summary>\nx\n</details>\n```\n").is_empty());
    assert!(find("---\ntitle: <details>\n</details>\n---\ntext\n").is_empty());
    // an unclosed outer block does not take the closed one inside it
    let inner = find("<details>\n<details>\n<summary>I</summary>\nx\n</details>\n");
    assert_eq!(inner.iter().map(|d| (d.summary.as_str(), d.depth)).collect::<Vec<_>>(), [("I", 0)]);
}

// spec: EDIT-188
#[test]
fn edit_188_the_tags_of_a_line_are_markup_and_the_summary_is_the_title() {
    let line = "<details open>";
    assert_eq!(tags_in_line(line), (one(0..14), None));
    let line = "<details><summary>Hi *you*</summary>";
    let (tags, title) = tags_in_line(line);
    assert_eq!(tags.iter().map(|r| &line[r.clone()]).collect::<Vec<_>>(), ["<details>", "<summary>", "</summary>"]);
    assert_eq!(title.map(|r| &line[r]), Some("Hi *you*"));
    let line = "  <SUMMARY class=\"x\">T</SUMMARY>  ";
    let (tags, title) = tags_in_line(line);
    assert_eq!((tags.len(), title.map(|r| &line[r])), (2, Some("T")));
    assert_eq!(tags_in_line("</details>"), (one(0..10), None));
    assert_eq!(tags_in_line("</DETAILS> "), (one(0..10), None));
    // any other line, a tag with text after it too
    for other in ["text", "<details> and text", "<summary>no close", "a </details>", ""] {
        assert_eq!(tags_in_line(other), (Vec::new(), None), "{other:?}");
    }
}

// spec: EDIT-188
#[test]
fn edit_188_an_export_prints_the_block_open_with_a_bold_title_and_keeps_the_lines() {
    let text = "before\n\n<details>\n<summary>The title</summary>\n\nBody\n</details>\n\nafter\n";
    let out = prepare_for_export(text);
    assert_eq!(out, "before\n\n**The title**\n\n\nBody\n\n\nafter\n");
    assert_eq!(out.lines().count(), text.lines().count(), "every line stays where it was");
    // the title on the line of the tag, the body right under it: a blank line keeps the title a paragraph of its own
    assert_eq!(flatten("<details><summary>T</summary>\nbody\n</details>\ntext\n"), "**T**\n\nbody\n\ntext\n");
    // text right before the block does not run into the title
    assert_eq!(flatten("text\n<details>\n<summary>T</summary>\nbody\n</details>\n"), "text\n\n**T**\n\nbody\n\n");
    // without a summary the title is the default; nested blocks are both open
    assert_eq!(flatten("<details>\nx\n</details>\n"), "**Details**\n\nx\n\n");
    let nested = flatten("<details>\n<summary>A</summary>\n<details>\n<summary>B</summary>\nx\n</details>\n</details>\n");
    assert!(nested.contains("**A**") && nested.contains("**B**") && !nested.contains('<'), "{nested}");
    // no block: the same text, not copied
    assert!(matches!(flatten("plain <details> text\n"), std::borrow::Cow::Borrowed(_)));
}
