//! The guard of the move (EXT-141, XWIKI-030 to XWIKI-037 and XWIKI-073 to XWIKI-093): the golden pairs of Markdown and XWiki 2.1 syntax of the writer that lived
//! in `src/xwiki_export/`, now through the two halves it became: the host's parser (`sink_doc::build`, Shale's own Markdown dialect, EXT-149) makes the tree and the
//! crate's writer (`shale_addon_xwiki::writer`) writes it. **The expected text is the one of the old writer, case for case**; the differences are the ones the move
//! made on purpose and each is marked where it is (the warnings of what the host cannot draw or map are the host's now).

use crate::sink_doc::{build, FileTarget, Targets};
use shale_addon_xwiki::writer::{write, Attachment, Output, Resolver};
use std::collections::{HashMap, HashSet};

/// What the two halves ask of the plan: the notes and files that are in it, and the diagrams the host drew.
#[derive(Default)]
struct Stub {
    pages: HashMap<&'static str, (&'static str, &'static str)>,
    files: HashMap<&'static str, (&'static str, bool)>,
    drawn: HashSet<u32>,
}

impl Targets for Stub {
    fn page(&mut self, target: &str) -> Option<String> {
        self.pages.get(target).map(|(key, _)| key.to_string())
    }

    fn file(&mut self, target: &str) -> Option<FileTarget> {
        self.files.get(target).map(|(name, image)| FileTarget { key: target.to_string(), name: name.to_string(), image: *image })
    }

    fn drawn(&mut self, n: u32) -> bool {
        self.drawn.contains(&n)
    }
}

impl Resolver for Stub {
    fn page(&mut self, key: &str) -> Option<String> {
        self.pages.values().find(|(k, _)| *k == key).map(|(_, reference)| reference.to_string())
    }

    fn attachment(&mut self, key: &str) -> Option<Attachment> {
        self.files.get(key).map(|(name, image)| Attachment { name: name.to_string(), image: *image })
    }

    fn render(&mut self, block: u32) -> Option<Attachment> {
        self.drawn.contains(&block).then(|| Attachment { name: format!("mermaid-{block}.png"), image: true })
    }

    fn download_path(&mut self, name: &str) -> Option<String> {
        Some(format!("/wiki/bin/download/Space/WebHome/{}", shale_addon_xwiki::names::encode(name)))
    }
}

fn stub(md: &str) -> Stub {
    let mut s = Stub::default();
    s.pages.insert("Other note", ("Other note.md", "Space.Other note.WebHome"));
    s.files.insert("pic.png", ("pic.png", true));
    s.files.insert("doc.pdf", ("doc.pdf", false));
    s.files.insert("clip.mp4", ("clip.mp4", false));
    s.files.insert("clip.webm", ("clip.webm", false));
    s.files.insert("sound.mp3", ("sound.mp3", false));
    s.files.insert("clip.mkv", ("clip.mkv", false));
    s.files.insert("clip.mov", ("clip.mov", false));
    s.files.insert("z_media/2026/12/talk.pdf", ("talk.pdf", false));
    // the diagrams the host draws: every mermaid block but one that is no diagram (the old stub failed on a text with `broken` in it)
    let blocks = crate::sinks::choose::fences(md).into_iter().filter(|(language, _)| language == "mermaid");
    for (n, (_, source)) in blocks.enumerate() {
        if !source.contains("broken") {
            s.drawn.insert(n as u32 + 1);
        }
    }
    s
}

const PAGE_KEYS: [&str; 13] = ["xwiki-layout", "toc", "toc-start", "xwiki-children", "xwiki-attachments", "xwiki-grid", "xwiki-captions", "dokumenttyp", "service", "servicekoordinator", "team", "status", "language"];

fn xw(md: &str) -> Output {
    let mut s = stub(md);
    let keys: Vec<String> = PAGE_KEYS.iter().map(|k| k.to_string()).collect();
    let built = build(md, &keys, &mut s);
    built.doc.validate().unwrap();
    let mut out = write(&built.doc, &mut s);
    // what the host could not map or draw is said by the host now, before what the writer could not write
    let mut warnings = built.warnings;
    warnings.append(&mut out.warnings);
    Output { warnings, ..out }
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
    assert_eq!(o.text, "== Sub ==\n\nText **bold** and //it// and //it// --gone-- {{{x}}}.\n\n=== Deep ===\n\n----\n\nEnd");
    // the property wins, and a first heading that says the same is dropped
    let o = xw("---\ntitle: My Title\n---\n# My title\n\nText\n");
    assert_eq!((o.title.as_deref(), o.text.as_str()), (Some("My Title"), "Text"));
    // a first heading that is not the title stays
    assert_eq!(text("---\ntitle: Other\n---\n# Head\n\nText\n"), "= Head =\n\nText");
    // a note with no title at all
    assert_eq!(xw("Just text\n").title, None);
}

// spec: XWIKI-030
#[test]
fn xwiki_030_what_xwiki_would_read_as_markup_is_escaped() {
    assert_eq!(text("Literal // and ** and ## and [[ and {{ here.\n"), "Literal ~/~/ and ~*~* and ~#~# and ~[~[ and ~{~{ here.");
    assert_eq!(text("a ~ b \\ c\n"), "a ~~ b ~\\ c");
    // the start of a line
    assert_eq!(text("; semi\n"), "~; semi");
    // HTML is no markup of XWiki 2.1 and is never written as a macro that runs it
    let html = text("<b>x</b> <script>alert(1)</script>\n");
    assert!(html.contains("<b>x</b>") && !html.contains("{{html"), "{html}");
    // code with a `}}}` in it is not written as verbatim text
    assert_eq!(text("`a }}} b`\n"), "##a ~}~}~} b##");
}

// spec: XWIKI-031
#[test]
fn xwiki_031_lists_nest_by_their_marker_and_quotes_by_their_depth() {
    assert_eq!(text("- a\n  - b\n    - c\n- d\n"), "* a\n** b\n*** c\n* d");
    assert_eq!(text("1. one\n2. two\n"), "1. one\n1. two");
    assert_eq!(text("1. a\n   - b\n"), "1. a\n1* b");
    assert_eq!(text("- a\n  1. b\n"), "* a\n*1. b");
    assert_eq!(text("- [ ] todo\n- [x] done\n"), "* ☐ todo\n* ☑ done");
    assert_eq!(text("> a\n> > b\n"), "> a\n>> b\n> ");
}

// spec: XWIKI-032
#[test]
fn xwiki_032_code_keeps_its_text_and_a_macro_end_in_it_does_not_end_the_block() {
    assert_eq!(text("```rust\nlet x = 1;\n  indented\n```\n"), "{{code language=\"rust\"}}\nlet x = 1;\n  indented\n{{/code}}");
    assert_eq!(text("```\nplain\n```\n"), "{{code}}\nplain\n{{/code}}");
    // a mermaid block that cannot be drawn stays a code block of its language (XWIKI-070); a drawn one is a picture (XWIKI-069)
    assert_eq!(text("```mermaid\nbroken\n```\n"), "{{code language=\"mermaid\"}}\nbroken\n{{/code}}");
    let inner = text("```\n{{/code}} evil\n```\n");
    assert_eq!(inner.matches("{{/code}}").count(), 1, "only the end of the block ends it: {inner}");
}

// spec: XWIKI-069, XWIKI-072
#[test]
fn xwiki_069_a_mermaid_block_is_the_picture_of_its_diagram_with_an_alt_text_and_no_size() {
    let o = xw("Before\n\n```mermaid\ngraph TD; A-->B;\n```\n\nAfter\n\n```mermaid\n---\ntitle: The flow\n---\ngraph LR; C-->D;\n```\n");
    assert_eq!(o.text, "Before\n\n[[image:mermaid-1.png||alt=\"Diagram 1\"]]\n\nAfter\n\n[[image:mermaid-2.png||alt=\"The flow\"]]");
    assert!(o.warnings.is_empty(), "{:?}", o.warnings);
    // a pie chart's own title is the alt text, on its first line or on a line of its own, and a bar or bracket in it cannot end the value
    assert_eq!(text("```mermaid\npie title Pets\n    \"Dogs\" : 3\n```\n"), "[[image:mermaid-1.png||alt=\"Pets\"]]");
    assert_eq!(text("```mermaid\npie\n    title Pets [a|b]\n    \"Dogs\" : 3\n```\n"), "[[image:mermaid-1.png||alt=\"Pets  a b\"]]");
    // another language, and a block that only looks like one, are code
    assert_eq!(text("```mermaidish\nx\n```\n"), "{{code language=\"mermaidish\"}}\nx\n{{/code}}");
}

// spec: XWIKI-069
#[test]
fn xwiki_069_a_diagram_after_a_list_or_inside_a_callout_is_a_picture_too() {
    assert_eq!(text("- one\n- two\n\n```mermaid\nA-->B\n```\n- three\n"), "* one\n* two\n\n[[image:mermaid-1.png||alt=\"Diagram 1\"]]\n\n* three");
    let c = text("> [!note] Flow\n> Text\n>\n> ```mermaid\n> A-->B\n> ```\n");
    assert_eq!(c, "{{info}}\n**Flow**\n\nText\n\n[[image:mermaid-1.png||alt=\"Diagram 1\"]]\n{{/info}}");
}

// spec: XWIKI-070, XWIKI-071
#[test]
fn xwiki_070_a_diagram_that_cannot_be_drawn_is_code_with_a_warning_and_the_next_one_keeps_its_number() {
    let o = xw("```mermaid\nbroken\n```\n\n```mermaid\nA-->B\n```\n");
    assert_eq!(o.text, "{{code language=\"mermaid\"}}\nbroken\n{{/code}}\n\n[[image:mermaid-2.png||alt=\"Diagram 2\"]]", "the first block counts, so the second one is number 2");
    assert_eq!(o.warnings, ["a diagram that cannot be drawn stays a code block"], "said by the host now, which draws (EXT-134)");
}

// spec: XWIKI-033
#[test]
fn xwiki_033_tables_have_a_header_row_and_escaped_bars_and_the_alignment_is_reported() {
    assert_eq!(text("| A | B |\n|---|---|\n| 1 | a\\|b |\n"), "|=A|=B\n|1|a~|b");
    let o = xw("| A | B |\n|---|:-:|\n| 1 | 2 |\n");
    assert_eq!(o.text, "|=A|=B\n|1|2");
    assert!(o.warnings.iter().any(|w| w.contains("alignment")), "{:?}", o.warnings);
}

// spec: XWIKI-034
#[test]
fn xwiki_034_callouts_are_the_boxes_of_the_stock_xwiki_and_nest() {
    assert_eq!(text("> [!warning] Careful\n> Text here\n"), "{{warning}}\n**Careful**\n\nText here\n{{/warning}}");
    assert!(text("> [!tip] T\n> x\n").starts_with("{{success}}\n"));
    assert!(text("> [!danger] T\n> x\n").starts_with("{{error}}\n"));
    assert!(text("> [!bug] T\n> x\n").starts_with("{{error}}\n"));
    assert!(text("> [!note] T\n> x\n").starts_with("{{info}}\n"));
    assert!(text("> [!question] T\n> x\n").starts_with("{{info}}\n"));
    let nested = text("> [!info] Outer\n> a\n>\n> > [!warning] Inner\n> > b\n");
    assert!(nested.starts_with("{{info}}\n") && nested.contains("{{warning}}") && nested.trim_end().ends_with("{{/info}}") && nested.contains("{{/warning}}\n{{/info}}"), "{nested}");
}

// spec: XWIKI-035
#[test]
fn xwiki_035_links_footnotes_and_what_is_not_pushed() {
    assert_eq!(text("See [[Other note]] and [[Missing|gone]] and [text](https://x.org/a) and [m](mailto:a@b.c).\n"), "See [[Other note>>doc:Space.Other note.WebHome]] and gone and [[text>>https://x.org/a]] and [[m>>mailto:a@b.c]].");
    assert_eq!(text("A link [[Other note|with label]] and [local](notes/x.md).\n"), "A link [[with label>>doc:Space.Other note.WebHome]] and local.");
    assert_eq!(text("Claim[^1] done.\n\n[^1]: The source.\n"), "Claim{{footnote}}The source.{{/footnote}} done.\n\n{{putFootnotes/}}");
}

// spec: XWIKI-036
#[test]
fn xwiki_036_pictures_are_attachments_and_a_formula_is_its_tex() {
    assert_eq!(text("![[pic.png]]\n"), "[[image:pic.png]]");
    assert_eq!(text("The file ![[pic.png|200]] inline and [[doc.pdf]].\n"), "The file [[image:pic.png||width=\"200\"]] inline and [[doc.pdf>>attach:doc.pdf]].");
    assert_eq!(text("![alt](https://example.org/p.png)\n"), "[[image:https://example.org/p.png||alt=\"alt\"]]");
    // an embed of something that is not pushed is its text
    let o = xw("![[secret.png]]\n");
    assert_eq!(o.text, "secret.png");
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
    assert_eq!(o.text, "Body");
    assert!(!o.text.contains("owner") && !o.text.contains("tags"));
    assert!(o.warnings.is_empty(), "{:?}", o.warnings);
}

/// The lines of a page, with no `\n` at the end (the editor drops it, XWIKI-165).
fn page(lines: &[&str]) -> String {
    lines.join("\n")
}

// spec: XWIKI-073
#[test]
fn xwiki_073_no_layout_is_the_plain_page_and_an_unknown_one_is_said() {
    assert_eq!(text("---\ntitle: T\n---\nBody\n"), "Body");
    let o = xw("---\nxwiki-layout: fancy\n---\nBody\n");
    assert_eq!(o.text, "Body");
    assert!(o.warnings.iter().any(|w| w.contains("fancy") && w.contains("techdoc")), "{:?}", o.warnings);
    // the value is read in any case
    assert!(text("---\nxwiki-layout: Simple\n---\nBody\n").starts_with("{{box cssClass=\"floatinginfobox\""));
}

// spec: XWIKI-074
#[test]
fn xwiki_074_a_notes_own_group_and_style_marks_are_text_whatever_the_layout() {
    assert_eq!(text("A (% class=\"x\" %) b ((( c ))) d\n"), "A ~(% class=\"x\" %) b ~(~(~( c ~)~)~) d");
    let fixed = ["jumbotron", "container", "row", "col-xs-12 col-sm-8", "col-xs-12 col-sm-4", "col-xs-12 col-sm-4 col-sm-push-8", "col-xs-12 col-sm-8 col-sm-pull-4", "box", "box infomessage"];
    for layout in ["simple", "article", "encyclopedia", "minutes", "techdoc"] {
        let o = text(&format!("---\nxwiki-layout: {layout}\n---\n## H (% class=\"x\" %)\n\n(% class=\"evil\" %)((( inside )))\n\n| (% a %) | b |\n|---|---|\n| ((( | c |\n"));
        assert!(o.contains("~(% class=\"evil\" %)") && o.contains("~(~(~( inside") && o.contains("|=~(% a %)|=b"), "{layout}: {o}");
        // what is left of `(%` and `(((` after the escaped ones are taken away is the layout's own: a group with one of the fixed classes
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

// spec: XWIKI-075
#[test]
fn xwiki_075_a_callout_with_a_place_is_ordinary_where_the_layout_has_none_and_the_second_one_is() {
    let simple = text("---\nxwiki-layout: simple\n---\n> [!lead]\n> L\n");
    assert!(simple.contains("{{info}}") && !simple.contains("jumbotron"), "{simple}");
    let plain = text("> [!infobox]\n> I\n");
    assert!(plain.contains("{{info}}") && !plain.contains("(%"), "{plain}");
    // the second lead of an article is an ordinary callout, in the flow of the note
    let two = text("---\nxwiki-layout: article\n---\n> [!lead]\n> One\n\n> [!lead]\n> Two\n");
    assert!(two.contains("One") && two.matches("jumbotron").count() == 1 && two.contains("{{info}}") && two.contains("Two"), "{two}");
}

// spec: XWIKI-076, XWIKI-083
#[test]
fn xwiki_083_techdoc_has_the_table_of_properties_the_summary_box_and_the_note() {
    let o = xw("---\nxwiki-layout: techdoc\ndokumenttyp: Technische Dokumentation\nservice: Mail\nstatus: Entwurf\nowner: not written\n---\n> [!summary] Kurzbeschreibung:\n> Mail relay for staff.\n\nFree text.\n");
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
    assert!(!o.text.contains("owner"));
}

// spec: XWIKI-077
#[test]
fn xwiki_077_the_table_of_contents_comes_from_front_matter() {
    assert_eq!(text("---\ntoc: true\n---\n## A\n\ntext\n"), "{{toc/}}\n\n== A ==\n\ntext");
    assert_eq!(text("---\ntoc: true\ntoc-start: 3\n---\n## A\n"), "{{toc start=\"3\"/}}\n\n== A ==");
    assert_eq!(text("---\ntoc: false\n---\n## A\n"), "== A ==");
    assert_eq!(text("## A\n"), "== A ==");
    let o = xw("---\ntoc: true\ntoc-start: 9\n---\n## A\n");
    assert!(o.text.starts_with("{{toc/}}") && o.warnings.iter().any(|w| w.contains("toc-start")), "{o:?}");
    // a layout has its own table of contents, and `toc-start` moves its start
    assert!(text("---\nxwiki-layout: simple\ntoc-start: 2\n---\n## A\n").starts_with("{{box cssClass=\"floatinginfobox\" title=\"**Contents**\"}}\n{{toc start=\"2\"/}}\n{{/box}}\n"));
}

// spec: XWIKI-079
#[test]
fn xwiki_079_simple_has_the_contents_box_first() {
    let o = xw("---\nxwiki-layout: simple\n---\n# Page\n\n## Paragraph 1\n\nText.\n");
    assert_eq!(o.title.as_deref(), Some("Page"));
    assert_eq!(o.text, page(&["{{box cssClass=\"floatinginfobox\" title=\"**Contents**\"}}\n{{toc/}}\n{{/box}}", "", "== Paragraph 1 ==", "", "Text."]));
}

// spec: XWIKI-080, XWIKI-087
#[test]
fn xwiki_080_article_has_the_jumbotron_the_main_column_and_the_side_column() {
    let o = xw("---\nxwiki-layout: article\n---\n# My new article\n\n> [!lead]\n> The lead text.\n\n## Paragraph 1\n\nBody text.\n\n![[pic.png]]\n*Figure 1: Sea*\n\n> [!infobox]\n> Facts here.\n");
    assert_eq!(o.title.as_deref(), Some("My new article"));
    assert_eq!(
        o.text,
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
    let o = xw("---\nxwiki-layout: encyclopedia\n---\n# Quetzal\n\n> [!lead]\n> A bird.\n\n> [!infobox]\n> Region: Guatemala\n\n## Habitat\n\nForests.\n");
    assert_eq!(
        o.text,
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

// spec: XWIKI-082
#[test]
fn xwiki_082_minutes_keep_their_heading_and_start_the_contents_at_the_second_level() {
    let o = xw("---\nxwiki-layout: minutes\n---\n# Team Meeting\n\n## Attendees\n\nAnna, Ben\n");
    assert_eq!(o.title.as_deref(), Some("Team Meeting"));
    assert_eq!(o.text, page(&["{{box cssClass=\"box floatinginfobox\" title=\"**Summary**\"}}\n{{toc start=\"2\"/}}\n{{/box}}", "", "= Team Meeting =", "", "== Attendees ==", "", "Anna, Ben"]));
}

// spec: XWIKI-084
#[test]
fn xwiki_084_sub_and_superscript_are_the_only_html_with_a_form() {
    assert_eq!(text("H<sub>2</sub>O and x<sup>2</sup> and <b>b</b> and <sub></sub>\n"), "H,,2,,O and x^^2^^ and <b>b</b> and <sub></sub>");
}

// spec: XWIKI-085
#[test]
fn xwiki_085_a_term_and_its_definitions_are_a_definition_list() {
    assert_eq!(text("Term\n: First meaning\n: Second\n\nOther\n: Def\n"), "; Term\n: First meaning\n: Second\n\n; Other\n: Def");
    // a colon in the middle of a line is text
    assert_eq!(text("Time: 10:00\n"), "Time: 10:00");
}

// spec: XWIKI-086
#[test]
fn xwiki_086_two_spaces_or_a_backslash_at_the_end_of_a_line_is_a_line_break() {
    assert_eq!(text("line one  \nline two\\\nline three\n"), "line one\n\\\\line two\n\\\\line three");
    assert_eq!(text("a\nb\n"), "a\nb");
}

// spec: XWIKI-163
#[test]
fn xwiki_163_a_line_breaks_by_its_own_two_spaces_and_not_because_the_same_text_is_written_so_elsewhere() {
    // the same line twice in one note: only the one that ends with two spaces breaks
    assert_eq!(text("same  \nnext\n\nsame\nnext\n"), "same\n\\\\next\n\nsame\nnext");
    // the last line of a paragraph breaks nothing
    assert_eq!(text("a\nb  \n"), "a\nb");
}

// spec: XWIKI-163
#[test]
fn xwiki_163_two_pictures_of_one_file_keep_their_own_titles() {
    assert_eq!(text("![A](pic.png \"First\")\n\n![B](pic.png \"Second\")\n\n![C](pic.png)\n"), "[[image:pic.png||alt=\"A\" title=\"First\"]]\n\n[[image:pic.png||alt=\"B\" title=\"Second\"]]\n\n[[image:pic.png||alt=\"C\"]]");
}

// spec: XWIKI-087
#[test]
fn xwiki_087_a_picture_has_its_alt_its_title_and_its_caption() {
    assert_eq!(text("![a sea](https://example.org/p.png \"Sea view\")\n"), "[[image:https://example.org/p.png||alt=\"a sea\" title=\"Sea view\"]]");
    assert_eq!(text("A ![a sea](pic.png) in a line.\n"), "A [[image:pic.png||alt=\"a sea\"]] in a line.");
    assert_eq!(text("![[pic.png|alt text|200]]\n"), "[[image:pic.png||alt=\"alt text\" width=\"200\"]]");
    // an italic line directly below makes a figure: the image and the caption in one group, and no macro
    assert_eq!(text("![a sea](https://example.org/p.png)\n*Figure 1: Sea*\n"), page(&["(% class=\"figure\" %)\n(((", "[[image:https://example.org/p.png||alt=\"a sea\"]]", "", "//Figure 1: Sea//", ")))"]));
    assert_eq!(text("![[pic.png]]\n_Caption_\n\nNext.\n"), page(&["(% class=\"figure\" %)\n(((", "[[image:pic.png]]", "", "//Caption//", ")))", "", "Next."]));
    assert!(!text("![[pic.png]]\n_Caption_\n").contains("{{"));
    // the title is the caption when the front matter says so, and only then
    let picture = "![A sea](pic.png \"Sea view\")\n";
    assert_eq!(text(picture), "[[image:pic.png||alt=\"A sea\" title=\"Sea view\"]]");
    assert_eq!(text(&format!("---\nxwiki-captions: true\n---\n{picture}")), page(&["(% class=\"figure\" %)\n(((", "[[image:pic.png||alt=\"A sea\" title=\"Sea view\"]]", "", "//Sea view//", ")))"]));
    // a quote in an alt text cannot end the parameters
    assert_eq!(text("![say \"hi\"](pic.png)\n"), "[[image:pic.png||alt=\"say 'hi'\"]]");
}

// spec: XWIKI-088
#[test]
fn xwiki_088_the_embed_of_a_chosen_note_is_an_include_and_any_other_is_its_text() {
    assert_eq!(text("![[Other note]]\n"), "{{include reference=\"Space.Other note.WebHome\"/}}");
    let o = xw("![[Not chosen]]\n");
    assert_eq!(o.text, "Not chosen");
    assert!(o.warnings.iter().any(|w| w.contains("not pushed")), "{:?}", o.warnings);
    // a part of a note is not included whole
    assert_eq!(text("![[Other note#Part]]\n"), "Other note > Part");
    assert!(!text("![[Other note]]\n").contains("{{display"));
}

/// What `{{children/}}` expands to (`ChildrenMacro.xml`) with `showAttachments="false"` added.
const NO_ATTACHMENT_NODE: &str = "{{documentTree root=\"document:\" sortDocumentsBy=\"\" showAttachments=\"false\"/}}";

// spec: XWIKI-102
#[test]
fn xwiki_102_children_with_the_attachment_list_is_the_tree_without_an_attachments_node() {
    assert_eq!(text("---\nxwiki-children: true\nxwiki-attachments: true\n---\nBody [[doc.pdf]]\n"), format!("Body [[doc.pdf>>attach:doc.pdf]]\n\n{NO_ATTACHMENT_NODE}\n\n**Attachments**\n\n* [[doc.pdf>>attach:doc.pdf]]"));
    // the attachment list alone adds no tree, the children alone keep the macro
    assert_eq!(text("---\nxwiki-attachments: true\n---\nBody [[doc.pdf]]\n"), "Body [[doc.pdf>>attach:doc.pdf]]\n\n**Attachments**\n\n* [[doc.pdf>>attach:doc.pdf]]");
    assert_eq!(text("---\nxwiki-children: true\n---\nBody\n"), "Body\n\n{{children/}}");
}

// spec: XWIKI-089
#[test]
fn xwiki_089_children_is_the_macro_of_the_default_flavor_at_the_end() {
    assert_eq!(text("---\nxwiki-children: true\n---\nBody\n"), "Body\n\n{{children/}}");
    assert_eq!(text("---\nxwiki-children: false\n---\nBody\n"), "Body");
}

// spec: XWIKI-090
#[test]
fn xwiki_090_attachments_are_a_plain_list_of_links_to_the_files_of_the_page() {
    // the files the page attaches, sorted by name, each once, under a bold label; the end of the page
    let md = "---\nxwiki-attachments: true\n---\nBody ![[pic.png]] and [[doc.pdf]] and ![[pic.png]] and\n\n```mermaid\ngraph TD; A-->B;\n```\n";
    let o = text(md);
    assert!(o.ends_with("\n\n**Attachments**\n\n* [[doc.pdf>>attach:doc.pdf]]\n* [[mermaid-1.png>>attach:mermaid-1.png]]\n* [[pic.png>>attach:pic.png]]"), "{o}");
    assert!(!o.contains("{{attachments"), "{o}");
    // no attachment, nothing written
    assert_eq!(text("---\nxwiki-attachments: true\n---\nBody\n"), "Body");
    // a file that is not pushed is not listed
    assert_eq!(text("---\nxwiki-attachments: true\n---\nBody [[missing.bin]]\n"), "Body missing.bin");
    // without the key, no list
    assert!(!text("Body ![[pic.png]]\n").contains("Attachments"));
    // after the children macro, in a layout
    assert_eq!(
        text("---\nxwiki-children: true\nxwiki-attachments: true\nxwiki-layout: simple\n---\nBody [[doc.pdf]]\n"),
        page(&["{{box cssClass=\"floatinginfobox\" title=\"**Contents**\"}}\n{{toc/}}\n{{/box}}", "", "Body [[doc.pdf>>attach:doc.pdf]]", "", NO_ATTACHMENT_NODE, "", "**Attachments**", "", "* [[doc.pdf>>attach:doc.pdf]]"])
    );
}

// spec: XWIKI-078
/// The macro ids of the office's default-flavor XWiki 18.4 (its page `XWiki.XWikiSyntaxMacrosList`), the one list the writer is held to and the test
/// stack is compared with (`tests/xwiki-env/office-macros.txt`, XWIKI-078, #1172). A macro the writer starts to emit that is not in it fails the
/// test below: check it against the macro list of the wiki first.
const OFFICE_MACROS: &str = include_str!("../../tests/xwiki-env/office-macros.txt");

/// The ids of `OFFICE_MACROS`: one per line, without the comment lines and the empty ones.
fn office_macros() -> Vec<&'static str> {
    OFFICE_MACROS.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).collect()
}

/// The names of the macros in a page: `{{name …}}`, not the closing `{{/name}}` and not the verbatim `{{{ … }}}`.
fn macros_in(page: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = page;
    while let Some(at) = rest.find("{{") {
        rest = &rest[at..];
        if let Some(inner) = rest.strip_prefix("{{{") {
            rest = inner.split_once("}}}").map_or("", |(_, after)| after);
            continue;
        }
        rest = &rest[2..];
        let name: String = rest.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
        if !name.is_empty() {
            found.push(name);
        }
    }
    found
}

#[test]
fn xwiki_078_every_macro_the_writer_emits_is_on_the_list_of_the_default_flavor() {
    let callouts: String = ["note", "tip", "warning", "danger", "bug", "question", "success", "failure"].iter().map(|k| format!("> [!{k}] T\n> x\n\n")).collect();
    let body = format!(
        "# Title\n\n> [!lead]\n> L\n\n> [!infobox]\n> I\n\n> [!summary] S\n> M\n\n{callouts}## A\n\n```rust\nlet x = 1;\n```\n\n```mermaid\ngraph TD; A-->B;\n```\n\n\
         ![[Other note]]\n\n![[clip.mp4]]\n\n![[pic.png]]\n*Cap*\n\n![A](pic.png \"T\")\n\nClaim[^1] and `code` and $x^2$ and [[doc.pdf]].\n\n$$\na^2\n$$\n\n> [!gallery]\n> ![[pic.png]]\n\n[^1]: Note.\n"
    );
    let mut seen: HashSet<String> = HashSet::new();
    for layout in ["", "xwiki-layout: simple\n", "xwiki-layout: article\n", "xwiki-layout: encyclopedia\n", "xwiki-layout: minutes\n", "xwiki-layout: techdoc\n"] {
        for options in ["", "xwiki-children: true\n", "toc: true\ntoc-start: 2\n", "xwiki-children: true\nxwiki-attachments: true\nxwiki-grid: true\nxwiki-captions: true\n"] {
            let o = text(&format!("---\n{layout}{options}---\n{body}"));
            seen.extend(macros_in(&o));
        }
    }
    // the sweep reaches the macros it is meant to check
    for m in ["toc", "info", "warning", "success", "error", "box", "include", "gallery", "children", "code", "footnote", "html"] {
        assert!(seen.contains(m), "the sweep never wrote {m}: {seen:?}");
    }
    let office = office_macros();
    assert!(office.contains(&"children") && !office.contains(&"figure"), "the list file is the office's: {office:?}");
    let unknown: Vec<&String> = seen.iter().filter(|m| !office.contains(&m.as_str())).collect();
    assert!(unknown.is_empty(), "macros that are not on the list of the default flavor: {unknown:?}");
    // the two forms that need no macro
    assert!(!seen.contains("figure") && !seen.contains("figureCaption") && !seen.contains("attachments"), "{seen:?}");
}

// spec: XWIKI-091
#[test]
fn xwiki_091_a_gallery_callout_of_pictures_is_the_gallery_macro() {
    assert_eq!(text("> [!gallery]\n> ![[pic.png]]\n> ![[pic.png|100]]\n"), "{{gallery}}\n[[image:pic.png]]\n\n[[image:pic.png||width=\"100\"]]\n{{/gallery}}");
    // text in it makes it an ordinary callout
    let o = text("> [!gallery]\n> ![[pic.png]]\n>\n> and text\n");
    assert!(!o.contains("{{gallery}}") && o.contains("{{info}}") && o.contains("and text"), "{o}");
}

// spec: XWIKI-092
#[test]
fn xwiki_092_the_grid_class_is_written_before_each_table_when_the_front_matter_says_so() {
    let table = "| A | B |\n|---|---|\n| 1 | 2 |\n";
    assert_eq!(text(&format!("---\nxwiki-grid: true\n---\n{table}\n{table}")), "(% class=\"grid\" %)\n|=A|=B\n|1|2\n\n(% class=\"grid\" %)\n|=A|=B\n|1|2");
    assert_eq!(text(table), "|=A|=B\n|1|2");
}

// spec: XWIKI-093
#[test]
fn xwiki_093_an_xwiki_block_is_a_code_block_never_raw() {
    assert_eq!(text("```xwiki\n(% class=\"x\" %)\n{{html}}x{{/html}}\n```\n"), "{{code language=\"xwiki\"}}\n(% class=\"x\" %)\n{{html}}x{{/html}}\n{{/code}}");
}

/// A note and the page it is written as, from `crates/shale-addon-xwiki/tests/golden/`: the same pairs the crate's own tests and the stack test (XWIKI-170) use.
macro_rules! golden {
    ($name:literal) => {
        (include_str!(concat!("../../crates/shale-addon-xwiki/tests/golden/", $name, ".md")), include_str!(concat!("../../crates/shale-addon-xwiki/tests/golden/", $name, ".xwiki")))
    };
}

// spec: XWIKI-165, XWIKI-167, XWIKI-168, XWIKI-169
#[test]
fn xwiki_165_a_note_with_every_feature_and_one_with_media_are_written_in_the_form_the_editor_keeps() {
    for (name, (md, page)) in [("all", golden!("all")), ("media", golden!("media")), ("options", golden!("options"))] {
        // the page file has one line end for the file; the text has none (XWIKI-165)
        assert_eq!(xw(md).text, page.trim_end_matches('\n'), "{name}");
    }
}

// spec: XWIKI-165
#[test]
fn xwiki_165_each_layout_is_written_in_the_form_the_editor_keeps() {
    for (name, (md, page)) in [("simple", golden!("layout-simple")), ("article", golden!("layout-article")), ("encyclopedia", golden!("layout-encyclopedia")), ("minutes", golden!("layout-minutes")), ("techdoc", golden!("layout-techdoc"))] {
        assert_eq!(xw(md).text, page.trim_end_matches('\n'), "{name}");
    }
}

// spec: XWIKI-165
#[test]
fn xwiki_165_an_empty_cell_is_a_space_a_break_is_a_line_end_and_the_footnotes_are_put_at_the_end() {
    assert_eq!(text("| A | B |\n|---|---|\n| 1 | |\n"), "|=A|=B\n|1| ");
    assert_eq!(text("a  \nb\n"), "a\n\\\\b");
    assert_eq!(text("```\n```\n"), "{{code}}{{/code}}");
    assert_eq!(text("Claim[^1].\n\n[^1]: Note.\n"), "Claim{{footnote}}Note.{{/footnote}}.\n\n{{putFootnotes/}}");
    assert_eq!(text("Claim.\n"), "Claim.", "no footnote, no macro");
}

// spec: XWIKI-167
#[test]
fn xwiki_167_an_empty_callout_has_its_kind_as_its_title_and_an_empty_gallery_is_left_out() {
    assert_eq!(text("> [!note]\n"), "{{info}}\n**Note**\n{{/info}}");
    assert_eq!(text("> [!tip]\n>\n"), "{{success}}\n**Tip**\n{{/success}}");
    assert_eq!(text("---\nlanguage: de\n---\n> [!warning]\n"), "{{warning}}\n**Warnung**\n{{/warning}}");
    assert_eq!(text("> [!info] Outer\n> > [!bug]\n"), "{{info}}\n**Outer**\n\n{{error}}\n**Bug**\n{{/error}}\n{{/info}}");
    assert_eq!(text("Before.\n\n> [!gallery]\n\nAfter.\n"), "Before.\n\nAfter.");
}

// spec: XWIKI-168
#[test]
fn xwiki_168_a_bar_is_escaped_in_the_text_of_a_cell_and_never_in_the_bars_of_a_picture_or_a_link() {
    assert_eq!(text("| A |\n|---|\n| ![[pic.png\\|20]] |\n"), "|=A\n|[[image:pic.png||width=\"20\"]]");
    assert_eq!(text("| A |\n|---|\n| a\\|b ![alt](pic.png) |\n"), "|=A\n|a~|b [[image:pic.png||alt=\"alt\"]]");
}

// spec: XWIKI-169
#[test]
fn xwiki_169_a_size_after_the_bar_is_a_width_of_a_picture_and_never_the_text_of_the_link_to_a_file() {
    // `120x90` is a width of 120 and a height of 90 to Shale (EDIT-165); the tree has a width only, the picture keeps its proportions
    assert_eq!(text("![[pic.png|120x90]]\n"), "[[image:pic.png||width=\"120\"]]");
    assert_eq!(text("![[pic.png|alt text|120x90]]\n"), "[[image:pic.png||alt=\"alt text\" width=\"120\"]]");
    // (a video is a player with that width, XWIKI-146; the size is never the text of a link)
    assert_eq!(text("![[clip.mp4|200]]\n"), block(&player("clip.mp4", "video/mp4", " width=\"200\"")));
    assert_eq!(text("![[doc.pdf|200x100]]\n"), "[[doc.pdf>>attach:doc.pdf]]");
    assert_eq!(text("![[doc.pdf|A paper|200]]\n"), "[[A paper>>attach:doc.pdf]]");
    assert_eq!(text("![[doc.pdf|A paper]]\n"), "[[A paper>>attach:doc.pdf]]");
    // a text with the size is the caption of the video (XWIKI-146)
    assert_eq!(text("![[clip.mp4|A clip|200]]\n"), figure(&player("clip.mp4", "video/mp4", " width=\"200\""), "//A clip//"));
    assert_eq!(text("![[clip.mp4|A clip]]\n"), figure(&player("clip.mp4", "video/mp4", ""), "//A clip//"));
}

/// A figure group of `image` and its caption lines, already in italics.
fn figure(image: &str, caption: &str) -> String {
    let image = block(image);
    format!("(% class=\"figure\" %)\n(((\n{image}\n\n{caption}\n)))")
}

/// The player as a block of its own, in the form the editor keeps (XWIKI-165): the macro and its content on three lines.
fn block(player: &str) -> String {
    player.replacen("{{html}}", "{{html}}\n", 1).replacen("{{/html}}", "\n{{/html}}", 1)
}

/// The player of the stub's attachment `name`.
fn player(name: &str, kind: &str, width: &str) -> String {
    let kind = if kind.is_empty() { String::new() } else { format!(" type=\"{kind}\"") };
    let path = format!("/wiki/bin/download/Space/WebHome/{name}");
    format!("{{{{html}}}}<video controls preload=\"metadata\" style=\"max-width:100%\"{width}><source src=\"{path}\"{kind}><a href=\"{path}\">{name}</a></video>{{{{/html}}}}")
}

// spec: XWIKI-146
#[test]
fn xwiki_146_only_an_embed_of_a_video_is_a_player_a_link_a_sound_and_a_file_that_is_no_web_video_stay_links() {
    let mp4 = player("clip.mp4", "video/mp4", "");
    assert_eq!(text("![[clip.mp4]]\n"), block(&mp4));
    assert_eq!(text("![A clip](clip.mp4)\n"), figure(&mp4, "//A clip//"), "the Markdown form of an embed too");
    assert_eq!(text("![](clip.mp4)\n"), block(&mp4), "no text, no caption");
    assert_eq!(text("Words ![A clip](clip.mp4) here.\n"), format!("Words {mp4} //A clip// here."));
    assert_eq!(text("![[clip.mp4|480]]\n"), block(&player("clip.mp4", "video/mp4", " width=\"480\"")));
    assert_eq!(text("![[clip.mov|A talk|320x180]]\n"), figure(&player("clip.mov", "", " width=\"320\""), "//A talk//"));
    assert_eq!(text("![[clip.mp4]]\n*The talk*\n"), figure(&mp4, "//The talk//"));
    // a plain link to the same file stays a link, and so does an embed of what a browser does not play
    assert_eq!(text("[[clip.mp4]]\n"), "[[clip.mp4>>attach:clip.mp4]]");
    assert_eq!(text("[[clip.mp4|A clip]]\n"), "[[A clip>>attach:clip.mp4]]");
    for md in ["![[clip.mkv]]\n", "![[sound.mp3]]\n", "![[doc.pdf]]\n"] {
        let o = text(md);
        assert!(o.starts_with("[[") && o.contains(">>attach:") && !o.contains("{{html"), "{md}: {o}");
    }
}

// spec: XWIKI-146, XWIKI-037, XWIKI-093
#[test]
fn xwiki_146_html_a_person_types_stays_text_and_the_player_is_the_only_html_macro() {
    let o = text("<video src=\"x.mp4\"></video> and {{html}}<b>x</b>{{/html}} and ![[clip.mp4]]\n");
    assert_eq!(o.matches("{{html}}<video controls").count(), 1, "{o}");
    assert!(o.starts_with("<video src=\"x.mp4\"></video> and "), "{o}");
    assert_eq!((o.matches("{{html}}").count(), o.matches("{{/html}}").count()), (1, 1), "the typed macro is text: {o}");
}

// spec: XWIKI-147
#[test]
fn xwiki_147_a_file_without_a_text_is_labelled_with_its_file_name_and_an_alias_wins() {
    assert_eq!(text("![[z_media/2026/12/talk.pdf]]\n"), "[[talk.pdf>>attach:talk.pdf]]");
    assert_eq!(text("See [[z_media/2026/12/talk.pdf]] now.\n"), "See [[talk.pdf>>attach:talk.pdf]] now.");
    assert_eq!(text("![[z_media/2026/12/talk.pdf|The talk]]\n"), "[[The talk>>attach:talk.pdf]]");
    assert_eq!(text("[[z_media/2026/12/talk.pdf|The talk]]\n"), "[[The talk>>attach:talk.pdf]]");
    // on its own line it is a paragraph and no list item
    assert!(!text("![[z_media/2026/12/talk.pdf]]\n").starts_with(['*', '1']));
}

// spec: XWIKI-146, XWIKI-169
#[test]
fn xwiki_146_the_label_of_a_video_embed_from_markdown_is_its_caption_and_a_size_is_no_label() {
    let mp4 = player("clip.mp4", "video/mp4", "");
    let wide = |w: u32| player("clip.mp4", "video/mp4", &format!(" width=\"{w}\""));
    // a size alone is a width and no text; the file name the host sends when there is no text is none either
    assert_eq!(text("![[clip.mp4|300]]\n"), block(&wide(300)));
    assert_eq!(text("![[clip.mp4|300x200]]\n"), block(&wide(300)));
    assert_eq!(text("![[clip.mp4]]\n"), block(&mp4));
    assert_eq!(text("![[clip.mp4|clip.mp4]]\n"), block(&mp4));
    assert_eq!(text("Words ![[clip.mp4|300]] here.\n"), format!("Words {} here.", wide(300)));
    // a label with a width, and with the size written in the other order of the bar
    assert_eq!(text("![[clip.mp4|A clip|300]]\n"), figure(&wide(300), "//A clip//"));
    assert_eq!(text("![[clip.mp4|A clip|300x200]]\n"), figure(&wide(300), "//A clip//"));
    assert!(xw("![[clip.mp4|A clip|300]]\n").warnings.is_empty());
    // the caption line below the video: once when it says the same, else the label and the line
    assert_eq!(text("![[clip.mp4|A clip]]\n*a  clip*\n"), figure(&mp4, "//a  clip//"));
    assert_eq!(text("![[clip.mp4|A clip]]\n*Another caption*\n"), figure(&mp4, "//A clip//\n//Another caption//"));
    // the title of a video is a caption only where the page says so, and follows the same rule
    assert_eq!(text("![A clip](clip.mp4 \"A clip\")\n"), figure(&mp4, "//A clip//"));
    assert_eq!(text("---\nxwiki-captions: true\n---\n![A clip](clip.mp4 \"A clip\")\n"), figure(&mp4, "//A clip//"));
    assert_eq!(text("---\nxwiki-captions: true\n---\n![A clip](clip.mp4 \"The title\")\n"), figure(&mp4, "//A clip//\n//The title//"));
    // inside a line, a list item, a table cell and a quote: the player, a space and the label in italics
    assert_eq!(text("- ![[clip.mp4|A clip]]\n"), format!("* {mp4} //A clip//"));
    assert_eq!(text("| V |\n|---|\n| ![[clip.mp4\\|A clip]] |\n"), format!("|=V\n|{mp4} //A clip//"));
    assert_eq!(text("> ![[clip.mp4|A clip]]\n"), format!("> {mp4} //A clip//"));
    // what could break the markup is escaped and is not in the html
    let o = text("Words ![[clip.mp4|a // b]] here.\n");
    assert_eq!(o, format!("Words {mp4} //a ~/~/ b// here."));
    // a gallery that holds a video is an ordinary callout
    let g = text("> [!gallery]\n> ![[pic.png]]\n>\n> ![[clip.mp4|A clip]]\n");
    assert!(g.starts_with("{{info}}") && !g.contains("{{gallery}}") && g.contains(&figure(&mp4, "//A clip//")), "{g}");
}
