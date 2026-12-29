//! EXT-149: a note as the document tree, built with the core's readers; what the core cannot map is plain text with a warning; and the Markdown to
//! tree to Markdown round trip of the subset a writer uses (required before a pull).

use super::{build, FileTarget, Targets};
use shale_source_protocol::doc::{Align, Block as B, Doc, Inline as I, PropValue};
use std::collections::{HashMap, HashSet};

#[derive(Default)]
struct Fake {
    pages: HashMap<String, String>,
    files: HashMap<String, FileTarget>,
    drawn: HashSet<u32>,
}

impl Targets for Fake {
    fn page(&mut self, target: &str) -> Option<String> {
        self.pages.get(target).cloned()
    }

    fn file(&mut self, target: &str) -> Option<FileTarget> {
        self.files.get(target).cloned()
    }

    fn drawn(&mut self, n: u32) -> bool {
        self.drawn.contains(&n)
    }
}

fn fake() -> Fake {
    let mut f = Fake::default();
    f.pages.insert("Other".into(), "Other.md".into());
    f.files.insert("pic.png".into(), FileTarget { key: "media/pic.png".into(), name: "pic.png".into(), image: true });
    f.drawn.insert(1);
    f
}

fn keys(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

fn text(t: &str) -> I {
    I::Text { text: t.into() }
}

const NOTE: &str = "---\ntitle: My page\ntoc: true\nxwiki-layout: lead\nbig: x\n---\n# The Heading\n\nPlain **bold** and `code` with [[Other]] and [[Missing]] and [site](https://x.example/a) and [rel](a/b.md) and ==lit== and a note[^1].\n\n- [ ] todo\n- [x] done\n  - nested\n\n1. one\n2. two\n\n| a | b |\n|---|--:|\n| 1 | 2 |\n\n> [!lead] The lead\n> Body text\n\n```rust\nfn main() {}\n```\n\n```mermaid\ngraph TD; A-->B\n```\n\n> quoted\n> > deeper\n\n---\n\n![[pic.png]]\n*A caption*\n\n![[Gone]]\n\n<!-- shale: bibliography -->\n\n[^1]: The note.\n";

// spec: EXT-149
#[test]
fn ext_149_the_host_builds_the_tree_with_the_core_readers_and_what_it_cannot_map_is_plain_text() {
    let mut targets = fake();
    let built = build(NOTE, &keys(&["toc", "xwiki-layout", "big"]), &mut targets);
    let doc = &built.doc;
    doc.validate().unwrap();
    assert_eq!(doc.title.as_deref(), Some("My page"), "the title property wins over the heading");
    assert_eq!(doc.properties.iter().map(|p| (p.key.as_str(), p.value.clone())).collect::<Vec<_>>(), [("toc", PropValue::Bool(true)), ("xwiki-layout", PropValue::Text("lead".into())), ("big", PropValue::Text("x".into()))]);
    assert!(matches!(&doc.blocks[0], B::Heading { level: 1, .. }));
    let B::Paragraph { content } = &doc.blocks[1] else { panic!("{:?}", doc.blocks[1]) };
    assert!(content.iter().any(|i| matches!(i, I::Strong { content } if content == &[text("bold")])));
    assert!(content.contains(&I::Code { text: "code".into() }));
    assert!(content.iter().any(|i| matches!(i, I::Link { key: Some(k), .. } if k == "Other.md")), "a link to a note of the plan is its key");
    assert!(content.iter().any(|i| matches!(i, I::Link { url: Some(u), .. } if u == "https://x.example/a")));
    assert!(content.iter().any(|i| matches!(i, I::Highlight { .. })));
    assert!(content.contains(&I::FootnoteRef { id: "1".into() }));
    // a link to a note that is not in the plan and a relative link are their shown text (SITE-007): no key, no address of the vault
    let plain: String = content.iter().filter_map(|i| if let I::Text { text } = i { Some(text.as_str()) } else { None }).collect();
    assert!(plain.contains("Missing") && plain.contains("rel"), "{plain}");
    assert!(!format!("{content:?}").contains("Missing.md") && !format!("{content:?}").contains("a/b.md"));
    assert_eq!(doc.footnotes[0].id, "1");
    // lists: task items and a nested list, then an ordered one
    let B::List { ordered: false, items, .. } = &doc.blocks[2] else { panic!("{:?}", doc.blocks[2]) };
    assert_eq!((items[0].checked, items[1].checked), (Some(false), Some(true)));
    assert!(items[1].blocks.iter().any(|b| matches!(b, B::List { .. })), "{:?}", items[1].blocks);
    assert!(matches!(&doc.blocks[3], B::List { ordered: true, start: None, .. }));
    let B::Table { align, rows, .. } = &doc.blocks[4] else { panic!("{:?}", doc.blocks[4]) };
    assert_eq!(align, &[Align::None, Align::Right]);
    assert!(rows[0].cells.iter().all(|c| c.header) && !rows[1].cells[0].header);
    let B::Callout { kind, title, blocks, .. } = &doc.blocks[5] else { panic!("{:?}", doc.blocks[5]) };
    assert_eq!((kind.as_str(), title), ("lead", &vec![text("The lead")]));
    assert!(matches!(&blocks[0], B::Paragraph { .. }));
    assert!(matches!(&doc.blocks[6], B::Code { language, text } if language == "rust" && text == "fn main() {}"));
    assert_eq!(doc.blocks[7], B::Render { block: 1, alt: "Diagram 1".into() });
    assert!(matches!(&doc.blocks[8], B::Quote { blocks } if blocks.iter().any(|b| matches!(b, B::Quote { .. }))));
    assert_eq!(doc.blocks[9], B::Rule);
    let B::Figure { key, caption, .. } = &doc.blocks[10] else { panic!("{:?}", doc.blocks[10]) };
    assert_eq!((key.as_str(), caption), ("media/pic.png", &vec![text("A caption")]));
    assert_eq!(doc.files.iter().map(|f| f.key.as_str()).collect::<Vec<_>>(), ["media/pic.png"]);
    // an embed of a note that is not in the plan is its text, and the PDF's marker line is said, not dropped silently
    assert!(built.warnings.iter().any(|w| w.contains("not pushed")), "{:?}", built.warnings);
    assert!(built.warnings.iter().any(|w| w.contains("marker line")), "{:?}", built.warnings);
}

// spec: EXT-149
#[test]
fn ext_149_a_diagram_the_host_did_not_draw_stays_a_code_block_and_an_included_note_is_its_key() {
    let mut t = fake();
    t.drawn.clear();
    t.pages.insert("Part".into(), "Part.md".into());
    let built = build("```mermaid\ntitle: x\n```\n\n![[Part]]\n\n![[Part#Section]]\n", &[], &mut t);
    assert!(matches!(&built.doc.blocks[0], B::Code { language, .. } if language == "mermaid"));
    assert_eq!(built.doc.blocks[1], B::Include { key: "Part.md".into() });
    assert!(!matches!(&built.doc.blocks[2], B::Include { .. }), "a part of a note is no include (SITE-007): {:?}", built.doc.blocks[2]);
    assert!(built.warnings.iter().any(|w| w.contains("cannot be drawn")));
    // the title of a drawn diagram is its alt text
    let mut t = fake();
    let built = build("```mermaid\n---\ntitle: Flow of things\n---\ngraph TD; A-->B\n```\n", &[], &mut t);
    assert_eq!(built.doc.blocks[0], B::Render { block: 1, alt: "Flow of things".into() });
}

/// The Markdown of a tree, for the subset a writer of the tree uses: the host's writer of the pull direction in small (ADR-0069).
fn markdown(doc: &Doc) -> String {
    fn inlines(list: &[I]) -> String {
        list.iter()
            .map(|i| match i {
                I::Text { text } => text.clone(),
                I::Emphasis { content } => format!("*{}*", inlines(content)),
                I::Strong { content } => format!("**{}**", inlines(content)),
                I::Code { text } => format!("`{text}`"),
                I::Link { url: Some(u), content, .. } => format!("[{}]({u})", inlines(content)),
                I::SoftBreak => "\n".to_string(),
                // what the core could not map comes back as it was written
                I::Protected { source, .. } => source.clone(),
                other => panic!("not in the subset: {other:?}"),
            })
            .collect()
    }
    fn list(out: &mut String, items: &[shale_source_protocol::doc::ListItem], ordered: bool, depth: usize) {
        for (n, item) in items.iter().enumerate() {
            let marker = if ordered { format!("{}. ", n + 1) } else { "- ".to_string() };
            let task = match item.checked {
                Some(true) => "[x] ",
                Some(false) => "[ ] ",
                None => "",
            };
            let (head, rest) = item.blocks.split_first().expect("an item has a first block");
            let B::Paragraph { content } = head else { panic!("{head:?}") };
            out.push_str(&format!("{}{marker}{task}{}\n", "  ".repeat(depth), inlines(content)));
            for b in rest {
                let B::List { ordered, items, .. } = b else { panic!("{b:?}") };
                list(out, items, *ordered, depth + 1);
            }
        }
    }
    fn blocks(list_of: &[B]) -> Vec<String> {
        list_of
            .iter()
            .map(|b| match b {
                B::Heading { level, content } => format!("{} {}", "#".repeat(*level as usize), inlines(content)),
                B::Paragraph { content } => inlines(content),
                B::List { ordered, items, .. } => {
                    let mut s = String::new();
                    list(&mut s, items, *ordered, 0);
                    s.trim_end().to_string()
                }
                B::Code { language, text } => format!("```{language}\n{text}\n```"),
                B::Rule => "---".to_string(),
                B::Quote { blocks: inner } => blocks(inner).join("\n\n").lines().map(|l| format!("> {l}")).collect::<Vec<_>>().join("\n"),
                B::Table { align, rows, .. } => {
                    let line = |r: &shale_source_protocol::doc::Row| format!("| {} |", r.cells.iter().map(|c| inlines(&c.content)).collect::<Vec<_>>().join(" | "));
                    let rule = align.iter().map(|a| if *a == Align::Right { "--:" } else { "---" }).collect::<Vec<_>>().join("|");
                    format!("{}\n|{rule}|\n{}", line(&rows[0]), rows[1..].iter().map(line).collect::<Vec<_>>().join("\n"))
                }
                B::Protected { source, .. } => source.clone(),
                other => panic!("not in the subset: {other:?}"),
            })
            .collect()
    }
    format!("{}\n", blocks(&doc.blocks).join("\n\n"))
}

// spec: EXT-149
#[test]
fn ext_149_markdown_to_tree_to_markdown_keeps_the_writers_subset() {
    let input = "# Title\n\nSome *emph* and **strong** with `code` and [site](https://x.example).\n\n- one\n  - nested\n- [x] done\n\n1. first\n2. second\n\n> quote\n\n---\n\n```rust\nfn main() {}\n```\n\n| a | b |\n|---|--:|\n| 1 | 2 |\n";
    let built = build(input, &[], &mut Fake::default());
    built.doc.validate().unwrap();
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    assert_eq!(markdown(&built.doc), input);
    // a protected inline (a link a pull could not map, in the target's own syntax) goes through the host's Markdown unchanged
    let kept = Doc { blocks: vec![B::Paragraph { content: vec![text("see "), I::Protected { syntax: "xwiki/2.1".into(), source: "[[Other Space.Page]]".into() }] }], ..Doc::default() };
    kept.validate().unwrap();
    assert_eq!(markdown(&kept), "see [[Other Space.Page]]\n");
}

fn media_fake() -> Fake {
    let mut f = fake();
    for (target, key, name) in [
        ("clip.mp4", "media/clip.mp4", "clip.mp4"),
        ("Talk.MOV", "media/Talk.MOV", "Talk.MOV"),
        ("clip.mkv", "media/clip.mkv", "clip.mkv"),
        ("sound.mp3", "media/sound.mp3", "sound.mp3"),
        ("z_media/2026/12/talk.pdf", "z_media/2026/12/talk.pdf", "talk.pdf"),
    ] {
        f.files.insert(target.into(), FileTarget { key: key.into(), name: name.into(), image: false });
    }
    f
}

fn embed(key: &str, alt: &str, width: Option<u32>) -> I {
    I::Embed { key: key.into(), url: None, alt: alt.into(), title: String::new(), width }
}

fn link(key: &str, label: &str) -> I {
    I::Link { key: Some(key.into()), url: None, colour: None, anchor: None, content: vec![text(label)] }
}

// spec: XWIKI-146
#[test]
fn xwiki_146_the_embed_of_a_video_is_an_embed_with_its_link_text_as_alt_and_any_other_file_stays_a_link() {
    let built = build("![[clip.mp4]]\n\n![[Talk.MOV|A talk|480]]\n\n![[clip.mp4|320]]\n\n![[clip.mkv]]\n\n![[sound.mp3]]\n", &[], &mut media_fake());
    built.doc.validate().unwrap();
    let figure = |key: &str, alt: &str, width: Option<u32>| B::Figure { key: key.into(), url: None, alt: alt.into(), title: String::new(), caption: vec![], width };
    assert_eq!(built.doc.blocks[0], figure("media/clip.mp4", "clip.mp4", None), "the text an older helper writes in its place is the name");
    assert_eq!(built.doc.blocks[1], figure("media/Talk.MOV", "A talk", Some(480)));
    assert_eq!(built.doc.blocks[2], figure("media/clip.mp4", "clip.mp4", Some(320)));
    assert_eq!(built.doc.blocks[3], B::Paragraph { content: vec![link("media/clip.mkv", "clip.mkv")] });
    assert_eq!(built.doc.blocks[4], B::Paragraph { content: vec![link("media/sound.mp3", "sound.mp3")] });
    // in a line, as the Markdown form, with a caption line, and a plain link
    let built = build("See ![[clip.mp4|200]] and ![A clip](clip.mp4) and [[clip.mp4]].\n\n![[clip.mp4]]\n*The talk*\n", &[], &mut media_fake());
    assert_eq!(
        built.doc.blocks[0],
        B::Paragraph { content: vec![text("See "), embed("media/clip.mp4", "clip.mp4", Some(200)), text(" and "), embed("media/clip.mp4", "A clip", None), text(" and "), link("media/clip.mp4", "clip.mp4"), text(".")] }
    );
    assert_eq!(built.doc.blocks[1], B::Figure { key: "media/clip.mp4".into(), url: None, alt: "clip.mp4".into(), title: String::new(), caption: vec![text("The talk")], width: None });
    // the files the tree names are listed as before
    assert!(built.doc.files.iter().any(|f| f.key == "media/clip.mp4"));
}

// spec: XWIKI-147
#[test]
fn xwiki_147_a_file_link_without_a_text_is_labelled_with_the_file_name_and_an_alias_wins() {
    let built = build("![[z_media/2026/12/talk.pdf]]\n\nSee [[z_media/2026/12/talk.pdf]] and [[z_media/2026/12/talk.pdf|the talk]] and ![[z_media/2026/12/talk.pdf|200]].\n", &[], &mut media_fake());
    assert_eq!(built.doc.blocks[0], B::Paragraph { content: vec![link("z_media/2026/12/talk.pdf", "talk.pdf")] }, "a paragraph on its own line, no list item");
    let B::Paragraph { content } = &built.doc.blocks[1] else { panic!("{:?}", built.doc.blocks) };
    assert_eq!(content[1], link("z_media/2026/12/talk.pdf", "talk.pdf"));
    assert_eq!(content[3], link("z_media/2026/12/talk.pdf", "the talk"));
    assert_eq!(content[5], link("z_media/2026/12/talk.pdf", "talk.pdf"), "a size is no text");
}

// spec: OWN-020, EXT-149
#[test]
fn own_020_the_tree_of_a_note_has_no_check_line_and_no_version_of_the_person_and_the_same_tree_when_only_the_line_changed() {
    let plain = "# T\n\ntext\n";
    let with = |value: &str| format!("{plain}\n<!-- shale: mine -->\nSECRET of mine\n<!-- /shale: mine -->\n\n<!-- shale: check 1 sha256-64 a={value} -->\n");
    let (a, b) = (build(&with("0123456789abcdef"), &[], &mut fake()), build(&with("fedcba9876543210"), &[], &mut fake()));
    let json = |x: &super::Built| serde_json::to_string(&x.doc).unwrap();
    assert!(!json(&a).contains("SECRET") && !json(&a).contains("shale:"), "{}", json(&a));
    assert_eq!(json(&a), json(&b), "a changed line is no new page");
    assert_eq!(json(&a), json(&build(plain, &[], &mut fake())), "the tree of the note without them");
    assert_eq!(a.warnings, vec!["1 of your versions was not sent".to_string()]);
}

/// The tree of a note as JSON, with `status` as a page option and the targets of [`fake`].
fn json_of(note: &str) -> (String, Vec<String>) {
    let built = build(note, &keys(&["status"]), &mut fake());
    (serde_json::to_string(&built.doc).unwrap(), built.warnings)
}

// spec: XWIKI-190, EXT-159
#[test]
fn xwiki_190_no_comment_is_in_the_tree_wherever_it_stands_and_the_text_around_it_is() {
    let notes = [
        "a %%SECRET%% KEEP b\n",
        "a <!-- SECRET --> KEEP b\n",
        "a %%SEC\nSECRET\nmore%% KEEP\n",
        "a <!--\nSECRET\n--> KEEP\n",
        "- item\n  - nested %%SECRET%% KEEP\n  - <!-- SECRET --> KEEP\n",
        "1. one\n   %%SECRET\n   SECRET%% KEEP\n",
        "> quote %%SECRET%% KEEP\n> > deeper <!-- SECRET --> KEEP\n",
        "> [!note] Title %%SECRET%% KEEP\n> body <!-- SECRET --> KEEP\n",
        "| a | b |\n|---|---|\n| x %%SECRET%% KEEP | y |\n",
        "| a | b |\n|---|---|\n| x %%SE|CRET%% KEEP | y <!-- SE|CRET --> |\n",
        "# Head %%SECRET%% KEEP\n",
        "text[^1]\n\n[^1]: note %%SECRET%% KEEP\n",
        "![alt <!-- SECRET --> KEEP](https://x.example/p.png)\n*cap %%SECRET%% KEEP*\n",
        "[[Other|alias %%SECRET%% KEEP]]\n",
        "[label <!-- SECRET --> KEEP](https://x.example/a)\n",
        "---\ntitle: T %%SECRET%% KEEP\nstatus: S <!-- SECRET --> KEEP\n---\nbody\n",
    ];
    for note in notes {
        let (json, _) = json_of(note);
        assert!(!json.contains("SECRET") && !json.contains("SE|CRET"), "a comment is in the tree of {note:?}: {json}");
        assert!(json.contains("KEEP"), "the text around the comment is lost in {note:?}: {json}");
    }
    // the title and the page option are the values without the comment
    let built = build("---\ntitle: T %%SECRET%% KEEP\nstatus: S <!-- SECRET --> KEEP\n---\nbody\n", &keys(&["status"]), &mut fake());
    assert_eq!(built.doc.title.as_deref(), Some("T  KEEP"));
    assert!(matches!(&built.doc.properties[0].value, PropValue::Text(t) if t == "S  KEEP"));
    // a sign in a value that never closes: the value is left out (see the test of the title below)
    assert_eq!(build("---\ntitle: a %% b\n---\nbody\n", &[], &mut fake()).doc.title, None);
}

// spec: XWIKI-190, EXT-159
#[test]
fn xwiki_190_a_link_a_picture_or_a_diagram_only_in_a_comment_is_not_in_the_tree_and_comment_signs_in_code_stay() {
    let (json, _) = json_of("KEEP %% [[Other]] ![[pic.png]] %% and <!-- [[Other]] -->\n\n%%\n```mermaid\ngraph TD; A-->B\n```\n%%\n");
    assert!(!json.contains("Other.md") && !json.contains("media/pic.png") && !json.contains("render"), "{json}");
    let (json, _) = json_of("a `%%` b and `<!-- c -->`\n\n```\n%% X %%\n<!-- Y -->\n```\n");
    assert!(json.contains("%% X %%") && json.contains("<!-- Y -->") && json.contains("<!-- c -->"), "{json}");
    // the first diagram that is not in a comment is the first diagram of the tree
    let built = build("%%\n```mermaid\nA\n```\n%%\n\n```mermaid\ngraph TD; A-->B\n```\n", &[], &mut fake());
    assert!(matches!(&built.doc.blocks.last(), Some(B::Render { block: 1, .. })), "{:?}", built.doc.blocks);
}

// spec: XWIKI-190, EXT-159
#[test]
fn xwiki_190_a_comment_that_never_closes_stops_the_note_and_the_tree_is_empty() {
    let built = build("# T\n\nKEEP\n\na %% SECRET goes on\n\nmore\n", &[], &mut fake());
    assert!(built.doc.blocks.is_empty() && built.doc.title.is_none(), "{:?}", built.doc);
    assert!(built.warnings.iter().any(|w| w.contains("line 5") && w.contains("%%")), "{:?}", built.warnings);
    assert!(!serde_json::to_string(&built.doc).unwrap().contains("SECRET"));
}

// spec: XWIKI-190, EXT-159
#[test]
fn xwiki_190_the_protected_fallback_has_neither_comments_nor_the_versions_of_the_person() {
    use crate::sinks::choose::DocInputs;
    let dir = test_dir::TestDir::new("sink-doc-fallback");
    std::fs::write(dir.join("A.md"), "x").unwrap();
    let vault = crate::vault::Vault::open(&dir).unwrap();
    let (notes, files, drawn): (HashSet<String>, HashSet<String>, HashSet<u32>) = Default::default();
    let inputs = DocInputs { notes: &notes, files: &files, held: &HashSet::new(), drawn: &drawn, page_keys: &[] };
    // a tree that is nested deeper than a tree may be does not validate
    let deep = format!("{}deep KEEP %%SECRET%%\n\n<!-- shale: mine -->\nMINE\n<!-- /shale: mine -->\n\n<!-- shale: check 1 sha256-64 a=0123456789abcdef -->\n", "> ".repeat(40));
    let (json, warnings) = super::make_json(&vault, std::path::Path::new("A.md"), &deep, &inputs);
    let json = String::from_utf8(json).unwrap();
    assert!(warnings.iter().any(|w| w.contains("not valid")), "{warnings:?}");
    assert!(json.contains("protected") && json.contains("KEEP"), "{json}");
    assert!(!json.contains("SECRET") && !json.contains("MINE") && !json.contains("shale:"), "{json}");
    // the fallback itself takes the text it is given
    let doc = super::protected(Some("T".into()), "KEEP\n");
    assert!(matches!(&doc.blocks[0], B::Protected { source, .. } if source == "KEEP\n"));
    // a note the gate refuses has an empty tree and its words
    let (json, warnings) = super::make_json(&vault, std::path::Path::new("A.md"), "a %% SECRET\n", &inputs);
    assert!(!String::from_utf8(json).unwrap().contains("SECRET") && warnings[0].contains("line 1"), "{warnings:?}");
}

// spec: XWIKI-190, EXT-159
#[test]
fn xwiki_190_a_value_with_a_comment_sign_that_never_closes_is_left_out_with_the_key_named_and_a_marker_like_comment_is_taken_out() {
    let note = "---\ntitle: Plan <!-- ask SECRET\nstatus: x %% SECRET\nteam: ok <!-- shale: SECRET --> fine\n---\n# The Heading\n\nbody\n";
    let built = build(note, &keys(&["status", "team"]), &mut fake());
    assert_eq!(built.doc.title.as_deref(), Some("The Heading"), "the title falls back to the heading");
    assert_eq!(built.doc.properties.len(), 1, "{:?}", built.doc.properties);
    assert!(matches!(&built.doc.properties[0].value, PropValue::Text(t) if t == "ok  fine"), "{:?}", built.doc.properties);
    let words = built.warnings.join("\n");
    assert!(words.contains("title") && words.contains("status") && !words.contains("SECRET") && !words.contains("Plan"), "{words}");
    assert!(!serde_json::to_string(&built.doc).unwrap().contains("SECRET"));
}

// spec: XWIKI-190, EXT-159
#[test]
fn xwiki_190_a_yaml_comment_of_the_properties_does_not_reach_the_tree() {
    let note = "---\n# SECRET line\ntitle: Plan # SECRET\nstatus: \"a # kept\" # SECRET\nteam: it's #SECRET\ntoc: true # SECRET\n---\nbody\n";
    let built = build(note, &keys(&["status", "team", "toc"]), &mut fake());
    let json = serde_json::to_string(&built.doc).unwrap();
    assert!(!json.contains("SECRET"), "{json}");
    assert_eq!(built.doc.title.as_deref(), Some("Plan"));
    let value = |key: &str| built.doc.properties.iter().find(|p| p.key == key).map(|p| p.value.clone());
    assert!(matches!(value("status"), Some(PropValue::Text(t)) if t == "a # kept"), "a # in quotes is the text");
    assert!(matches!(value("team"), Some(PropValue::Text(t)) if t == "it's"), "an apostrophe is no quote");
    assert!(matches!(value("toc"), Some(PropValue::Bool(true))));
}

// spec: XWIKI-190, EXT-159
#[test]
fn xwiki_190_the_fallback_and_the_tree_have_no_comment_that_looks_like_a_marker_or_hides_behind_a_backtick() {
    use crate::sinks::choose::DocInputs;
    let dir = test_dir::TestDir::new("sink-doc-fallback-strict");
    std::fs::write(dir.join("A.md"), "x").unwrap();
    let vault = crate::vault::Vault::open(&dir).unwrap();
    let (notes, files, drawn): (HashSet<String>, HashSet<String>, HashSet<u32>) = Default::default();
    let inputs = DocInputs { notes: &notes, files: &files, held: &HashSet::new(), drawn: &drawn, page_keys: &[] };
    let tail = "deep KEEP <!-- shale: SECRET --> <!-- dataflow:x SECRET --> %% ` %% x %%SECRET%% `y`\n\n<!-- shale-table SECRET -->\n";
    let (json, warnings) = super::make_json(&vault, std::path::Path::new("A.md"), &format!("{}{tail}", "> ".repeat(40)), &inputs);
    let json = String::from_utf8(json).unwrap();
    assert!(warnings.iter().any(|w| w.contains("not valid")) && json.contains("KEEP") && !json.contains("SECRET"), "{warnings:?} {json}");
    // a strip that joins text into a marker-like comment: the next round marks it, so it goes in the fallback too
    let joined = "deep KEEP <!%%x%%-- shale SECRET --> <!%%x%%-- /shale SECRET --> <!%%x%%-- dataflow:x SECRET -->\n";
    let (json, warnings) = super::make_json(&vault, std::path::Path::new("A.md"), &format!("{}{joined}", "> ".repeat(40)), &inputs);
    let json = String::from_utf8(json).unwrap();
    assert!(warnings.iter().any(|w| w.contains("not valid")) && json.contains("KEEP") && !json.contains("SECRET"), "{warnings:?} {json}");
    let (json, _) = json_of(joined);
    assert!(!json.contains("SECRET") && json.contains("KEEP"), "{json}");
    // the tree of a note with the same text
    let (json, _) = json_of(&format!("a {tail}"));
    assert!(!json.contains("SECRET") && json.contains("KEEP"), "{json}");
}

// spec: EDIT-469, EDIT-472
#[test]
fn edit_469_an_attendee_list_in_the_document_tree_is_no_checkbox_and_marks_who_is_present() {
    let built = build("> [!attendees]\n> - [x] Ada\n> - [ ] Ben\n", &[], &mut fake());
    let out = format!("{:?}", built.doc.blocks);
    assert!(out.contains("1 of 2 present"), "{out}");
    assert!(out.contains("\u{2713} Ada") && out.contains("\u{25cb} Ben"), "{out}");
    assert!(!out.contains("checked: Some"), "no checkbox: {out}");
}
