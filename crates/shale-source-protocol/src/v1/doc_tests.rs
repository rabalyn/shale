use super::*;
use serde_json::json;

fn text(t: &str) -> Inline {
    Inline::Text { text: t.into() }
}

fn rich() -> Doc {
    Doc {
        version: DOC_VERSION,
        title: Some("Title".into()),
        properties: vec![Property { key: "toc".into(), value: PropValue::Bool(true) }, Property { key: "toc-start".into(), value: PropValue::Int(2) }, Property { key: "xwiki-layout".into(), value: PropValue::Text("lead".into()) }],
        blocks: vec![
            Block::Heading { level: 1, content: vec![text("Title")] },
            Block::Paragraph {
                content: vec![
                    text("a "),
                    Inline::Strong { content: vec![text("b")] },
                    Inline::Link { key: Some("Other.md".into()), url: None, colour: Some("#aabbcc".into()), anchor: Some("Part".into()), content: vec![text("Ann")] },
                    Inline::Highlight { content: vec![text("h")] },
                    Inline::LineBreak,
                    Inline::FootnoteRef { id: "1".into() },
                ],
            },
            Block::List { ordered: false, start: None, items: vec![ListItem { checked: Some(true), blocks: vec![Block::Paragraph { content: vec![text("done")] }] }] },
            Block::Table { align: vec![Align::Left, Align::Right], rows: vec![Row { cells: vec![Cell { header: true, colspan: 2, rowspan: 1, content: vec![text("h")] }] }], caption: vec![] },
            Block::Callout { kind: "infobox".into(), open: Some(false), title: vec![text("T")], blocks: vec![Block::Rule] },
            Block::Code { language: "rust".into(), text: "fn main() {}".into() },
            Block::Math { tex: "x^2".into() },
            Block::Figure { key: "pics/a.png".into(), url: None, alt: "a".into(), title: "t".into(), caption: vec![text("cap")], width: Some(300) },
            Block::Include { key: "Part.md".into() },
            Block::Render { block: 1, alt: "Diagram 1".into() },
            Block::Protected { syntax: "xwiki/2.1".into(), source: "{{velocity}}x{{/velocity}}".into() },
        ],
        footnotes: vec![Footnote { id: "1".into(), blocks: vec![Block::Paragraph { content: vec![text("note")] }] }],
        files: vec![FileRef { key: "pics/a.png".into(), name: "a.png".into() }],
    }
}

// spec: EXT-149
#[test]
fn ext_149_a_document_round_trips_as_json_and_a_node_this_version_does_not_know_is_unknown() {
    let doc = rich();
    doc.validate().unwrap();
    let back: Doc = serde_json::from_value(serde_json::to_value(&doc).unwrap()).unwrap();
    assert_eq!(back, doc);
    let newer: Doc = serde_json::from_value(json!({"version": 9, "future": 1, "blocks": [{"type": "timeline", "x": 1}, {"type": "paragraph", "content": [{"type": "sparkle"}, {"type": "text", "text": "kept", "more": 1}]}]})).unwrap();
    assert_eq!(newer.blocks[0], Block::Unknown);
    assert_eq!(newer.blocks[1], Block::Paragraph { content: vec![Inline::Unknown, text("kept")] });
    // the optional parts are left out of the JSON while they are default
    let v = serde_json::to_value(Doc { blocks: vec![Block::Table { align: vec![], rows: vec![Row { cells: vec![Cell { header: false, colspan: 1, rowspan: 1, content: vec![] }] }], caption: vec![] }], ..Doc::default() }).unwrap();
    assert_eq!(v["blocks"][0]["rows"][0]["cells"][0], json!({"content": []}));
    assert!(v.get("properties").is_none() && v.get("footnotes").is_none() && v.get("files").is_none());
}

// spec: EXT-149
#[test]
fn ext_149_what_the_core_cannot_map_is_kept_as_protected_with_its_syntax_and_source() {
    let doc =
        Doc { blocks: vec![Block::Protected { syntax: "xwiki/2.1".into(), source: "{{macro/}}".into() }, Block::Paragraph { content: vec![Inline::Protected { syntax: "xwiki/2.1".into(), source: "[[x]]".into() }] }], ..Doc::default() };
    let back: Doc = serde_json::from_str(&serde_json::to_string(&doc).unwrap()).unwrap();
    assert_eq!(back, doc);
    doc.validate().unwrap();
}

// spec: EXT-149
#[test]
fn ext_149_links_keys_colours_headings_and_depth_are_checked() {
    let link = |key: Option<&str>, url: Option<&str>, colour: Option<&str>| Doc {
        blocks: vec![Block::Paragraph { content: vec![Inline::Link { key: key.map(Into::into), url: url.map(Into::into), colour: colour.map(Into::into), anchor: None, content: vec![] }] }],
        ..Doc::default()
    };
    assert!(link(Some("A.md"), None, None).validate().is_ok());
    assert!(link(None, Some("https://wiki.example/x"), Some("#00ff00")).validate().is_ok());
    assert!(link(None, Some("mailto:a@b.example"), None).validate().is_ok());
    for bad in [
        link(None, None, None),
        link(Some("A.md"), Some("https://x.example"), None),
        link(None, Some("javascript:alert(1)"), None),
        link(None, Some("https://a b"), None),
        link(Some("../A.md"), None, None),
        link(Some("/abs"), None, None),
        link(Some("A.md"), None, Some("red")),
        link(Some("A.md"), None, Some("#12345")),
    ] {
        assert!(bad.validate().is_err(), "{bad:?}");
    }
    let heading = |level| Doc { blocks: vec![Block::Heading { level, content: vec![] }], ..Doc::default() };
    assert!(heading(6).validate().is_ok() && heading(0).validate().is_err() && heading(7).validate().is_err());
    let mut nested = Block::Rule;
    for _ in 0..40 {
        nested = Block::Quote { blocks: vec![nested] };
    }
    assert_eq!(Doc { blocks: vec![nested], ..Doc::default() }.validate().unwrap_err().field, "doc");
    let table = |colspan| Doc { blocks: vec![Block::Table { align: vec![], rows: vec![Row { cells: vec![Cell { header: false, colspan, rowspan: 1, content: vec![] }] }], caption: vec![] }], ..Doc::default() };
    assert!(table(2).validate().is_ok() && table(0).validate().is_err());
    let figure = Doc { blocks: vec![Block::Figure { key: "a/../b.png".into(), url: None, alt: String::new(), title: String::new(), caption: vec![], width: None }], ..Doc::default() };
    assert_eq!(figure.validate().unwrap_err().field, "figure.key");
    // a picture on the web is a figure or an embed by address, never with a key as well
    let web = |key: &str, url: Option<&str>| Doc { blocks: vec![Block::Figure { key: key.into(), url: url.map(Into::into), alt: String::new(), title: String::new(), caption: vec![], width: None }], ..Doc::default() };
    assert!(web("", Some("https://x.example/a.png")).validate().is_ok());
    assert!(web("a.png", Some("https://x.example/a.png")).validate().is_err() && web("", None).validate().is_err() && web("", Some("mailto:a@b.example")).validate().is_err());
}

// spec: EXT-149
#[test]
fn ext_149_a_document_has_at_most_200000_nodes_and_its_properties_are_short_typed_scalars() {
    let many = |n: usize| Doc { blocks: vec![Block::Rule; n], ..Doc::default() };
    assert!(many(super::MAX_NODES).validate().is_ok());
    assert!(many(super::MAX_NODES + 1).validate().is_err());
    let prop = |value| Doc { properties: vec![Property { key: "k".into(), value }], ..Doc::default() };
    assert!(prop(PropValue::Text("short".into())).validate().is_ok());
    assert!(prop(PropValue::Text("x".repeat(201))).validate().is_err());
    assert!(prop(PropValue::Text("a\nb".into())).validate().is_err());
    let p: Property = serde_json::from_value(json!({"key": "n", "value": 3})).unwrap();
    assert_eq!(p.value, PropValue::Int(3));
}
