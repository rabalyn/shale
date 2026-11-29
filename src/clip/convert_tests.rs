//! The HTML of a clip as Markdown, and its images (CLIP-034 to CLIP-038, CLIP-043 to CLIP-045).

use super::convert::to_markdown;
use super::image::{reencode, Skip, MAX_CLIP};
use super::Image;

fn md(html: &str) -> String {
    to_markdown(html, &mut |src, alt, _, _| format!("<img {src} {alt}>"))
}

// spec: CLIP-087
#[test]
fn clip_087_a_row_of_short_items_is_one_line_with_its_links_and_separators() {
    assert_eq!(md("<p>Hit Chance › Expertise › <a href=\"https://e.org/i\">Intellect</a> › Spell Power</p>"), "Hit Chance › Expertise › [Intellect](https://e.org/i) › Spell Power");
    assert_eq!(md("<p><a href=\"https://e.org/\">Home</a> / <a href=\"https://e.org/w\">WoW</a> / Guide</p>"), "[Home](https://e.org/) / [WoW](https://e.org/w) / Guide");
    // two rows are two paragraphs
    assert_eq!(md("<p>A › B</p><p>C › D</p>"), "A › B\n\nC › D");
    // a separator in the middle of a line starts nothing
    assert_eq!(md("<p>A → B / C • D</p>"), "A → B / C • D");
}

// spec: CLIP-035
#[test]
fn clip_035_the_allowed_elements_become_markdown() {
    let html = "<h1>Title</h1><p>a <strong>b</strong> <em>c</em> <del>d</del><br>e <code>x</code> <a href=\"https://e.org/p\">link</a></p>\
                <ul><li>one</li><li>two<ul><li>deep</li></ul></li></ul><ol><li>first</li><li>second</li></ol>\
                <blockquote><p>quoted</p></blockquote><pre><code>let a = `1`;\nlet b;\n</code></pre><hr>\
                <table><thead><tr><th>A</th><th>B</th></tr></thead><tbody><tr><td>1</td><td>2</td></tr><tr><td>3</td></tr></tbody></table>";
    let expected = "# Title\n\n\
        a **b** *c* ~~d~~  \ne `x` [link](https://e.org/p)\n\n\
        - one\n- two\n  - deep\n\n\
        1. first\n2. second\n\n\
        > quoted\n\n\
        ```\nlet a = `1`;\nlet b;\n```\n\n\
        ---\n\n\
        | A | B |\n| --- | --- |\n| 1 | 2 |\n| 3 |  |";
    assert_eq!(md(html), expected);
}

// spec: CLIP-035
#[test]
fn clip_035_a_code_block_is_fenced_longer_than_any_fence_in_it() {
    assert_eq!(md("<pre>a\n```\nb</pre>"), "````\na\n```\nb\n````");
}

// spec: CLIP-034
#[test]
fn clip_034_a_hostile_spool_file_keeps_only_the_allowlist() {
    let html = "<script>alert(1)</script><style>p{}</style><p onclick=\"x()\" class=\"c\" style=\"color:red\">hi <span id=\"s\">there</span></p>\
                <form action=\"/x\"><input name=\"p\" value=\"secret\"><button>go</button></form><iframe src=\"https://e.org\">frame</iframe><div data-x=\"1\">div text</div>\
                <svg><text>vector</text></svg><textarea>typed</textarea><!-- comment -->";
    let out = md(html);
    assert_eq!(out, "hi there\n\ngodiv text");
    for bad in ["alert", "onclick", "style", "secret", "frame", "vector", "typed", "comment"] {
        assert!(!out.contains(bad), "{bad}: {out}");
    }
}

// spec: CLIP-034
#[test]
fn clip_034_broken_and_deeply_nested_html_does_not_stop_the_conversion() {
    let nested = "<blockquote>".repeat(5_000) + "deep" + "</blockquote>".repeat(5_000).as_str();
    assert!(md(&nested).contains("deep"));
    assert_eq!(md("<p>a<p>b <b>c</b> </nope> < 3 <"), "a\n\nb c < 3 \\<");
    assert_eq!(md("<ul><li>a<li>b</ul>"), "- a\n- b");
}

// spec: CLIP-037
#[test]
fn clip_037_only_http_https_and_mailto_links_stay_links() {
    let html = "<p><a href=\"javascript:alert(1)\">j</a> <a href=\"data:text/html,x\">d</a> <a href=\"file:///etc/passwd\">f</a> <a href=\"https://e.org/a b\">ok</a> <a href=\"mailto:a@b.c\">m</a> <a href=\"\">n</a></p>";
    assert_eq!(md(html), "j d f [ok](https://e.org/a%20b) [m](mailto:a@b.c) n");
}

// spec: CLIP-038
#[test]
fn clip_038_page_text_cannot_add_markdown_or_wiki_link_syntax() {
    let out = md("<p>---</p><p>![[x]] [[y]] <b>no</b> # not a heading</p><p>- not a list\n1. nor this\n=== </p><p>`tick` $m$ |bar| <u>x</u> &lt;b&gt;</p>");
    assert!(!out.contains("[["), "{out}");
    assert!(!out.contains("!["), "{out}");
    // no tag is made: every `<` of the text has its backslash
    assert!(!out.replace("\\<", "").contains('<'), "{out}");
    for line in out.lines() {
        let t = line.trim_start();
        assert!(!t.starts_with("---") && !t.starts_with("- ") && !t.starts_with("1.") && !t.starts_with('#') && !t.starts_with("==="), "{line}");
    }
    assert!(out.contains("\\-\\-\\-") || out.starts_with("\\---"), "{out}");
    // a heading's text is escaped too
    assert_eq!(md("<h2>[[a]] | b</h2>"), "## \\[\\[a\\]\\] | b");
}

// spec: CLIP-047
#[test]
fn clip_047_every_image_is_asked_for_with_its_address_and_alt() {
    assert_eq!(md("<p>x <img src=\"https://e.org/i.png\" alt=\"a b\" title=\"t\" onerror=\"x\"> y</p>"), "x <img https://e.org/i.png a b> y");
}

fn png(width: u32, height: u32) -> Vec<u8> {
    let mut out = Vec::new();
    let image = image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(width, height, image::Rgb([200, 30, 30])));
    image.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
    out
}

fn image(bytes: &[u8]) -> Image {
    Image { src: "https://e.org/i".into(), mime: "image/png".into(), data: crate::mail::imap_client::base64_encode(bytes) }
}

// spec: CLIP-044
#[test]
fn clip_044_an_image_is_decoded_and_written_again_under_a_name_made_of_its_hash() {
    let mut used = 0;
    let stored = reencode(&image(&png(3, 2)), &mut used).unwrap();
    assert!(stored.bytes.starts_with(b"\x89PNG"));
    let name = stored.name.strip_suffix(".png").unwrap();
    assert_eq!(name.len(), 64);
    assert!(name.chars().all(|c| c.is_ascii_hexdigit()));
    assert_eq!(name, crate::mail::oauth::sha256(&stored.bytes).iter().map(|b| format!("{b:02x}")).collect::<String>());
    // the same picture twice is the same name (CLIP-046)
    assert_eq!(reencode(&image(&png(3, 2)), &mut used).unwrap().name, stored.name);
    assert_ne!(reencode(&image(&png(4, 2)), &mut used).unwrap().name, stored.name);
}

// spec: CLIP-044
#[test]
fn clip_044_a_picture_with_bytes_after_it_is_written_again_without_them() {
    let mut polyglot = png(2, 2);
    polyglot.extend_from_slice(b"<svg onload=alert(1)></svg>");
    let stored = reencode(&image(&polyglot), &mut 0).unwrap();
    assert!(!String::from_utf8_lossy(&stored.bytes).contains("svg"));
}

// spec: CLIP-044
#[test]
fn clip_044_a_decompression_bomb_or_a_cut_file_is_refused() {
    assert_eq!(reencode(&image(&png(20_000, 1)), &mut 0), Err(Skip::Broken));
    assert_eq!(reencode(&image(&png(1, 20_000)), &mut 0), Err(Skip::Broken));
    let cut = png(40, 40);
    assert_eq!(reencode(&image(&cut[..cut.len() / 2]), &mut 0), Err(Skip::Broken));
}

// spec: CLIP-045
#[test]
fn clip_045_svg_and_other_formats_are_never_taken() {
    let svg = b"<svg xmlns=\"http://www.w3.org/2000/svg\"><script>alert(1)</script></svg>";
    assert_eq!(reencode(&image(svg), &mut 0), Err(Skip::Format));
    assert_eq!(reencode(&image(b"GIF"), &mut 0), Err(Skip::Format));
    assert_eq!(reencode(&image(b""), &mut 0), Err(Skip::Format));
}

// spec: CLIP-043
#[test]
fn clip_043_an_image_over_10_mb_or_over_40_mb_with_the_others_is_not_taken() {
    let big = vec![0u8; 10 * 1024 * 1024 + 1];
    assert_eq!(reencode(&image(&big), &mut 0), Err(Skip::TooLarge));
    // base64 text that is too long is refused before it is decoded
    let text = Image { src: String::new(), mime: String::new(), data: "A".repeat(20 * 1024 * 1024) };
    assert_eq!(reencode(&text, &mut 0), Err(Skip::TooLarge));
    // four images of 9 MB fit in 40 MB, the fifth does not
    let nine = image(&vec![0u8; 9 * 1024 * 1024]);
    let mut used = 0;
    for _ in 0..4 {
        assert_eq!(reencode(&nine, &mut used), Err(Skip::Format));
    }
    assert_eq!(reencode(&nine, &mut used), Err(Skip::ClipFull));
    assert!(used <= MAX_CLIP);
}

// spec: CLIP-049
#[test]
fn clip_049_a_video_becomes_its_poster_a_titled_link_and_the_duration_and_nothing_is_fetched() {
    let html = "<p>before</p><video src=\"https://e.org/v.mp4\" title=\"A talk\" alt=\"205\" controls autoplay><img src=\"https://e.org/p.png\"><source src=\"https://e.org/x.webm\"></video><p>after</p>";
    assert_eq!(md(html), "before\n\n<img https://e.org/p.png >\n\n[A talk](https://e.org/v.mp4) (3:25)\n\nafter");
    // an hour and more, no poster
    assert_eq!(md("<video src=\"https://e.org/v\" title=\"Long\" alt=\"3725\"></video>"), "[Long](https://e.org/v) (1:02:05)");
    // no address, or one that is no link (CLIP-037), no title, a duration that is no number
    assert_eq!(md("<video src=\"javascript:x\" title=\"T\" alt=\"soon\"></video>"), "T");
    assert_eq!(md("<video></video>"), "video");
    // the page's own words cannot add syntax
    assert_eq!(md("<video title=\"a [[b]] *c*\"></video>"), md("<p>a [[b]] *c*</p>"));
}

/// What the reader shows of Markdown that holds no syntax: a backslash before punctuation is not shown, a hard
/// break (two spaces at the end of a line) is a line end.
fn read_back(md: &str) -> String {
    let b: Vec<char> = md.replace("  \n", "\n").chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == '\\' && b.get(i + 1).is_some_and(char::is_ascii_punctuation) {
            i += 1;
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

/// Whether the app's own readers find syntax in `md`: a link or embed, a tag, a block id, math, a comment, a
/// heading, a task.
fn finds_syntax(md: &str) -> Option<&'static str> {
    use crate::markdown;
    if !markdown::find_links(md).is_empty() {
        return Some("a link");
    }
    if !markdown::find_tags(md).is_empty() {
        return Some("a tag");
    }
    if !markdown::blocks::find(md).is_empty() {
        return Some("a block id");
    }
    if !markdown::find_math(md).is_empty() {
        return Some("math");
    }
    if !markdown::find_headings(md).is_empty() {
        return Some("a heading");
    }
    if !markdown::find_tasks(md).is_empty() {
        return Some("a task");
    }
    if !markdown::comments::find(md).is_empty() {
        return Some("a comment");
    }
    None
}

// spec: CLIP-038
#[test]
fn clip_038_percent_exclamation_and_digit_dot_in_the_middle_of_a_line_are_text() {
    // the text of the icy-veins page of #857
    let html = "<p>Haste is worth 8% and 0.017% per point, up to 200%.</p><p>NEW! Patch 11.2.5. WoW: Forever! Really? Yes: (a) {b} 3 > 2, 5 < 7, a.b, x=y, ~5 min, $5, up^2, #1 and C#.</p>";
    assert_eq!(md(html), "Haste is worth 8% and 0.017% per point, up to 200%.\n\nNEW! Patch 11.2.5. WoW: Forever! Really? Yes: (a) {b} 3 > 2, 5 < 7, a.b, x=y, ~5 min, $5, up^2, #1 and C#.");
    // not even at the start of a line when no marker follows
    assert_eq!(md("<p>1.5 times, 2025 was good, -5 degrees, +3, ~2, $9, 100%</p>"), "1.5 times, 2025 was good, -5 degrees, +3, ~2, $9, 100%");
}

// spec: CLIP-038
#[test]
fn clip_038_a_br_is_one_hard_break_and_never_a_backslash_or_a_blank_line() {
    // the page shape of #857: a space before the break, two breaks in a row, a break at either end
    let html = "<p><br>Blizzard. <br><br> \u{a9} 2026 <b>Blizzard</b><br>Other <i>x</i><br></p>";
    let out = md(html);
    assert_eq!(out, "Blizzard.  \n\u{a9} 2026 Blizzard  \nOther x");
    assert!(!out.contains('\\') && !out.contains("\n\n"), "{out:?}");
    // a break at the edge of emphasis stays outside the marks
    assert_eq!(md("<p>a <em>b<br></em>c</p>"), "a *b*  \nc");
    // in a heading and in a table cell it is a space, and a line that starts after a break is guarded
    assert_eq!(md("<h2>a<br>b</h2>"), "## a b");
    assert_eq!(md("<table><tr><td>a<br>b</td></tr></table>"), "| a b |\n| --- |");
    assert_eq!(md("<p>a<br>- b<br>1. c</p>"), "a  \n\\- b  \n1\\. c");
}

// spec: CLIP-038
#[test]
fn clip_038_every_text_that_needs_an_escape_still_gets_it_and_reads_back_as_the_page_text() {
    let cases = [
        // markers at the start of a line
        "- item",
        "+ item",
        "1. first",
        "12) second",
        "# heading",
        "###### six",
        "> quote",
        "---",
        "-----",
        "===",
        "| a | b |",
        ":--- | ---",
        // wiki links, embeds, links, footnotes
        "[[note]]",
        "![[pic.png]]",
        "see [[a]] and ![[b]]",
        "[text](https://e.org)",
        "![alt](https://e.org/i.png)",
        "[^1] and ^[inline]",
        "[x]: https://e.org",
        // emphasis, code, strike, highlight, comment, math, tags, block ids, html, entities
        "*bold* and **more** and _under_ and __dunder__",
        "`code` and ``more``",
        "~~gone~~ ==marked== %%hidden%% $x^2$ and $$y$$",
        "a #tag and #a/b here",
        "text ^block-id",
        "<b>bold</b> <!-- c --> </div> <https://e.org>",
        "&amp; &#65; &lt;",
        "back\\slash and \\* and \\",
    ];
    let html_of = |text: &str| text.replace('&', "&amp;").replace('<', "&lt;");
    for text in cases {
        let out = md(&format!("<p>{}</p>", html_of(text)));
        assert_eq!(read_back(&out), text, "{out}");
        assert_eq!(finds_syntax(&out), None, "{text}: {out}");
        assert!(!out.contains("[["), "{text}: {out}");
        // as the second line after a break
        let second = md(&format!("<p>first<br>{}</p>", html_of(text)));
        assert_eq!(read_back(&second), format!("first\n{text}"), "{second}");
        assert_eq!(finds_syntax(&second), None, "{text}: {second}");
    }
    // a heading and a table cell
    assert_eq!(md("<h2>[[a]] | b</h2>"), "## \\[\\[a\\]\\] | b");
    assert_eq!(md("<table><tr><td>a | b</td><td><code>x|y</code></td></tr></table>"), "| a \\| b | `x\\|y` |\n| --- | --- |");
    // a number before a dot at the start of a line only when a space follows
    assert_eq!(md("<p>1. a</p>"), "1\\. a");
    assert_eq!(md("<p>1.5</p>"), "1.5");
    // a `!` before a link is an image, so it is escaped there only
    assert_eq!(md("<p>NEW!<a href=\"https://e.org\">x</a></p>"), "NEW\\![x](https://e.org)");
    assert_eq!(md("<p>NEW! <a href=\"https://e.org\">x</a></p>"), "NEW! [x](https://e.org)");
}

// spec: CLIP-047
#[test]
fn clip_047_a_card_with_an_unsaved_image_is_a_link_with_its_words() {
    // the card of #857, with the sink of the importer for a picture that stays a link
    let sink = &mut |src: &str, alt: &str, _: &str, _: Option<(u32, u32)>| format!("[{alt}]({src})");
    let card = "<a href=\"https://e.org/guide\"><img src=\"https://e.org/s.jpg\" alt=\"Shaman Guide\"><span>Shaman Guide</span></a>";
    let out = to_markdown(card, sink);
    assert_eq!(out, "[Shaman Guide](https://e.org/guide)");
    assert!(!out.contains("[["), "{out}");
    // no words: the alt text, then `image`
    assert_eq!(to_markdown("<a href=\"https://e.org/g\"><img src=\"https://e.org/s.jpg\" alt=\"Only alt\"></a>", sink), "[Only alt](https://e.org/g)");
    assert_eq!(to_markdown("<a href=\"https://e.org/g\"><img src=\"https://e.org/s.jpg\"></a>", sink), "[image](https://e.org/g)");
    // a link with a bad address keeps the words only
    assert_eq!(to_markdown("<a href=\"javascript:x\"><img src=\"https://e.org/s.jpg\" alt=\"A\">Words</a>", sink), "Words");
    // a saved picture inside a link keeps working
    let saved = &mut |_: &str, alt: &str, _: &str, _: Option<(u32, u32)>| format!("![[z_media/p.png|{alt}]]");
    assert_eq!(to_markdown(card, saved), "[![[z_media/p.png|Shaman Guide]]Shaman Guide](https://e.org/guide)");
    // a picture outside a link is unchanged, and a `!` before it stays as it is
    assert_eq!(to_markdown("<p>Wow!<img src=\"https://e.org/s.jpg\" alt=\"A\"></p>", sink), "Wow\\![A](https://e.org/s.jpg)");
}

// spec: CLIP-038
#[test]
fn clip_038_a_br_marker_never_reaches_the_note_from_any_element() {
    let pages = [
        "<p>x <a href=\"https://e.org\">a<br>b</a> y</p>",
        "<a href=\"https://e.org\">a<br>b</a>",
        "<ul><li>a<br>b</li><li><strong>c<br>d</strong></li></ul>",
        "<ol><li>a<br><br>b<br></li></ol>",
        "<blockquote>a<br>b</blockquote><blockquote><p>c<br>d</p></blockquote>",
        "<figure><figcaption>a<br>b</figcaption></figure>",
        "<table><tr><th>h<br>1</th><td>a<br>b</td><td><a href=\"https://e.org\">l<br>m</a></td></tr></table>",
        "<h2>a<br>b</h2><h3><em>c<br>d</em></h3>",
        "<p><strong>a<br>b</strong> <em><del>c<br>d</del></em> <code>e<br>f</code></p>",
        "<pre>a<br>b</pre>",
        "<video title=\"a\" src=\"https://e.org/v.mp4\">a<br>b</video>",
        "a<br>b<br>",
        "<br><br>",
    ];
    for html in pages {
        let out = md(html);
        assert!(!out.chars().any(|c| c.is_control() && c != '\n'), "{html}: {out:?}");
    }
    // a stray marker in the page's own text is dropped, not kept
    let out = md("<p>a\u{1}b\u{1}c</p>");
    assert!(!out.chars().any(|c| c.is_control() && c != '\n'), "{out:?}");
}

// spec: CLIP-082
#[test]
fn clip_082_the_drawn_size_of_a_picture_is_two_whole_numbers_in_range_or_it_is_dropped() {
    let size_of = |attrs: &str| {
        let mut seen: Vec<Option<(u32, u32)>> = Vec::new();
        to_markdown(&format!("<p><img src=\"https://e.org/a.png\" {attrs}></p>"), &mut |_, _, _, size| {
            seen.push(size);
            String::new()
        });
        assert_eq!(seen.len(), 1, "{attrs}");
        seen[0]
    };
    assert_eq!(size_of("width=\"18\" height=\"18\""), Some((18, 18)));
    assert_eq!(size_of("height=\"20\" width=\"640\""), Some((640, 20)));
    assert_eq!(size_of("width=\"16384\" height=\"1\""), Some((16384, 1)));
    // hostile input: no sign, unit, fraction, exponent, space, zero, out of range, empty, or only one of the two
    for bad in [
        "width=\"-18\" height=\"18\"",
        "width=\"+18\" height=\"18\"",
        "width=\"18px\" height=\"18\"",
        "width=\"1.5\" height=\"18\"",
        "width=\"1e1\" height=\"18\"",
        "width=\" 18\" height=\"18\"",
        "width=\"0\" height=\"18\"",
        "width=\"18\" height=\"0\"",
        "width=\"16385\" height=\"18\"",
        "width=\"99999999999\" height=\"18\"",
        "width=\"\" height=\"18\"",
        "width=\"18\"",
        "height=\"18\"",
        "width=\"0x12\" height=\"18\"",
        "",
    ] {
        assert_eq!(size_of(bad), None, "{bad}");
    }
    // only a picture has a size
    let mut seen = Vec::new();
    to_markdown("<p><a href=\"https://e.org\" width=\"5\" height=\"5\">x</a><img src=\"https://e.org/b.png\" width=\"9\" height=\"9\"></p>", &mut |_, _, _, size| {
        seen.push(size);
        String::new()
    });
    assert_eq!(seen, [Some((9, 9))]);
}

// spec: CLIP-084
#[test]
fn clip_084_a_details_is_a_collapsible_callout_with_its_summary_as_the_title_and_its_content_inside() {
    assert_eq!(md("<details><summary>Weapon DPS Scaling</summary><p>First.</p><p>Second <strong>b</strong>.</p></details>"), "> [!note]- Weapon DPS Scaling\n> First.\n>\n> Second **b**.");
    // a list and a nested fold inside
    assert_eq!(md("<details><summary>Q?</summary><ul><li>a</li><li>b</li></ul><details><summary>Inner</summary><p>deep</p></details></details>"), "> [!note]- Q?\n> - a\n> - b\n>\n> > [!note]- Inner\n> > deep");
    // no summary: the title is "Details"; no content: only the title; nothing at all: nothing
    assert_eq!(md("<details><p>Only content</p></details>"), "> [!note]- Details\n> Only content");
    assert_eq!(md("<details><summary>Only title</summary></details>"), "> [!note]- Only title");
    assert_eq!(md("<p>a</p><details></details><p>b</p>"), "a\n\nb");
    // the title is one escaped line, never a second line or syntax of its own
    assert_eq!(md("<details><summary>[[x]]<br>two *a*</summary><p>c</p></details>"), "> [!note]- \\[\\[x\\]\\] two \\*a\\*\n> c");
    // between other blocks, and in a list item
    assert_eq!(md("<p>before</p><details><summary>S</summary>text</details><p>after</p>"), "before\n\n> [!note]- S\n> text\n\nafter");
    assert_eq!(md("<ul><li><details><summary>S</summary><p>t</p></details></li></ul>"), "- > [!note]- S\n  > t");
}

// spec: CLIP-085
#[test]
fn clip_085_an_aside_is_a_callout_of_its_kind_with_its_title_and_content() {
    assert_eq!(md("<aside title=\"warning\"><summary>Release Disclaimer</summary><p>Not final.</p></aside>"), "> [!warning] Release Disclaimer\n> Not final.");
    assert_eq!(md("<aside title=\"note\"><summary>Tip</summary>Use it.</aside>"), "> [!note] Tip\n> Use it.");
    // an unknown kind (hostile or not) is a note; a box without a title has only the mark
    assert_eq!(md("<aside title=\"danger\"><p>x</p></aside>"), "> [!note]\n> x");
    assert_eq!(md("<aside><p>x</p></aside>"), "> [!note]\n> x");
    assert_eq!(md("<aside title=\"WARNING\"><p>x</p></aside>"), "> [!note]\n> x", "the kind is exactly `warning`");
    // no title and no content: nothing; a title alone is kept
    assert_eq!(md("<aside title=\"warning\"></aside>"), "");
    assert_eq!(md("<aside title=\"warning\"><summary>Only</summary></aside>"), "> [!warning] Only");
    // a box in a quote and a box with a list
    assert_eq!(md("<blockquote><aside><summary>T</summary><ul><li>a</li></ul></aside></blockquote>"), "> > [!note] T\n> > - a");
    // the page cannot start syntax of its own through the title or the content
    assert_eq!(md("<aside title=\"warning\"><summary># not a heading</summary><p>- not a list</p></aside>"), "> [!warning] # not a heading\n> \\- not a list");
}
