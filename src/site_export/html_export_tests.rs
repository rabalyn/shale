//! What an export writes for raw HTML in a note (SITE-103, SITE-104, #1462): the Markdown of the page, and the summary. The pages
//! that Hugo builds from it are in `hugo_html_tests.rs`.

use super::test_support::{page, Fixture};
use serde_json::Value;

fn body(page: &str) -> String {
    page.strip_prefix("---\n").and_then(|p| p.split_once("\n---\n")).map(|(_, b)| b.to_string()).expect("a page has front matter")
}

/// The JSON of every shortcode of the theme in a text, in order.
fn shortcodes(text: &str) -> Vec<Value> {
    text.match_indices("{{< shale-html \"")
        .map(|(at, open)| {
            let rest = &text[at + open.len()..];
            let code = &rest[..rest.find("\" >}}").expect("a shortcode ends")];
            serde_json::from_slice(&crate::encoding::base64_decode(code.as_bytes())).unwrap()
        })
        .collect()
}

/// The address of the site that every `shale-url` shortcode of a text stands for, in order.
fn urls(text: &str) -> Vec<String> {
    text.match_indices("{{< shale-url \"")
        .map(|(at, open)| {
            let rest = &text[at + open.len()..];
            let code = &rest[..rest.find("\" >}}").expect("a shortcode ends")];
            let json: Value = serde_json::from_slice(&crate::encoding::base64_decode(code.as_bytes())).unwrap();
            json["dest"].as_str().unwrap().to_string()
        })
        .collect()
}

fn vault(tag: &str, files: &[(&str, &str)]) -> Fixture {
    let f = Fixture::with(tag, "\"all_notes\": true", files);
    f.bytes("pic.png", &std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/icon/shale-256.png")).unwrap());
    f
}

/// The summary lines about openers that are never closed.
fn unclosed(e: &super::plan::Export) -> Vec<&String> {
    e.warnings.iter().filter(|w| w.contains("never closed")).collect()
}

const OTHER: &str = "# Other\n\n## Head\n\nx\n";
const HIDDEN: &str = "---\npublish: false\n---\nHidden.\n";

// spec: SITE-104
#[test]
fn site_104_a_picture_or_link_in_an_html_block_is_a_shortcode_and_in_a_paragraph_it_is_markdown() {
    let note = "Intro [[Other]] and ![[pic.png|Para|120]] and <img src=\"pic.png\" alt=\"Inline\" width=\"50\">.\n\n\
        <p align=\"center\"><img src=\"pic.png\" alt=\"Sea &amp; sky\" width=\"300px\" class=\"c\" onerror=\"boom()\" style=\"float: left\"></p>\n\n\
        <picture>\n<source srcset=\"pic.png\">\n<img src=\"pic.png\" alt=\"Pic\">\n</picture>\n\n\
        <div>\nSee [[Other]], [[Other#Head|the head]], [a_b](Other.md) and [[Hidden]] and ![[pic.png|Cap|200]] and [[Nope]] and ![[missing.png]]\n</div>\n";
    let f = vault("s104a", &[("N.md", note), ("Other.md", OTHER), ("Hidden.md", HIDDEN)]);
    let e = f.export();
    let b = body(&page(&e, "n.md"));
    let first = b.lines().next().unwrap();
    assert!(first.contains("[Other](/other/)") && first.contains("![Para](/media/files/pic.png \"shale:width=120\")") && first.contains("![Inline](/media/files/pic.png \"shale:width=50\")"), "a paragraph is Markdown: {first}");
    // nothing of Markdown stands in an HTML block, and nothing that was dropped from a picture before comes back
    for line in b.lines().skip(1).filter(|l| l.starts_with('<') || l.starts_with("See ")) {
        assert!(!line.contains("![") && !line.contains("](") && !line.contains("[["), "{line}");
    }
    assert!(!b.contains("onerror") && !b.contains("boom"), "{b}");
    let codes = shortcodes(&b);
    assert_eq!(codes.len(), 6, "{b}");
    let img = |dest: &str, alt: &str, parts: &str| serde_json::json!({"k": "img", "dest": dest, "alt": alt, "parts": parts});
    let want_p = {
        let mut v = img("/media/files/pic.png", "Sea & sky", "width=300");
        v["attrs"] = serde_json::json!({"class": "c", "style": "float: left", "width": "300"});
        v
    };
    assert_eq!(codes[0], want_p, "the picture of a paragraph tag keeps its alt text, size, class and style");
    assert_eq!(codes[1], img("/media/files/pic.png", "Pic", ""));
    assert_eq!(codes[2], serde_json::json!({"k": "a", "dest": "/other/", "text": "Other"}));
    assert_eq!(codes[3], serde_json::json!({"k": "a", "dest": "/other/#head", "text": "the head"}));
    assert_eq!(codes[4], serde_json::json!({"k": "a", "dest": "/other/", "text": "a_b"}), "the label of a Markdown link is plain text in an HTML block");
    assert_eq!(codes[5], img("/media/files/pic.png", "Cap", "width=200"));
    // a note that is not published, and one that does not exist, are their text; an embed of a file that is not there is the words of a file that is not available, never its name (SITE-106)
    assert!(b.contains("and Hidden and ") && b.contains(" and Nope and Embedded file not available\n"), "{b}");
    // what is not a picture tag keeps its other attributes, and its address is the one of the site (SITE-107)
    assert!(b.contains("<source srcset=\"{{< shale-url \"") && b.contains("\" >}}\">\n{{< shale-html \""), "{b}");
    assert_eq!(urls(&b), ["/media/files/pic.png"], "{b}");
    assert!(unclosed(&e).is_empty(), "{:?}", e.warnings);
}

// spec: SITE-104
#[test]
fn site_104_a_link_in_a_tag_a_script_a_style_or_a_textarea_is_its_words_and_never_its_target() {
    let note = "<script>\nvar a = \"[[Other]] ![[pic.png]] <img src='pic.png'>\";\n</script>\n\n<style>\n/* [[Other]] */\n</style>\n\n<textarea>[[Other]] <img src=\"pic.png\"></textarea>\n\n\
        <pre>\n[[Secret/Plan|the plan]] [[Other]] <img src=\"pic.png\" alt=\"P\">\n</pre>\n\n<a href=\"Other.md\" title=\"[[Other]] <img src='pic.png'>\">t [[Other]]</a>\n\ntext <span title=\"[[Other]]\">x</span> [[Other]]\n\n<textarea>[[Secret/Plan|Tom's plan]]</textarea> <b title=\"[[Secret/Plan|it]]\">y</b>\n";
    let f = vault("s104b", &[("N.md", note), ("Other.md", OTHER), ("Secret/Plan.md", "---\npublish: false\n---\nx\n")]);
    let b = body(&page(&f.export(), "n.md"));
    for same in [
        "var a = \"Other pic.png <img src='pic.png'>\";",
        "/* Other */",
        "<textarea>Other <img src=\"pic.png\"></textarea>",
        "<textarea>Tom&#39;s plan</textarea> <b title=\"it\">y</b>",
        // (a pre is an HTML block like any other: a link in it is a link, and a note that is not published is its shown text)
        "<pre>\nthe plan {{< shale-html \"",
        // (a paragraph that starts with a tag: the link between two tags is Markdown, the one in an attribute is its words)
        "\" >}}\" title=\"Other <img src='pic.png'>\">t [Other](/other/)</a>",
        "text <span title=\"Other\">x</span> [Other](/other/)",
    ] {
        assert!(b.contains(same), "{same} is missing: {b}");
    }
    assert!(!b.contains("Secret"), "the place of a note that is not published is nowhere: {b}");
    assert_eq!(shortcodes(&b).len(), 2, "the link and the picture tag of the pre are the only ones: {b}");
    assert!(b.contains("<a href=\"{{< shale-url \""), "the address of a tag is the address of the site (SITE-107): {b}");
    assert_eq!(urls(&b), ["/other/"], "{b}");
}

// spec: SITE-103
#[test]
fn site_103_an_opener_that_is_never_closed_is_text_and_the_summary_names_the_note_the_tag_and_the_line() {
    let f = vault("s103a", &[("N.md", "# T\n\nbefore\n\n<script>\nalert(1)\n\nafter words\n")]);
    let e = f.export();
    let b = body(&page(&e, "n.md"));
    assert!(b.contains("&lt;script>\nalert(1)\n\nafter words"), "{b}");
    assert_eq!(unclosed(&e).len(), 1, "{:?}", e.warnings);
    let w = unclosed(&e)[0];
    assert!(w.starts_with("N.md: ") && w.contains("<script>") && w.contains("in line 5") && w.contains("never closed"), "{w}");
    assert!(!w.contains("alert") && !w.contains("after words") && !w.contains("before"), "no word of the note: {w}");
}

// spec: SITE-103
#[test]
fn site_103_the_line_is_the_line_of_the_note_as_it_is_stored_or_not_named() {
    // the front matter is not in the text that is converted; an aligned block gets two lines; both are counted back
    let note = "---\ntitle: X\n---\n<div align=\"center\">\ntext\n</div>\n\n<svg>\nafter\n";
    let e = vault("s103b", &[("N.md", note)]).export();
    assert!(unclosed(&e).len() == 1 && unclosed(&e)[0].contains("<svg> in line 8 "), "{:?}", e.warnings);
    // a note that is written into the text, and a callout, move the lines: no line is named, and nothing false is said
    let e = vault("s103c", &[("N.md", "![[E]]\n\n<svg>\nafter\n"), ("E.md", "one\ntwo\n")]).export();
    assert!(unclosed(&e).len() == 1 && unclosed(&e)[0].starts_with("N.md: <svg> is never closed") && !unclosed(&e)[0].contains("line"), "{:?}", e.warnings);
    let e = vault("s103d", &[("N.md", "> [!note] A title\n> one\n> two\n\n<svg>\nafter\n")]).export();
    assert!(unclosed(&e).len() == 1 && !unclosed(&e)[0].contains("line"), "{:?}", e.warnings);
}

// spec: SITE-103
// spec: EDIT-317
#[test]
fn site_103_a_comment_that_is_never_closed_is_said_once_and_a_note_with_comments_keeps_its_lines() {
    let e = vault("s103f", &[("N.md", "%%private%%\n\n<!-- open\n\nafter\n\n<svg>\nend\n")]).export();
    let said = unclosed(&e);
    assert_eq!(said.len(), 2, "{said:?}");
    assert_eq!(said.iter().filter(|w| w.contains("<!--") && w.contains("line 3")).count(), 1, "{said:?}");
    assert_eq!(said.iter().filter(|w| w.contains("<svg> in line 7 ")).count(), 1, "{said:?}");
    let b = body(&page(&e, "n.md"));
    assert!(b.contains("&lt;!&#45;&#45; open\n\nafter") && !b.contains("private"), "{b}");
}

// spec: SITE-103
#[test]
fn site_103_a_note_with_thousands_of_openers_has_a_short_summary() {
    let f = vault("s103e", &[("N.md", &"<svg>\n".repeat(3000))]);
    let e = f.export();
    let said = unclosed(&e);
    assert_eq!(said.len(), 6, "five named and a count: {:?}", said.iter().map(|w| w.len()).collect::<Vec<_>>());
    assert!(said[5].starts_with("N.md: 2995 more tags that are never closed"), "{}", said[5]);
    assert!(body(&page(&e, "n.md")).starts_with("&lt;svg>\n&lt;svg>"));
}

// spec: SITE-104
#[test]
fn site_104_a_shortcode_a_note_writes_by_hand_is_text_and_so_is_every_other() {
    let note = "x {{< shale-html \"e30=\" >}} y\n\n<div>{{< shale-html \"e30=\" >}} and {{% x %}}</div>\n";
    let b = body(&page(&vault("s104c", &[("N.md", note)]).export(), "n.md"));
    assert!(!b.contains("{{< shale-html") && shortcodes(&b).is_empty(), "{b}");
    assert!(b.contains("{{</* shale-html \"e30=\" */>}}") && b.contains("{{%/* x */%}}"), "{b}");
}

// spec: SITE-104
#[test]
fn site_104_a_dollar_in_an_html_block_is_not_escaped_and_one_in_a_paragraph_is() {
    let note = "<div>costs $5 and $10 <span title=\"$a\">$b</span></div>\n\ncosts $5 and $10\n\nA <span>$b</span> and `$c`\n";
    let b = body(&page(&vault("s104d", &[("N.md", note)]).export(), "n.md"));
    assert!(b.contains("<div>costs $5 and $10 <span title=\"$a\">$b</span></div>"), "no backslash in an HTML block: {b}");
    assert!(b.contains("costs \\$5 and \\$10\n\nA <span>\\$b</span> and `$c`"), "{b}");
}

// spec: SITE-104
#[test]
fn site_104_a_diagram_in_an_html_block_is_a_picture_tag_and_in_a_paragraph_a_markdown_picture() {
    // (a test program cannot start the helper that draws a diagram: it is drawn in this process)
    let _in_process = crate::mermaid::export::InProcess::on();
    let note = "<div>\n```mermaid\nflowchart TD\n  A --> B\n```\n</div>\n\n```mermaid\nflowchart TD\n  C --> D\n```\n";
    let e = vault("s104e", &[("N.md", note)]).export();
    let b = body(&page(&e, "n.md"));
    let codes = shortcodes(&b);
    assert_eq!(codes.len(), 1, "{b}");
    assert!(codes[0]["parts"].as_str().unwrap().starts_with("diagram=") && codes[0]["alt"] == "flowchart TD\n  A --> B", "{:?}", codes[0]);
    assert_eq!(b.matches("![flowchart TD&#10;  C --> D](/media/diagrams/").count(), 1, "{b}");
    assert!(b.starts_with("<div>\n{{< shale-html \"") && b.contains("\" >}}\n</div>\n"), "{b}");
}

// spec: SITE-103, EDIT-188
#[test]
fn site_103_html_in_a_note_that_is_closed_is_written_as_it_was() {
    let note =
        "<div align=\"center\">\nCentred **text**\n</div>\n\n<details>\n<summary>S</summary>\n\nInside *em*\n\n</details>\n\n<script>var x = 1;</script>\n\n<svg width=\"1\"><path d=\"M0 0\"/></svg> and <video src=\"v.mp4\"></video>\n";
    let e = vault("s103f", &[("N.md", note)]).export();
    let b = body(&page(&e, "n.md"));
    for kept in ["<div align=\"center\">\n\nCentred **text**\n\n</div>", "<script>var x = 1;</script>", "<svg width=\"1\"><path d=\"M0 0\"/></svg> and <video></video>"] {
        assert!(b.contains(kept), "{kept} is changed: {b}");
    }
    // a `<details>` block is printed open by every export, the site too, its title a bold line (EDIT-188)
    assert!(b.contains("**S**") && b.contains("Inside *em*") && !b.contains("<details>") && !b.contains("<summary>"), "{b}");
    assert!(unclosed(&e).is_empty(), "{:?}", e.warnings);
}

// spec: NBX-015
#[test]
fn nbx_015_a_link_in_a_table_row_goes_to_the_site_as_it_stands() {
    let row = "| [A1\\|22](https://netbox.example.test/1/) |";
    let f = vault("nbx015", &[("N.md", &format!("| a |\n|---|\n{row}\n"))]);
    let b = body(&page(&f.export(), "n.md"));
    assert!(b.contains(row), "Hugo reads the escaped bar as a bar: {b}");
}
