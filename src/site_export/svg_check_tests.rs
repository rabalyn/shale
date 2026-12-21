//! The SVG check and the list of copyable extensions (SITE-096, SEC-039, SEC-093).

use super::body::site_refusal;
use super::test_support::{page, Fixture};
use crate::media::outside::Library;
use crate::publish_rules::files::active_content;
use crate::publish_rules::svg_check::refusal;
use test_dir::TestDir;

fn svg(inner: &str) -> Vec<u8> {
    format!("<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" width=\"2\" height=\"2\">{inner}</svg>").into_bytes()
}

// spec: SITE-096, SEC-093, SEC-039
#[test]
fn sec_093_a_plain_svg_passes_and_every_class_of_script_in_one_is_refused() {
    let ok = [
        "<rect width=\"1\" height=\"1\" fill=\"red\"/>",
        "<defs><linearGradient id=\"g\"/></defs><rect fill=\"url(#g)\" style=\"fill:url(#g)\"/>",
        "<style>.a{fill:url(#g)}</style><use xlink:href=\"#g\"/><image href=\"https://example.com/a.png\"/>",
        "<image xlink:href=\"data:image/png;base64,AAAA\"/>",
        "<title>onload=</title><text>javascript:alert(1) &lt;script&gt;</text>",
    ];
    for inner in ok {
        assert_eq!(refusal(&svg(inner)), None, "{inner}");
    }
    let bad = [
        "<script>alert(1)</script>",
        "<s:script xmlns:s=\"http://www.w3.org/2000/svg\">alert(1)</s:script>",
        "<x:script xmlns:x=\"urn:other\">alert(1)</x:script>",
        "<foreignObject><p xmlns=\"http://www.w3.org/1999/xhtml\">x</p></foreignObject>",
        "<iframe/>",
        "<embed/>",
        "<object/>",
        "<handler>alert(1)</handler>",
        "<listener/>",
        "<rect onload=\"x()\"/>",
        "<rect ONCLICK=\"x()\"/>",
        "<rect ev:onclick=\"x()\" xmlns:ev=\"http://www.w3.org/2001/xml-events\"/>",
        "<a href=\"javascript:alert(1)\"><rect/></a>",
        "<a xlink:href=\"&#106;avascript:alert(1)\"><rect/></a>",
        "<a href=\"jav&#9;ascript:alert(1)\"><rect/></a>",
        "<a href=\"data:text/html,x\"><rect/></a>",
        "<image href=\"data:image/svg+xml;base64,AAAA\"/>",
        "<image href=\"file:///etc/passwd\"/>",
        "<a href=\"x.svg\"><rect/></a>",
        "<a><animate attributeName=\"href\" to=\"javascript:alert(1)\"/><rect/></a>",
        "<a><set attributeName=\"xlink:href\" to=\"javascript:alert(1)\"/><rect/></a>",
        "<style>@import url(https://example.com/a.css);</style>",
        "<style>.a{background:url(https://example.com/a.png)}</style>",
        "<style>@im\\70ort 'x.css';</style>",
        "<rect style=\"fill:url(http://example.com/x)\"/>",
    ];
    for inner in bad {
        assert!(refusal(&svg(inner)).is_some(), "{inner}");
    }
}

// spec: SITE-096, SEC-093
#[test]
fn sec_093_an_svg_that_is_not_utf_8_or_not_an_svg_or_names_a_stylesheet_is_refused() {
    let plain = svg("<rect/>");
    assert_eq!(refusal(&plain), None);
    // a UTF-8 byte order mark is fine, any other is not
    assert_eq!(refusal(&[b"\xEF\xBB\xBF".as_slice(), plain.as_slice()].concat()), None);
    let text = String::from_utf8(plain.clone()).unwrap();
    let utf16: Vec<u8> = [0xFF, 0xFE].into_iter().chain(text.encode_utf16().flat_map(|u| u.to_le_bytes())).collect();
    assert!(refusal(&utf16).is_some(), "UTF-16 with a byte order mark");
    let nul: Vec<u8> = [plain.as_slice(), b"\0"].concat();
    assert!(refusal(&nul).is_some(), "a NUL");
    assert!(refusal(b"<svg xmlns=\"http://www.w3.org/2000/svg\"><rect").is_some(), "not well formed");
    assert!(refusal(b"<html xmlns=\"http://www.w3.org/1999/xhtml\"><body/></html>").is_some(), "a page in an .svg file");
    assert!(refusal(b"<svg><rect/></svg>").is_some(), "no SVG namespace");
    let pi = format!("<?xml-stylesheet href=\"x.css\"?>{text}");
    assert!(refusal(pi.as_bytes()).is_some(), "a processing instruction");
    assert!(refusal(b"<!DOCTYPE svg [<!ENTITY a \"b\">]><svg xmlns=\"http://www.w3.org/2000/svg\"/>").is_some(), "a DTD cannot be checked");
}

// spec: SITE-096, SEC-093
#[test]
fn sec_093_a_formula_svg_is_checked_like_any_other_and_one_that_shale_wrote_passes() {
    let drawn = crate::math::svg::write("x^2+1", false, "N.md").unwrap();
    assert_eq!(refusal(&drawn), None, "a formula SVG that Shale drew");
    let disguised = String::from_utf8(drawn).unwrap().replace("</svg>", "<script>alert(1)</script></svg>");
    assert!(crate::math::svg::read(disguised.as_bytes()).is_some(), "it still reads as a formula");
    assert!(refusal(disguised.as_bytes()).is_some(), "a formula SVG with a script is refused");
    let dir = TestDir::new("svg-formula");
    let path = dir.join("f.svg");
    std::fs::write(&path, disguised).unwrap();
    assert!(active_content(&path).is_some(), "active_content has no exception for a formula");
}

// spec: SITE-096, SEC-093
#[test]
fn sec_093_only_pictures_sounds_videos_pdfs_and_plain_documents_are_copyable() {
    let dir = TestDir::new("svg-ext");
    let check = |name: &str, bytes: &[u8]| {
        let p = dir.join(name);
        std::fs::write(&p, bytes).unwrap();
        site_refusal(&p).is_some()
    };
    for name in ["a.png", "a.JPG", "a.jpeg", "a.gif", "a.webp", "a.avif", "a.bmp", "a.ico", "a.mp3", "a.flac", "a.mp4", "a.webm", "a.pdf", "a.txt", "a.md", "a.csv", "a.odt", "a.docx", "a.xlsx", "a.pptx"] {
        assert!(!check(name, b"data"), "{name} is copied");
    }
    assert!(!check("ok.svg", &svg("<rect/>")), "a plain SVG is copied");
    for name in ["a.js", "a.mjs", "a.cjs", "a.wasm", "a.html", "a.htm", "a.xhtml", "a.xml", "a.xsl", "a.xslt", "a.svgz", "a.swf", "a.jar", "a.JS", "noext", "a.exe", "a.bin"] {
        assert!(check(name, b"data"), "{name} is refused");
    }
    assert!(check("bad.svg", &svg("<script/>")), "an SVG with a script is refused");
}

// spec: SEC-039, SITE-047, SEC-093
#[test]
fn sec_093_the_theme_policy_allows_no_object_and_no_template_writes_one() {
    let files = super::theme::files("T", None);
    let base = &files.iter().find(|(p, _)| p.ends_with("layouts/_default/baseof.html")).expect("the base layout").1;
    assert!(base.contains("object-src 'none'") && !base.contains("object-src 'self'"), "{base}");
    assert!(base.contains("script-src 'self' 'wasm-unsafe-eval'") && base.contains("frame-src 'none'"), "{base}");
    for (path, text) in files.iter().filter(|(p, _)| p.contains("/layouts/")) {
        assert!(!text.contains("<object") && !text.contains("<embed") && !text.contains("<iframe"), "{path} writes a plug-in or frame");
    }
}

// spec: SITE-096, SEC-093
#[test]
fn sec_093_a_linked_script_or_xml_file_is_not_copied_and_a_picture_or_document_is() {
    let f = Fixture::with("s093", "\"all_notes\": true", &[("N.md", "[a](evil.js) [b](evil.mjs) [c](x.xml) [d](x.xsl) [e](m.wasm) [f](z.svgz) ![[pic.png]] [g](data.csv)\n")]);
    for n in ["evil.js", "evil.mjs", "x.xml", "x.xsl", "m.wasm", "z.svgz"] {
        f.file(n, "data");
    }
    f.file("data.csv", "a,b");
    f.bytes("pic.png", b"png");
    let e = f.export();
    let mut names: Vec<&str> = e.media.iter().map(|m| m.rsplit('/').next().unwrap()).collect();
    names.sort_unstable();
    assert_eq!(names, ["data.csv", "pic.png"], "{:?}", e.media);
    assert_eq!(e.warnings.len(), 6, "{:?}", e.warnings);
    assert!(e.warnings.iter().all(|w| w.contains("is not published")), "{:?}", e.warnings);
    let b = page(&e, "n.md");
    assert!(!b.contains("/media/files/evil.js"), "a refused file is only its text: {b}");
}

// spec: SITE-096, SEC-093, SEC-040, SITE-106
#[test]
fn sec_093_a_picture_from_outside_the_vault_with_script_is_not_copied() {
    let f = Fixture::with("s093o", "\"all_notes\": true, \"outside_media\": true", &[("N.md", "![[@Media/bad.svg]] ![[@Media/ok.png]]\n")]);
    let lib = f.root.join("library");
    std::fs::create_dir_all(&lib).unwrap();
    std::fs::write(lib.join("bad.svg"), "<svg xmlns=\"http://www.w3.org/2000/svg\"><script>alert(1)</script></svg>").unwrap();
    std::fs::write(lib.join("ok.png"), b"png").unwrap();
    let e = f.export_with(&[Library { name: "Media".into(), path: lib }]);
    assert_eq!(e.media.len(), 1, "{:?}", e.media);
    assert!(e.media[0].ends_with("/ok.png"));
    // an SVG is no kind of outside media: no file of it is written or linked, and its embed is the neutral words, never its typed target (SITE-007, SITE-106)
    let b = page(&e, "n.md");
    assert!(b.contains(crate::markdown::export_scope::FILE_NOT_AVAILABLE) && !b.contains("bad.svg"), "{b}");
    assert!(e.warnings.iter().all(|w| !w.contains("ok.png")), "{:?}", e.warnings);
}
