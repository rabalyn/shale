use super::*;
use crate::property_test_support;
use proptest::prelude::*;

fn md(html: &str) -> String {
    html_to_markdown(html, &[]).text
}

// spec: EXT-100, ZAM-052
#[test]
fn zam_052_the_signature_marker_of_zammad_becomes_the_signature_line_and_scripts_styles_and_tracking_pixels_are_dropped() {
    let html = r#"<p>Hello</p><div class="x js-signatureMarker"></div><p>Julia<br>Support</p><style>p{color:red}</style><script>alert(1)</script><img src="https://t.example/p.gif" width="1" height="1"><a href="https://zammad.example/doc">the docs</a>"#;
    assert_eq!(md(html), "Hello\n\n-- \n\nJulia\nSupport\n\n[the docs](https://zammad.example/doc)");
    // a span marks it as well; a class that only looks like it does not
    assert_eq!(md(r#"a<span class="js-signatureMarker"></span>b"#), "a\n\n-- \nb");
    assert_eq!(md(r#"<span class="js-signatureMarkerNot">x</span>"#), "x");
    // a signature inside a quote stays in the quote's level
    assert_eq!(md(r#"<blockquote><p>q</p><span class="js-signatureMarker"></span><p>sig</p></blockquote>"#), "> q\n>\n> -- \n>\n> sig");
}

// spec: EXT-100, ZAM-052
#[test]
fn zam_052_links_lists_and_tables_are_kept_as_text() {
    assert_eq!(md(r#"<ul><li>one</li><li>two <a href="https://x.example/a">link</a></li></ul>"#), "- one\n- two [link](https://x.example/a)");
    assert_eq!(md("<table><tr><td>a</td><td>b</td></tr><tr><td>c</td><td>d</td></tr></table>"), "a b\nc d");
}

// spec: EXT-100, ZAM-024
#[test]
fn zam_024_a_blockquote_inside_a_blockquote_gets_one_bar_per_level() {
    let html = r#"<p>My answer</p>
<blockquote type="cite"><p>Their question</p>
<blockquote type="cite"><p>My first message</p><blockquote type="cite"><p>The oldest</p></blockquote></blockquote><p>After the inner ones</p></blockquote><p>Regards</p>"#;
    let expected = "My answer\n\n> Their question\n>\n> > My first message\n> >\n> > > The oldest\n>\n> After the inner ones\n\nRegards";
    assert_eq!(md(html), expected);
}

// spec: EXT-100, ZAM-024
#[test]
fn zam_024_every_line_of_a_level_carries_the_bars_and_a_break_inside_a_quote_stays_in_it() {
    assert_eq!(md("<blockquote>one<br>two<blockquote>deep<br>deeper</blockquote></blockquote>after"), "> one\n> two\n>\n> > deep\n> > deeper\n\nafter");
    // an unclosed quote ends with the text; a stray closing tag does nothing
    assert_eq!(md("</blockquote>start<blockquote>open"), "start\n\n> open");
}

// spec: EXT-100, ZAM-024
#[test]
fn zam_024_a_plain_text_body_keeps_its_quote_lines() {
    let text = "My answer\r\n\r\n> Their question  \r\n> > My first message\r\n>> compact form\r\n\r\nRegards\r\n\r\n";
    assert_eq!(text_to_markdown(text), "My answer\n\n> Their question\n> > My first message\n>> compact form\n\nRegards");
    assert_eq!(body_to_markdown(text, &BodyKind::Text, &[]).text, text_to_markdown(text));
    assert_eq!(body_to_markdown("<p>x</p>", &BodyKind::Html, &[]).text, "x");
    // a markdown body is kept as it is, with its line ends normalised
    assert_eq!(body_to_markdown("\r\n\r\n**bold**  \r\n> q\r\n\r\n", &BodyKind::Markdown, &[]).text, "**bold**  \n> q");
}

// spec: EXT-116, SEC-041
#[test]
fn ext_116_sec_041_a_text_body_is_neutralised() {
    let text = "see [[Private note]] and ![[@Library/a.png]]\r\n<img src=x onerror=y> file:///etc/passwd\r\n> a quote [[x]]\r\n";
    let got = text_to_markdown(text);
    assert_eq!(got, "see \\[[Private note]] and !\\[[@Library/a.png]]\n\\<img src=x onerror=y> file\\:///etc/passwd\n> a quote \\[[x]]");
    assert_eq!(body_to_markdown(text, &BodyKind::Text, &[]).text, got);
    // the same for a Markdown body, and a text that holds nothing of it is the bytes it was
    assert_eq!(body_to_markdown("[[x]] ![[y]]\n", &BodyKind::Markdown, &[]).text, "\\[[x]] !\\[[y]]");
    assert_eq!(text_to_markdown("a < b, a plain line\n\n"), "a < b, a plain line");
    // converting twice changes nothing
    assert_eq!(text_to_markdown(&got), got);
}

// spec: EXT-100, ZAM-024
#[test]
fn zam_024_a_quote_marker_the_author_typed_is_not_a_second_quote_level() {
    // a mail whose HTML still holds the plain-text marker of a reply: one level, the typed marker is text
    assert_eq!(md("<blockquote>&gt; typed marker</blockquote>"), "> \\> typed marker");
    assert_eq!(md("<p>&gt; at the start</p><p>1. not a list</p><p># not a heading</p><p>- not an item</p>"), "\\> at the start\n\n1\\. not a list\n\n\\# not a heading\n\n\\- not an item");
}

#[test]
fn text_and_inline_markup() {
    assert_eq!(md("<p>Hello <b>bold</b> and <strong> strong </strong>, <i>it</i> <del>gone</del> <code>a`b</code></p>"), "Hello **bold** and **strong** , *it* ~~gone~~ `a'b`");
    assert_eq!(md("<p>a_b snake_case * star [x] \\ <b></b>&lt;script&gt;</p>"), "a_b snake_case \\* star \\[x\\] \\\\ \\<script>");
    assert_eq!(md("<p>a  \n  b&nbsp;c &amp; d</p>"), "a b c & d");
    assert_eq!(
        md(r#"<p>see <a href="https://example.com/a b">the docs</a>, <a href="javascript:alert(1)">bad</a> <a href="https://x.test">https://x.test</a> <a href="mailto:a@x.test"></a></p>"#),
        "see [the docs](https://example.com/a%20b), bad https://x.test mailto:a@x.test"
    );
    assert_eq!(md(r#"<img src="cid:1" alt="logo"><img src="cid:2">"#), "logo");
}

fn inline(url_tail: &str, content_id: &str, md: Option<&str>) -> Inline {
    Inline { url_tail: url_tail.into(), content_id: content_id.into(), md: md.map(str::to_string) }
}

// spec: EXT-100, ZAM-058
#[test]
fn zam_058_an_img_that_shows_a_file_of_the_article_becomes_its_embed_at_that_place() {
    let files = [
        inline("", "shot@example", Some("![[a/7-shot.png]]")),
        inline("/ticket_attachment/1/5/8", "", Some("![[a/8-plan.png]]")),
        inline("/ticket_attachment/1/5/9", "logo@example", None),
        inline("", "big@example", Some("Not downloaded: big.png, 2.0 MB, [open in Zammad](https://z.example/#ticket/zoom/1)")),
    ];
    let html = r#"<p>One</p><img src="cid:shot@example" alt="x"><p>Two <img src="cid:%3Cshot@example%3E"> three</p><img src="https://z.example/api/v1/ticket_attachment/1/5/8?view=inline"><p>Four</p><img src="/api/v1/ticket_attachment/1/5/9"><img src="CID:big@example"><p>Five</p><img src="cid:unknown" alt="alt text">"#;
    let got = html_to_markdown(html, &files);
    assert_eq!(got.text, "One\n\n![[a/7-shot.png]]\n\nTwo ![[a/7-shot.png]] three\n\n![[a/8-plan.png]]\n\nFour\n\nNot downloaded: big.png, 2.0 MB, [open in Zammad](https://z.example/#ticket/zoom/1)\n\nFive\n\nalt text");
    // the files that stand in the text, a logo that is left out among them (once each); the unknown one is no file
    assert_eq!(got.used, [0, 1, 2, 3]);
    // the same text without files: the alt texts, nothing else
    assert_eq!(html_to_markdown(html, &[]).text, "One\n\nx\n\nTwo three\n\nFour\n\nFive\n\nalt text");
    // another address that holds a number is no download of Zammad's
    assert_eq!(html_to_markdown(r#"<img src="https://x.example/other/1/5/8" alt="o"><img src="/ticket_attachment/1/5/80"><img src="cid:">"#, &files).text, "o");
    // a body in plain text has no pictures
    assert_eq!(body_to_markdown("cid:shot@example", &BodyKind::Text, &files), Body { text: "cid:shot@example".into(), used: vec![] });
}

#[test]
fn lists_code_and_things_that_are_not_text() {
    assert_eq!(md("<p>Steps</p><ul><li>one</li><li>two<ul><li>inner</li></ul></li></ul><ol><li>first</li><li>second</li></ol>after"), "Steps\n\n- one\n- two\n  - inner\n\n1. first\n2. second\n\nafter");
    assert_eq!(md("<pre>line 1\n  line 2\n```\n</pre>after"), "````\nline 1\n  line 2\n```\n````\n\nafter");
    assert_eq!(md("<p>a</p><style>p { color: red }</style><script>var x = '<p>';</script><!-- c --><!DOCTYPE html><?xml x?>b <script>never closed"), "a\n\nb");
    assert_eq!(md("<table><tr><td>a</td><td>b</td></tr><tr><td>c</td></tr></table>"), "a b\nc");
    assert_eq!(md("1 < 2 and <p"), "1 \\< 2 and \\<p");
    assert_eq!(md(""), "");
    assert_eq!(md("<blockquote></blockquote>"), "");
}

#[test]
fn quotes_deeper_than_the_limit_stay_on_the_last_level() {
    let html = format!("{}deep{}", "<blockquote>".repeat(50), "</blockquote>".repeat(50));
    assert_eq!(md(&html), format!("{}deep", "> ".repeat(MAX_DEPTH)));
}

// spec: EXT-100, EXT-040
#[test]
fn ext_100_the_document_converter_is_a_second_converter_and_the_callers_of_the_core_ones_keep_their_output() {
    use crate::html_markdown as core;
    // the posts of the feeds and the chat archive: unchanged (CHAT-506, SOC-*)
    assert_eq!(core::html_to_markdown("<p>First line<br>second line</p><p>Second paragraph</p>"), "First line\nsecond line\n\nSecond paragraph");
    assert_eq!(core::html_to_markdown("<p>a < b and 3 > 2</p>"), "a < b and 3 > 2");
    assert_eq!(core::html_to_markdown("<p>a <b>bold</b>, <i>it</i></p>"), "a **bold**, *it*");
    assert_eq!(core::html_to_markdown_blocks("<h1>Title</h1><p>text</p>"), "**Title**\n\ntext");
    assert_eq!(core::html_to_markdown_blocks("<blockquote><p>a</p><blockquote><p>b</p></blockquote></blockquote>"), "> a\n>\n> > b");
    // what only the document converter does: a typed `>` and a typed list marker are escaped, a blockquote is one bar per level on each line
    let html = "<p>&gt; typed</p><p>1. typed</p><blockquote>one<br>two</blockquote>";
    assert_eq!(md(html), "\\> typed\n\n1\\. typed\n\n> one\n> two");
    assert!(core::html_to_markdown(html).starts_with("> typed"), "the core converter writes the typed marker as it is: {:?}", core::html_to_markdown(html));
}

fn html_piece() -> impl Strategy<Value = String> {
    prop_oneof![
        3 => Just("<blockquote type=\"cite\">".to_string()),
        3 => Just("</blockquote>".to_string()),
        2 => Just("<p>".to_string()),
        2 => Just("</p>".to_string()),
        2 => Just("<br>".to_string()),
        1 => Just("<ul><li>".to_string()),
        1 => Just("</li></ul>".to_string()),
        1 => Just("<ol><li>".to_string()),
        1 => Just("<pre>".to_string()),
        1 => Just("</pre>".to_string()),
        1 => Just("<b>".to_string()),
        1 => Just("</b>".to_string()),
        1 => Just("<code>".to_string()),
        1 => Just("</code>".to_string()),
        1 => Just("<a href=\"https://x.test/a_b\">".to_string()),
        1 => Just("</a>".to_string()),
        1 => Just("<script>".to_string()),
        1 => Just("&gt;".to_string()),
        1 => Just("&lt;".to_string()),
        1 => Just("```".to_string()),
        1 => Just("\r\n".to_string()),
        1 => Just("<!--".to_string()),
        4 => "[a-zA-Z0-9 #>*_`~.\\-]{0,8}",
        2 => "\\PC{0,6}",
    ]
}

fn html_text() -> impl Strategy<Value = String> {
    prop::collection::vec(html_piece(), 0..24).prop_map(|p| p.concat())
}

/// The number of `> ` bars a line starts with.
fn bars(line: &str) -> usize {
    let mut rest = line;
    let mut n = 0;
    while let Some(r) = rest.strip_prefix("> ").or_else(|| (rest == ">").then_some("")) {
        n += 1;
        rest = r;
    }
    n
}

proptest! {
    #![proptest_config(property_test_support::config())]

    // spec: EXT-100, ZAM-087
    #[test]
    fn zam_087_any_html_gives_clean_lines_that_never_start_a_level_beyond_the_limit(html in html_text()) {
        let out = html_to_markdown(&html, &[]).text;
        prop_assert_eq!(&out, &html_to_markdown(&html, &[]).text, "the same body gives the same bytes");
        prop_assert!(!out.contains('\r') && !out.contains('\0'));
        prop_assert!(!out.starts_with('\n') && !out.ends_with('\n') && !out.ends_with(' '));
        for line in out.lines() {
            prop_assert!(bars(line) <= MAX_DEPTH, "too many bars in {line:?}");
            prop_assert!(!line.ends_with(' '), "trailing space in {line:?}");
        }
        prop_assert!(!out.contains("\n\n\n"), "at most one blank line in a row");
    }

    // spec: EXT-100, ZAM-087
    #[test]
    fn zam_087_nested_quotes_keep_their_level(depth in 1usize..=MAX_DEPTH, words in prop::collection::vec("[a-z]{3,8}", 1..4)) {
        let html: String = format!("{}{}{}", "<blockquote type=\"cite\">".repeat(depth), words.iter().map(|w| format!("<p>{w}</p>")).collect::<String>(), "</blockquote>".repeat(depth));
        let out = html_to_markdown(&html, &[]).text;
        for w in &words {
            prop_assert!(out.lines().any(|l| l == format!("{}{w}", "> ".repeat(depth))), "{w} not at level {depth} in {out:?}");
        }
    }

    // spec: EXT-100, ZAM-087
    #[test]
    fn zam_087_a_plain_text_body_keeps_every_line_and_converts_to_itself(text in "[ a-z>\r\n]{0,60}") {
        let out = text_to_markdown(&text);
        prop_assert_eq!(text_to_markdown(&out), out.clone(), "converting twice changes nothing");
        let normal = text.replace("\r\n", "\n").replace('\r', "\n");
        for line in normal.lines().filter(|l| !l.trim().is_empty()) {
            prop_assert!(out.lines().any(|o| o == line.trim_end()), "{line:?} lost in {out:?}");
        }
    }
}
