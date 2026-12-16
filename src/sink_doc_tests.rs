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
