//! A link or a picture written for the place it stands in (SITE-104, #1462): Markdown in a paragraph, the shortcode of the theme in
//! an HTML block, nothing in a tag or in the text of a script. Nothing here builds a site; `hugo_html_tests.rs` shows the pages.

use super::html_form::{form_at, html_text, img_attrs, Form, Html, Late, Piece};
use crate::markdown::html_raw::analyse;
use serde_json::Value;

/// The JSON a shortcode of the theme carries.
fn decoded(code: &str) -> Value {
    let inner = code.strip_prefix("{{< shale-html \"").and_then(|c| c.strip_suffix("\" >}}")).unwrap_or_else(|| panic!("{code}"));
    assert!(inner.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=')), "one argument that holds no quote, brace or `>`: {inner}");
    serde_json::from_slice(&crate::encoding::base64_decode(inner.as_bytes())).unwrap()
}

fn short(piece: &Piece, tag: Option<&super::html_form::ImgAttrs>) -> Value {
    match piece.html(tag) {
        Html::Short(code) => decoded(&code),
        other => panic!("{other:?}"),
    }
}

// spec: SITE-104
#[test]
fn site_104_a_piece_in_a_paragraph_is_the_markdown_it_always_was() {
    let link = |text: &str, markdown| Piece::Link { dest: "/n/#h".into(), text: text.into(), markdown, mark: String::new() };
    assert_eq!(link("a_b *c*", false).markdown(), "[a\\_b \\*c\\*](/n/#h)", "an alias of a wiki link is text");
    assert_eq!(link("a_b *c*", true).markdown(), "[a_b *c*](/n/#h)", "the label of a Markdown link is Markdown");
    let embed = |parts: &[&str]| Piece::Embed { alt: "Sea at dusk".into(), url: "/media/files/x.png".into(), parts: parts.iter().map(|p| p.to_string()).collect() };
    assert_eq!(embed(&[]).markdown(), "![Sea at dusk](/media/files/x.png)");
    assert_eq!(embed(&["width=300", "height=200"]).markdown(), "![Sea at dusk](/media/files/x.png \"shale:width=300;height=200\")");
    let diagram = Piece::Embed { alt: "a --> b\nb --> c".into(), url: "/media/diagrams/d.svg".into(), parts: vec!["diagram=10x20".into()] };
    assert_eq!(diagram.markdown(), "![a --> b&#10;b --> c](/media/diagrams/d.svg \"shale:diagram=10x20\")", "a line break is a character reference");
    assert_eq!(Piece::Text { text: "a_b".into(), markdown: false }.markdown(), "a\\_b");
    assert_eq!(Piece::Missing { name: "a_b.png".into() }.markdown(), "*(media not available: a\\_b.png)*");
}

// spec: SITE-104
#[test]
fn site_104_a_piece_in_an_html_block_is_one_shortcode_whose_argument_no_text_can_break() {
    let hostile = "\"}} >}} {{< shale-html \"x\" >}} `<script>alert(1)</script>` \\ & ' $";
    let a = short(&Piece::Link { dest: "/n/".into(), text: hostile.into(), markdown: true, mark: String::new() }, None);
    assert_eq!((a["k"].as_str(), a["dest"].as_str(), a["text"].as_str()), (Some("a"), Some("/n/"), Some(hostile)), "the label is plain text, whatever it was");
    let img = short(&Piece::Embed { alt: hostile.into(), url: "/media/files/x.png".into(), parts: vec!["width=300".into(), "player=video".into()] }, None);
    assert_eq!((img["k"].as_str(), img["alt"].as_str(), img["parts"].as_str(), img["dest"].as_str()), (Some("img"), Some(hostile), Some("width=300;player=video"), Some("/media/files/x.png")));
    assert!(img.get("attrs").is_none() && img.get("title").is_none());
    // text of a link that is not written is HTML text, with nothing of Markdown in it
    assert_eq!(Piece::Text { text: "a_b <i> & \"c\" *d*".into(), markdown: true }.html(None), Html::Text("a_b &lt;i&gt; &amp; &quot;c&quot; *d*".into()));
    assert_eq!(Piece::Missing { name: "<b>.png".into() }.html(None), Html::Text("<em>(media not available: &lt;b&gt;.png)</em>".into()));
    assert_eq!(html_text("a&b<c>\"d\""), "a&amp;b&lt;c&gt;&quot;d&quot;");
}

// spec: SITE-104
#[test]
fn site_104_an_img_tag_keeps_what_cannot_run_or_load_anything_and_nothing_else() {
    let tag = "<img src=\"a.png\" alt=\"a &amp; b\" title='A \"title\"' width=\"300px\" height=\"50%\" class=\"x y_z-1\" style=\"float: left; margin: 0 4px\" align=\"LEFT\" \
        onerror=\"alert(1)\" onload=\"x()\" srcset=\"b.png 2x\" sizes=\"100vw\" loading=\"eager\" id=\"i\" data-x=\"y\" hidden>";
    let a = img_attrs(tag);
    assert_eq!(a.alt.as_deref(), Some("a & b"));
    assert_eq!(a.title.as_deref(), Some("A \"title\""));
    assert_eq!((a.width.as_deref(), a.height.as_deref(), a.class.as_deref(), a.align.as_deref()), (Some("300"), Some("50%"), Some("x y_z-1"), Some("left")));
    assert_eq!(a.style.as_deref(), Some("float: left; margin: 0 4px"));
    let piece = Piece::Embed { alt: "from the alias".into(), url: "/media/files/a.png".into(), parts: vec!["width=300".into()] };
    let what = short(&piece, Some(&a));
    assert_eq!(what["alt"], "a & b", "the alt text of the tag, not the alias");
    assert_eq!(what["title"], "A \"title\"");
    let mut kept: Vec<&str> = what["attrs"].as_object().unwrap().keys().map(String::as_str).collect();
    kept.sort_unstable();
    assert_eq!(kept, ["align", "class", "height", "style", "width"]);
    let all = what.to_string();
    for dropped in ["onerror", "onload", "srcset", "sizes", "loading", "data-x", "alert", "b.png", "hidden"] {
        assert!(!all.contains(dropped), "{dropped} is not written: {all}");
    }
}

// spec: SITE-104
#[test]
fn site_104_an_attribute_that_could_load_or_run_something_is_dropped() {
    let attrs = |a: &str| img_attrs(&format!("<img src=\"a.png\" {a}>"));
    assert_eq!(attrs("style=\"background: url(http://e.example/x)\"").style, None, "a function can load");
    assert_eq!(attrs("style=\"width: calc(1px + 2px)\"").style, None);
    assert_eq!(attrs("style=\"a: b\\\" c\"").style, None);
    assert_eq!(attrs("style=\"@import x\"").style, None);
    assert_eq!(attrs("class=\"a\\\" onerror=\\\"x\"").class, None);
    assert_eq!(attrs("class=\"a b\"").class.as_deref(), Some("a b"));
    assert_eq!(attrs("align=\"javascript:x\"").align, None);
    assert_eq!(attrs("width=\"3e5\" height=\"-1\"").width, None);
    assert_eq!(attrs("width=\"100000\"").width, None, "at most five digits");
    assert_eq!(attrs("width=\"0\"").width.as_deref(), Some("0"));
    assert_eq!(attrs("alt=\"\" title=\"  \"").alt, None, "empty is none");
    // a value that is not quoted is not read (the tag was always read so)
    assert_eq!(attrs("width=300").width, None);
}

// spec: SITE-104
#[test]
fn site_104_the_markers_of_late_text_are_not_in_the_note_and_text_that_looks_like_a_shortcode_is_made_text() {
    let note = "a \u{FDD0} b {{< shale-html \"e30=\" >}} {{% x %}} {{<";
    let mut late = Late::new(note);
    let one = late.done("{{< shale-html \"e30=\" >}}".to_string());
    let two = late.embed(Piece::Embed { alt: "d".into(), url: "/media/diagrams/d.svg".into(), parts: vec!["diagram=1x1".into()] });
    assert!(!note.contains(&one[..3]) && !one.contains('\u{FDD0}'), "the marker is a character the note does not have: {one:?}");
    let text = format!("{note} [{one}] <{two}>");
    // an embed in an HTML block is a shortcode, anywhere else Markdown
    late.resolve(&text, &|at| at > note.len() + 5 && text[at..].starts_with(&two));
    let out = late.assemble(&text);
    assert!(out.contains("{{</* shale-html \"e30=\" */>}} {{%/* x */%}} &#123;&#123;<"), "the note's own shortcodes are text: {out}");
    assert!(out.contains(" [{{< shale-html \"e30=\" >}}] <"), "the one that was put in is put in as it is: {out}");
    assert!(out.contains("{{< shale-html \""), "{out}");
    assert_eq!(out.matches("{{< shale-html").count(), 2, "{out}");
    // a title of another note that holds the character shifts nothing
    assert_eq!(late.clean(format!("a{}b", &one[..3])), "ab");
    // and the same embed outside a block is Markdown, neutralised
    let mut late = Late::new("x");
    let marker = late.embed(Piece::Embed { alt: "{{< x >}}".into(), url: "/m.svg".into(), parts: vec![] });
    late.resolve(&marker, &|_| false);
    assert_eq!(late.assemble(&marker), "![{{\\< x >}}](/m.svg)", "the `<` of the alt text is escaped, so no shortcode is left in it");
}

// spec: SITE-104
#[test]
fn site_104_the_form_of_a_link_depends_on_where_it_stands() {
    let text = "[[p]] in a paragraph\n\n<div>[[b]] <img src=\"x.png\"> <a title=\"[[t]] <img src='y.png'>\">[[i]]</a></div>\n\n<script>\n[[s]] <img src=\"z.png\">\n</script>\n\n<pre>\n[[r]] <img src=\"w.png\">\n</pre>\n\n<!-- [[c]] <img src=\"v.png\"> -->\n\nA <span title=\"[[a]]\">[[q]]</span> <img src=\"u.png\">\n";
    let raw = analyse(text, &[]);
    let at = |s: &str| text.find(s).unwrap();
    let form = |s: &str, img: bool| form_at(&raw, at(s), img);
    assert_eq!(form("[[p]]", false), Form::Markdown);
    assert_eq!(form("[[b]]", false), Form::Html);
    assert_eq!(form("<img src=\"x.png\">", true), Form::Html, "a picture tag of an HTML block");
    assert_eq!(form("[[t]]", false), Form::Words, "an attribute");
    assert_eq!(form("<img src='y.png'>", true), Form::Leave, "a picture tag in an attribute is not a tag");
    assert_eq!(form("[[i]]", false), Form::Html);
    assert_eq!(form("[[s]]", false), Form::Words);
    assert_eq!(form("<img src=\"z.png\">", true), Form::Leave, "the text of a script");
    assert_eq!(form("[[r]]", false), Form::Html, "a pre is a block like any other");
    assert_eq!(form("<img src=\"w.png\">", true), Form::Html, "a picture tag of a pre is a tag");
    assert_eq!(form("[[c]]", false), Form::Words);
    assert_eq!(form("<img src=\"v.png\">", true), Form::Leave, "a comment");
    assert_eq!(form("[[a]]", false), Form::Words);
    assert_eq!(form("[[q]]", false), Form::Markdown, "text between two inline tags of a paragraph");
    assert_eq!(form("<img src=\"u.png\">", true), Form::Markdown);
}

// spec: PPL-020, SITE-104
#[test]
fn ppl_020_the_mark_of_a_person_is_the_title_of_the_link_in_a_paragraph_and_in_an_html_block() {
    let mark = "shale:person=#112233,#aabbcc;group=#445566,#ddeeff";
    let link = |mark: &str| Piece::Link { dest: "/anna/".into(), text: "Anna".into(), markdown: false, mark: mark.into() };
    assert_eq!(link(mark).markdown(), format!("[Anna](/anna/ \"{mark}\")"));
    assert_eq!(short(&link(mark), None)["title"].as_str(), Some(mark), "the partial reads the same title");
    assert!(short(&link(""), None).get("title").is_none());
}
