//! EXT-141 (the tests of the add-on moved with its code), XWIKI-030 to XWIKI-037 and XWIKI-073 to XWIKI-093 on trees built by hand: what the writer makes of each node of the document tree (EXT-149). The same
//! cases from Markdown, through the host's parser, are the guard of the move in `src/addon_xwiki/writer_tests.rs` of the host.

use crate::writer::{escape, write, Attachment, Output, Resolver};
use shale_source_protocol::doc::{Align, Block as B, Cell, Definition, Doc, Footnote, Inline as I, ListItem, PropValue, Property, Row};
use std::collections::HashMap;

#[derive(Default)]
struct Stub {
    pages: HashMap<&'static str, &'static str>,
    files: HashMap<&'static str, (&'static str, bool)>,
    renders: HashMap<u32, &'static str>,
    /// no download path to give (a sub-wiki): a video is a link
    no_player: bool,
}

impl Resolver for Stub {
    fn page(&mut self, key: &str) -> Option<String> {
        self.pages.get(key).map(|r| r.to_string())
    }

    fn attachment(&mut self, key: &str) -> Option<Attachment> {
        self.files.get(key).map(|(name, image)| Attachment { name: name.to_string(), image: *image })
    }

    fn render(&mut self, block: u32) -> Option<Attachment> {
        self.renders.get(&block).map(|name| Attachment { name: name.to_string(), image: true })
    }

    fn download_path(&mut self, name: &str) -> Option<String> {
        (!self.no_player).then(|| format!("/ctx/bin/download/Space/Note/WebHome/{}", crate::names::encode(name)))
    }
}

fn stub() -> Stub {
    let mut s = Stub::default();
    s.pages.insert("Other note.md", "Space.Other note.WebHome");
    s.files.insert("pic.png", ("pic.png", true));
    s.files.insert("doc.pdf", ("doc.pdf", false));
    for (key, name) in [
        ("clip.mp4", "clip.mp4"),
        ("clip.m4v", "clip.m4v"),
        ("clip.webm", "clip.webm"),
        ("clip.ogv", "clip.ogv"),
        ("clip.mov", "clip.mov"),
        ("LOUD.MP4", "LOUD.MP4"),
        ("clip.mkv", "clip.mkv"),
        ("clip.avi", "clip.avi"),
        ("sound.mp3", "sound.mp3"),
        ("noext", "noext"),
        ("quote", "a\"><script>.mp4"),
        ("macro", "x{{/html}}{{groovy}}.mp4"),
        ("bar", "a|b.mp4"),
        ("amp", "a&b 'c'.mp4"),
        ("umlaut", "Größe ä.mp4"),
        ("space", "my clip.mp4"),
        ("folder/own.mp4", "folder_own.mp4"),
    ] {
        s.files.insert(key, (name, false));
    }
    s.renders.insert(1, "mermaid-1.png");
    s.renders.insert(2, "mermaid-2.png");
    s
}

fn t(s: &str) -> I {
    I::Text { text: s.into() }
}

fn para(content: Vec<I>) -> B {
    B::Paragraph { content }
}

fn ptext(s: &str) -> B {
    para(vec![t(s)])
}

fn heading(level: u8, s: &str) -> B {
    B::Heading { level, content: vec![t(s)] }
}

fn prop(key: &str, value: PropValue) -> Property {
    Property { key: key.into(), value }
}

fn doc(blocks: Vec<B>) -> Doc {
    Doc { blocks, ..Doc::default() }
}

fn with(properties: Vec<Property>, blocks: Vec<B>) -> Doc {
    Doc { properties, blocks, ..Doc::default() }
}

fn xw(d: &Doc) -> Output {
    write(d, &mut stub())
}

fn text(d: &Doc) -> String {
    xw(d).text
}

fn page(lines: &[&str]) -> String {
    lines.join("\n")
}

fn image(key: &str) -> I {
    I::Embed { key: key.into(), url: None, alt: String::new(), title: String::new(), width: None }
}

fn figure(key: &str, alt: &str, title: &str, caption: Vec<I>) -> B {
    B::Figure { key: key.into(), url: None, alt: alt.into(), title: title.into(), caption, width: None }
}

// spec: XWIKI-030
#[test]
fn xwiki_030_headings_text_marks_and_the_title() {
    // the first level-1 heading is the title and is not repeated
    let d = Doc {
        title: Some("Title".into()),
        blocks: vec![
            heading(1, "Title"),
            heading(2, "Sub"),
            para(vec![t("Text "), I::Strong { content: vec![t("bold")] }, t(" and "), I::Emphasis { content: vec![t("it")] }, t(" "), I::Strike { content: vec![t("gone")] }, t(" "), I::Code { text: "x".into() }, t(".")]),
            heading(3, "Deep"),
            B::Rule,
            ptext("End"),
        ],
        ..Doc::default()
    };
    let o = xw(&d);
    assert_eq!(o.title.as_deref(), Some("Title"));
    assert_eq!(o.text, "== Sub ==\n\nText **bold** and //it// --gone-- {{{x}}}.\n\n=== Deep ===\n\n----\n\nEnd");
    // the property wins, and a first heading that says the same is dropped
    let d = Doc { title: Some("My Title".into()), blocks: vec![heading(1, "My title"), ptext("Text")], ..Doc::default() };
    let o = xw(&d);
    assert_eq!((o.title.as_deref(), o.text.as_str()), (Some("My Title"), "Text"));
    // a first heading that is not the title stays
    let d = Doc { title: Some("Other".into()), blocks: vec![heading(1, "Head"), ptext("Text")], ..Doc::default() };
    assert_eq!(text(&d), "= Head =\n\nText");
    // a note with no title at all
    assert_eq!(xw(&doc(vec![ptext("Just text")])).title, None);
    // with no property the first level-1 heading is the title
    assert_eq!(xw(&doc(vec![heading(1, "Own"), ptext("x")])).title.as_deref(), Some("Own"));
    // underline and highlight
    let d = doc(vec![para(vec![I::Underline { content: vec![t("u")] }, t(" "), I::Highlight { content: vec![t("h")] }])]);
    assert_eq!(text(&d), "__u__ h");
}

// spec: XWIKI-030
#[test]
fn xwiki_030_what_xwiki_would_read_as_markup_is_escaped() {
    assert_eq!(text(&doc(vec![ptext("Literal // and ** and ## and [[ and {{ here.")])), "Literal ~/~/ and ~*~* and ~#~# and ~[~[ and ~{~{ here.");
    assert_eq!(text(&doc(vec![ptext("a ~ b \\ c")])), "a ~~ b ~\\ c");
    // the start of a line
    assert_eq!(text(&doc(vec![ptext("; semi")])), "~; semi");
    assert_eq!(text(&doc(vec![ptext("1. not a list")])), "~1. not a list");
    // HTML is no markup of XWiki 2.1 and is never written as a macro that runs it
    let html = text(&doc(vec![ptext("<b>x</b> <script>alert(1)</script>")]));
    assert!(html.contains("<b>x</b>") && !html.contains("{{html"), "{html}");
    // code with a `}}}` in it is not written as verbatim text
    assert_eq!(text(&doc(vec![para(vec![I::Code { text: "a }}} b".into() }])])), "##a ~}~}~} b##");
    // a cell escapes the bar, plain escaping alone does not
    assert_eq!(escape("a|b", true), "a~|b");
    assert_eq!(escape("a|b", false), "a|b");
}

// spec: XWIKI-031
#[test]
fn xwiki_031_lists_nest_by_their_marker_and_quotes_by_their_depth() {
    let item = |s: &str, nested: Vec<B>| ListItem { checked: None, blocks: std::iter::once(ptext(s)).chain(nested).collect() };
    let bullets = |items: Vec<ListItem>| B::List { ordered: false, start: None, items };
    let numbers = |items: Vec<ListItem>| B::List { ordered: true, start: None, items };
    let d = doc(vec![bullets(vec![item("a", vec![bullets(vec![item("b", vec![bullets(vec![item("c", vec![])])])])]), item("d", vec![])])]);
    assert_eq!(text(&d), "* a\n** b\n*** c\n* d");
    assert_eq!(text(&doc(vec![numbers(vec![item("one", vec![]), item("two", vec![])])])), "1. one\n1. two");
    assert_eq!(text(&doc(vec![numbers(vec![item("a", vec![bullets(vec![item("b", vec![])])])])])), "1. a\n1* b");
    assert_eq!(text(&doc(vec![bullets(vec![item("a", vec![numbers(vec![item("b", vec![])])])])])), "* a\n*1. b");
    let tasks = bullets(vec![ListItem { checked: Some(false), blocks: vec![ptext("todo")] }, ListItem { checked: Some(true), blocks: vec![ptext("done")] }]);
    assert_eq!(text(&doc(vec![tasks])), "* ☐ todo\n* ☑ done");
    let quote = B::Quote { blocks: vec![ptext("a"), B::Quote { blocks: vec![ptext("b")] }] };
    assert_eq!(text(&doc(vec![quote])), "> a\n>> b\n> ");
    // two paragraphs in one quote are parted by a blank quote line, and a block that is no paragraph is written plainly and said
    let quote = B::Quote { blocks: vec![ptext("a"), ptext("b"), B::Code { language: String::new(), text: "c".into() }] };
    let o = xw(&doc(vec![quote]));
    assert!(o.text.starts_with("> a\n>\n> b\n>"), "{}", o.text);
    assert!(o.warnings.iter().any(|w| w.contains("quote")), "{:?}", o.warnings);
}

// spec: XWIKI-031
#[test]
fn xwiki_031_a_list_item_with_more_than_a_paragraph_is_written_plainly_and_said() {
    let item = ListItem { checked: None, blocks: vec![ptext("first"), ptext("second"), B::Code { language: String::new(), text: "x".into() }] };
    let o = xw(&doc(vec![B::List { ordered: false, start: None, items: vec![item] }]));
    assert!(o.text.starts_with("* first\n* second"), "{}", o.text);
    assert!(o.warnings.iter().any(|w| w.contains("list item")), "{:?}", o.warnings);
}

// spec: XWIKI-032
#[test]
fn xwiki_032_code_keeps_its_text_and_a_macro_end_in_it_does_not_end_the_block() {
    let code = |lang: &str, s: &str| doc(vec![B::Code { language: lang.into(), text: s.into() }]);
    assert_eq!(text(&code("rust", "let x = 1;\n  indented")), "{{code language=\"rust\"}}\nlet x = 1;\n  indented\n{{/code}}");
    assert_eq!(text(&code("", "plain")), "{{code}}\nplain\n{{/code}}");
    // a mermaid block the host could not draw stays a code block of its language (XWIKI-070)
    assert_eq!(text(&code("mermaid", "broken")), "{{code language=\"mermaid\"}}\nbroken\n{{/code}}");
    let inner = text(&code("", "{{/code}} evil"));
    assert_eq!(inner.matches("{{/code}}").count(), 1, "only the end of the block ends it: {inner}");
    // XWIKI-093: a block of the language `xwiki` is code, never written raw
    assert_eq!(text(&code("xwiki", "(% class=\"x\" %)\n{{html}}x{{/html}}")), "{{code language=\"xwiki\"}}\n(% class=\"x\" %)\n{{html}}x{{/html}}\n{{/code}}");
}

// spec: XWIKI-069, XWIKI-072
#[test]
fn xwiki_069_a_render_is_the_picture_of_its_diagram_with_an_alt_text_and_no_size() {
    let d = doc(vec![ptext("Before"), B::Render { block: 1, alt: "Diagram 1".into() }, ptext("After"), B::Render { block: 2, alt: "The flow".into() }]);
    let o = xw(&d);
    assert_eq!(o.text, "Before\n\n[[image:mermaid-1.png||alt=\"Diagram 1\"]]\n\nAfter\n\n[[image:mermaid-2.png||alt=\"The flow\"]]");
    assert!(o.warnings.is_empty(), "{:?}", o.warnings);
    // a bar or a bracket in the alt cannot end the value, and an empty one is "Diagram n"
    assert_eq!(text(&doc(vec![B::Render { block: 1, alt: "Pets [a|b]".into() }])), "[[image:mermaid-1.png||alt=\"Pets  a b\"]]");
    assert_eq!(text(&doc(vec![B::Render { block: 2, alt: String::new() }])), "[[image:mermaid-2.png||alt=\"Diagram 2\"]]");
    // a diagram that has no picture in the plan is its alt text, and said
    let o = xw(&doc(vec![B::Render { block: 9, alt: "Lost".into() }]));
    assert_eq!(o.text, "Lost");
    assert!(o.warnings.iter().any(|w| w.contains("no picture")), "{:?}", o.warnings);
}

// spec: XWIKI-033
#[test]
fn xwiki_033_tables_have_a_header_row_and_escaped_bars_and_the_alignment_is_reported() {
    let row = |cells: &[(&str, bool)]| Row { cells: cells.iter().map(|(s, h)| Cell { header: *h, colspan: 1, rowspan: 1, content: vec![t(s)] }).collect() };
    let table = |align: Vec<Align>, caption: Vec<I>| B::Table { align, rows: vec![row(&[("A", true), ("B", true)]), row(&[("1", false), ("a|b", false)])], caption };
    let o = xw(&doc(vec![table(vec![Align::None, Align::None], vec![])]));
    assert_eq!(o.text, "|=A|=B\n|1|a~|b");
    assert!(o.warnings.is_empty());
    let o = xw(&doc(vec![table(vec![Align::None, Align::Center], vec![])]));
    assert!(o.warnings.iter().any(|w| w.contains("alignment")), "{:?}", o.warnings);
    // the caption line of a numbered table, and the cells that span
    let spanned = B::Table {
        align: vec![],
        rows: vec![Row { cells: vec![Cell { header: true, colspan: 2, rowspan: 1, content: vec![t("Wide")] }, Cell { header: false, colspan: 1, rowspan: 3, content: vec![t("Tall")] }] }],
        caption: vec![t("Table 1")],
    };
    assert_eq!(text(&doc(vec![spanned])), "|=(% colspan=\"2\" %)Wide|(% rowspan=\"3\" %)Tall\n\n//Table 1//");
}

// spec: XWIKI-092
#[test]
fn xwiki_092_the_grid_class_is_written_before_each_table_when_the_page_says_so() {
    let table = || B::Table {
        align: vec![],
        rows: vec![Row { cells: vec![Cell { header: true, colspan: 1, rowspan: 1, content: vec![t("A")] }] }, Row { cells: vec![Cell { header: false, colspan: 1, rowspan: 1, content: vec![t("1")] }] }],
        caption: vec![],
    };
    assert_eq!(text(&with(vec![prop("xwiki-grid", PropValue::Bool(true))], vec![table(), table()])), "(% class=\"grid\" %)\n|=A\n|1\n\n(% class=\"grid\" %)\n|=A\n|1");
    assert_eq!(text(&doc(vec![table()])), "|=A\n|1");
}

// spec: XWIKI-034
#[test]
fn xwiki_034_callouts_are_the_boxes_of_the_stock_xwiki_and_nest() {
    let callout = |kind: &str, title: &str, blocks: Vec<B>| B::Callout { kind: kind.into(), open: None, title: if title.is_empty() { vec![] } else { vec![t(title)] }, blocks };
    assert_eq!(text(&doc(vec![callout("warning", "Careful", vec![ptext("Text here")])])), "{{warning}}\n**Careful**\n\nText here\n{{/warning}}");
    for (kind, mac) in [("tip", "success"), ("success", "success"), ("done", "success"), ("danger", "error"), ("bug", "error"), ("failure", "error"), ("note", "info"), ("question", "info"), ("caution", "warning"), ("anything", "info")] {
        assert!(text(&doc(vec![callout(kind, "T", vec![ptext("x")])])).starts_with(&format!("{{{{{mac}}}}}")), "{kind}");
    }
    let nested = text(&doc(vec![callout("info", "Outer", vec![ptext("a"), callout("warning", "Inner", vec![ptext("b")])])]));
    assert!(nested.starts_with("{{info}}") && nested.contains("{{warning}}") && nested.trim_end().ends_with("{{/info}}") && nested.contains("{{/warning}}\n{{/info}}"), "{nested}");
}

// spec: XWIKI-035
#[test]
fn xwiki_035_links_footnotes_and_what_is_not_pushed() {
    let link = |key: Option<&str>, url: Option<&str>, label: &str| I::Link { key: key.map(String::from), url: url.map(String::from), colour: None, anchor: None, content: vec![t(label)] };
    let d = doc(vec![para(vec![
        t("See "),
        link(Some("Other note.md"), None, "Other note"),
        t(" and "),
        t("gone"),
        t(" and "),
        link(None, Some("https://x.org/a"), "text"),
        t(" and "),
        link(None, Some("mailto:a@b.c"), "m"),
        t(" and "),
        link(Some("Not chosen.md"), None, "plain"),
        t(" and "),
        link(Some("doc.pdf"), None, "the pdf"),
        t("."),
    ])]);
    assert_eq!(text(&d), "See [[Other note>>doc:Space.Other note.WebHome]] and gone and [[text>>https://x.org/a]] and [[m>>mailto:a@b.c]] and plain and [[the pdf>>attach:doc.pdf]].");
    // a label that holds the end of a link or the separator cannot end it
    assert_eq!(text(&doc(vec![para(vec![link(Some("Other note.md"), None, "a>>b")])])), "[[a~>~>b>>doc:Space.Other note.WebHome]]");
    let d = Doc { blocks: vec![para(vec![t("Claim"), I::FootnoteRef { id: "1".into() }, t(" done.")])], footnotes: vec![Footnote { id: "1".into(), blocks: vec![ptext("The source.")] }], ..Doc::default() };
    assert_eq!(text(&d), "Claim{{footnote}}The source.{{/footnote}} done.\n\n{{putFootnotes/}}");
    // a footnote that names itself ends, and a reference to none is nothing
    let d = Doc {
        blocks: vec![para(vec![I::FootnoteRef { id: "1".into() }, I::FootnoteRef { id: "2".into() }])],
        footnotes: vec![Footnote { id: "1".into(), blocks: vec![para(vec![t("self "), I::FootnoteRef { id: "1".into() }])] }],
        ..Doc::default()
    };
    assert_eq!(text(&d), "{{footnote}}self{{/footnote}}\n\n{{putFootnotes/}}");
}

// spec: XWIKI-036
#[test]
fn xwiki_036_pictures_are_attachments_and_a_formula_is_its_tex() {
    assert_eq!(text(&doc(vec![figure("pic.png", "", "", vec![])])), "[[image:pic.png]]");
    let sized = I::Embed { key: "pic.png".into(), url: None, alt: String::new(), title: String::new(), width: Some(200) };
    assert_eq!(text(&doc(vec![para(vec![t("The file "), sized, t(" inline.")])])), "The file [[image:pic.png||width=\"200\"]] inline.");
    let web = B::Figure { key: String::new(), url: Some("https://example.org/p.png".into()), alt: "alt".into(), title: String::new(), caption: vec![], width: None };
    assert_eq!(text(&doc(vec![web])), "[[image:https://example.org/p.png||alt=\"alt\"]]");
    // an address with a bar or a bracket is no picture: its alt text is written
    let odd = B::Figure { key: String::new(), url: Some("https://example.org/p.png?a=[1]".into()), alt: "odd".into(), title: String::new(), caption: vec![], width: None };
    let o = xw(&doc(vec![odd]));
    assert_eq!(o.text, "odd");
    assert!(o.warnings.iter().any(|w| w.contains("not pushed")));
    // formulas
    let f = xw(&doc(vec![B::Math { tex: "a^2 + b^2".into() }, para(vec![t("Inline "), I::Math { tex: "x^2".into() }, t(" here.")])]));
    assert!(f.text.contains("{{code language=\"latex\"}}\na^2 + b^2\n{{/code}}") && f.text.contains("{{{$x^2$}}}"), "{}", f.text);
    assert!(f.warnings.iter().any(|w| w.contains("formula")));
}

// spec: XWIKI-037
#[test]
fn xwiki_037_what_has_no_form_is_written_plainly_and_said() {
    let o = xw(&doc(vec![ptext("Body"), B::Protected { syntax: "xwiki/2.1".into(), source: "{{html}}x{{/html}}".into() }, B::Unknown, para(vec![I::Protected { syntax: "x".into(), source: "[[a]]".into() }, I::Unknown])]));
    assert!(o.text.contains("~{~{html") && !o.text.contains("{{html"), "{}", o.text);
    assert!(o.text.contains("~[~[a"), "{}", o.text);
    assert!(o.warnings.len() >= 3, "{:?}", o.warnings);
    // a note with nothing but plain text says nothing
    assert!(xw(&doc(vec![ptext("Body")])).warnings.is_empty());
}

// spec: XWIKI-073
#[test]
fn xwiki_073_no_layout_is_the_plain_page_and_an_unknown_one_is_said() {
    assert_eq!(text(&with(vec![], vec![ptext("Body")])), "Body");
    let o = xw(&with(vec![prop("xwiki-layout", PropValue::Text("fancy".into()))], vec![ptext("Body")]));
    assert_eq!(o.text, "Body");
    assert!(o.warnings.iter().any(|w| w.contains("fancy") && w.contains("techdoc")), "{:?}", o.warnings);
    assert!(text(&with(vec![prop("xwiki-layout", PropValue::Text("Simple".into()))], vec![ptext("Body")])).starts_with("{{box cssClass=\"floatinginfobox\""));
}

fn layout_of(name: &str, blocks: Vec<B>) -> Doc {
    with(vec![prop("xwiki-layout", PropValue::Text(name.into()))], blocks)
}

// spec: XWIKI-074
#[test]
fn xwiki_074_a_notes_own_group_and_style_marks_are_text_whatever_the_layout() {
    assert_eq!(text(&doc(vec![ptext("A (% class=\"x\" %) b ((( c ))) d")])), "A ~(% class=\"x\" %) b ~(~(~( c ~)~)~) d");
    let fixed = ["jumbotron", "container", "row", "col-xs-12 col-sm-8", "col-xs-12 col-sm-4", "col-xs-12 col-sm-4 col-sm-push-8", "col-xs-12 col-sm-8 col-sm-pull-4", "box", "box infomessage"];
    for layout in ["simple", "article", "encyclopedia", "minutes", "techdoc"] {
        let table =
            B::Table { align: vec![], rows: vec![Row { cells: vec![Cell { header: true, colspan: 1, rowspan: 1, content: vec![t("(% a %)")] }, Cell { header: true, colspan: 1, rowspan: 1, content: vec![t("b")] }] }], caption: vec![] };
        let o = text(&layout_of(layout, vec![heading(2, "H (% class=\"x\" %)"), ptext("(% class=\"evil\" %)\n((( inside )))"), table]));
        assert!(o.contains("~(% class=\"evil\" %)") && o.contains("~(~(~( inside") && o.contains("|=~(% a %)|=b"), "{layout}: {o}");
        for l in o.lines() {
            let bare = l.replace("~(", "");
            if bare.contains("(%") {
                assert!(fixed.iter().any(|c| l == format!("(% class=\"{c}\" %)")), "{layout}: {l}");
            } else if bare.contains("(((") {
                assert_eq!(l, "(((", "{layout}: {l}");
            }
        }
    }
}

fn callout(kind: &str, blocks: Vec<B>) -> B {
    B::Callout { kind: kind.into(), open: None, title: vec![], blocks }
}

// spec: XWIKI-075
#[test]
fn xwiki_075_a_callout_with_a_place_is_ordinary_where_the_layout_has_none_and_the_second_one_is() {
    let simple = text(&layout_of("simple", vec![callout("lead", vec![ptext("L")])]));
    assert!(simple.contains("{{info}}") && !simple.contains("jumbotron"), "{simple}");
    let plain = text(&doc(vec![callout("infobox", vec![ptext("I")])]));
    assert!(plain.contains("{{info}}") && !plain.contains("(%"), "{plain}");
    let two = text(&layout_of("article", vec![callout("lead", vec![ptext("One")]), callout("lead", vec![ptext("Two")])]));
    assert!(two.contains("One") && two.matches("jumbotron").count() == 1 && two.contains("{{info}}") && two.contains("Two"), "{two}");
}

// spec: XWIKI-076, XWIKI-083
#[test]
fn xwiki_083_techdoc_has_the_table_of_properties_the_summary_box_and_the_note() {
    let props = vec![
        prop("xwiki-layout", PropValue::Text("techdoc".into())),
        prop("dokumenttyp", PropValue::Text("Technische Dokumentation".into())),
        prop("service", PropValue::Text("Mail".into())),
        prop("status", PropValue::Text("Entwurf".into())),
        prop("owner", PropValue::Text("not written".into())),
    ];
    let summary = B::Callout { kind: "summary".into(), open: None, title: vec![t("Kurzbeschreibung:")], blocks: vec![ptext("Mail relay for staff.")] };
    let o = xw(&with(props, vec![summary, ptext("Free text.")]));
    assert_eq!(
        o.text,
        page(&[
            "|=Dokumenttyp|Technische Dokumentation",
            "|=Service|Mail",
            "|=Servicekoordinator:in| ",
            "|=Verantwortliches Team (ggf. Triade)| ",
            "|=Status der Dokumentation|Entwurf",
            "",
            "(% class=\"box infomessage\" %)\n(((",
            "**Kurzbeschreibung:**",
            "",
            "Mail relay for staff.",
            ")))",
            "",
            "Free text.",
        ])
    );
}

// spec: XWIKI-077
#[test]
fn xwiki_077_the_table_of_contents_comes_from_the_page_options() {
    let toc = |on: bool, start: Option<PropValue>| {
        let mut p = vec![prop("toc", PropValue::Bool(on))];
        p.extend(start.map(|s| prop("toc-start", s)));
        with(p, vec![heading(2, "A"), ptext("text")])
    };
    assert_eq!(text(&toc(true, None)), "{{toc/}}\n\n== A ==\n\ntext");
    assert_eq!(text(&toc(true, Some(PropValue::Int(3)))), "{{toc start=\"3\"/}}\n\n== A ==\n\ntext");
    assert_eq!(text(&toc(false, None)), "== A ==\n\ntext");
    let o = xw(&toc(true, Some(PropValue::Int(9))));
    assert!(o.text.starts_with("{{toc/}}") && o.warnings.iter().any(|w| w.contains("toc-start")), "{o:?}");
    let simple = with(vec![prop("xwiki-layout", PropValue::Text("simple".into())), prop("toc-start", PropValue::Int(2))], vec![heading(2, "A")]);
    assert!(text(&simple).starts_with("{{box cssClass=\"floatinginfobox\" title=\"**Contents**\"}}\n{{toc start=\"2\"/}}\n{{/box}}"));
}

// spec: XWIKI-079, XWIKI-082
#[test]
fn xwiki_079_simple_has_the_contents_box_first_and_the_minutes_keep_their_heading() {
    let d = Doc { title: Some("Page".into()), properties: vec![prop("xwiki-layout", PropValue::Text("simple".into()))], blocks: vec![heading(1, "Page"), heading(2, "Paragraph 1"), ptext("Text.")], ..Doc::default() };
    let o = xw(&d);
    assert_eq!(o.title.as_deref(), Some("Page"));
    assert_eq!(o.text, page(&["{{box cssClass=\"floatinginfobox\" title=\"**Contents**\"}}\n{{toc/}}\n{{/box}}", "", "== Paragraph 1 ==", "", "Text."]));
    let d = Doc { title: Some("Team Meeting".into()), properties: vec![prop("xwiki-layout", PropValue::Text("minutes".into()))], blocks: vec![heading(1, "Team Meeting"), heading(2, "Attendees"), ptext("Anna, Ben")], ..Doc::default() };
    assert_eq!(xw(&d).text, page(&["{{box cssClass=\"box floatinginfobox\" title=\"**Summary**\"}}\n{{toc start=\"2\"/}}\n{{/box}}", "", "= Team Meeting =", "", "== Attendees ==", "", "Anna, Ben"]));
}

// spec: XWIKI-080, XWIKI-087
#[test]
fn xwiki_080_article_has_the_jumbotron_the_main_column_and_the_side_column() {
    let d = Doc {
        title: Some("My new article".into()),
        properties: vec![prop("xwiki-layout", PropValue::Text("article".into()))],
        blocks: vec![
            heading(1, "My new article"),
            callout("lead", vec![ptext("The lead text.")]),
            heading(2, "Paragraph 1"),
            ptext("Body text."),
            figure("pic.png", "", "", vec![t("Figure 1: Sea")]),
            callout("infobox", vec![ptext("Facts here.")]),
        ],
        ..Doc::default()
    };
    assert_eq!(
        xw(&d).text,
        page(&[
            "(% class=\"jumbotron\" %)\n(((",
            "(% class=\"container\" %)\n(((",
            "= My new article =",
            "",
            "The lead text.",
            ")))",
            ")))",
            "",
            "(% class=\"row\" %)\n(((",
            "(% class=\"col-xs-12 col-sm-8\" %)\n(((",
            "== Paragraph 1 ==",
            "",
            "Body text.",
            ")))",
            "",
            "(% class=\"col-xs-12 col-sm-4\" %)\n(((",
            "{{box title=\"**Contents**\"}}\n{{toc/}}\n{{/box}}",
            "",
            "Facts here.",
            "",
            "(% class=\"figure\" %)\n(((",
            "[[image:pic.png]]",
            "",
            "//Figure 1: Sea//",
            ")))",
            ")))",
            ")))",
        ])
    );
}

// spec: XWIKI-081
#[test]
fn xwiki_081_encyclopedia_has_the_side_boxes_placed_right_and_the_lead_in_the_main_column() {
    let d = Doc {
        title: Some("Quetzal".into()),
        properties: vec![prop("xwiki-layout", PropValue::Text("encyclopedia".into()))],
        blocks: vec![heading(1, "Quetzal"), callout("lead", vec![ptext("A bird.")]), callout("infobox", vec![ptext("Region: Guatemala")]), heading(2, "Habitat"), ptext("Forests.")],
        ..Doc::default()
    };
    assert_eq!(
        xw(&d).text,
        page(&[
            "(% class=\"row\" %)\n(((",
            "(% class=\"col-xs-12 col-sm-4 col-sm-push-8\" %)\n(((",
            "(% class=\"box\" %)\n(((",
            "= Quetzal =",
            "",
            "Region: Guatemala",
            ")))",
            "",
            "(% class=\"box\" %)\n(((",
            "**Contents**",
            "",
            "{{toc/}}",
            ")))",
            ")))",
            "",
            "(% class=\"col-xs-12 col-sm-8 col-sm-pull-4\" %)\n(((",
            "(% class=\"jumbotron\" %)\n(((",
            "(% class=\"container\" %)\n(((",
            "A bird.",
            ")))",
            ")))",
            "",
            "== Habitat ==",
            "",
            "Forests.",
            ")))",
            ")))",
        ])
    );
}

// spec: XWIKI-084
#[test]
fn xwiki_084_sub_and_superscript_are_the_only_html_with_a_form() {
    let d = doc(vec![para(vec![t("H"), I::Sub { content: vec![t("2")] }, t("O and x"), I::Sup { content: vec![t("2")] }, t(" and <b>b</b>")])]);
    assert_eq!(text(&d), "H,,2,,O and x^^2^^ and <b>b</b>");
}

// spec: XWIKI-085
#[test]
fn xwiki_085_a_term_and_its_definitions_are_a_definition_list() {
    let d = doc(vec![B::DefinitionList { items: vec![Definition { term: vec![t("Term")], definitions: vec![vec![ptext("First meaning")], vec![ptext("Second")]] }] }, ptext("Time: 10:00")]);
    assert_eq!(text(&d), "; Term\n: First meaning\n: Second\n\nTime: 10:00");
}

// spec: XWIKI-086
#[test]
fn xwiki_086_a_hard_line_break_is_two_backslashes_and_a_soft_break_a_line_end() {
    assert_eq!(text(&doc(vec![para(vec![t("line one"), I::LineBreak, t("line two"), I::LineBreak, t("line three")])])), "line one\n\\\\line two\n\\\\line three");
    assert_eq!(text(&doc(vec![para(vec![t("a"), I::SoftBreak, t("b")])])), "a\nb");
}

// spec: XWIKI-087
#[test]
fn xwiki_087_a_picture_has_its_alt_its_title_and_its_caption() {
    let url = |alt: &str, title: &str, caption: Vec<I>| B::Figure { key: String::new(), url: Some("https://example.org/p.png".into()), alt: alt.into(), title: title.into(), caption, width: None };
    assert_eq!(text(&doc(vec![url("a sea", "Sea view", vec![])])), "[[image:https://example.org/p.png||alt=\"a sea\" title=\"Sea view\"]]");
    let inline = I::Embed { key: "pic.png".into(), url: None, alt: "a sea".into(), title: String::new(), width: None };
    assert_eq!(text(&doc(vec![para(vec![t("A "), inline, t(" in a line.")])])), "A [[image:pic.png||alt=\"a sea\"]] in a line.");
    // a caption makes a figure: the image and the caption in one group, and no macro
    assert_eq!(text(&doc(vec![url("a sea", "", vec![t("Figure 1: Sea")])])), page(&["(% class=\"figure\" %)\n(((", "[[image:https://example.org/p.png||alt=\"a sea\"]]", "", "//Figure 1: Sea//", ")))"]));
    // the title is the caption when the page says so, and only then, as a block and as a line of a paragraph
    let block = figure("pic.png", "A sea", "Sea view", vec![]);
    assert_eq!(text(&doc(vec![block.clone()])), "[[image:pic.png||alt=\"A sea\" title=\"Sea view\"]]");
    let captions = vec![prop("xwiki-captions", PropValue::Bool(true))];
    let expected = page(&["(% class=\"figure\" %)\n(((", "[[image:pic.png||alt=\"A sea\" title=\"Sea view\"]]", "", "//Sea view//", ")))"]);
    assert_eq!(text(&with(captions.clone(), vec![block])), expected);
    let line = I::Embed { key: "pic.png".into(), url: None, alt: "A sea".into(), title: "Sea view".into(), width: None };
    assert_eq!(text(&with(captions.clone(), vec![para(vec![line.clone()])])), expected);
    assert_eq!(text(&doc(vec![para(vec![line.clone()])])), "[[image:pic.png||alt=\"A sea\" title=\"Sea view\"]]");
    // a paragraph with text before and after the picture line keeps its text in paragraphs
    let mixed = para(vec![t("Before"), I::SoftBreak, line, I::SoftBreak, t("After")]);
    let o = text(&with(captions, vec![mixed]));
    assert!(o.starts_with("Before\n\n(% class=\"figure\" %)\n(((") && o.ends_with(")))\n\nAfter") && !o.contains("{{"), "{o}");
    // a quote in an alt text cannot end the parameters
    assert_eq!(text(&doc(vec![figure("pic.png", "say \"hi\"", "", vec![])])), "[[image:pic.png||alt=\"say 'hi'\"]]");
    // a picture that is not an image file of the plan is its alt text
    assert_eq!(text(&doc(vec![figure("doc.pdf", "the pdf", "", vec![])])), "the pdf");
}

// spec: XWIKI-088
#[test]
fn xwiki_088_the_include_of_a_chosen_note_is_an_include_and_any_other_is_its_name() {
    assert_eq!(text(&doc(vec![B::Include { key: "Other note.md".into() }])), "{{include reference=\"Space.Other note.WebHome\"/}}");
    let o = xw(&doc(vec![B::Include { key: "Folder/Not chosen.md".into() }]));
    assert_eq!(o.text, "Not chosen");
    assert!(o.warnings.iter().any(|w| w.contains("not pushed")), "{:?}", o.warnings);
}

/// What `{{children/}}` expands to (`ChildrenMacro.xml`) with `showAttachments="false"` added.
const NO_ATTACHMENT_NODE: &str = "{{documentTree root=\"document:\" sortDocumentsBy=\"\" showAttachments=\"false\"/}}";

/// A paragraph that links the file `doc.pdf` of the plan.
fn pdf_link() -> B {
    para(vec![t("Body "), I::Link { key: Some("doc.pdf".into()), url: None, colour: None, anchor: None, content: vec![t("doc.pdf")] }])
}

// spec: XWIKI-102
#[test]
fn xwiki_102_children_with_the_attachment_list_is_the_tree_without_an_attachments_node() {
    let both = vec![prop("xwiki-children", PropValue::Bool(true)), prop("xwiki-attachments", PropValue::Bool(true))];
    assert_eq!(text(&with(both, vec![pdf_link()])), format!("Body [[doc.pdf>>attach:doc.pdf]]\n\n{NO_ATTACHMENT_NODE}\n\n**Attachments**\n\n* [[doc.pdf>>attach:doc.pdf]]"));
    // the attachment list alone adds no tree, the children alone keep the macro
    assert_eq!(text(&with(vec![prop("xwiki-attachments", PropValue::Bool(true))], vec![pdf_link()])), "Body [[doc.pdf>>attach:doc.pdf]]\n\n**Attachments**\n\n* [[doc.pdf>>attach:doc.pdf]]");
    assert_eq!(text(&with(vec![prop("xwiki-children", PropValue::Bool(true))], vec![ptext("Body")])), "Body\n\n{{children/}}");
}

// spec: XWIKI-089
#[test]
fn xwiki_089_children_is_the_macro_of_the_default_flavor_at_the_end() {
    assert_eq!(text(&with(vec![prop("xwiki-children", PropValue::Bool(true))], vec![ptext("Body")])), "Body\n\n{{children/}}");
    assert_eq!(text(&with(vec![prop("xwiki-children", PropValue::Bool(false))], vec![ptext("Body")])), "Body");
}

// spec: XWIKI-090
#[test]
fn xwiki_090_attachments_are_a_plain_list_of_links_to_the_files_of_the_page() {
    let on = || vec![prop("xwiki-attachments", PropValue::Bool(true))];
    // the files the page attaches, sorted by name, each once, under a bold label; the end of the page
    let blocks = vec![
        para(vec![t("Body "), image("pic.png"), t(" and "), I::Link { key: Some("doc.pdf".into()), url: None, colour: None, anchor: None, content: vec![t("doc.pdf")] }, t(" and "), image("pic.png")]),
        B::Render { block: 1, alt: String::new() },
    ];
    let o = text(&with(on(), blocks));
    assert!(o.ends_with("\n\n**Attachments**\n\n* [[doc.pdf>>attach:doc.pdf]]\n* [[mermaid-1.png>>attach:mermaid-1.png]]\n* [[pic.png>>attach:pic.png]]"), "{o}");
    assert!(!o.contains("{{attachments"), "{o}");
    // no attachment, nothing written
    assert_eq!(text(&with(on(), vec![ptext("Body")])), "Body");
    // a file that is not pushed is not listed
    let missing = para(vec![t("Body "), I::Link { key: Some("missing.bin".into()), url: None, colour: None, anchor: None, content: vec![t("missing.bin")] }]);
    assert_eq!(text(&with(on(), vec![missing])), "Body missing.bin");
    // without the key, no list
    assert!(!text(&doc(vec![para(vec![t("Body "), image("pic.png")])])).contains("Attachments"));
    // after the children macro, in a layout
    let all = vec![prop("xwiki-children", PropValue::Bool(true)), prop("xwiki-attachments", PropValue::Bool(true)), prop("xwiki-layout", PropValue::Text("simple".into()))];
    assert_eq!(
        text(&with(all, vec![pdf_link()])),
        page(&["{{box cssClass=\"floatinginfobox\" title=\"**Contents**\"}}\n{{toc/}}\n{{/box}}", "", "Body [[doc.pdf>>attach:doc.pdf]]", "", NO_ATTACHMENT_NODE, "", "**Attachments**", "", "* [[doc.pdf>>attach:doc.pdf]]"])
    );
}

// spec: XWIKI-091
#[test]
fn xwiki_091_a_gallery_callout_of_pictures_is_the_gallery_macro() {
    let sized = I::Embed { key: "pic.png".into(), url: None, alt: String::new(), title: String::new(), width: Some(100) };
    let pictures = callout("gallery", vec![figure("pic.png", "", "", vec![]), para(vec![sized, I::SoftBreak, image("pic.png")])]);
    assert_eq!(text(&doc(vec![pictures])), "{{gallery}}\n[[image:pic.png]]\n\n[[image:pic.png||width=\"100\"]]\n\n[[image:pic.png]]\n{{/gallery}}");
    // text in it makes it an ordinary callout
    let o = text(&doc(vec![callout("gallery", vec![figure("pic.png", "", "", vec![]), ptext("and text")])]));
    assert!(!o.contains("{{gallery}}") && o.contains("{{info}}") && o.contains("and text"), "{o}");
    // one with nothing in it is left out: an empty macro shows an error box (XWIKI-165)
    assert_eq!(text(&doc(vec![ptext("a"), callout("gallery", vec![]), ptext("b")])), "a\n\nb");
}

fn cell(text: &str, header: bool) -> Cell {
    Cell { header, colspan: 1, rowspan: 1, content: if text.is_empty() { vec![] } else { vec![t(text)] } }
}

fn titled(kind: &str, title: &str, blocks: Vec<B>) -> B {
    B::Callout { kind: kind.into(), open: None, title: vec![t(title)], blocks }
}

// spec: XWIKI-165
#[test]
fn xwiki_165_the_text_has_no_line_end_at_its_end_and_a_callout_has_no_blank_line_before_its_end() {
    assert_eq!(text(&doc(vec![ptext("a")])), "a");
    assert_eq!(text(&doc(vec![])), "");
    // the body of a callout, a nested one, a table and a code block in it: the end of the macro follows the last line
    let inner = titled("bug", "Inner", vec![ptext("Inner text.")]);
    let code = B::Code { language: "rust".into(), text: "fn main() {}".into() };
    let outer = titled("info", "Nested", vec![ptext("Outer."), inner, code]);
    assert_eq!(text(&doc(vec![outer, ptext("After.")])), "{{info}}\n**Nested**\n\nOuter.\n\n{{error}}\n**Inner**\n\nInner text.\n{{/error}}\n\n{{code language=\"rust\"}}\nfn main() {}\n{{/code}}\n{{/info}}\n\nAfter.");
    let table = B::Table { align: vec![], rows: vec![Row { cells: vec![cell("A", true), cell("B", true)] }, Row { cells: vec![cell("1", false), cell("2", false)] }], caption: vec![] };
    assert_eq!(text(&doc(vec![callout("example", vec![table])])), "{{info}}\n|=A|=B\n|1|2\n{{/info}}");
    // a title alone
    assert_eq!(text(&doc(vec![titled("warning", "Title only", vec![])])), "{{warning}}\n**Title only**\n{{/warning}}");
}

// spec: XWIKI-165
#[test]
fn xwiki_165_a_group_a_box_and_the_toc_are_written_as_the_editor_keeps_them_also_with_a_callout_inside() {
    let body = vec![ptext("Body."), titled("note", "Short", vec![ptext("A summary.")])];
    let o = text(&layout_of("article", body.clone()));
    assert!(o.contains("(% class=\"col-xs-12 col-sm-8\" %)\n(((\nBody.\n\n{{info}}\n**Short**\n\nA summary.\n{{/info}}\n)))\n\n(% class=\"col-xs-12 col-sm-4\" %)\n(((\n{{box title=\"**Contents**\"}}\n{{toc/}}\n{{/box}}\n)))"), "{o}");
    assert_eq!(text(&with(vec![prop("toc", PropValue::Bool(true)), prop("toc-start", PropValue::Int(2))], vec![ptext("x")])), "{{toc start=\"2\"/}}\n\nx");
    assert_eq!(text(&layout_of("minutes", vec![ptext("x")])), "{{box cssClass=\"box floatinginfobox\" title=\"**Summary**\"}}\n{{toc start=\"2\"/}}\n{{/box}}\n\nx");
}

// spec: XWIKI-165
#[test]
fn xwiki_165_an_empty_cell_is_one_space_in_a_header_row_too_and_in_the_properties_of_the_techdoc() {
    let table = B::Table {
        align: vec![],
        rows: vec![Row { cells: vec![cell("Empty head", true), cell("", true)] }, Row { cells: vec![cell("", false), cell("", false)] }, Row { cells: vec![cell("b", false), cell("", false), cell("x", false)] }],
        caption: vec![],
    };
    assert_eq!(text(&doc(vec![ptext("Before."), table, ptext("After.")])), "Before.\n\n|=Empty head|= \n| | \n|b| |x\n\nAfter.");
    // the last cell of the page stays empty: the space is the end of the text
    let last = B::Table { align: vec![], rows: vec![Row { cells: vec![cell("1", false), cell("", false)] }], caption: vec![] };
    assert_eq!(text(&doc(vec![last])), "|1| ");
    let o = text(&layout_of("techdoc", vec![ptext("x")]));
    assert!(o.starts_with("|=Dokumenttyp| \n|=Service| \n"), "{o}");
}

// spec: XWIKI-165
#[test]
fn xwiki_165_a_hard_break_is_a_line_end_and_two_backslashes_at_the_start_of_the_next_line() {
    assert_eq!(text(&doc(vec![para(vec![t("line one"), I::LineBreak, t("line two")])])), "line one\n\\\\line two");
    // on one line (a cell, a list item, a heading) the break is `\\` alone and a soft break a space: a line end would end the row or the item
    let table = B::Table { align: vec![], rows: vec![Row { cells: vec![Cell { header: false, colspan: 1, rowspan: 1, content: vec![t("a"), I::LineBreak, t("b"), I::SoftBreak, t("c")] }] }], caption: vec![] };
    assert_eq!(text(&doc(vec![table])), "|a\\\\b c");
    let item = ListItem { checked: None, blocks: vec![para(vec![t("a"), I::LineBreak, t("b")])] };
    assert_eq!(text(&doc(vec![B::List { ordered: false, start: None, items: vec![item] }])), "* a\\\\b");
}

// spec: XWIKI-165
#[test]
fn xwiki_165_an_empty_code_block_is_on_one_line_a_nested_quote_that_ends_the_quote_has_an_empty_line_after_it_and_footnotes_are_put_at_the_end() {
    assert_eq!(text(&doc(vec![B::Code { language: String::new(), text: String::new() }])), "{{code}}{{/code}}");
    assert_eq!(text(&doc(vec![B::Code { language: "rust".into(), text: String::new() }])), "{{code language=\"rust\"}}{{/code}}");
    let quote = B::Quote { blocks: vec![ptext("A quote"), ptext("second"), B::Quote { blocks: vec![ptext("nested")] }] };
    assert_eq!(text(&doc(vec![quote, ptext("After.")])), "> A quote\n>\n> second\n>> nested\n> \n\nAfter.");
    let with_note = Doc { blocks: vec![para(vec![t("Claim"), I::FootnoteRef { id: "1".into() }])], footnotes: vec![Footnote { id: "1".into(), blocks: vec![ptext("Note.")] }], ..Doc::default() };
    assert_eq!(text(&with_note), "Claim{{footnote}}Note.{{/footnote}}\n\n{{putFootnotes/}}");
    let unused = Doc { blocks: vec![ptext("Claim")], footnotes: vec![Footnote { id: "1".into(), blocks: vec![ptext("Note.")] }], ..Doc::default() };
    assert_eq!(text(&unused), "Claim");
}

// spec: XWIKI-167
#[test]
fn xwiki_167_an_empty_callout_has_its_kind_as_its_title_and_an_empty_gallery_is_left_out() {
    assert_eq!(text(&doc(vec![callout("note", vec![])])), "{{info}}\n**Note**\n{{/info}}");
    assert_eq!(text(&doc(vec![callout("tip", vec![para(vec![])])])), "{{success}}\n**Tip**\n{{/success}}");
    assert_eq!(text(&doc(vec![callout("hint", vec![])])), "{{success}}\n**Tip**\n{{/success}}", "an alias is the name of its type, as Shale shows it");
    assert_eq!(text(&doc(vec![callout("idea", vec![])])), "{{info}}\n**Idea**\n{{/info}}", "a word of the vault's own is written with a capital");
    assert_eq!(text(&with(vec![prop("language", PropValue::Text("de".into()))], vec![callout("warning", vec![])])), "{{warning}}\n**Warnung**\n{{/warning}}");
    // nested: the outer has the inner one as its body
    assert_eq!(text(&doc(vec![titled("info", "Outer", vec![callout("bug", vec![])])])), "{{info}}\n**Outer**\n\n{{error}}\n**Bug**\n{{/error}}\n{{/info}}");
    // a title of its own is kept, and an empty gallery is nothing
    assert_eq!(text(&doc(vec![titled("note", "Mine", vec![])])), "{{info}}\n**Mine**\n{{/info}}");
    assert_eq!(text(&doc(vec![ptext("a"), callout("gallery", vec![]), ptext("b")])), "a\n\nb");
    assert_eq!(text(&doc(vec![titled("gallery", "Pictures", vec![])])), "{{info}}\n**Pictures**\n{{/info}}");
}

// spec: XWIKI-168
#[test]
fn xwiki_168_a_bar_is_escaped_in_the_text_of_a_cell_and_never_in_the_bars_of_a_picture_or_a_link() {
    let picture = I::Embed { key: "pic.png".into(), url: None, alt: "a|b".into(), title: String::new(), width: Some(20) };
    let link = I::Link { key: Some("Other note.md".into()), url: None, colour: None, anchor: None, content: vec![t("x|y")] };
    let web = I::Link { key: None, url: Some("https://x.org/a?b=1|2".into()), colour: None, anchor: None, content: vec![t("p|q")] };
    let table =
        B::Table { align: vec![], rows: vec![Row { cells: vec![Cell { header: false, colspan: 1, rowspan: 1, content: vec![t("a|b "), picture, t(" "), link, t(" "), web, t(" "), I::Code { text: "c|d".into() }] }] }], caption: vec![] };
    assert_eq!(text(&doc(vec![table])), "|a~|b [[image:pic.png||alt=\"a b\" width=\"20\"]] [[x~|y>>doc:Space.Other note.WebHome]] [[p~|q>>https://x.org/a?b=1|2]] {{{c~|d}}}");
    // outside a cell nothing is escaped
    assert_eq!(text(&doc(vec![para(vec![t("a|b")])])), "a|b");
}

// spec: XWIKI-165
#[test]
fn xwiki_165_each_layout_is_the_page_the_editor_keeps() {
    let figure = B::Figure { key: "pic.png".into(), url: None, alt: String::new(), title: String::new(), caption: vec![t("Figure 1: Sea")], width: None };
    for name in ["simple", "article", "encyclopedia", "minutes", "techdoc"] {
        let mut props = vec![prop("xwiki-layout", PropValue::Text(name.into()))];
        if name == "techdoc" {
            props.push(prop("service", PropValue::Text("Mail".into())));
            props.push(prop("status", PropValue::Text("Draft".into())));
        }
        let blocks = vec![
            heading(1, &format!("Layout {name}")),
            callout("lead", vec![ptext("The lead.")]),
            callout("infobox", vec![ptext("Facts.")]),
            titled("summary", "Short", vec![ptext("A summary.")]),
            heading(2, "Part"),
            ptext("Body."),
            figure.clone(),
        ];
        let expected = match name {
            "simple" => include_str!("../tests/golden/layout-simple.xwiki"),
            "article" => include_str!("../tests/golden/layout-article.xwiki"),
            "encyclopedia" => include_str!("../tests/golden/layout-encyclopedia.xwiki"),
            "minutes" => include_str!("../tests/golden/layout-minutes.xwiki"),
            _ => include_str!("../tests/golden/layout-techdoc.xwiki"),
        };
        assert_eq!(text(&with(props, blocks)), expected.trim_end_matches('\n'), "{name}");
    }
}

/// The player the writer makes of the attachment `name` shown at `path`, with the `type` (empty: none) and the width.
fn player(name: &str, path: &str, kind: &str, width: &str) -> String {
    let kind = if kind.is_empty() { String::new() } else { format!(" type=\"{kind}\"") };
    format!("{{{{html}}}}<video controls preload=\"metadata\" style=\"max-width:100%\"{width}><source src=\"{path}\"{kind}><a href=\"{path}\">{name}</a></video>{{{{/html}}}}")
}

/// The player as a block of its own, in the form the editor keeps (XWIKI-165): the macro and its content on three lines.
fn block(player: &str) -> String {
    player.replacen("{{html}}", "{{html}}\n", 1).replacen("{{/html}}", "\n{{/html}}", 1)
}

fn embed(key: &str, alt: &str, width: Option<u32>) -> I {
    I::Embed { key: key.into(), url: None, alt: alt.into(), title: String::new(), width }
}

// spec: XWIKI-146
#[test]
fn xwiki_146_a_video_embed_alone_on_its_line_is_the_fixed_html_player_as_a_block_of_three_lines() {
    let figure = B::Figure { key: "clip.mp4".into(), url: None, alt: "clip.mp4".into(), title: String::new(), caption: vec![], width: None };
    let expected = block(&player("clip.mp4", "/ctx/bin/download/Space/Note/WebHome/clip.mp4", "video/mp4", ""));
    assert_eq!(text(&doc(vec![figure.clone()])), expected);
    assert_eq!(expected.lines().count(), 3, "the macro, the player and the end of the macro, each on its line");
    // a width of the embed is the width of the video element
    let wide = B::Figure { key: "clip.mp4".into(), url: None, alt: String::new(), title: String::new(), caption: vec![], width: Some(480) };
    assert_eq!(text(&doc(vec![wide])), block(&player("clip.mp4", "/ctx/bin/download/Space/Note/WebHome/clip.mp4", "video/mp4", " width=\"480\"")));
    // with a caption line it is a figure group
    let captioned = B::Figure { key: "clip.mp4".into(), url: None, alt: "clip.mp4".into(), title: String::new(), caption: vec![t("A talk")], width: None };
    assert_eq!(text(&doc(vec![captioned])), page(&["(% class=\"figure\" %)\n(((", &expected, "", "//A talk//", ")))"]));
}

// spec: XWIKI-146
#[test]
fn xwiki_146_each_video_kind_has_its_type_by_the_extension_in_any_case_and_a_mov_has_none() {
    for (key, kind) in [("clip.mp4", "video/mp4"), ("clip.m4v", "video/mp4"), ("clip.webm", "video/webm"), ("clip.ogv", "video/ogg"), ("clip.mov", ""), ("LOUD.MP4", "video/mp4")] {
        let got = text(&doc(vec![para(vec![embed(key, key, None)])]));
        assert_eq!(got, block(&player(key, &format!("/ctx/bin/download/Space/Note/WebHome/{key}"), kind, "")), "{key}");
        assert_eq!(got.contains("type="), !kind.is_empty(), "{key}");
    }
}

// spec: XWIKI-146
#[test]
fn xwiki_146_a_video_in_a_line_a_list_a_callout_and_a_cell_is_the_same_player() {
    let p = player("clip.mp4", "/ctx/bin/download/Space/Note/WebHome/clip.mp4", "video/mp4", "");
    assert_eq!(text(&doc(vec![para(vec![t("See "), embed("clip.mp4", "clip.mp4", None), t(" here.")])])), format!("See {p} here."));
    let item = |content: Vec<I>| ListItem { checked: None, blocks: vec![para(content)] };
    assert_eq!(text(&doc(vec![B::List { ordered: false, start: None, items: vec![item(vec![embed("clip.mp4", "clip.mp4", None)])] }])), format!("* {p}"));
    let o = text(&doc(vec![titled("info", "A video", vec![B::Figure { key: "clip.mp4".into(), url: None, alt: String::new(), title: String::new(), caption: vec![], width: None }])]));
    assert_eq!(o, format!("{{{{info}}}}\n**A video**\n\n{}\n{{{{/info}}}}", block(&p)));
    let table = B::Table { align: vec![Align::None], rows: vec![Row { cells: vec![cell("A", true)] }, Row { cells: vec![Cell { content: vec![embed("clip.mp4", "clip.mp4", None)], ..cell("", false) }] }], caption: vec![] };
    assert_eq!(text(&doc(vec![table])), format!("|=A\n|{p}"));
}

// spec: XWIKI-146
#[test]
fn xwiki_146_a_link_to_a_video_a_sound_and_the_other_files_stay_links() {
    let link = |key: &str, label: &str| I::Link { key: Some(key.into()), url: None, colour: None, anchor: None, content: vec![t(label)] };
    assert_eq!(text(&doc(vec![para(vec![link("clip.mp4", "clip.mp4")])])), "[[clip.mp4>>attach:clip.mp4]]");
    // embeds of what is no video to play: its text, as before
    for key in ["clip.mkv", "clip.avi", "sound.mp3", "noext", "doc.pdf"] {
        let o = xw(&doc(vec![para(vec![embed(key, "shown", None)])]));
        assert_eq!(o.text, "shown", "{key}");
        assert!(!o.text.contains("{{html"), "{key}");
    }
}

// spec: XWIKI-146
#[test]
fn xwiki_146_without_a_download_path_a_video_is_the_link_with_the_text_of_the_embed() {
    let mut s = stub();
    s.no_player = true;
    assert_eq!(write(&doc(vec![para(vec![embed("clip.mp4", "A clip", Some(200))])]), &mut s).text, "[[A clip>>attach:clip.mp4]]");
    let mut s = stub();
    s.no_player = true;
    // an older host sends no text: the name
    assert_eq!(write(&doc(vec![para(vec![embed("clip.webm", "", None)])]), &mut s).text, "[[clip.webm>>attach:clip.webm]]");
    // the attachment is still listed
    let mut s = stub();
    s.no_player = true;
    let listed = write(&with(vec![prop("xwiki-attachments", PropValue::Bool(true))], vec![para(vec![embed("clip.mp4", "clip.mp4", None)])]), &mut s).text;
    assert!(listed.contains("attach:clip.mp4"), "{listed}");
}

// spec: XWIKI-146, XWIKI-037
#[test]
fn xwiki_146_a_hostile_file_name_cannot_end_the_macro_a_cell_or_the_element() {
    for key in ["quote", "macro", "bar", "amp", "umlaut", "space"] {
        let o = text(&doc(vec![para(vec![embed(key, "", None)])]));
        // exactly the one macro: one start, one end, at the two ends of the text, one element of each kind
        assert!(o.starts_with("{{html}}\n<video ") && o.ends_with("</video>\n{{/html}}"), "{key}: {o}");
        let inner = &o["{{html}}\n".len()..o.len() - "\n{{/html}}".len()];
        assert!(!inner.contains(['{', '}', '|', '\n']) && !inner.contains("<script"), "{key}: {inner}");
        assert_eq!(inner.matches('<').count(), 5, "{key}: video, source, a and the two end tags only: {inner}");
        assert_eq!(inner.matches("</a>").count(), 1, "{key}");
    }
    let shown = |key: &str| text(&doc(vec![para(vec![embed(key, "", None)])]));
    assert!(shown("macro").contains(">x&#123;&#123;/html&#125;&#125;&#123;&#123;groovy&#125;&#125;.mp4</a>"), "{}", shown("macro"));
    assert!(shown("bar").contains(">a&#124;b.mp4</a>"));
    assert!(shown("amp").contains(">a&amp;b &#39;c&#39;.mp4</a>"));
    assert!(shown("quote").contains(">a&quot;&gt;&lt;script&gt;.mp4</a>"));
    assert!(shown("umlaut").contains(">Größe ä.mp4</a>"));
    // the path is percent-encoded (the stub's resolver does it), also for the umlaut and the space
    assert!(shown("space").contains("src=\"/ctx/bin/download/Space/Note/WebHome/my%20clip.mp4\""));
    assert!(shown("umlaut").contains("Gr%C3%B6%C3%9Fe%20%C3%A4.mp4\""));
}

//

const PATH: &str = "/ctx/bin/download/Space/Note/WebHome/clip.mp4";

/// A figure group of `image` and the already written `caption` (the italics of its lines included).
fn group(image: &str, caption: &str) -> String {
    page(&["(% class=\"figure\" %)\n(((", &block(image), "", caption, ")))"])
}

fn video_figure(alt: &str, title: &str, caption: Vec<I>, width: Option<u32>) -> B {
    B::Figure { key: "clip.mp4".into(), url: None, alt: alt.into(), title: title.into(), caption, width }
}

fn captions() -> Vec<Property> {
    vec![prop("xwiki-captions", PropValue::Bool(true))]
}

// spec: XWIKI-146, XWIKI-087
#[test]
fn xwiki_146_the_label_of_a_video_alone_on_its_line_is_its_caption_in_the_figure_group() {
    let p = player("clip.mp4", PATH, "video/mp4", "");
    let expected = group(&p, "//A clip//");
    let o = xw(&doc(vec![video_figure("A clip", "", vec![], None)]));
    assert_eq!(o.text, expected);
    assert!(o.warnings.is_empty(), "nothing is dropped any more: {:?}", o.warnings);
    // a paragraph that is only the video is the same
    assert_eq!(text(&doc(vec![para(vec![embed("clip.mp4", "A clip", None)])])), expected);
    // the width works with a label, and the player is the one a video without a label has
    let wide = player("clip.mp4", PATH, "video/mp4", " width=\"300\"");
    assert_eq!(text(&doc(vec![video_figure("A clip", "", vec![], Some(300))])), group(&wide, "//A clip//"));
    // white space of the label is folded to one line
    assert_eq!(text(&doc(vec![video_figure("A \n  clip", "", vec![], None)])), expected);
}

// spec: XWIKI-146, XWIKI-087
#[test]
fn xwiki_146_a_written_caption_with_the_same_words_is_shown_once_another_follows_the_label() {
    let p = player("clip.mp4", PATH, "video/mp4", "");
    // the same words (white space folded, case ignored): the written caption only, as it was written
    assert_eq!(text(&doc(vec![video_figure("A  Clip", "", vec![t("a clip")], None)])), group(&p, "//a clip//"));
    assert_eq!(text(&doc(vec![video_figure("A clip", "", vec![I::Strong { content: vec![t("A CLIP")] }], None)])), group(&p, "//**A CLIP**//"));
    // another caption: the label first and the written one on the next line of the same caption, each line in its own italics
    let both = text(&doc(vec![video_figure("A clip", "", vec![t("Written")], None)]));
    assert_eq!(both, group(&p, "//A clip//\n//Written//"));
    assert_eq!(both.matches("//").count(), 4);
}

// spec: XWIKI-146, XWIKI-087
#[test]
fn xwiki_146_a_title_that_is_a_caption_follows_the_same_rule_as_a_written_caption() {
    let p = player("clip.mp4", PATH, "video/mp4", "");
    let on = |blocks: Vec<B>| text(&with(captions(), blocks));
    // title equal to the label: once; another title: the label first
    assert_eq!(on(vec![video_figure("A clip", "a  CLIP", vec![], None)]), group(&p, "//a  CLIP//"));
    assert_eq!(on(vec![video_figure("A clip", "The title", vec![], None)]), group(&p, "//A clip//\n//The title//"));
    // a written caption wins over the title, as for a picture
    assert_eq!(on(vec![video_figure("A clip", "The title", vec![t("Written")], None)]), group(&p, "//A clip//\n//Written//"));
    // the page does not make captions of titles: the label alone
    assert_eq!(text(&doc(vec![video_figure("A clip", "The title", vec![], None)])), group(&p, "//A clip//"));
    // no label: the title alone, as before
    assert_eq!(on(vec![video_figure("clip.mp4", "The title", vec![], None)]), group(&p, "//The title//"));
    // a paragraph that is only the video with a title
    let line = para(vec![I::Embed { key: "clip.mp4".into(), url: None, alt: "A clip".into(), title: "The title".into(), width: None }]);
    assert_eq!(on(vec![line]), group(&p, "//A clip//\n//The title//"));
}

// spec: XWIKI-146
#[test]
fn xwiki_146_the_label_of_a_video_in_a_line_a_list_a_cell_a_heading_and_a_quote_is_in_italics_after_the_player() {
    let p = player("clip.mp4", PATH, "video/mp4", "");
    let v = || embed("clip.mp4", "A clip", None);
    assert_eq!(text(&doc(vec![para(vec![t("See "), v(), t(" here.")])])), format!("See {p} //A clip// here."));
    let item = ListItem { checked: None, blocks: vec![para(vec![v()])] };
    assert_eq!(text(&doc(vec![B::List { ordered: false, start: None, items: vec![item] }])), format!("* {p} //A clip//"));
    assert_eq!(text(&doc(vec![B::Heading { level: 2, content: vec![t("Talk "), v()] }])), format!("== Talk {p} //A clip// =="));
    assert_eq!(text(&doc(vec![B::Quote { blocks: vec![para(vec![v()])] }])), format!("> {p} //A clip//"));
    let table = B::Table { align: vec![Align::None], rows: vec![Row { cells: vec![cell("A", true)] }, Row { cells: vec![Cell { content: vec![v()], ..cell("", false) }] }], caption: vec![] };
    assert_eq!(text(&doc(vec![table])), format!("|=A\n|{p} //A clip//"));
    // a title is no caption inside a line, even when the page makes captions of titles
    let titled = I::Embed { key: "clip.mp4".into(), url: None, alt: "A clip".into(), title: "T".into(), width: None };
    assert_eq!(text(&with(captions(), vec![para(vec![t("See "), titled])])), format!("See {p} //A clip//"));
}

// spec: XWIKI-146
#[test]
fn xwiki_146_a_label_that_is_the_file_name_or_empty_is_no_caption_and_the_link_has_none() {
    let p = player("clip.mp4", PATH, "video/mp4", "");
    for alt in ["", "   ", "clip.mp4", " clip.mp4 "] {
        assert_eq!(text(&doc(vec![video_figure(alt, "", vec![], None)])), block(&p), "{alt:?}");
        assert_eq!(text(&doc(vec![para(vec![t("x "), embed("clip.mp4", alt, None)])])), format!("x {p}"), "{alt:?}");
    }
    // the vault name and the attachment name of a file that has two
    let own = player("folder_own.mp4", "/ctx/bin/download/Space/Note/WebHome/folder_own.mp4", "video/mp4", "");
    for alt in ["own.mp4", "folder_own.mp4"] {
        let figure = B::Figure { key: "folder/own.mp4".into(), url: None, alt: alt.into(), title: String::new(), caption: vec![], width: None };
        assert_eq!(text(&doc(vec![figure])), block(&own), "{alt}");
    }
    let figure = B::Figure { key: "folder/own.mp4".into(), url: None, alt: "own".into(), title: String::new(), caption: vec![], width: None };
    assert_eq!(text(&doc(vec![figure])), group(&own, "//own//"));
    // without a download path the link has the label as its text and no caption is added
    let mut s = stub();
    s.no_player = true;
    let link = "[[A clip>>attach:clip.mp4]]";
    assert_eq!(write(&doc(vec![video_figure("A clip", "", vec![], None)]), &mut s).text, link);
    let mut s = stub();
    s.no_player = true;
    assert_eq!(write(&doc(vec![video_figure("A clip", "", vec![t("Written")], None)]), &mut s).text, group(link, "//Written//"));
}

// spec: XWIKI-146, XWIKI-037
#[test]
fn xwiki_146_the_label_is_escaped_and_never_in_the_html() {
    let p = player("clip.mp4", PATH, "video/mp4", "");
    let hostile = "a//b {{/html}} ]] x/";
    let escaped = "a~/~/b ~{~{/html~}~} ~]~] x~/";
    assert_eq!(text(&doc(vec![para(vec![t("See "), embed("clip.mp4", hostile, None), t(" here.")])])), format!("See {p} //{escaped}// here."));
    assert_eq!(text(&doc(vec![video_figure(hostile, "", vec![], None)])), group(&p, &format!("//{escaped}//")));
    // a bar in a cell is escaped, and in a figure it is only text
    let table = B::Table { align: vec![Align::None], rows: vec![Row { cells: vec![cell("A", true)] }, Row { cells: vec![Cell { content: vec![embed("clip.mp4", "a|b", None)], ..cell("", false) }] }], caption: vec![] };
    assert_eq!(text(&doc(vec![table])), format!("|=A\n|{p} //a~|b//"));
    assert_eq!(text(&doc(vec![video_figure("a|b", "", vec![], None)])), group(&p, "//a|b//"));
    // the player is byte for byte the one of a video with no label, whatever the label holds
    for label in ["<b>x</b> & \"q\" '{{groovy}}'", hostile, "a|b"] {
        let o = text(&doc(vec![video_figure(label, "", vec![], None)]));
        let (from, to) = (o.find("{{html}}").unwrap(), o.find("{{/html}}").unwrap() + "{{/html}}".len());
        assert_eq!(&o[from..to], block(&p), "{label}");
        assert_eq!((o.matches("{{html}}").count(), o.matches("{{/html}}").count()), (1, 1), "{label}: {o}");
        assert!(!o[from..to].contains(label.split(' ').next().unwrap()), "{label}");
    }
    assert!(text(&doc(vec![video_figure("{{groovy}}x", "", vec![], None)])).contains("//~{~{groovy~}~}x//"));
}

// spec: XWIKI-146, XWIKI-091, XWIKI-080
#[test]
fn xwiki_146_a_video_with_a_label_in_a_gallery_and_the_article_layout() {
    let p = player("clip.mp4", PATH, "video/mp4", "");
    let cap = group(&p, "//A clip//");
    // a gallery with a video is an ordinary callout and the same rules hold in it
    let pic = B::Figure { key: "pic.png".into(), url: None, alt: String::new(), title: String::new(), caption: vec![], width: None };
    let o = text(&doc(vec![titled("gallery", "Videos", vec![pic, video_figure("A clip", "", vec![], None)])]));
    assert_eq!(o, format!("{{{{info}}}}\n**Videos**\n\n[[image:pic.png]]\n\n{cap}\n{{{{/info}}}}"));
    // the article layout puts a captioned figure in the side column, a video with a label too
    let article = text(&with(vec![prop("xwiki-layout", PropValue::Text("article".into()))], vec![ptext("Body"), video_figure("A clip", "", vec![], None)]));
    let (side, at) = (article.find("col-sm-4").unwrap(), article.find(&cap).unwrap());
    assert!(side < at, "{article}");
    assert!(article.find("Body").unwrap() < side && article.matches(&block(&p)).count() == 1, "{article}");
}
