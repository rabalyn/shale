//! The comments of a note (EDIT-154) and the shared pass before every export.

use super::comments::{contains, find, mask, strip, unclosed};
use super::export_prep::prepare_for_export;

// spec: EDIT-154
#[test]
fn edit_154_an_inline_comment_and_a_block_over_lines_are_comments() {
    let text = "a %%secret%% b\n%%\nmore\n\nsecret\n%%\nz\n";
    let found = find(text);
    assert_eq!(found.len(), 2);
    assert_eq!(&text[found[0].clone()], "%%secret%%");
    assert_eq!(&text[found[1].clone()], "%%\nmore\n\nsecret\n%%");
    assert_eq!(strip(text), "a  b\n\n\n\n\n\nz\n");
    assert_eq!(find("%%%%").len(), 1, "an empty comment");
    assert_eq!(strip("a%%%%b"), "ab");
    assert_eq!(strip("two %%a%% in %%b%% a line"), "two  in  a line");
}

// spec: EDIT-154
#[test]
fn edit_154_the_lines_stay_where_they_were() {
    let text = "one\n  %%x\ny\r\nz%%  \n- item %%c%%\n> %%q%% quoted\nlast é %%ü%% end";
    let out = strip(text);
    assert_eq!(out.matches('\n').count(), text.matches('\n').count(), "the same number of lines");
    assert_eq!(out.matches('\r').count(), 1, "a line end of a comment stays whole");
    assert_eq!(out, "one\n  \n\r\n  \n- item \n>  quoted\nlast é  end");
    let masked = mask(text);
    assert_eq!(masked.len(), text.len(), "the same bytes, for the reading view");
    assert_eq!(masked.lines().count(), text.lines().count());
    assert!(!masked.contains("%%") && !masked.contains('x') && !masked.contains('ü'), "{masked:?}");
    assert!(masked.starts_with("one\n  ") && masked.ends_with(&format!("last é{}end", " ".repeat(8))), "{masked:?}");
}

// spec: EDIT-154
#[test]
fn edit_154_a_comment_in_a_list_a_quote_or_a_heading_is_stripped_there() {
    assert_eq!(strip("- a %%x%%\n  - b %%y\n    z%% c\n"), "- a \n  - b \n c\n");
    assert_eq!(strip("# Title %%draft%%\n> %%x%%\n"), "# Title \n> \n");
}

// spec: EDIT-154
#[test]
fn edit_154_code_keeps_its_percent_signs() {
    let text = "`%%a%%` and ``%% b %%``\n```\n%%\nfence\n%%\n```\n~~~\n%%x%%\n~~~\nreal %%gone%%\n";
    assert_eq!(strip(text), "`%%a%%` and ``%% b %%``\n```\n%%\nfence\n%%\n```\n~~~\n%%x%%\n~~~\nreal \n");
    // a comment that is opened before a code span and closed in the next line
    assert_eq!(strip("x %%a `b`\nc%% `%%d%%`\n"), "x \n `%%d%%`\n");
    // the front matter is YAML
    assert_eq!(strip("---\ntitle: 100%%\nrate: 5%%\n---\n%%gone%%\n"), "---\ntitle: 100%%\nrate: 5%%\n---\n\n");
}

// spec: EDIT-154
#[test]
fn edit_154_a_comment_that_is_not_closed_is_text() {
    assert_eq!(strip("a %% b\nc\n"), "a %% b\nc\n");
    assert_eq!(strip("%%a%% and %% b\n"), " and %% b\n", "the one that closes is a comment, the last one is text");
    assert_eq!(strip("%%\nin a fence?\n```\n%%\n```\n"), "%%\nin a fence?\n```\n%%\n```\n", "a percent sign in a fence closes nothing");
    assert!(matches!(strip("no comment here"), std::borrow::Cow::Borrowed(_)));
}

// spec: EDIT-154
#[test]
fn edit_154_the_percent_signs_of_an_excalidraw_drawing_are_its_own() {
    let drawing = "---\n\nexcalidraw-plugin: parsed\n---\n# Excalidraw Data\n\n## Text Elements\n%%\n## Drawing\n```compressed-json\nx\n```\n%%";
    assert_eq!(strip(drawing), drawing);
    assert!(find(drawing).is_empty());
}

// spec: EDIT-154
#[test]
fn edit_154_contains_says_whether_a_place_is_in_a_comment() {
    let text = "a %%b%% c %%d%% e";
    let found = find(text);
    assert!(contains(&found, 2) && contains(&found, 6) && !contains(&found, 7) && !contains(&found, 0) && contains(&found, 12));
    assert!(!contains(&[], 0));
}

// spec: EDIT-154
#[test]
fn edit_154_the_pass_before_an_export_strips_the_comments_and_then_flattens_a_carousel() {
    let text = "%%private%%\n> [!carousel] Layers %%hidden%%\n> ![[a.png|First]]\n> ![[b.png|Second]]\n\n%%\nprivate\n%%\n";
    let out = prepare_for_export(text);
    assert!(!out.contains("private") && !out.contains("hidden") && !out.contains("%%"), "{out:?}");
    assert!(out.contains("**Layers**") && out.contains("*First*") && out.contains("![[b.png]]"), "{out:?}");
    assert!(matches!(prepare_for_export("plain\n"), std::borrow::Cow::Borrowed("plain\n")));
}

// spec: EDIT-157
#[test]
fn edit_157_a_link_in_a_comment_is_no_link() {
    let text = "[[A]] %%[[B]] [c](C.md)%% [[D]]\n%%\n[[E]]\n%%\n`%%` [[F]] `%%`\n";
    let targets: Vec<String> = super::find_links(text).into_iter().map(|l| l.target).collect();
    assert_eq!(targets, ["A", "D", "F"]);
}

// spec: EDIT-157
#[test]
fn edit_157_a_tag_in_a_comment_is_no_tag() {
    let text = "#a %%#b%% #c\n%%\n#d\n%%\n`%%` #e `%%`\n";
    let found = super::find_tags(text);
    let tags: Vec<&str> = found.iter().map(|t| t.1.as_str()).collect();
    assert_eq!(tags, ["a", "c", "e"]);
    assert_eq!(&text[found[1].0.clone()], "#c", "the offsets are the note's");
}

// spec: EDIT-157
#[test]
fn edit_157_a_task_in_a_comment_is_no_task() {
    let text = "- [ ] one\n%%\n- [ ] two\n%%\n- [x] three %%- [ ] four%%\n";
    let tasks = super::find_tasks(text);
    let seen: Vec<(usize, &str)> = tasks.iter().map(|t| (t.line, t.text.as_str())).collect();
    assert_eq!(seen, [(0, "one"), (4, "three")]);
    assert_eq!(&text[tasks[1].check_offset..tasks[1].check_offset + 1], "x");
}

// spec: EDIT-172
#[test]
fn edit_172_an_html_comment_is_a_comment_but_a_marker_of_shale_is_not() {
    let text = "a <!-- hidden --> b\n<!--\nover\nlines\n-->\nz `<!-- code -->` %% x <!-- y %% w\n";
    let found = find(text);
    assert_eq!(found.len(), 3, "{found:?}");
    assert_eq!(&text[found[0].clone()], "<!-- hidden -->");
    assert_eq!(&text[found[1].clone()], "<!--\nover\nlines\n-->");
    assert_eq!(&text[found[2].clone()], "%% x <!-- y %%", "a delimiter inside a comment is text");
    assert_eq!(strip("a <!-- hidden --> b"), "a  b");
    for own in ["<!-- shale: bibliography -->", "<!--shale-table cols=1,2-->", "<!-- dataflow:begin x -->", "<!--  shale: list-of-figures -->"] {
        assert!(find(own).is_empty(), "{own} is the program's");
    }
    assert!(find("<!-- never closed\nx").is_empty(), "an unclosed one stays text");
    assert!(find("```\n<!-- c -->\n```\n").is_empty(), "not in fenced code");
}

// spec: EXT-159
#[test]
fn ext_159_unclosed_names_the_line_and_the_sign_of_the_first_comment_that_never_closes() {
    assert_eq!(unclosed("a\nb %% open\nc\n"), Some((2, "%%")));
    assert_eq!(unclosed("a\n\n<!-- open\nc"), Some((3, "<!--")));
    // closed ones before it do not count, the line is the one of the opener
    assert_eq!(unclosed("%%a%% b\n<!-- c -->\nd %% e\nf\n"), Some((3, "%%")));
    assert_eq!(unclosed("x %%a\nb%% c <!-- d\ne\n"), Some((2, "<!--")));
    // closed over lines, and nothing at all
    assert_eq!(unclosed("%%\nx\n%%\n"), None);
    assert_eq!(unclosed("plain text\n"), None);
    assert_eq!(unclosed(""), None);
}

// spec: EXT-159
#[test]
fn ext_159_unclosed_looks_where_find_looks() {
    // code span, fenced code, front matter and Shale's own markers hold no comment
    assert_eq!(unclosed("a `%%` b\n"), None);
    assert_eq!(unclosed("```\n%% open\n<!-- open\n```\n"), None);
    assert_eq!(unclosed("---\ntitle: a %% b\n---\nbody\n"), None);
    assert_eq!(unclosed("<!-- shale: mine -->\n<!-- shale-table cols=1 -->\n<!-- dataflow:begin x -->\n"), None);
    // after the front matter and a fence the lines still count from the top of the note
    assert_eq!(unclosed("---\nk: v\n---\n```\ncode\n```\nx %% y\n"), Some((7, "%%")));
    // an Excalidraw drawing's `%%` lines are its own
    assert_eq!(unclosed("---\n\nexcalidraw-plugin: parsed\n---\n## Drawing\n%%\nx\n"), None);
}
