//! Paste as Markdown (CLIP-056): the converter of the clips on the HTML of a clipboard.

use super::paste::paste_markdown;
use test_dir::TestDir;

const NOW: i64 = 1_790_000_000;

fn png_data_url(seed: u8) -> String {
    let mut out = Vec::new();
    image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(4, 4, image::Rgb([seed, 9, 9]))).write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
    format!("data:image/png;base64,{}", crate::mail::imap_client::base64_encode(&out))
}

// spec: CLIP-056
#[test]
fn clip_056_the_html_of_the_clipboard_becomes_markdown_through_the_allowlist_of_the_clips() {
    let vault = TestDir::new("clip-paste-text");
    let html = "<h2>Title</h2><p>a <strong>b</strong> <a href=\"https://e.org/p\">link</a> <a href=\"javascript:x\">bad</a></p><script>alert(1)</script>\
                <ul><li>one</li><li>two</li></ul><img src=\"https://e.org/i.png\" alt=\"remote\"><p onclick=\"x()\">[[not a link]] *plain*</p>";
    let md = paste_markdown(html, vault.path(), NOW).unwrap();
    assert_eq!(md, "## Title\n\na **b** [link](https://e.org/p) bad\n\n- one\n- two\n\n[remote](https://e.org/i.png)\n\n\\[\\[not a link\\]\\] \\*plain\\*");
    // nothing but the text: no file was made, nothing was fetched
    assert_eq!(std::fs::read_dir(vault.path()).unwrap().count(), 0);
    // no HTML at all gives nothing to insert
    assert_eq!(paste_markdown("", vault.path(), NOW).unwrap(), "");
}

// spec: CLIP-056, CLIP-040, CLIP-046, CLIP-047
#[test]
fn clip_056_a_data_picture_is_kept_by_the_rules_of_the_clips_and_every_other_picture_stays_a_link() {
    let vault = TestDir::new("clip-paste-images");
    let data = png_data_url(4);
    let svg = format!("data:image/svg+xml;base64,{}", crate::mail::imap_client::base64_encode(b"<svg><script>1</script></svg>"));
    let html = format!("<p><img src=\"{data}\" alt=\"inline pic\"> <img src=\"{svg}\" alt=\"vector\"> <img src=\"https://e.org/x.png\" alt=\"far\"></p>");
    let md = paste_markdown(&html, vault.path(), NOW).unwrap();
    let embeds: Vec<&str> = md.split("![[").skip(1).collect();
    assert_eq!(embeds.len(), 1, "{md}");
    let target = embeds[0].split("|inline pic]]").next().unwrap();
    assert!(target.starts_with("z_media/") && target.ends_with(".png"), "{md}");
    assert!(std::fs::read(vault.path().join(target)).unwrap().starts_with(b"\x89PNG"), "the picture is a file of the vault");
    assert!(md.contains("vector") && !md.contains("<svg") && md.contains("[far](https://e.org/x.png)"), "{md}");
    // the same picture twice is one file (CLIP-046)
    paste_markdown(&html, vault.path(), NOW).unwrap();
    assert_eq!(std::fs::read_dir(vault.path().join(target).parent().unwrap()).unwrap().count(), 1);
}

fn files_below(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            out.extend(files_below(&p));
        } else {
            out.push(p);
        }
    }
    out
}

// spec: CLIP-056
#[test]
fn clip_056_html_from_a_browser_with_its_wrapper_and_fragment_markers_becomes_markdown() {
    let vault = TestDir::new("clip-paste-browser");
    let html = "<html><body><!--StartFragment--><h2>Title</h2><p>Some <strong>bold</strong> and <a href=\"https://example.org/x\">a link</a>.</p><ul><li>one</li><li>two</li></ul><!--EndFragment--></body></html>";
    let md = paste_markdown(html, vault.path(), NOW).unwrap();
    assert_eq!(md, "## Title\n\nSome **bold** and [a link](https://example.org/x).\n\n- one\n- two");
    assert!(files_below(vault.path()).is_empty(), "no picture, no file");
}

// spec: CLIP-056, CLIP-038
#[test]
fn clip_056_what_the_allowlist_strips_never_reaches_the_note() {
    let vault = TestDir::new("clip-paste-hostile");
    let html = "<p onclick=\"steal()\" style=\"x\">Hi<script>alert(1)</script><style>p{}</style></p><iframe src=\"https://evil.example/\"></iframe>\
                <a href=\"javascript:alert(1)\">bad</a><p>[[Secret note]] ![[z_media/x.png]] <strong>x</strong></p>";
    let md = paste_markdown(html, vault.path(), NOW).unwrap();
    for gone in ["alert", "steal", "iframe", "evil.example", "javascript:", "onclick", "p{}"] {
        assert!(!md.contains(gone), "{gone} in {md}");
    }
    // a page cannot write a wiki link or an embed of its own
    assert!(!md.contains("[[") && !md.contains("![["), "{md}");
    assert!(md.contains("Hi") && md.contains("**x**"), "{md}");
    assert!(files_below(vault.path()).is_empty());
}

// spec: CLIP-056
#[test]
fn clip_056_html_with_nothing_the_allowlist_keeps_gives_nothing_to_insert() {
    let vault = TestDir::new("clip-paste-nothing");
    assert_eq!(paste_markdown("<script>x()</script><style>a{}</style>", vault.path(), NOW).unwrap(), "");
    assert!(files_below(vault.path()).is_empty());
}

// spec: CLIP-056, CLIP-046
#[test]
fn clip_056_a_data_picture_is_a_file_named_by_its_hash() {
    let (a, b) = (TestDir::new("clip-paste-hash-a"), TestDir::new("clip-paste-hash-b"));
    let html = |seed| format!("<p><img src=\"{}\" alt=\"A cat\"></p>", png_data_url(seed));
    let name_of = |vault: &TestDir, html: &str| {
        let md = paste_markdown(html, vault.path(), NOW).unwrap();
        let rel = md.strip_prefix("![[").and_then(|m| m.strip_suffix("|A cat]]")).unwrap_or_else(|| panic!("{md}")).to_string();
        assert!(vault.path().join(&rel).is_file(), "{rel}");
        rel
    };
    // the same bytes get the same name in any vault; other bytes another
    let (one, again, other) = (name_of(&a, &html(1)), name_of(&b, &html(1)), name_of(&a, &html(2)));
    assert_eq!(one, again);
    assert_ne!(one, other);
    assert_eq!(files_below(a.path()).len(), 2);
}

// spec: CLIP-056, CLIP-040
#[test]
fn clip_056_a_data_picture_that_fails_a_check_is_skipped_alone() {
    let vault = TestDir::new("clip-paste-badimg");
    let html = format!(
        "<p><img src=\"data:image/svg+xml;base64,{}\" alt=\"Vector\"><img src=\"data:image/png;base64,AAAA\" alt=\"Broken\"><img src=\"data:image/png,notbase64\" alt=\"Plain\"><img src=\"{}\" alt=\"Good\"></p>",
        crate::mail::imap_client::base64_encode(b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>"),
        png_data_url(2)
    );
    let md = paste_markdown(&html, vault.path(), NOW).unwrap();
    assert!(md.contains("![[z_media/") && md.contains("|Good]]"), "{md}");
    for alt in ["Vector", "Broken", "Plain"] {
        assert!(md.contains(alt), "{alt} in {md}");
    }
    // no file but the good one, and no base64 text in the note
    assert_eq!(files_below(vault.path()).len(), 1);
    assert!(!md.contains("base64"), "{md}");
}
