//! The HTML of a clip as Markdown, and its images (CLIP-034 to CLIP-038, CLIP-043 to CLIP-045).

use super::convert::to_markdown;
use super::image::{reencode, Skip, MAX_CLIP};
use super::Image;

fn md(html: &str) -> String {
    to_markdown(html, &mut |src, alt, _| format!("<img {src} {alt}>"))
}

// spec: CLIP-035
#[test]
fn clip_035_the_allowed_elements_become_markdown() {
    let html = "<h1>Title</h1><p>a <strong>b</strong> <em>c</em> <del>d</del><br>e <code>x</code> <a href=\"https://e.org/p\">link</a></p>\
                <ul><li>one</li><li>two<ul><li>deep</li></ul></li></ul><ol><li>first</li><li>second</li></ol>\
                <blockquote><p>quoted</p></blockquote><pre><code>let a = `1`;\nlet b;\n</code></pre><hr>\
                <table><thead><tr><th>A</th><th>B</th></tr></thead><tbody><tr><td>1</td><td>2</td></tr><tr><td>3</td></tr></tbody></table>";
    let expected = "# Title\n\n\
        a **b** *c* ~~d~~\\\ne `x` [link](https://e.org/p)\n\n\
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
    assert_eq!(md("<p>a<p>b <b>c</b> </nope> < 3 <"), "a\n\nb c \\< 3 \\<");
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
    assert!(!out.contains("<b>") && !out.contains("<u>"), "{out}");
    for line in out.lines() {
        let t = line.trim_start();
        assert!(!t.starts_with("---") && !t.starts_with("- ") && !t.starts_with("1.") && !t.starts_with('#') && !t.starts_with("==="), "{line}");
    }
    assert!(out.contains("\\-\\-\\-") || out.starts_with("\\---"), "{out}");
    // a heading's text is escaped too
    assert_eq!(md("<h2>[[a]] | b</h2>"), "## \\[\\[a\\]\\] \\| b");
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
