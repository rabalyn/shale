//! The step of the PDF, LaTeX and Typst exports for raw HTML tags with an address (PDF-051, #1504). It is a function of text: no vault, no writer.

use super::export_prep::raw_html_out;
use super::html_out::without_addresses;
use std::borrow::Cow;

/// A note with the forms that print an address today, each with a word that has to stay: for the tests of every writer. None of `PRIVATE_BITS` may be in what a writer makes.
pub(crate) const NOTE: &str = "# Doc\n\nRead <a href=\"Private/Plan für Anna.md\">planword</a> and <a href='file:///home/anna/x.md'>fileword</a> now.\n\n\
<video src=\"Private/photo of Anna.png\">videoword</video>\n\n\
<picture><source srcset=\"Private/photo of Anna.png 1x\">pictureword</picture>\n\n\
<span style=\"background:url(/home/anna/p.png)\">spanword</span> and <file:///home/anna/Private/x.md> endword\n";

/// The words of [`NOTE`] that stay.
pub(crate) const KEPT: &[&str] = &["planword", "fileword", "videoword", "pictureword", "spanword", "endword"];

/// What of [`NOTE`] is an address: none of it is in a text a writer makes.
pub(crate) const PRIVATE_BITS: &[&str] = &["Private", "Anna", "/home/anna", "x.md", "photo of"];

/// What each form becomes: the tag as typed, the text after the step, and how many things were taken out.
const FORMS: &[(&str, &str, usize)] = &[
    ("<a href=\"https://example.org/x?a=1&amp;b=2\">words</a>", "[words](https://example.org/x?a=1&b=2)", 0),
    ("<A HREF='mailto:a@example.org'>words</A>", "[words](mailto:a@example.org)", 0),
    ("<a href=tel:+4912345>words</a>", "[words](tel:+4912345)", 0),
    ("<a href=\"Private/Plan für Anna.md\">words</a>", "words", 1),
    ("<a href=\"Private%2FPlan.md\">words</a>", "words", 1),
    ("<a href=\"file:///home/anna/x.md\">words</a>", "words", 1),
    ("<a href=\"//example.org/x\">words</a>", "words", 1),
    ("<a href=\"javascript:alert(1)\">words</a>", "words", 1),
    ("<a href=\"#place\">words</a>", "words", 0),
    ("<a name=\"here\">words</a>", "words", 0),
    ("<a>words</a>", "words", 0),
    ("<a href=\"https://example.org/a b\">words</a>", "words", 0),
    ("<a href=\"https://example.org/\">two [x] words</a>", "two [x] words", 0),
    ("<a href=\"https://example.org/\">a <b>b</b></a>", "a <b>b</b>", 0),
    ("!<a href=\"https://example.org/\">words</a>", "!words", 0),
    ("<a href=\"https://example.org/\">one</a> <a href=\"https://example.org/2\">two</a>", "[one](https://example.org/) [two](https://example.org/2)", 0),
    ("<a href=\"https://example.org/\">open <a href=\"https://example.org/2\">inner</a></a>", "open [inner](https://example.org/2)", 0),
    ("<video src=\"Private/x.mp4\" controls>words</video>", "words", 1),
    ("<audio controls><source src=\"Private/x.mp3\"></audio>words", "words", 2),
    ("<iframe src=\"https://example.org/\">words</iframe>", "words", 1),
    ("<object data=\"x.pdf\">words</object>", "words", 1),
    ("<embed src=\"x.pdf\">words", "words", 1),
    ("<picture><source srcset=\"a.png 1x\"><img src=\"https://example.org/a.png\">words</picture>", "words", 3),
    ("<img src=\"https://example.org/a.png\">words", "words", 1),
    ("<track src=\"a.vtt\"><link href=\"a.css\"><base href=\"x/\">words", "words", 3),
    ("<span style=\"background: url(/home/anna/p.png)\">words</span>", "words", 1),
    ("<div srcdoc=\"x\">words</div>", "words", 1),
    ("<span data-x=\"file:///home/anna/x\">words</span>", "words", 1),
    ("<span title=\"x\" cite=\"Private/Plan.md\">words</span>", "words", 1),
    ("<iframe src=\"x.html\"><a href=\"Private/x.md\">words</a></iframe>", "words", 2),
    ("a <<video src=x>a href=\"Private/x.md\">words</a>", "a words", 2),
    ("<meta http-equiv=refresh content=\"0; url=Private/x.md\">words", "words", 1),
    ("a <i fill=\"url(Private/x.svg)\">words</i>", "a words", 1),
    ("<span cite=\"https://example.org/\">words</span>", "<span cite=\"https://example.org/\">words</span>", 0),
    ("<file:///home/anna/Private/x.md>", "(link to a file)", 1),
    ("<FILE:///C:/Users/anna/x.md> words", "(link to a file) words", 1),
    ("<ftp://example.org/x> words", "(link to a file) words", 1),
    ("<https://example.org/x> <mailto:a@example.org> <a@example.org> words", "<https://example.org/x> <mailto:a@example.org> <a@example.org> words", 0),
];

// spec: PDF-051
#[test]
fn pdf_051_every_form_of_a_tag_with_an_address_is_its_words_or_a_link_and_a_file_link_is_a_word() {
    for (typed, expected, taken) in FORMS {
        let done = without_addresses(typed);
        assert_eq!(&*done.text, *expected, "for {typed}");
        assert_eq!(done.lines.len(), *taken, "for {typed}");
    }
}

// spec: PDF-051
#[test]
fn pdf_051_the_other_tags_stay_as_they_are_and_a_text_that_has_none_of_these_is_the_same_text() {
    for same in [
        "plain words\n",
        "a <mark>b</mark> <u>c</u> <sub>d</sub> <sup>e</sup>, a <br> and a <foo>x</foo>\n",
        "<span style=\"color: red\">x</span> and <span style=\"background: url(https://example.org/a.png)\">y</span>\n",
        "<span title=\"Private/Plan.md\" data-x=\"y\">x</span> <b class=\"a\">z</b>\n",
        "<div>\n<p>words</p>\n</div>\n",
        "`<a href=\"Private/Plan.md\">x</a>` and\n\n```\n<video src=\"Private/x.mp4\">v</video>\n<file:///home/anna/x>\n```\n\n    <embed src=\"x\">\n",
        "math\n\n$$\n<a href=\"Private/x\">y</a>\n$$\n",
        "<https://example.org/x> and <a@example.org>\n",
    ] {
        let done = without_addresses(same);
        assert!(matches!(done.text, Cow::Borrowed(t) if t == same), "changed: {same:?} -> {:?}", done.text);
        assert!(done.lines.is_empty());
    }
}

/// Words in angle brackets that only look like a tag: no address is in them.
pub(crate) const PLACEHOLDERS: &[&str] = &["cp <source> <dest>", "the <link> field", "<object> is missing", "step <a>, then <b>"];

// spec: PDF-051
#[test]
fn pdf_051_a_word_in_angle_brackets_stays_and_an_end_tag_goes_only_with_its_start_tag() {
    // (taking the `attrs.is_empty()` test out of `Run::tag` loses each of them)
    super::export_prep::begin();
    for same in PLACEHOLDERS.iter().copied().chain(["a lone </a> and </video>", "<img> or <VIDEO> or <embed />"]) {
        let out = raw_html_out(same, "Notes/T.md", same);
        assert!(matches!(out, Cow::Borrowed(t) if t == same), "changed: {same:?} -> {out:?}");
        assert!(super::export_prep::take_comment_notices().is_empty(), "{same}");
    }
    for (typed, expected, taken) in [
        ("<video><source src=\"Private/x.mp4\"></video>words", "words", 2),
        ("x <object>words</object>", "x words", 1),
        // the end tag belongs to the nearest start tag before it
        ("step <a>, then <a href=\"Private/x.md\">words</a>", "step <a>, then words", 1),
        ("<video src=\"x.mp4\">words</video> and </video>", "words and </video>", 1),
        ("x <i cite=\"Private/x.md\">a <i>b</i> c</i>", "x a <i>b</i> c", 1),
    ] {
        let done = without_addresses(typed);
        assert_eq!((&*done.text, done.lines.len()), (expected, taken), "for {typed}");
    }
}

// spec: PDF-051
#[test]
fn pdf_051_a_link_in_the_front_matter_is_its_words_and_the_properties_stay() {
    // (without the `self.front` test in `Run::anchor` the title would be `[y](https://example.org)`)
    let note = "---\ntitle: <a href=\"https://example.org\">y</a>\nauthor: <a href=\"Private/Anna.md\">Ada</a>\ntags: [one, two]\n---\n\n<a href=\"https://example.org\">y</a>\n";
    let out = without_addresses(note).text.into_owned();
    assert_eq!(out, "---\ntitle: y\nauthor: Ada\ntags: [one, two]\n---\n\n[y](https://example.org)\n");
    let expected: Vec<(String, Vec<String>)> = [("title", vec!["y"]), ("author", vec!["Ada"]), ("tags", vec!["one", "two"])].into_iter().map(|(k, v)| (k.to_string(), v.into_iter().map(str::to_string).collect())).collect();
    assert_eq!(super::front_matter_values(&out), expected);
}

// spec: PDF-051
#[test]
fn pdf_051_a_picture_that_is_drawn_stays_and_the_lines_never_change() {
    let drawn = "<img src=\"photo.png\" alt=\"x\" width=\"30\">\n";
    assert!(matches!(without_addresses(drawn).text, Cow::Borrowed(_)), "an `<img>` that find_links reads is drawn as it is");
    let note = "a <a href=\"Private/Plan.md\">b</a>\n> <source src=\"Private/x.png\">\n> - <track src=\"x\">\n\n- <embed src=\"x\">\n\nlast <video\n  src=\"Private/x.mp4\"\n  controls>words</video>\n";
    let out = without_addresses(note).text.into_owned();
    assert_eq!(out.matches('\n').count(), note.matches('\n').count(), "{out:?}");
    for (before, after) in note.split('\n').zip(out.split('\n')) {
        let content = after.trim_start_matches([' ', '>', '-', '\t']);
        assert!(before.trim().is_empty() || !content.trim_matches([' ', '\t']).is_empty(), "a line of the paragraph is empty: {after:?}");
    }
    assert!(!out.contains("Private") && out.starts_with("a b\n") && out.contains("words"), "{out:?}");
}

// spec: PDF-051
#[test]
fn pdf_051_a_tag_over_several_lines_in_a_quote_a_list_or_a_table_loses_no_line_and_starts_no_block() {
    let note = "> x <a\n> href=\"Private/Plan.md\">- dash</a>\n\n- item <a href=\"Private/Plan.md\"\n  title=\"t\">words</a>\n\n| a | b |\n|---|---|\n| <a href=\"Private/Plan\\|x.md\">cell</a> | y |\n";
    let out = without_addresses(note).text.into_owned();
    let lines: Vec<&str> = out.lines().map(|l| l.trim_matches(' ')).collect();
    assert_eq!(lines, ["> x", "> \u{a0}- dash", "", "- item", "words", "", "| a | b |", "|---|---|", "| cell | y |"], "{out:?}");
}

// spec: PDF-051
#[test]
fn pdf_051_what_was_taken_out_is_said_once_for_the_note_with_the_lines_and_never_the_address() {
    super::export_prep::begin();
    let own = "# T\n\nfirst <a href=\"Private/Plan für Anna.md\">w</a>\n\n<video src=\"/home/anna/x.mp4\">v</video> <file:///home/anna/y.md>\n";
    let out = raw_html_out(own, "Notes/T.md", own);
    assert!(!out.contains("Private") && !out.contains("anna"), "{out}");
    let said = super::export_prep::take_comment_notices();
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].starts_with("“Notes/T.md”: 3 HTML tags") && said[0].contains("lines 3, 5"), "{said:?}");
    assert!(!said[0].contains("Private") && !said[0].contains("anna") && !said[0].contains("mp4"), "{said:?}");
    // a note read twice is said once; an embedded note makes the lines unknown; a web link says nothing
    raw_html_out(own, "Notes/T.md", own);
    assert!(super::export_prep::take_comment_notices().is_empty());
    raw_html_out(own, "Other.md", "# T\n");
    let said = super::export_prep::take_comment_notices();
    assert!(said.len() == 1 && !said[0].contains("line"), "{said:?}");
    let web = "<a href=\"https://example.org/\">w</a>\n";
    assert!(raw_html_out(web, "Web.md", web).contains("[w](https://example.org/)"));
    assert!(super::export_prep::take_comment_notices().is_empty());
}
