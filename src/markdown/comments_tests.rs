//! The comments of a note (EDIT-154) and the shared pass before every export.

use super::comments::{contains, find, in_message, is_marker, mask, notices, opener_left, strip, unclosed};
use super::export_prep::{begin, check_comments, prepare_for_export, quietly, take_comment_notices};
use crate::block_cuts_tests::{soup, Rng};
use std::ops::Range;

/// The line of the first closed HTML comment of `text` that holds another `<!--`, as the notice of the export says it (`notices`).
fn nested(text: &str) -> Option<usize> {
    notices(text, "").iter().find(|n| n.contains("holds another")).and_then(|n| n.split("line ").nth(1)).and_then(|r| r.split(':').next()).and_then(|l| l.parse().ok())
}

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
    // (changed by #1461: a lone `%%` after a comment closed on its line holds back the text between, EDIT-316)
    assert_eq!(strip("%%a%% and %% b\n"), " b\n", "the lone mark takes the text since the comment that closed on its line into the comment");
    assert_eq!(strip("%%a%%\nand %% b\n"), "\nand %% b\n", "a comment that closed on another line holds nothing back");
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

// spec: EDIT-316
#[test]
fn edit_316_an_opener_that_no_closer_follows_is_text_and_the_scan_goes_on_behind_it() {
    // an HTML opener that is never closed: a `%%` comment below it is a comment (before, it was printed)
    let text = "a <!-- b\n%%secret%%\n";
    assert_eq!(find(text), one(9..19));
    assert_eq!(strip(text), "a <!-- b\n\n");
    assert_eq!(mask(text), format!("a <!-- b\n{}\n", " ".repeat(10)));
    // a `%%` that is never closed: an HTML comment below it is a comment
    let text = "50 %% x\n<!-- secret -->\n";
    assert_eq!(find(text), one(8..23));
    assert_eq!(strip(text), "50 %% x\n\n");
    assert_eq!(unclosed(text), Some((1, "%%")));
    // a closed comment keeps its meaning: the first closer after the opener, over lines, and what it holds is text
    let text = "x <!-- a\n%% b\n--> c\n";
    assert_eq!(find(text), one(2..17));
    assert_eq!(strip(text), "x \n\n c\n");
    assert_eq!(unclosed(text), None);
    // an HTML comment that closes below an opener of its own kind takes it in, as in CommonMark: what lies between is out (the warning of EDIT-317)
    let text = "a <!-- b\n\n<!-- c -->\n";
    assert_eq!(find(text), one(2..20));
    assert_eq!(nested(text), Some(1));
    // no closer anywhere: nothing is a comment, and the text is whole
    for text in ["a <!-- b\nc %% d\n", "<!--<!--<!--", "%%", "x%%\ny <!--\n"] {
        assert!(find(text).is_empty() && matches!(strip(text), std::borrow::Cow::Borrowed(_)), "{text:?}");
    }
    // a closer in fenced code or the front matter is none; one in a code span is one (the scan reads a comment's text as text)
    assert_eq!(unclosed("<!-- a\n```\n-->\n```\n"), Some((1, "<!--")));
    assert_eq!(unclosed("---\nk: -->\n---\n<!-- a\n"), Some((4, "<!--")));
    assert_eq!(find("<!-- a\n`-->`\n"), one(0..11));
}

// spec: EDIT-316
#[test]
fn edit_316_a_closed_comment_keeps_its_meaning_in_lists_quotes_code_and_with_multi_byte_text() {
    // a list, a quote, umlauts and CJK next to the marks
    let text = "- Größe %%geheim%% ü\n> %%é\nx%% ö\n日本語%%秘密%%語\n";
    assert_eq!(strip(text), "- Größe  ü\n> \n ö\n日本語語\n");
    assert_eq!(mask(text).len(), text.len());
    // next to a code span, the marks in the span are text
    assert_eq!(strip("`%%` %%gone%% `x`"), "`%%`  `x`");
    assert_eq!(strip("%%gone%% `<!-- not -->` <!-- gone -->"), " `<!-- not -->` ");
    // in a fence nothing is a comment, below it one is
    assert_eq!(strip("```\n%%\n```\n%%a%%\n"), "```\n%%\n```\n\n");
    // Windows line ends: the comment keeps its line ends, the text next to it is whole
    let text = "a %%x\r\ny%% b\r\n";
    assert_eq!(find(text), one(2..10));
    assert_eq!(strip(text), "a \r\n b\r\n");
    // an opener of either kind before them: the private text of the comments below it stays out, as the pairing is written
    for opener in ["%%", "<!--"] {
        let text = format!("é {opener} ü\n%%geheim%% <!-- auch -->\n");
        let out = strip(&text);
        assert!(!out.contains("geheim") && !out.contains("auch") && out.starts_with('é'), "{opener}: {out:?}");
    }
}

// spec: EDIT-316
#[test]
fn edit_316_a_lone_percent_pair_after_a_comment_on_its_line_holds_the_text_back() {
    // `%% b` / `%%` closes it, and the second mark of the line has no partner: its text is a comment too
    let text = "a %% b\n%%secret%% tail\n";
    assert_eq!(find(text), one(2..17), "the editor and the reading view show it");
    assert_eq!(strip(text), "a \n tail\n");
    assert_eq!(mask(text), format!("a {}\n{} tail\n", " ".repeat(4), " ".repeat(10)));
    assert_eq!(unclosed(text), Some((2, "%%")));
    // the mark that closes may stand after other comments of the line: the held range takes them in
    let text = "x %% a\nb %% <!-- c --> d %% e\n";
    assert_eq!(find(text), one(2..27));
    assert_eq!(strip(text), "x \n e\n");
    // a partner behind it: the pairing stands as written (the shape of the stray mark that is not held back: the text between two comments is text)
    let text = "a %% b\n%%secret%% tail\n%% more";
    assert_eq!(strip(text), "a \nsecret\n more");
    assert_eq!(unclosed(text), None);
    // not after a comment of its line: plain text
    assert_eq!(strip("%%a%%\nand %% b\n"), "\nand %% b\n");
    assert_eq!(strip("a %% b\n"), "a %% b\n");
    // a mark in a code span of that line is no mark
    assert_eq!(strip("%%a%% `%%` and\n"), " `%%` and\n");
}

// spec: EDIT-316
#[test]
fn edit_316_a_lone_percent_alone_on_its_line_after_a_closer_alone_on_its_line_is_held_back_in_an_export_only() {
    let text = "a %% b\n%%\nsecret\n%%\n";
    // the editor and the reading view cannot show it (they would read backwards over blocks)
    assert_eq!(find(text), one(2..9));
    assert!(mask(text).contains("secret"));
    // an export leaves the text between the marks out (every line stays where it was)
    assert_eq!(strip(text), "a \n\n\n\n");
    assert_eq!(unclosed(text), Some((4, "%%")));
    assert!(notices(text, "N.md")[0].contains("line 4") && notices(text, "N.md")[0].contains("the editor does not show it"));
    // the closer did not stand alone: no hold
    assert_eq!(strip("a %% b\nc %%\nsecret\n%%\n"), "a \n\nsecret\n%%\n");
    // the lone mark does not stand alone: no hold
    assert_eq!(strip("a %% b\n%%\nsecret\n%% x\n"), "a \n\nsecret\n%% x\n");
    // HTML comments have no such rule
    assert_eq!(strip("<!-- a\n-->\nsecret\n<!--\n"), "\n\nsecret\n<!--\n");
}

// spec: EDIT-316
#[test]
fn edit_316_unclosed_names_the_line_and_the_opener_of_the_first_comment_never_closed() {
    assert_eq!(unclosed("plain\n"), None);
    assert_eq!(unclosed("a\n<!-- never\nb\n"), Some((2, "<!--")));
    assert_eq!(unclosed("%%a%%\n<!-- b -->\n"), None);
    assert_eq!(unclosed("x\ny %% z\n"), Some((2, "%%")));
    assert_eq!(unclosed("%%a%% %%b\n"), Some((1, "%%")), "the lone mark that is held back");
    // the front matter, fenced code, code spans, Shale's markers and Excalidraw files are not read
    assert_eq!(unclosed("---\nx: 100%%\n---\nok\n"), None);
    assert_eq!(unclosed("```\n%% <!--\n```\n"), None);
    assert_eq!(unclosed("`%%` and `<!--`\n"), None);
    assert_eq!(unclosed("<!-- shale: x -->\n<!-- dataflow:begin y -->\n"), None);
    assert_eq!(unclosed("---\nexcalidraw-plugin: parsed\n---\n%%\n<!--\n"), None);
    // the first of several
    assert_eq!(unclosed("a <!-- b\n\nc %% d\n"), Some((1, "<!--")));
    // nested: a closed HTML comment that holds another `<!--`, but not one of Shale's markers
    assert_eq!(nested("a <!-- b <!-- c -->\n"), Some(1));
    assert_eq!(nested("x\n<!-- b\nc <!-- d\n-->\n"), Some(2), "the line the comment starts on");
    assert_eq!(nested("<!-- a <!-- shale-list --> b -->\n"), None);
    assert_eq!(nested("<!-- a <!-- shale: x --> b -->\n"), Some(1), "`shale: x` is no marker");
    assert_eq!(nested("<!-- a -->\n<!-- b -->\n"), None);
    assert_eq!(nested("%% a <!-- b %%\n"), None, "a `%%` comment holds what it likes");
}

// spec: EDIT-316
#[test]
fn edit_316_the_text_of_a_pair_of_marks_on_a_line_is_never_in_the_export_whatever_stands_before_it() {
    const SECRET: &str = "ZQSECRETZQ";
    // the text with a line `word %%SECRET%% word` between a prefix and a suffix; None when that line is in fenced code (it is code then)
    let held = |prefix: &str, suffix: &str, crlf: bool| -> Option<bool> {
        let mut text = format!("{prefix}\nword %%{SECRET}%% word\n{suffix}");
        if crlf {
            text = text.replace('\n', "\r\n");
        }
        let line = prefix.matches('\n').count() + 1;
        if super::fenced_code_lines(&text).get(line).copied().unwrap_or(true) {
            return None;
        }
        Some(!strip(&text).contains(SECRET) && !mask(&text).contains(SECRET))
    };
    let mut r = Rng::new(3164);
    let (mut checked, mut crlf_checked) = (0, 0);
    for round in 0..800 {
        let (np, ns) = (r.below(30), r.below(30));
        let crlf = r.chance(25);
        // (a) any stray openers before it that are no `%%`, anything after
        // (b) anything before it, and no `%%` after it: a stray `%%` above flips the pairing, and the lone second mark is held back
        let (prefix, suffix) = if round % 2 == 0 { (soup(&mut r, np, false), soup(&mut r, ns, true)) } else { (soup(&mut r, np, true), soup(&mut r, ns, false)) };
        if let Some(ok) = held(&prefix, &suffix, crlf) {
            assert!(ok, "round {round}, crlf {crlf}, prefix {prefix:?}, suffix {suffix:?}");
            checked += 1;
            crlf_checked += usize::from(crlf);
        }
    }
    assert!(checked > 300 && crlf_checked > 40, "{checked} texts checked, {crlf_checked} with Windows line ends");
    // the one shape that no rule holds back, and it is the pairing as written: a stray `%%` above whose partner is the first mark of the line
    // AND a `%%` below the line, so that the second mark opens a comment of its own
    assert_eq!(held("a %% b", "%% more", false), Some(false));
    assert_eq!(held("a %% b", "", false), Some(true));
}

// spec: EDIT-316
#[test]
fn edit_316_many_openers_without_a_closer_are_read_in_linear_work() {
    let work = |text: &str| {
        super::comments::STEPS.with(|s| s.set(0));
        let found = find(text);
        (super::comments::STEPS.with(|s| s.get()), found.len())
    };
    // a line of n openers, none closed, of each kind: the work grows with the length of the line and no opener reads to the end
    for opener in ["<!-- ", "%% ", "<!--%%"] {
        let (small, found_small) = work(&opener.repeat(2_000));
        let (big, found_big) = work(&opener.repeat(4_000));
        assert!(small > 0 && big <= 2 * small + 100 && big <= 60 * 4_000 * opener.len(), "{opener:?}: {small} steps for 2 000, {big} for 4 000");
        // `%% ` repeated pairs up (every second one closes the one before); the others are text
        assert!(found_small <= 1_000 && found_big <= 2_000, "{found_small} {found_big}");
    }
    // many lines, one opener each, none closed
    let (small, found) = work(&"a <!-- b\n".repeat(2_000));
    let (big, _) = work(&"a <!-- b\n".repeat(4_000));
    assert!(found == 0 && big <= 2 * small + 100, "{small} steps for 2 000 lines, {big} for 4 000");
    // many openers and one closer at the end: the closer pairs with the first, the text between is read once
    let (small, found) = work(&format!("{}-->", "<!-- ".repeat(2_000)));
    let (big, _) = work(&format!("{}-->", "<!-- ".repeat(4_000)));
    assert!(found == 1 && big <= 2 * small + 100, "{small} steps for 2 000, {big} for 4 000");
}

// spec: EDIT-317
#[test]
fn edit_317_each_doubtful_comment_is_said_once_with_the_note_and_the_line_and_without_its_text() {
    // the lines are those of the note's own text, front matter included
    let text = "---\ntitle: x\n---\nOK <!-- PRIVATEA <!-- PRIVATEB -->\nz\nlone %% PRIVATEC\n";
    let said = notices(text, "Note.md");
    assert_eq!(said.len(), 2, "{said:?}");
    assert!(said[0].starts_with("“Note.md”, line 4") && said[0].contains("holds another"), "{said:?}");
    assert!(said[1].starts_with("“Note.md”, line 6") && said[1].contains("“%%” is never closed"), "{said:?}");
    assert!(said.iter().all(|w| !w.contains("PRIVATE")), "{said:?}");
    assert_eq!((nested(text), unclosed(text)), (Some(4), Some((6, "%%"))));
    // a note without a doubtful place says nothing
    assert!(notices("%%a%% <!-- b -->\n", "N.md").is_empty());
    // what is kept for an export: once for a note read twice, nothing for a quiet reading or a text without a name
    begin();
    check_comments(text, "Note.md");
    check_comments(text, "Note.md");
    quietly(|| check_comments(text, "Other.md"));
    check_comments(text, "");
    check_comments("plain", "Plain.md");
    let kept = take_comment_notices();
    assert_eq!(kept, said);
    assert!(take_comment_notices().is_empty(), "taken once");
    // the next export begins clean, and the same note is said again
    begin();
    check_comments(text, "Note.md");
    assert_eq!(take_comment_notices().len(), 2);
}

// spec: EDIT-172
#[test]
fn edit_172_every_marker_that_the_code_writes_or_reads_is_no_comment_and_a_persons_words_with_the_same_word_are() {
    // the person's versions and the check line: the readers of `own` decide, for a line that starts with the `<!--`
    let blocks = [
        crate::own::blocks::OPEN.to_string(),
        crate::own::blocks::CLOSE.to_string(),
        "<!--shale:mine-->".into(),
        "  <!-- /SHALE: Mine -->".into(),
        "<!-- shale: mine, ask Tom -->".into(),
        "<!-- shale: minecraft -->".into(),
        "<!-- shale: mine".into(),
    ];
    let check = [
        crate::own::line::render(&[]),
        "<!-- shale: check 1 sha256-64 a=0123456789abcdef -->".into(),
        "<!-- shale: check 2 sha256-64 a=0123456789abcdef -->".into(),
        "<!-- shale: check x -->".into(),
        "<!-- shale: check 1 sha256-64 a=0123".into(),
    ];
    for line in blocks.iter().chain(&check) {
        let text = format!("a\n{line}\nb\n");
        assert!(crate::own::output::is_marker_line(line), "{line:?}");
        assert!(find(&text).is_empty() && matches!(strip(&text), std::borrow::Cow::Borrowed(_)) && mask(&text) == text, "{line:?} is no comment");
    }
    // the exact forms of the other families (the writers and the readers of them)
    let table = [
        crate::table::meta_line(&crate::table::Meta { cells: Some(false), sizes: crate::table::Sizes { cols: vec![120.0, 80.0], rows: vec![30.0, 30.0] } }).unwrap(),
        "<!-- shale-table -->".into(),
        "<!--shale-table rows=1-->".into(),
        "<!-- shale-table rows=1 cols=1,x edit=cells -->".into(),
    ];
    let thesis: Vec<String> = ["bibliography", "list-of-figures", "list-of-tables", "list-of-abbreviations", "list-of-glossary"].iter().map(|w| format!("<!-- shale: {w} -->")).collect();
    let list = ["<!-- shale-list -->", "<!-- shale-list lower-alpha -->", "<!-- shale-list upper-alpha -->", "<!-- shale-list lower-roman -->", "<!-- shale-list upper-roman -->"].map(String::from);
    let flow = ["<!-- dataflow:begin vault_open -->", "<!-- dataflow:end vault_open -->"].map(String::from);
    for marker in table.iter().chain(&thesis).chain(&list).chain(&flow) {
        let text = format!("a\n{marker}\nb\n");
        assert!(find(&text).is_empty() && matches!(strip(&text), std::borrow::Cow::Borrowed(_)) && mask(&text) == text && unclosed(&text).is_none(), "{marker:?} is no comment");
        let inner = marker.trim().strip_prefix("<!--").unwrap().strip_suffix("-->").unwrap();
        assert!(is_marker(inner), "{marker:?}");
    }
    // the readers and this list agree: whatever the parsers of the markers accept as a marker is one here
    for line in table.iter().chain(&thesis).chain(&list).chain(&flow).map(|l| l.trim()).chain(["<!-- shale: bibliography extra -->", "<!--shale:bibliography-->", "<!-- shale-table Tom is slow -->"]) {
        let inner = line.strip_prefix("<!--").and_then(|l| l.strip_suffix("-->")).unwrap_or("");
        if crate::thesis::Marker::of(line).is_some() || crate::table::parse_meta(line).is_some_and(|m| m != crate::table::Meta::default()) {
            assert!(is_marker(inner), "a reader takes {line:?} for a marker");
        }
    }
    // a person's words behind such a word, and the words of the person's versions and the check line anywhere but at the start of a line, are a comment: found,
    // gone in an export, blanked in the reading view
    for words in [
        "<!-- shale is too slow here, ask TOM -->",
        "<!-- shale: todo TOM -->",
        "<!-- shale: bibliography, see TOM -->",
        "<!-- shale-table TOM is slow -->",
        "<!-- shale-table cols=1 TOM -->",
        "<!-- shale-table foo=TOM -->",
        "<!-- shale-list of TOM -->",
        "<!-- shale-list TOM -->",
        "<!-- dataflow: TOM -->",
        "<!-- dataflow:begin -->",
        "<!--shale:bibliography-->",
        "text <!-- shale: mine, ask TOM -->",
        "<!-- shale: checkout password TOM -->",
        "<!--SHALE: check with TOM-->",
        "  <!-- shale: check with TOM -->",
        "text <!-- /shale: mine TOM -->",
    ] {
        let text = format!("a\n{words}\nb\n");
        assert_eq!(find(&text).len(), 1, "{words:?}");
        assert!(!strip(&text).contains("TOM") && strip(&text).matches('\n').count() == 3, "{words:?}");
        assert!(!mask(&text).contains("TOM") && mask(&text).len() == text.len(), "{words:?}");
    }
    // a marker of the person's versions with no `-->` on its line is a marker (the readers of `own` take it for one); another family needs the `-->`
    let text = "a\n<!-- shale: mine\ntext\n<!-- /shale: mine -->\nb\n";
    assert!(find(text).is_empty());
    let text = "x <!-- shale-table cols=1\ny --> z\n";
    assert_eq!(find(text), one(2..31), "without its `-->` on its line it is no marker: a comment up to the `-->` below");
    // a `<!--` in the middle of a line inside a comment is an opener, even with the words of a marker of the person's versions
    assert_eq!(nested("<!-- a <!-- shale: mine --> b -->\n"), Some(1));
    assert_eq!(nested("<!-- a <!-- shale-list --> b -->\n"), None);
    // many markers on a line are read in linear work
    let work = |n: usize| {
        super::comments::STEPS.with(|s| s.set(0));
        find(&format!("{}-->", "<!--shale-list ".repeat(n)));
        super::comments::STEPS.with(|s| s.get())
    };
    let (small, big) = (work(2_000), work(4_000));
    assert!(small > 0 && big <= 2 * small + 100, "{small} steps for 2 000, {big} for 4 000");
}

// spec: EDIT-172
#[test]
fn edit_172_the_scan_takes_a_line_for_a_marker_of_the_person_s_versions_exactly_when_the_readers_of_own_do_and_no_text_is_left_between_the_marks() {
    let mut r = Rng::new(1725);
    let (mut refused, mut checked, mut markers) = (0, 0, 0);
    let case = |r: &mut Rng, w: &str| -> String { (*r.pick(&[w.to_string(), w.to_uppercase(), w[..1].to_uppercase() + &w[1..]])).clone() };
    for round in 0..1_500 {
        let (indent, before) = (*r.pick(&["", "  ", "\t", "", ""]), *r.pick(&["", "", "", "text ", "`x` "]));
        let (sp1, sp2, sp3) = (*r.pick(&["", " ", "  "]), *r.pick(&["", " ", " "]), *r.pick(&["", " ", "  "]));
        let slash = *r.pick(&["", "", "/"]);
        let word = ["shale:", "shale", "shale;"][r.below(3)];
        let name = *r.pick(&["mine", "check", "checkout", "minecraft", "mine,", "check 1 sha256-64", "check 1 sha256-64 a=0123456789abcdef", "bibliography"]);
        let tail = *r.pick(&["", " with TOM", ", ask TOM", " TOM"]);
        let (w, n) = (case(&mut r, word), case(&mut r, name));
        let close = *r.pick(&["-->", "-->", "-->", ""]);
        let line = format!("{indent}{before}<!--{sp1}{slash}{sp2}{w} {n}{tail}{sp3}{close}");
        let text = format!("a\n{line}\nb\n");
        let own = crate::own::output::is_marker_line(&line);
        // the scan and the readers agree: no comment exactly when the `<!--` is the first thing on the line and a reader takes the line for a marker (or an exact marker of another family)
        let first = line.trim_start().starts_with("<!--");
        let at = line.find("<!--").unwrap() + 4;
        let other = line[at..].find("-->").is_some_and(|e| is_marker(&line[at..at + e]));
        let comment_free = find(&text).is_empty();
        if close == "-->" {
            assert_eq!(comment_free, (own && first) || other, "round {round}: {line:?}");
        } else if own && first {
            assert!(comment_free, "round {round}: {line:?}");
        }
        markers += usize::from(comment_free && close == "-->");
        // what an export reads: the readers first (a block that has no partner refuses the note), then the comments
        let Ok((read, _)) = crate::own::output::strip_for_export(&text) else {
            refused += 1;
            continue;
        };
        if close == "-->" {
            assert!(!strip(&read).contains("TOM"), "round {round}: {line:?} -> {:?}", strip(&read));
        }
        checked += 1;
    }
    assert!(refused > 40 && checked > 600 && markers > 30, "{refused} refused, {checked} read, {markers} markers");
    // a block of the person's versions written in any spacing is gone before the comments are read, and so is a check line glued to a word
    let text = "a\n<!--SHALE:Mine-->\nPRIVATE\n  <!-- /shale:  mine TOM -->\nb\n";
    let out = crate::own::output::strip_for_export(text).unwrap().0;
    assert!(!out.contains("PRIVATE") && !out.contains("TOM"), "{out:?}");
    let glued = "my words<!-- shale: check 1 sha256-64 a=0123456789abcdef -->\nnext TOM\n";
    let out = crate::own::output::strip_for_export(glued).unwrap().0;
    assert_eq!(strip(&out), "my words\nnext TOM\n");
    let glued_front = "<!-- shale: check 1 sha256-64 a=0123456789abcdef -->my words\n";
    assert_eq!(strip(&crate::own::output::strip_for_export(glued_front).unwrap().0), "my words\n");
}

// spec: EDIT-316
#[test]
fn edit_316_a_line_is_read_from_left_to_right_and_what_opens_first_wins() {
    // a backtick in a comment pairs with nothing outside it
    assert_eq!(strip("%% ` %% x %%private%% `y`\n"), " x  `y`\n");
    assert_eq!(strip("<!-- ` --> x %%private%% `y`\n"), " x  `y`\n");
    // a comment over two lines whose last line has a backtick before the closer
    assert_eq!(strip("%% a\nb ` c %% `d` %%x%%\n"), "\n `d` \n");
    // a code span holds `%%` and `<!--`: no mark
    assert_eq!(strip("a `%% x %%` b %%c%%\n"), "a `%% x %%` b \n");
    assert_eq!(strip("a `<!-- x -->` b <!-- c -->\n"), "a `<!-- x -->` b \n");
    // a double run is a span of its own, a lone run is text
    assert_eq!(strip("``a %% b`` %%c%% `` d\n"), "``a %% b``  `` d\n");
    assert_eq!(strip("`` ` %%x%% ``\n"), "`` ` %%x%% ``\n");
    assert_eq!(strip("` %%x%%\n"), "` \n", "a run with no partner is text");
    // a backtick inside a comment of the line before, and a span that starts in the comment's line below
    assert_eq!(strip("%%a`\nb%% `c %%x%%`\n"), "\n `c %%x%%`\n");
}

// spec: EDIT-316
#[test]
fn edit_316_strip_again_reaches_a_text_that_no_longer_changes_and_each_round_that_changes_it_makes_it_shorter() {
    let mut r = Rng::new(3165);
    let (mut rounds_seen, mut changed_texts) = (0, 0);
    for round in 0..600 {
        let n = 3 + r.below(40);
        let mut text = soup(&mut r, n, true);
        if r.chance(20) {
            text = text.replace('\n', "\r\n");
        }
        let lines = text.matches('\n').count();
        let start = text.clone();
        for k in 0..=text.len() {
            let next = strip(&text).into_owned();
            assert_eq!(next.matches('\n').count(), lines, "the lines stay, round {round}");
            if next == text {
                assert!(find(&text).is_empty(), "a text that no longer changes has no comment: {text:?}");
                break;
            }
            // each round takes out text that starts with a mark, so the text gets shorter and the rounds end
            assert!(next.len() < text.len(), "round {round}, step {k}: {text:?}");
            rounds_seen += 1;
            text = next;
            assert!(k < start.len(), "no end");
        }
        changed_texts += usize::from(text != start);
    }
    assert!(rounds_seen > 300 && changed_texts > 300, "{rounds_seen} rounds, {changed_texts} texts changed");
}

// spec: EDIT-172
#[test]
fn edit_172_a_private_use_character_behind_the_opener_makes_a_comment_of_every_marker_word() {
    // the gate of the XWiki export (#1460) relies on it: `<!--` and a character of U+E000 to U+E007 is never a marker, whatever follows
    let words = [
        "shale: mine",
        "/shale: mine",
        " /shale: mine",
        "shale: check 1 sha256-64 a=0123456789abcdef",
        "shale: bibliography",
        "shale: list-of-figures",
        "shale-table cols=1 rows=2",
        "shale-table",
        "shale-list",
        "shale-list lower-alpha",
        "dataflow:begin x",
        "dataflow:end x",
    ];
    for c in '\u{E000}'..='\u{E007}' {
        for word in words {
            for close in ["-->", ""] {
                let line = format!("<!--{c} {word} {close}");
                assert!(!is_marker(&format!("{c} {word} ")), "{line:?}");
                assert!(!crate::own::output::is_marker_line(&line), "{line:?}");
                // at the start of a line, with the closer on it or below it
                let text = format!("a\n{line}\nb\n");
                if close.is_empty() {
                    assert_eq!(unclosed(&text), Some((2, "<!--")), "{line:?}: an opener that nothing closes");
                    let below = format!("a\n{line}\n-->\nb\n");
                    assert_eq!(find(&below).len(), 1, "{line:?}");
                } else {
                    assert_eq!(find(&text).len(), 1, "{line:?}");
                    assert!(!strip(&text).contains(word.trim()), "{line:?}");
                }
                // inside a comment, and after other text on its line
                let inside = format!("<!-- a {line} b -->\n");
                assert!(nested(&inside).is_some(), "{line:?}: an opener inside a comment");
                assert_eq!(find(&format!("text {line}\n-->\n")).len(), 1, "{line:?}");
            }
        }
    }
}

// spec: EDIT-154, CHAT-570
#[test]
fn chat_570_a_message_is_scanned_as_text_with_no_front_matter_and_no_marker_of_the_program() {
    // a note's front matter and an Excalidraw drawing hold no comment; a message that looks like one is text like any other
    for text in ["---\n%%x%%\n---\n", "---\nexcalidraw-plugin: parsed\n---\n%%x%%", "---\nexcalidraw-plugin: parsed\n%%x%%\n---\n"] {
        assert!(find(text).is_empty(), "{text:?}: in a note");
        assert_eq!(in_message(text).unwrap().len(), 1, "{text:?}: in a message");
    }
    // no HTML comment is a marker of the program, and none of the person's versions or the check line is one
    for marker in ["<!-- shale-list -->", "<!-- shale: bibliography -->", "<!-- dataflow:begin x -->", "<!-- shale-table cols=2 -->", "<!-- shale: mine -->", "<!-- /shale: mine -->", "<!-- shale: check 1 sha256-64 x=0123456789abcdef -->"] {
        let text = format!("a\n{marker}\nb");
        assert!(find(&text).is_empty(), "{marker}: in a note it is no comment");
        let found = in_message(&text).unwrap();
        assert_eq!(found.len(), 1, "{marker}");
        assert_eq!(&text[found[0].clone()], marker);
    }
    // a marker inside a comment is a nested opener there
    assert_eq!(in_message("<!-- a <!-- shale-list --> b -->"), Err((1, "<!--")));
    assert!(notices("<!-- a <!-- shale-list --> b -->", "").is_empty(), "(a note says nothing of it)");
    // the same as a note otherwise: code, and openers that nothing closes
    assert_eq!(in_message("`%%` here\n```\n%% x\n```\n<!-- c -->").unwrap().len(), 1);
    assert_eq!(in_message("plain 100 % text").unwrap(), Vec::<std::ops::Range<usize>>::new());
    assert_eq!(in_message("a %%b%% c").unwrap(), find("a %%b%% c"));
}

// spec: EDIT-154, CHAT-570
#[test]
fn chat_570_a_message_names_the_line_and_the_sign_of_the_first_doubt_of_any_kind() {
    // an opener that nothing closes, of either kind, and the first of two in line order
    assert_eq!(in_message("a %% b"), Err((1, "%%")));
    assert_eq!(in_message("x\ny <!-- z"), Err((2, "<!--")));
    assert_eq!(in_message("a %% b\n<!-- c"), Err((1, "%%")));
    assert_eq!(in_message("<!-- a\n%% b"), Err((1, "<!--")));
    // a closed HTML comment that holds another opener
    assert_eq!(in_message("ok\n<!-- a <!-- b --> c"), Err((2, "<!--")));
    // the stray mark of #1480: the pairs would shift
    assert!(matches!(in_message("50 %% x\n%%SECRET%%"), Err((_, "%%"))));
    // the lone `%%` after a comment closed on its line, and the block form that only an export read before
    assert_eq!(in_message("%%a%% b %% c"), Err((1, "%%")));
    assert_eq!(in_message("a %% b\n%%\nsecret\n%%"), Err((4, "%%")));
    assert_eq!(find("a %% b\n%%\nsecret\n%%").len(), 1, "(the editor does not show the held block)");
    // every comment closed: the ranges
    let text = "é %%ü%% <!-- ö -->";
    let found = in_message(text).unwrap();
    assert_eq!(found.iter().map(|r| &text[r.clone()]).collect::<Vec<_>>(), ["%%ü%%", "<!-- ö -->"]);
}

// spec: CHAT-570, #1485
#[test]
fn chat_570_a_percent_comment_that_holds_an_opener_nothing_closes_is_a_doubt_with_the_line_of_the_opener() {
    // the shape: the `%%` comment ends at its second `%%`, and ` SECRET -->` would be sent as text
    assert_eq!(in_message("%% a <!-- b %% SECRET -->"), Err((1, "<!--")));
    assert_eq!(in_message("x %% a <!-- b %% SECRET -->"), Err((1, "<!--")));
    // over lines: the line of the `<!--`, not of the `%%`
    assert_eq!(in_message("ok\n%% a\n<!-- b\n%% SECRET -->"), Err((3, "<!--")));
    // the smaller line wins: the scan's doubt (an opener that nothing closes) is on line 2
    assert_eq!(in_message("%% a <!-- b %% ok\nz <!-- unclosed"), Err((1, "<!--")));
    // on a tie the scan's doubt comes first (the lone `%%` after the closed comment, line 1)
    assert_eq!(in_message("%%a <!-- b%% c %% d"), Err((1, "%%")));
    // a `<!--` that is closed inside the comment is fine
    let text = "%% a <!-- x --> b %% ok";
    let found = in_message(text).unwrap();
    assert_eq!(found.iter().map(|r| &text[r.clone()]).collect::<Vec<_>>(), ["%% a <!-- x --> b %%"]);
    // a lone `-->` in prose is no comment and no doubt
    assert_eq!(in_message("a --> b"), Ok(vec![]));
    assert_eq!(in_message("a --> b\n%%x%% -->").unwrap().len(), 1);
}

// spec: CHAT-570, #1485
#[test]
fn chat_570_opener_left_is_the_offset_of_the_first_opener_no_end_follows_inside_one_comment() {
    assert_eq!(opener_left("%% a <!-- b %%"), Some(5));
    assert_eq!(opener_left("%%<!--%%"), Some(2));
    // an HTML comment ends at its first end, so an opener inside it has none behind it inside the comment
    assert_eq!(opener_left("<!-- a <!-- b -->"), Some(7));
    // (a text that is not one comment: the first `-->` is behind the opener)
    assert_eq!(opener_left("<!-- a <!-- b --> c -->"), None);
    assert_eq!(opener_left("%% a <!-- x --> b %%"), None);
    assert_eq!(opener_left("%% a <!-- x --> <!-- y %%"), Some(16));
    assert_eq!(opener_left("%% é <!-- b %%"), Some(6), "bytes");
    assert_eq!(opener_left("%% plain %%"), None);
    assert_eq!(opener_left("<!-- plain -->"), None);
    // not a comment of either form: nothing to say
    assert_eq!(opener_left("<!-- a"), None);
}

/// The ranges of a text with one comment: what `find` says of it.
fn one(r: Range<usize>) -> Vec<Range<usize>> {
    vec![r]
}
