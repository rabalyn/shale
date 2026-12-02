//! XWIKI-030 to XWIKI-037: golden pairs of Markdown and XWiki 2.1 syntax, and the escaping.

use super::writer::{write, Attachment, Output, Resolver};
use std::collections::HashMap;

#[derive(Default)]
struct Stub {
    pages: HashMap<&'static str, &'static str>,
    files: HashMap<&'static str, (&'static str, bool)>,
}

impl Resolver for Stub {
    fn page(&mut self, target: &str) -> Option<String> {
        self.pages.get(target).map(|r| r.to_string())
    }

    fn attachment(&mut self, target: &str) -> Option<Attachment> {
        self.files.get(target).map(|(name, image)| Attachment { name: name.to_string(), image: *image })
    }
}

fn stub() -> Stub {
    let mut s = Stub::default();
    s.pages.insert("Other note", "Space.Other note.WebHome");
    s.files.insert("pic.png", ("pic.png", true));
    s.files.insert("doc.pdf", ("doc.pdf", false));
    s
}

fn xw(md: &str) -> Output {
    write(md, &mut stub())
}

fn text(md: &str) -> String {
    xw(md).text
}

// spec: XWIKI-030
#[test]
fn xwiki_030_headings_text_and_the_title() {
    // the first `#` heading is the title and is not repeated
    let o = xw("# Title\n\n## Sub\n\nText **bold** and *it* and _it_ ~~gone~~ `x`.\n\n### Deep\n\n---\n\nEnd\n");
    assert_eq!(o.title.as_deref(), Some("Title"));
    assert_eq!(o.text, "== Sub ==\n\nText **bold** and //it// and //it// --gone-- {{{x}}}.\n\n=== Deep ===\n\n----\n\nEnd\n");
    // the property wins, and a first heading that says the same is dropped
    let o = xw("---\ntitle: My Title\n---\n# My title\n\nText\n");
    assert_eq!((o.title.as_deref(), o.text.as_str()), (Some("My Title"), "Text\n"));
    // a first heading that is not the title stays
    assert_eq!(text("---\ntitle: Other\n---\n# Head\n\nText\n"), "= Head =\n\nText\n");
    // a note with no title at all
    assert_eq!(xw("Just text\n").title, None);
}

// spec: XWIKI-030
#[test]
fn xwiki_030_what_xwiki_would_read_as_markup_is_escaped() {
    assert_eq!(text("Literal // and ** and ## and [[ and {{ here.\n"), "Literal ~/~/ and ~*~* and ~#~# and ~[~[ and ~{~{ here.\n");
    assert_eq!(text("a ~ b \\ c\n"), "a ~~ b ~\\ c\n");
    // the start of a line
    assert_eq!(text("; semi\n"), "~; semi\n");
    // HTML is no markup of XWiki 2.1 and is never written as a macro that runs it
    let html = text("<b>x</b> <script>alert(1)</script>\n");
    assert!(html.contains("<b>x</b>") && !html.contains("{{html"), "{html}");
    // code with a `}}}` in it is not written as verbatim text
    assert_eq!(text("`a }}} b`\n"), "##a ~}~}~} b##\n");
}

// spec: XWIKI-031
#[test]
fn xwiki_031_lists_nest_by_their_marker_and_quotes_by_their_depth() {
    assert_eq!(text("- a\n  - b\n    - c\n- d\n"), "* a\n** b\n*** c\n* d\n");
    assert_eq!(text("1. one\n2. two\n"), "1. one\n1. two\n");
    assert_eq!(text("1. a\n   - b\n"), "1. a\n1* b\n");
    assert_eq!(text("- a\n  1. b\n"), "* a\n*1. b\n");
    assert_eq!(text("- [ ] todo\n- [x] done\n"), "* ☐ todo\n* ☑ done\n");
    assert_eq!(text("> a\n> > b\n"), "> a\n>> b\n");
}

// spec: XWIKI-032
#[test]
fn xwiki_032_code_keeps_its_text_and_a_macro_end_in_it_does_not_end_the_block() {
    assert_eq!(text("```rust\nlet x = 1;\n  indented\n```\n"), "{{code language=\"rust\"}}\nlet x = 1;\n  indented\n{{/code}}\n");
    assert_eq!(text("```\nplain\n```\n"), "{{code}}\nplain\n{{/code}}\n");
    assert_eq!(text("```mermaid\ngraph TD; A-->B;\n```\n"), "{{code language=\"mermaid\"}}\ngraph TD; A-->B;\n{{/code}}\n");
    let inner = text("```\n{{/code}} evil\n```\n");
    assert_eq!(inner.matches("{{/code}}").count(), 1, "only the end of the block ends it: {inner}");
}

// spec: XWIKI-033
#[test]
fn xwiki_033_tables_have_a_header_row_and_escaped_bars_and_the_alignment_is_reported() {
    assert_eq!(text("| A | B |\n|---|---|\n| 1 | a\\|b |\n"), "|=A|=B\n|1|a~|b\n");
    let o = xw("| A | B |\n|---|:-:|\n| 1 | 2 |\n");
    assert_eq!(o.text, "|=A|=B\n|1|2\n");
    assert!(o.warnings.iter().any(|w| w.contains("alignment")), "{:?}", o.warnings);
}

// spec: XWIKI-034
#[test]
fn xwiki_034_callouts_are_the_boxes_of_the_stock_xwiki_and_nest() {
    assert_eq!(text("> [!warning] Careful\n> Text here\n"), "{{warning}}\n**Careful**\n\nText here\n\n{{/warning}}\n");
    assert!(text("> [!tip] T\n> x\n").starts_with("{{success}}\n"));
    assert!(text("> [!danger] T\n> x\n").starts_with("{{error}}\n"));
    assert!(text("> [!bug] T\n> x\n").starts_with("{{error}}\n"));
    assert!(text("> [!note] T\n> x\n").starts_with("{{info}}\n"));
    assert!(text("> [!question] T\n> x\n").starts_with("{{info}}\n"));
    let nested = text("> [!info] Outer\n> a\n>\n> > [!warning] Inner\n> > b\n");
    assert!(nested.starts_with("{{info}}\n") && nested.contains("{{warning}}") && nested.trim_end().ends_with("{{/info}}") && nested.contains("{{/warning}}\n\n{{/info}}"), "{nested}");
}

// spec: XWIKI-035
#[test]
fn xwiki_035_links_footnotes_and_what_is_not_pushed() {
    assert_eq!(text("See [[Other note]] and [[Missing|gone]] and [text](https://x.org/a) and [m](mailto:a@b.c).\n"), "See [[Other note>>doc:Space.Other note.WebHome]] and gone and [[text>>https://x.org/a]] and [[m>>mailto:a@b.c]].\n");
    assert_eq!(text("A link [[Other note|with label]] and [local](notes/x.md).\n"), "A link [[with label>>doc:Space.Other note.WebHome]] and local.\n");
    assert_eq!(text("Claim[^1] done.\n\n[^1]: The source.\n"), "Claim{{footnote}}The source.{{/footnote}} done.\n");
}

// spec: XWIKI-036
#[test]
fn xwiki_036_pictures_are_attachments_and_a_formula_is_its_tex() {
    assert_eq!(text("![[pic.png]]\n"), "[[image:pic.png]]\n");
    assert_eq!(text("The file ![[pic.png|200]] inline and [[doc.pdf]].\n"), "The file [[image:pic.png||width=\"200\"]] inline and [[doc.pdf>>attach:doc.pdf]].\n");
    assert_eq!(text("![alt](https://example.org/p.png)\n"), "[[image:https://example.org/p.png]]\n");
    // an embed of something that is not pushed is its text
    let o = xw("![[secret.png]]\n");
    assert_eq!(o.text, "secret.png\n");
    assert!(o.warnings.iter().any(|w| w.contains("not pushed")));
    // formulas
    let f = xw("$$\na^2 + b^2\n$$\n\nInline $x^2$ here.\n");
    assert!(f.text.contains("{{code language=\"latex\"}}\na^2 + b^2\n{{/code}}") && f.text.contains("{{{$x^2$}}}"), "{}", f.text);
    assert!(f.warnings.iter().any(|w| w.contains("formula")));
}

// spec: XWIKI-037
#[test]
fn xwiki_037_front_matter_is_not_written_and_plain_writing_is_said() {
    let o = xw("---\ntitle: T\ntags: [a, b]\nowner: x@y.z\n---\nBody\n");
    assert_eq!(o.text, "Body\n");
    assert!(!o.text.contains("owner") && !o.text.contains("tags"));
    assert!(o.warnings.is_empty(), "{:?}", o.warnings);
}
