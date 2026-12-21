//! The raw HTML of a text (SITE-103, #1462): where the HTML blocks are, what a browser would take for the content of a tag that is
//! never closed, and the fix that writes such an opener as text. Nothing here builds a site; `hugo_html_tests.rs` shows the pages.

use super::html_raw::{analyse, fix_unclosed};

fn kinds(text: &str) -> Vec<(u8, bool)> {
    analyse(text, &[]).blocks.iter().map(|b| (b.kind, b.closed)).collect()
}

/// The openers that are never closed, one of each kind that a note can hold: as they are written at the start of a line.
const OPENERS: &[&str] = &[
    "<!-- open",
    "<?php open",
    "<!DOCTYPE open",
    "<![CDATA[ open",
    "<script>",
    "<style>",
    "<textarea>",
    "<pre>",
    "<title>",
    "<iframe>",
    "<noembed>",
    "<noframes>",
    "<noscript>",
    "<template>",
    "<select>",
    "<object>",
    "<video>",
    "<audio>",
    "<canvas>",
    "<svg>",
    "<math>",
    "<plaintext>",
    "<details>",
    "<dialog>",
    "<datalist>",
    "<progress>",
    "<meter>",
];

// spec: SITE-103
#[test]
fn site_103_every_type_of_html_block_is_found_with_its_type_and_whether_it_is_closed() {
    let cases: &[(&str, &[(u8, bool)])] = &[
        ("<script>\nx\n</script>\n", &[(1, true)]),
        ("<pre>\nx\n</pre>\n", &[(1, true)]),
        ("<STYLE>\nx\n</style>\n", &[(1, true)]),
        ("<script>\nx\n</SCRIPT>\nbelow *em*\n", &[(1, true)]),
        ("<script>x</pre>\n", &[(1, true)]),
        ("<textarea>\nx\n", &[(1, false)]),
        ("<!-- a -->\n", &[(2, true)]),
        ("<!-- a\n\nb\n", &[(2, false)]),
        ("<!-->\n", &[(2, true)]),
        ("<?php x ?>\n", &[(3, true)]),
        ("<?php\nx\n", &[(3, false)]),
        ("<!DOCTYPE html>\n", &[(4, true)]),
        ("<!ELEMENT x\n\ny\n", &[(4, false)]),
        ("<![CDATA[x]]>\n", &[(5, true)]),
        ("<![CDATA[\nx\n", &[(5, false)]),
        ("<div>\nx\n\ny\n", &[(6, true)]),
        ("<custom-tag>\nx\n", &[(7, true)]),
        // type 7 does not interrupt a paragraph, types 1 to 6 do
        ("para\n<custom-tag>\n", &[]),
        ("para\n<div>\n", &[(6, true)]),
        ("para\n<script>\n", &[(1, false)]),
        ("para\n<!-- a\n", &[(2, false)]),
        // in a quote and in a list item
        ("> <div>\n> x\n\nafter\n", &[(6, true)]),
        ("> <!-- a\n> b\n\nafter\n", &[(2, false)]),
        ("- <!-- a\n  b\n\n  c\n", &[(2, false)]),
        ("1. <script>\n   x\n   </script>\n", &[(1, true)]),
        // two blocks, the first closed
        ("<!-- a -->\n\n<div>\n\n<script>\n", &[(2, true), (6, true), (1, false)]),
        // an indent of up to three spaces is part of the block's start; four is code
        ("   <div>\n", &[(6, true)]),
        ("    <div>\n", &[]),
        // in code it is no block
        ("```\n<script>\n```\n", &[]),
        ("`<script>` and <b>x</b>\n", &[]),
    ];
    for (text, want) in cases {
        assert_eq!(&kinds(text), want, "the blocks of {text:?}");
    }
}

// spec: SITE-103
#[test]
fn site_103_the_range_and_the_lines_of_a_block_are_those_of_its_text_without_the_marks_of_a_quote() {
    let text = "intro\n\n> <div\n> class=\"a\">\n> x\n\nafter\n";
    let raw = analyse(text, &[]);
    assert_eq!(raw.blocks.len(), 1);
    let b = &raw.blocks[0];
    assert_eq!(&text[b.range.clone()], "<div\n> class=\"a\">\n> x");
    // the tag spans two lines of the quote and is one tag
    assert!(raw.problems.is_empty(), "{:?}", raw.problems);
    assert_eq!(raw.tags.len(), 1);
    assert!(raw.block_at(text.find("class").unwrap()).is_some() && raw.block_at(text.find("after").unwrap()).is_none());
}

// spec: SITE-103
#[test]
fn site_103_an_opener_that_is_never_closed_is_written_as_text_wherever_it_stands() {
    for opener in OPENERS {
        let forms = [
            format!("{opener}\n\nwords below\n"),
            format!("A line\n{opener}\nwords below\n"),
            format!("> {opener}\n> words below\n\nafter the quote\n"),
            format!("- {opener}\n  words below\n\nafter the list\n"),
            format!("{opener}\nwords below\n"),
        ];
        for text in &forms {
            let fixed = fix_unclosed(text, &[]);
            assert!(!fixed.problems.is_empty(), "{opener}: {text:?} has an opener that hides the text below it");
            assert!(fixed.text.contains("&lt;"), "{opener}: {:?}", fixed.text);
            assert_eq!(fixed.text.matches('\n').count(), text.matches('\n').count(), "{opener}: no line is added or taken away");
            let decoded = fixed.text.replace("&lt;", "<").replace("&#45;", "-").replace("&#34;", "\"").replace("&#39;", "'");
            assert_eq!(decoded, *text, "{opener}: the escaped opener keeps its characters");
            // a fixed point: nothing more is found, and the words are in no HTML block
            let again = analyse(&fixed.text, &[]);
            assert!(again.problems.is_empty(), "{opener}: {text:?} is {:?} and still has {:?}", fixed.text, again.problems);
            let below = fixed.text.find("words below").unwrap();
            assert!(!again.is_raw(below), "{opener}: the words below are page text in {:?}", fixed.text);
        }
    }
}

// spec: SITE-103
#[test]
fn site_103_an_opener_in_the_middle_of_a_paragraph_is_text_too() {
    for opener in ["<script>", "<style>", "<textarea>", "<title>", "<svg>", "<plaintext>", "<iframe src=\"x\">"] {
        let text = format!("A paragraph with {opener} in it\n\nwords below\n");
        let fixed = fix_unclosed(&text, &[]);
        assert_eq!(fixed.problems.len(), 1, "{opener}");
        assert!(fixed.text.contains("with &lt;"), "{}", fixed.text);
    }
}

// spec: SITE-103
#[test]
fn site_103_what_is_closed_stays_as_it_is_in_any_case_and_inside_text() {
    let text = "<!-- c -->\n\n<script>a</script>\n\n<style>b</style>\n\n<textarea>t</textarea>\n\n<svg><path d=\"M0 0\"/></svg>\n\n<svg/>\n\n<video><source src=a></video>\n\n\
        text <title>t</title> <iframe src=x></iframe> <noscript>n</noscript> <template><p>x</p></template> <select><option>o</option></select> <object data=x></object> <audio></audio> <canvas></canvas> <math></math> <meter></meter> <progress></progress> <script>x</SCRIPT> <STYLE>s</Style>\n\n\
        <script>\nvar a = \"<!-- not a comment of the page\";\n</script>\n\n<div class=\"a\"\n  title='b'>\ntext\n</div>\n\n<pre>\n  code\n</pre>\n\n<details>\n<summary>s</summary>\n\nx\n\n</details>\n\n<!DOCTYPE html>\n\n<?php x ?>\n\n<![CDATA[x]]>\n\n<p>a < b and c > d</p>\n";
    let fixed = fix_unclosed(text, &[]);
    assert_eq!(fixed.text, text);
    assert!(fixed.problems.is_empty(), "{:?}", fixed.problems);
}

// spec: SITE-103
#[test]
fn site_103_an_xmp_that_is_never_closed_is_kept_because_its_words_stay_on_the_page() {
    let text = "<xmp>\nwords below\n";
    assert!(fix_unclosed(text, &[]).problems.is_empty());
}

// spec: SITE-103
#[test]
fn site_103_an_end_tag_in_code_or_before_the_opener_does_not_close_it() {
    // the end tags of a code span and of a fence are text
    let text = "A <script> here\n\nlater `</script>` and\n\n```\n</script>\n```\n\nwords below\n";
    let fixed = fix_unclosed(text, &[]);
    assert_eq!(fixed.problems.len(), 1);
    assert!(fixed.text.starts_with("A &lt;script> here") && fixed.text.contains("`</script>`") && fixed.text.contains("```\n</script>\n```"), "{}", fixed.text);
    // an end tag before the opener, and one of another element, do not
    let text = "</svg>\n\n<svg>\n\n</video>\nwords below\n";
    assert_eq!(fix_unclosed(text, &[]).problems.len(), 1);
    // a block of type 1 goes on through blank lines to its end tag
    let text = "<script>\n\nMarkdown *between*\n\n</script>\n";
    assert!(fix_unclosed(text, &[]).problems.is_empty());
    // the end tag may come with Markdown between, in another paragraph
    let text = "a <script> b\n\nMarkdown *between*\n\ne </script> f\n";
    assert!(fix_unclosed(text, &[]).problems.is_empty());
    assert!(analyse(text, &[]).in_literal(text.find("Markdown").unwrap()));
    // a nest: the inner opener is closed by the one end tag, the outer is not
    let text = "<svg>\n\n<svg>\n\n</svg>\n";
    assert_eq!(fix_unclosed(text, &[]).problems.iter().map(|p| p.at).collect::<Vec<_>>(), vec![0]);
}

// spec: SITE-103
#[test]
fn site_103_a_tag_in_an_html_block_that_never_ends_is_text() {
    for text in ["<div class=\"a\n\nbelow\n", "<table\n\nbelow\n", "<div title='x\n\nbelow\n", "<div a=\"b\" c\n\nbelow\n"] {
        let fixed = fix_unclosed(text, &[]);
        assert_eq!(fixed.problems.len(), 1, "{text:?}");
        assert!(fixed.problems[0].tag.starts_with("<div") || fixed.problems[0].tag.starts_with("<table"), "{:?}", fixed.problems);
        assert!(analyse(&fixed.text, &[]).problems.is_empty(), "{:?}", fixed.text);
    }
    // a `>` inside a quoted value does not end the tag, and a tag may take several lines
    let text = "<div title=\"a > b\"\n  class=x>\nbelow\n</div>\n";
    assert!(fix_unclosed(text, &[]).problems.is_empty());
    let text = "<div title='before' class=\"never\n\nsay 'this' -- next\n";
    assert_eq!(fix_unclosed(text, &[]).text, "&lt;div title=&#39;before&#39; class=&#34;never\n\nsay 'this' -- next\n");
}

// spec: SITE-103
#[test]
fn site_103_the_text_below_an_opener_may_be_markdown_and_hold_more_of_them_and_the_fix_goes_on_to_the_end() {
    // the first opener hides everything: a fence with a `<style>` in it that is code once the opener is text, and an opener that is not
    let text = "<!-- a\n\n<script>\n```\n<style>\n```\nwords\n";
    let fixed = fix_unclosed(text, &[]);
    assert_eq!(fixed.text, "&lt;!&#45;&#45; a\n\n&lt;script>\n```\n<style>\n```\nwords\n");
    assert_eq!(fixed.problems.iter().map(|p| p.tag.as_str()).collect::<Vec<_>>(), vec!["<!--", "<script>"]);
    assert!(fixed.rounds <= 4, "{}", fixed.rounds);
    // the same in a quote, with an inline code span
    let text = "> <!-- a\n>\n> `<script>` b\n> <svg>\n";
    let fixed = fix_unclosed(text, &[]);
    assert_eq!(fixed.text, "> &lt;!&#45;&#45; a\n>\n> `<script>` b\n> &lt;svg>\n");
}

// spec: SITE-103
#[test]
fn site_103_math_is_not_html() {
    // Shale reads `$$ … $$` as math, and Goldmark does too before any HTML
    let text = "$$\n<script>\n$$\n\nwords\n";
    let math = crate::markdown::find_math(text);
    let ranges: Vec<_> = math.iter().map(|m| m.range.clone()).collect();
    assert!(!ranges.is_empty());
    assert!(fix_unclosed(text, &ranges).problems.is_empty());
}

// spec: SITE-103
#[test]
fn site_103_the_lines_are_where_they_were_and_a_problem_is_where_the_opener_is() {
    let text = "one\n\ntwo <svg> here\n\n<!-- three\nfour\n";
    let fixed = fix_unclosed(text, &[]);
    let lines: Vec<(usize, &str)> = fixed.problems.iter().map(|p| (text[..p.at].matches('\n').count() + 1, p.tag.as_str())).collect();
    assert_eq!(lines, vec![(3, "<svg>"), (5, "<!--")]);
    assert_eq!(&text[fixed.problems[0].at..fixed.problems[0].at + 1], "<");
}

// spec: SITE-103
#[test]
fn site_103_a_note_of_twenty_thousand_openers_is_read_in_a_few_rounds_and_in_work_that_grows_with_its_size() {
    let n = 20_000;
    let notes = [
        "<!--\n".repeat(n),
        "<script>\n".repeat(n),
        "<svg>\n".repeat(n),
        "<div class=\"\n\n".repeat(n),
        "<div ".repeat(n),
        "<a <a <a \n".repeat(n),
        "<style>\n<script>\n<textarea>\n<title>\n".repeat(n / 4),
        format!("{}{}", "<!--\n".repeat(n / 2), "```\n<script>\n```\n".repeat(n / 8)),
    ];
    for text in notes {
        let fixed = fix_unclosed(&text, &[]);
        assert!(fixed.rounds <= 5, "{} rounds", fixed.rounds);
        // the work is counted in bytes of tags that were read, never in time (DEV-130): at most 16 for each byte of the text, in each round
        assert!(fixed.steps <= fixed.rounds * (16 * text.len() + 1024), "{} steps for {} bytes", fixed.steps, text.len());
        assert!(analyse(&fixed.text, &[]).problems.is_empty() || fixed.rounds == 5);
        assert_eq!(fixed.text.matches('\n').count(), text.matches('\n').count());
    }
    // every opener of the plainest ones is found, in two rounds
    let text = "<!--\n".repeat(n);
    let fixed = fix_unclosed(&text, &[]);
    assert_eq!(fixed.problems.len(), n);
    assert_eq!(fixed.rounds, 2);
}

// spec: SITE-103
#[test]
fn site_103_the_places_where_markdown_is_not_read_are_the_blocks_the_tags_and_the_text_of_script() {
    let text = "<div title=\"[[a]]\">[[b]]</div>\n\n<script>\n[[c]]\n</script>\n\n<pre>\n[[d]]\n</pre>\n\n<!-- [[e]] -->\n\n<textarea>[[f]]</textarea>\n\nand [[g]] and <span title=\"[[h]]\">[[i]]</span>\n";
    let raw = analyse(text, &[]);
    let at = |s: &str| text.find(s).unwrap();
    assert!(raw.tag_at(at("[[a]]")).is_some() && raw.tag_at(at("[[b]]")).is_none(), "an attribute is in a tag");
    assert!(raw.block_at(at("[[b]]")).is_some());
    assert!(raw.in_literal(at("[[c]]")) && !raw.in_literal(at("[[d]]")) && raw.block_at(at("[[d]]")).is_some() && raw.in_literal(at("[[e]]")) && raw.in_literal(at("[[f]]")));
    assert!(raw.block_at(at("[[g]]")).is_none() && !raw.is_raw(at("[[g]]")), "text of a paragraph");
    assert!(raw.tag_at(at("[[h]]")).is_some() && !raw.is_raw(at("[[i]]")));
}
