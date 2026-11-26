//! Formula SVGs (EDIT-145, EDIT-146): what is written, what is read back, and the cache.

use super::svg::{cached, embedded, embeds_of, is_svg_target, read, read_file, reads_of, with_source, write, Scope, NAMESPACE};
use crate::markdown::find_links;
use std::path::PathBuf;

fn svg(tex: &str, display: bool) -> String {
    String::from_utf8(write(tex, display, "Notes/Thesis.md").unwrap()).unwrap()
}

fn tmp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("shale-svg-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

// spec: EDIT-145
#[test]
fn edit_145_a_fraction_is_paths_and_a_rect_with_the_tex_in_the_title_and_the_metadata() {
    let s = svg(r"\frac{a}{b}", true);
    assert!(s.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\""), "{s}");
    assert!(s.matches("<path d=\"M").count() >= 2, "a and b are outlines: {s}");
    assert_eq!(s.matches("<rect ").count(), 1, "the fraction bar is one rect: {s}");
    assert!(!s.contains("<text") && !s.contains("font-family"), "no font is needed");
    assert!(s.contains("<title>\\frac{a}{b}</title>"));
    assert!(s.contains(&format!("<shale:math xmlns:shale=\"{NAMESPACE}\" version=\"1\" display=\"true\" descent=\"")));
    assert!(s.contains("source=\"Notes/Thesis.md\"><![CDATA[\\frac{a}{b}]]></shale:math>"));
    assert!(s.contains("viewBox=\"0 0 "), "{s}");
    // the picture is 16 px per em: the fraction is higher than one em and not as high as five
    let h: f32 = s.split("height=\"").nth(1).unwrap().split('"').next().unwrap().parse().unwrap();
    assert!((16.0..80.0).contains(&h), "{h}");
}

// spec: EDIT-145
#[test]
fn edit_145_the_ink_is_black_and_light_in_a_dark_colour_scheme() {
    let s = svg("x^2", false);
    assert!(s.contains("<style>.f{fill:#000000}@media (prefers-color-scheme: dark){.f{fill:#e6e6e6}}</style>"), "{s}");
    assert!(s.contains("<g class=\"f\" fill=\"#000000\">"), "{s}");
}

// spec: EDIT-145
#[test]
fn edit_145_the_same_input_gives_the_same_bytes_and_other_input_other_bytes() {
    let a = write(r"\sum_{i=1}^n i", true, "a.md").unwrap();
    assert_eq!(a, write(r"\sum_{i=1}^n i", true, "a.md").unwrap());
    assert_ne!(a, write(r"\sum_{i=1}^n i", false, "a.md").unwrap(), "the display flag is in it");
    assert_ne!(a, write(r"\sum_{i=1}^n i", true, "b.md").unwrap(), "so is the source");
    assert_ne!(a, write(r"\sum_{i=1}^n j", true, "a.md").unwrap());
}

// spec: EDIT-145
#[test]
fn edit_145_what_is_written_is_read_back_whatever_the_tex_holds() {
    for tex in [r"E = mc^2", r"\text{a < b > c \% 'q'}", "a +\n b", r"x \text{ ]]> } y", r"\text{ü ß é ]]>]]> }", "  x  "] {
        for display in [false, true] {
            let bytes = write(tex, display, "dir/Ünï & <note>.md").unwrap();
            let f = read(&bytes).unwrap_or_else(|| panic!("{tex:?} is not read back"));
            assert_eq!(f.tex, tex.trim(), "{tex:?}");
            assert_eq!(f.display, display);
            assert_eq!(f.source, "dir/Ünï & <note>.md");
        }
    }
}

// spec: EDIT-145
#[test]
fn edit_145_a_cdata_end_in_the_tex_is_split_across_two_sections() {
    let s = svg(r"\text{a]]>b}", false);
    assert!(s.contains("<![CDATA[\\text{a]]]]><![CDATA[>b}]]>"), "{s}");
}

// spec: EDIT-145
#[test]
fn edit_145_the_descent_is_the_depth_below_the_baseline_in_em() {
    let deep = read(&write(r"\frac{a}{b}", true, "").unwrap()).unwrap();
    let flat = read(&write("x", false, "").unwrap()).unwrap();
    assert!(deep.descent > flat.descent && flat.descent > 0.0, "{} {}", deep.descent, flat.descent);
    assert!(deep.descent < 2.0, "in em, not in px: {}", deep.descent);
    let text = svg(r"\frac{a}{b}", true);
    let written: f32 = text.split("descent=\"").nth(1).unwrap().split('"').next().unwrap().parse().unwrap();
    assert!((written - deep.descent).abs() < 1e-6, "{written}");
}

// spec: EDIT-145
#[test]
fn edit_145_a_formula_that_does_not_typeset_is_not_written() {
    for bad in [r"\unknowncommand", r"\frac{a}{", r"\left( x", ""] {
        let e = write(bad, false, "a.md").unwrap_err();
        assert!(!e.is_empty(), "{bad:?}");
    }
    assert!(write("x + \u{25a1}", false, "a.md").unwrap_err().contains("placeholder"), "the builder's placeholder is no formula");
    assert!(write("x\u{1}y", false, "a.md").unwrap_err().contains("U+0001"));
    assert!(write("x", false, "a\u{0}.md").is_err());
}

// spec: EDIT-145
#[test]
fn edit_145_only_an_svg_with_shale_math_of_version_1_is_a_formula_svg() {
    let plain = br#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><rect width="10" height="10"/></svg>"#;
    assert_eq!(read(plain), None);
    let other = |v: &str, ns: &str| format!("<svg xmlns=\"http://www.w3.org/2000/svg\"><metadata><shale:math xmlns:shale=\"{ns}\" version=\"{v}\" display=\"false\" descent=\"0.2\" source=\"a.md\">x</shale:math></metadata></svg>");
    assert!(read(other("1", NAMESPACE).as_bytes()).is_some());
    assert_eq!(read(other("2", NAMESPACE).as_bytes()), None, "another version");
    assert_eq!(read(other("1", "urn:other").as_bytes()), None, "another namespace");
    assert_eq!(read(b"not xml at all"), None);
    assert_eq!(read(&[0xff, 0xfe, 0x00]), None);
    assert_eq!(read(b"<html><shale:math xmlns:shale=\"urn:shale:formula:1\" version=\"1\">x</shale:math></html>"), None, "not an svg");
    // a hand-made file with the bare minimum
    let f = read(b"<svg xmlns=\"http://www.w3.org/2000/svg\"><metadata><shale:math xmlns:shale=\"urn:shale:formula:1\" version=\"1\"> y </shale:math></metadata></svg>").unwrap();
    assert_eq!((f.tex.as_str(), f.display, f.descent, f.source.as_str()), ("y", false, 0.0, ""));
    // a file nested too deeply is refused, not a stack overflow
    let deep = format!("<svg xmlns=\"http://www.w3.org/2000/svg\">{}{}</svg>", "<g>".repeat(5000), "</g>".repeat(5000));
    assert_eq!(read(deep.as_bytes()), None);
}

// spec: EDIT-146
#[test]
fn edit_146_the_cache_reads_a_file_once_and_again_when_it_changed() {
    let dir = tmp("cache");
    let path = dir.join("f.svg");
    std::fs::write(&path, write("a^2", false, "n.md").unwrap()).unwrap();
    let first = cached(&path).unwrap();
    assert_eq!(first.tex, "a^2");
    for _ in 0..5 {
        assert_eq!(cached(&path).unwrap().tex, "a^2");
    }
    assert_eq!(reads_of(&path), 1, "five more frames read nothing");
    // another formula in the file: its length (and time) differ
    std::fs::write(&path, write(r"\frac{a^2}{b}", true, "n.md").unwrap()).unwrap();
    assert_eq!(cached(&path).unwrap().tex, r"\frac{a^2}{b}");
    assert_eq!(reads_of(&path), 2);
    // a file that is no formula SVG, or that is gone
    std::fs::write(&path, b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>").unwrap();
    assert_eq!(cached(&path), None);
    std::fs::remove_file(&path).unwrap();
    assert_eq!(cached(&path), None);
    assert_eq!(cached(&dir.join("never.svg")), None);
    let _ = std::fs::remove_dir_all(&dir);
}

// spec: EDIT-146
#[test]
fn edit_146_tex_that_does_not_typeset_is_no_formula_for_the_cache() {
    let dir = tmp("cache-bad");
    let path = dir.join("bad.svg");
    std::fs::write(&path, "<svg xmlns=\"http://www.w3.org/2000/svg\"><metadata><shale:math xmlns:shale=\"urn:shale:formula:1\" version=\"1\">\\nope{</shale:math></metadata></svg>").unwrap();
    assert_eq!(cached(&path), None);
    let _ = std::fs::remove_dir_all(&dir);
}

// spec: EDIT-146
#[test]
fn edit_146_the_scope_names_the_formula_svgs_by_target_and_gives_back_the_one_before() {
    let dir = tmp("scope");
    std::fs::write(dir.join("f.svg"), write("x^2", false, "n.md").unwrap()).unwrap();
    std::fs::write(dir.join("p.svg"), "<svg xmlns=\"http://www.w3.org/2000/svg\"/>").unwrap();
    let text = "a ![[f.svg]] b ![[p.svg]] c ![[F.SVG]] d [[f.svg]] e ![[x.png]] ![[gone.svg]]";
    let links: Vec<_> = find_links(text).into_iter().map(|l| (l, true)).collect();
    let embeds = embeds_of(&links, |t| Some(dir.join(t.to_lowercase())));
    let mut keys: Vec<_> = embeds.keys().cloned().collect();
    keys.sort();
    assert_eq!(keys, ["F.SVG", "f.svg"], "plain svgs, links, other files and missing files are not named");
    assert!(embedded("f.svg").is_none());
    {
        let _outer = Scope::set(embeds);
        assert_eq!(embedded("f.svg").unwrap().tex, "x^2");
        {
            let _inner = Scope::set(Default::default());
            assert!(embedded("f.svg").is_none());
        }
        assert!(embedded("f.svg").is_some(), "the outer scope is back");
    }
    assert!(embedded("f.svg").is_none());
    assert!(is_svg_target("a/b.SVG") && is_svg_target("é.svg") && !is_svg_target("a.png") && !is_svg_target(".svg") && !is_svg_target("svg"));
    let _ = std::fs::remove_dir_all(&dir);
}

// spec: NAV-075
#[test]
fn nav_075_read_file_reads_a_formula_svg_and_leaves_every_other_file_unparsed() {
    let d = tmp("read-file");
    std::fs::write(d.join("f.svg"), write(r"\alpha", true, "N.md").unwrap()).unwrap();
    std::fs::write(d.join("pic.svg"), "<svg xmlns=\"http://www.w3.org/2000/svg\"><text>x</text></svg>").unwrap();
    std::fs::write(d.join("broken.svg"), format!("<svg {NAMESPACE}")).unwrap();
    let f = read_file(&d.join("f.svg")).unwrap();
    assert_eq!((f.tex.as_str(), f.display), (r"\alpha", true));
    assert!(read_file(&d.join("pic.svg")).is_none(), "no namespace: no formula SVG");
    assert!(read_file(&d.join("broken.svg")).is_none(), "the namespace without a formula");
    assert!(read_file(&d.join("missing.svg")).is_none());
    let _ = std::fs::remove_dir_all(&d);
}

// spec: VAULT-049
#[test]
fn vault_049_with_source_changes_only_the_source_attribute_and_escapes_it() {
    let bytes = write(r"\frac{a}{b}", true, "Notes/Thesis.md").unwrap();
    let out = with_source(&bytes, "A&B \"x\"/<y>.md").unwrap();
    let (a, b) = (read(&bytes).unwrap(), read(&out).unwrap());
    assert_eq!(b.source, "A&B \"x\"/<y>.md");
    assert_eq!((a.tex, a.display, a.descent), (b.tex, b.display, b.descent));
    let (a, b) = (String::from_utf8(bytes).unwrap(), String::from_utf8(out).unwrap());
    assert_eq!(a.replace("source=\"Notes/Thesis.md\"", "source=\"A&amp;B &quot;x&quot;/&lt;y&gt;.md\""), b, "every other byte is the same");
    // an SVG that is no formula, or has no source attribute, is not changed
    assert!(with_source(b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>", "x.md").is_none());
    let none = "<svg xmlns=\"http://www.w3.org/2000/svg\"><metadata><shale:math xmlns:shale=\"urn:shale:formula:1\" version=\"1\">x</shale:math></metadata></svg>";
    assert!(with_source(none.as_bytes(), "x.md").is_none());
}
