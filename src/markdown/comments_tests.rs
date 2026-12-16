//! The comments of a note (EDIT-154) and the shared pass before every export.

use super::comments::{contains, find, mask, nested, notices, strip, unclosed};
use super::export_prep::{begin, check_comments, prepare_for_export, quietly, take_comment_notices};
use crate::block_cuts_tests::{soup, Rng};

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

// spec: EDIT-316
#[test]
fn edit_316_an_opener_that_no_closer_follows_is_text_and_the_scan_goes_on_behind_it() {
    // an HTML opener that is never closed: a `%%` comment below it is a comment (before, it was printed)
    let text = "a <!-- b\n%%secret%%\n";
    assert_eq!(find(text), [9..19]);
    assert_eq!(strip(text), "a <!-- b\n\n");
    assert_eq!(mask(text), format!("a <!-- b\n{}\n", " ".repeat(10)));
    // a `%%` that is never closed: an HTML comment below it is a comment
    let text = "50 %% x\n<!-- secret -->\n";
    assert_eq!(find(text), [8..23]);
    assert_eq!(strip(text), "50 %% x\n\n");
    assert_eq!(unclosed(text), Some((1, "%%")));
    // a closed comment keeps its meaning: the first closer after the opener, over lines, and what it holds is text
    let text = "x <!-- a\n%% b\n--> c\n";
    assert_eq!(find(text), [2..17]);
    assert_eq!(strip(text), "x \n\n c\n");
    assert_eq!(unclosed(text), None);
    // an HTML comment that closes below an opener of its own kind takes it in, as in CommonMark: what lies between is out (the warning of EDIT-317)
    let text = "a <!-- b\n\n<!-- c -->\n";
    assert_eq!(find(text), [2..20]);
    assert_eq!(nested(text), Some(1));
    // no closer anywhere: nothing is a comment, and the text is whole
    for text in ["a <!-- b\nc %% d\n", "<!--<!--<!--", "%%", "x%%\ny <!--\n"] {
        assert!(find(text).is_empty() && matches!(strip(text), std::borrow::Cow::Borrowed(_)), "{text:?}");
    }
    // a closer in fenced code or the front matter is none; one in a code span is one (the scan reads a comment's text as text)
    assert_eq!(unclosed("<!-- a\n```\n-->\n```\n"), Some((1, "<!--")));
    assert_eq!(unclosed("---\nk: -->\n---\n<!-- a\n"), Some((4, "<!--")));
    assert_eq!(find("<!-- a\n`-->`\n"), [0..11]);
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
    assert_eq!(find(text), [2..10]);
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
    assert_eq!(find(text), [2..17], "the editor and the reading view show it");
    assert_eq!(strip(text), "a \n tail\n");
    assert_eq!(mask(text), format!("a {}\n{} tail\n", " ".repeat(4), " ".repeat(10)));
    assert_eq!(unclosed(text), Some((2, "%%")));
    // the mark that closes may stand after other comments of the line: the held range takes them in
    let text = "x %% a\nb %% <!-- c --> d %% e\n";
    assert_eq!(find(text), [2..27]);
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
    assert_eq!(find(text), [2..9]);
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
    assert_eq!(nested("<!-- a <!-- shale: x --> b -->\n"), None);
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
