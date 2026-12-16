//! A note as the document tree of the add-on API (EXT-149, owner decision 2026-12-11): Shale parses its own Markdown dialect with the readers the
//! PDF and site writers use (`pdf::blocks`, callouts, tables, links, footnotes) and hands the sink a neutral tree, so an add-on carries no Markdown parser.
//! Everything that points elsewhere is a **plan entry key** and only when the target is in the plan (SITE-007); what the core cannot map is plain text
//! with a warning, never dropped silently. Shell-level, so it may use the features; `sinks::choose` gets it as a function (no new layer pair).
//!
//! * [`build`]: the tree of one note, asking a [`Targets`] what its links, embeds and diagrams point to;
//! * [`VaultTargets`]: the targets of a vault and the plan of a run.

use crate::markdown;
use crate::pdf::blocks::{self, Block, Item, ListLine, ParaLine, QuoteLine};
use crate::vault::{rel_to_string, FileKind, Shown, Vault};
use shale_source_protocol::doc::{Align, Block as B, Cell, Definition, Doc, FileRef, Footnote, Inline, ListItem, PropValue, Property, Row, DOC_VERSION};
use std::collections::{HashMap, HashSet};
use std::path::Path;

/// What the links, embeds and diagrams of a note point to.
pub trait Targets {
    /// The plan key of the note a link names, or none (not chosen, not found, a name that several notes share: SITE-007).
    fn page(&mut self, target: &str) -> Option<String>;
    /// The file a link or an embed names, when it is in the plan.
    fn file(&mut self, target: &str) -> Option<FileTarget>;
    /// Whether the host drew the `n`-th diagram of the note (counted from 1): there is a `render` entry for it.
    fn drawn(&mut self, n: u32) -> bool;
    /// The file a link or an embed names when the host holds it back because a private note that is not sent links it too (ADDON-044): the tree then has the person's
    /// own words for it and never its name or address. None for a file that is in the plan, one that is not held back for this reason and everything else.
    fn held(&mut self, _target: &str) -> Option<Held> {
        None
    }
}

/// A file the plan holds back (ADDON-044).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Held {
    /// a file: an embed of it is the person's own words for it, if any
    File,
    /// a picture of a formula (an SVG that Shale drew from TeX): the embed is the formula's source, so the formula does not vanish
    Formula { tex: String },
}

/// A file of the plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileTarget {
    pub key: String,
    pub name: String,
    pub image: bool,
}

/// The extensions of a video a browser plays in a page (XWIKI-146): the embed of such a file is sent as an embed, any other file as a link. `mkv` and
/// `avi` are no web formats and stay links.
const PLAYED: [&str; 5] = ["mp4", "m4v", "webm", "ogv", "mov"];

/// Whether the file `name` is a video that is shown as a player (XWIKI-146).
fn is_played(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, ext)| PLAYED.contains(&ext.to_ascii_lowercase().as_str()))
}

/// The tree and what could not be mapped.
#[derive(Debug, Default)]
pub struct Built {
    pub doc: Doc,
    pub warnings: Vec<String>,
}

fn first<'a>(fm: &'a [(String, Vec<String>)], key: &str) -> Option<&'a str> {
    fm.iter().find(|(k, _)| k == key).and_then(|(_, v)| v.first()).map(|v| v.trim())
}

/// The text of a line that is italic from its first to its last character (`*text*`, `_text_`): the caption of the picture above it.
fn italic_only(line: &str) -> Option<&str> {
    let line = line.trim();
    for mark in ['*', '_'] {
        let inner = line.strip_prefix(mark).and_then(|r| r.strip_suffix(mark));
        if let Some(inner) = inner.filter(|i| !i.trim().is_empty() && !i.contains(mark) && !i.starts_with(char::is_whitespace) && !i.ends_with(char::is_whitespace)) {
            return Some(inner);
        }
    }
    None
}

/// The address and the title of the `(src "title")` of a picture, from the text after its `(`, and how many bytes it takes with the `)`.
fn split_target(s: &str) -> Option<(&str, Option<String>, usize)> {
    let end = s.find(')')?;
    if let Some(q) = s.find(" \"").filter(|q| *q < end) {
        let t = &s[q + 2..];
        let t_end = t.find("\")")?;
        let src = s[..q].trim();
        return (!src.is_empty() && !src.contains(' ')).then(|| (src, Some(t[..t_end].to_string()), q + 2 + t_end + 2));
    }
    let src = s[..end].trim();
    (!src.is_empty() && !src.contains(' ')).then_some((src, None, end + 1))
}

/// The alt text and the width of the part after the `|` of an embed: `200`, `alt text` or `alt text|200`, and `120x90` or `alt text|120x90` the way
/// Shale reads it (EDIT-052, EDIT-165, `LinkSpan::embed_ask`): the width counts. The tree has no height, so the picture keeps its proportions.
fn split_alias(alias: Option<&str>) -> (String, Option<u32>) {
    let Some(a) = alias.map(str::trim).filter(|a| !a.is_empty()) else { return (String::new(), None) };
    let digits = |n: &str| Some(n).filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())).and_then(|n| n.parse::<u32>().ok()).filter(|n| *n > 0);
    let width = |w: &str| match w.trim().split_once(['x', 'X']) {
        Some((w, h)) => digits(h).and(digits(w)),
        None => digits(w.trim()),
    };
    if let Some(w) = width(a) {
        return (String::new(), Some(w));
    }
    match a.rsplit_once('|') {
        Some((alt, w)) if width(w).is_some() => (alt.trim().to_string(), width(w)),
        _ => (a.to_string(), None),
    }
}

/// A block of the core's flat model with the type word and written title of the callout it heads (the model keeps only the kind).
struct Node {
    block: Block,
    word: String,
    title: Option<String>,
    open: Option<bool>,
}

/// A callout that is open while the blocks are read: its blocks so far, its type word, its title and whether it is folded.
type Frame = (Vec<B>, String, Vec<Inline>, Option<bool>);

struct Ctx<'a> {
    t: &'a mut dyn Targets,
    warnings: Vec<String>,
    notes: HashMap<String, String>,
    used: Vec<String>,
    opened: HashSet<String>,
    files: Vec<FileRef>,
    diagrams: u32,
}

/// What a held-back file is in a tree (ADDON-044): the formula's source for a formula picture, else the words the person gave it (the alt text), which may be none.
fn held_inline(held: Held, alt: String) -> Inline {
    match held {
        Held::Formula { tex } => Inline::Math { tex },
        Held::File => Inline::Text { text: alt },
    }
}

/// Pushes text, joining it to the text before it.
fn push_text(out: &mut Vec<Inline>, text: &str) {
    if text.is_empty() {
        return;
    }
    if let Some(Inline::Text { text: last }) = out.last_mut() {
        last.push_str(text);
    } else {
        out.push(Inline::Text { text: text.to_string() });
    }
}

impl Ctx<'_> {
    fn warn(&mut self, m: &str) {
        if !self.warnings.iter().any(|w| w == m) {
            self.warnings.push(m.to_string());
        }
    }

    /// Says that the value of the property `key` is left out because a comment sign in it never closes (the text is never named); none, for `or_else`.
    fn warn_value(&mut self, key: &str) -> Option<String> {
        self.warn(&format!("the value of {key} has a comment sign that is never closed and is left out"));
        None
    }

    fn file(&mut self, target: &str) -> Option<FileTarget> {
        let f = self.t.file(target)?;
        if !self.files.iter().any(|r| r.key == f.key) {
            self.files.push(FileRef { key: f.key.clone(), name: f.name.clone() });
        }
        Some(f)
    }

    // ------------------------------------------------------------ inline

    fn inlines(&mut self, text: &str) -> Vec<Inline> {
        let text = text.trim();
        let mut out: Vec<Inline> = Vec::new();
        let mut at = 0;
        while at < text.len() {
            let rest = &text[at..];
            if let Some((spans, used)) = self.span(rest) {
                for s in spans {
                    match s {
                        Inline::Text { text } => push_text(&mut out, &text),
                        other => out.push(other),
                    }
                }
                at += used;
                continue;
            }
            let c = rest.chars().next().unwrap_or(' ');
            push_text(&mut out, &c.to_string());
            at += c.len_utf8();
        }
        out
    }

    fn picture(&mut self, rest: &str) -> Option<(Inline, usize)> {
        let r = rest.strip_prefix("![")?;
        if r.starts_with('[') {
            return None;
        }
        let close = r.find("](")?;
        let (src, title, len) = split_target(&r[close + 2..])?;
        let alt = r[..close].trim().to_string();
        let used = 2 + close + 2 + len;
        if src.starts_with("http://") || src.starts_with("https://") {
            return Some((Inline::Embed { key: String::new(), url: Some(src.to_string()), alt, title: title.unwrap_or_default(), width: None }, used));
        }
        if let Some(held) = self.t.held(src) {
            return Some((held_inline(held, alt), used));
        }
        let f = self.file(src).filter(|f| f.image || is_played(&f.name))?;
        Some((Inline::Embed { key: f.key, url: None, alt, title: title.unwrap_or_default(), width: None }, used))
    }

    fn embed_inline(&mut self, link: &markdown::LinkSpan) -> Inline {
        if link.target.starts_with("http://") || link.target.starts_with("https://") {
            return Inline::Embed { key: String::new(), url: Some(link.target.clone()), alt: String::new(), title: link.title.clone().unwrap_or_default(), width: None };
        }
        if let Some(held) = self.t.held(&link.target) {
            // an embed shows the file and nothing else: its name is not written where the note shows only the embed (ADDON-044)
            return held_inline(held, split_alias(link.alias.as_deref()).0);
        }
        if let Some(f) = self.file(&link.target) {
            let (alt, width) = split_alias(link.alias.as_deref());
            let title = link.title.clone().unwrap_or_default();
            // a size after the bar (`![[clip.mp4|200]]`) is no link text (XWIKI-165); a file without text shows its name, not its vault path (XWIKI-147)
            let text = if alt.is_empty() { f.name.clone() } else { alt.clone() };
            return if f.image {
                Inline::Embed { key: f.key, url: None, alt, title, width }
            } else if is_played(&f.name) {
                // XWIKI-146: a video is an embed so the writer can show a player; its alt is the link text it was, for a writer that cannot
                Inline::Embed { key: f.key, url: None, alt: text, title, width }
            } else {
                Inline::Link { key: Some(f.key), url: None, colour: None, anchor: None, content: vec![Inline::Text { text }] }
            };
        }
        // a note that is shown inside a line has no form: it is a link to it, or its text when it is not pushed
        // (a part of a note, `![[note#Heading]]`, is plain text: only a whole note is a link, SITE-007)
        match self.t.page(&link.target).filter(|_| link.heading.is_none()) {
            Some(key) => Inline::Link { key: Some(key), url: None, colour: None, anchor: None, content: vec![Inline::Text { text: link.display() }] },
            None => {
                self.warn("an embed of something that is not pushed is written as its text");
                Inline::Text { text: link.display() }
            }
        }
    }

    fn span(&mut self, rest: &str) -> Option<(Vec<Inline>, usize)> {
        if let Some(r) = rest.strip_prefix('`') {
            let end = r.find('`').filter(|e| *e > 0)?;
            return Some((vec![Inline::Code { text: r[..end].to_string() }], end + 2));
        }
        if rest.starts_with('$') {
            let open = if rest.starts_with("$$") { 2 } else { 1 };
            let end = rest[open..].find(&rest[..open])?;
            let tex = &rest[open..open + end];
            if tex.trim().is_empty() || (open == 1 && tex.starts_with(' ')) {
                return None;
            }
            return Some((vec![Inline::Math { tex: tex.trim().to_string() }], open + end + open));
        }
        if rest.starts_with("![[") || rest.starts_with("[[") {
            let l = markdown::find_links(rest).into_iter().find(|l| l.range.start == 0)?;
            let used = l.range.end;
            if l.embed {
                return Some((vec![self.embed_inline(&l)], used));
            }
            let mut content = vec![Inline::Text { text: l.display() }];
            if let Some(f) = self.file(&l.target).filter(|_| l.heading.is_none()) {
                // XWIKI-147: a link to a file without text is labelled with the file's name, not its path in the vault
                if l.alias.as_deref().is_none_or(|a| a.trim().is_empty()) {
                    content = vec![Inline::Text { text: f.name.clone() }];
                }
                return Some((vec![Inline::Link { key: Some(f.key), url: None, colour: None, anchor: None, content }], used));
            }
            return Some(match self.t.page(&l.target) {
                Some(key) => (vec![Inline::Link { key: Some(key), url: None, colour: None, anchor: l.heading.clone(), content }], used),
                None => (content, used),
            });
        }
        if let Some(r) = rest.strip_prefix("[^") {
            let end = r.find(']')?;
            let label = r[..end].to_string();
            self.notes.get(&label)?;
            if !self.used.contains(&label) {
                self.used.push(label.clone());
            }
            return Some((vec![Inline::FootnoteRef { id: label }], end + 3));
        }
        if rest.starts_with("![") {
            let (embed, used) = self.picture(rest)?;
            return Some((vec![embed], used));
        }
        for (open, close, kind) in [("<sub>", "</sub>", 0), ("<sup>", "</sup>", 1), ("<u>", "</u>", 2)] {
            if let Some(r) = rest.strip_prefix(open) {
                let end = r.find(close).filter(|e| *e > 0)?;
                let content = self.inlines(&r[..end]);
                let node = match kind {
                    0 => Inline::Sub { content },
                    1 => Inline::Sup { content },
                    _ => Inline::Underline { content },
                };
                return Some((vec![node], open.len() + end + close.len()));
            }
        }
        if rest.starts_with('[') {
            let close = rest.find("](")?;
            let url_end = rest[close + 2..].find(')')?;
            let (label, url) = (&rest[1..close], &rest[close + 2..close + 2 + url_end]);
            let used = close + 2 + url_end + 1;
            if url.is_empty() || url.contains(' ') {
                return None;
            }
            let content = self.inlines(label);
            if url.starts_with("http://") || url.starts_with("https://") || url.starts_with("mailto:") {
                return Some((vec![Inline::Link { key: None, url: Some(url.to_string()), colour: None, anchor: None, content }], used));
            }
            // a relative link: the text it shows
            return Some((content, used));
        }
        for (mark, kind) in [("**", 0), ("__", 0), ("~~", 1), ("==", 2), ("*", 3), ("_", 3)] {
            let Some(r) = rest.strip_prefix(mark) else { continue };
            let end = r.find(mark).filter(|e| *e > 0)?;
            let inner = &r[..end];
            if inner.starts_with(char::is_whitespace) || inner.ends_with(char::is_whitespace) {
                return None;
            }
            let content = self.inlines(inner);
            let node = match kind {
                0 => vec![Inline::Strong { content }],
                1 => vec![Inline::Strike { content }],
                2 => vec![Inline::Highlight { content }],
                _ => vec![Inline::Emphasis { content }],
            };
            return Some((node, mark.len() * 2 + end));
        }
        None
    }

    // ------------------------------------------------------------ blocks

    fn paragraph(&mut self, lines: &[(&str, bool)]) -> B {
        let mut content: Vec<Inline> = Vec::new();
        for (k, (line, marked)) in lines.iter().enumerate() {
            let backslash = line.ends_with('\\') && !line.ends_with("\\\\");
            let hard = k + 1 < lines.len() && (backslash || *marked);
            let shown = if backslash { line.trim_end_matches('\\').trim_end() } else { *line };
            content.extend(self.inlines(shown));
            if k + 1 < lines.len() {
                content.push(if hard { Inline::LineBreak } else { Inline::SoftBreak });
            }
        }
        B::Paragraph { content }
    }

    /// `Term` and `: definition` lines as a definition list; a line that is neither is a paragraph.
    fn definitions(&mut self, lines: &[ParaLine], out: &mut Vec<B>) {
        let mut items: Vec<Definition> = Vec::new();
        for (i, line) in lines.iter().map(|l| l.text.as_str()).enumerate() {
            if let Some(d) = line.strip_prefix(": ") {
                let blocks = vec![B::Paragraph { content: self.inlines(d) }];
                match items.last_mut() {
                    Some(item) => item.definitions.push(blocks),
                    None => out.push(B::Paragraph { content: self.inlines(line) }),
                }
            } else if lines.get(i + 1).is_some_and(|n| n.text.starts_with(": ")) {
                items.push(Definition { term: self.inlines(line), definitions: Vec::new() });
            } else {
                if !items.is_empty() {
                    out.push(B::DefinitionList { items: std::mem::take(&mut items) });
                }
                out.push(B::Paragraph { content: self.inlines(line) });
            }
        }
        if !items.is_empty() {
            out.push(B::DefinitionList { items });
        }
    }

    fn para(&mut self, lines: &[ParaLine], out: &mut Vec<B>) {
        if lines.is_empty() {
            return;
        }
        if !lines[0].text.starts_with(": ") && lines.iter().skip(1).any(|l| l.text.starts_with(": ")) {
            return self.definitions(lines, out);
        }
        let mut text: Vec<(&str, bool)> = Vec::new();
        let mut i = 0;
        while i < lines.len() {
            let line = lines[i].text.as_str();
            // a picture alone on its line with an italic line below it is a figure with that caption
            if let Some((Inline::Embed { key, url, alt, title, .. }, _)) = self.picture(line).filter(|(_, used)| *used == line.len()) {
                if let Some(c) = lines.get(i + 1).and_then(|l| italic_only(&l.text)) {
                    if !text.is_empty() {
                        out.push(self.paragraph(&text));
                        text.clear();
                    }
                    let caption = self.inlines(c);
                    out.push(B::Figure { key, url, alt, title, caption, width: None });
                    i += 2;
                    continue;
                }
            }
            text.push((line, lines[i].hard));
            i += 1;
        }
        if !text.is_empty() {
            out.push(self.paragraph(&text));
        }
    }

    fn quote(&mut self, lines: &[QuoteLine], depth: usize) -> Vec<B> {
        let mut out = Vec::new();
        let mut text: Vec<(&str, bool)> = Vec::new();
        let mut i = 0;
        while i < lines.len() {
            let l = &lines[i];
            if l.depth.max(1) > depth {
                if !text.is_empty() {
                    out.push(self.paragraph(&std::mem::take(&mut text)));
                }
                let end = lines[i..].iter().position(|n| n.depth.max(1) <= depth).map_or(lines.len(), |p| i + p);
                out.push(B::Quote { blocks: self.quote(&lines[i..end], depth + 1) });
                i = end;
                continue;
            }
            if l.text.is_empty() {
                if !text.is_empty() {
                    out.push(self.paragraph(&std::mem::take(&mut text)));
                }
            } else {
                text.push((l.text.as_str(), false));
            }
            i += 1;
        }
        if !text.is_empty() {
            out.push(self.paragraph(&text));
        }
        out
    }

    /// Nested lists by indentation; a different kind of item at one level starts another list.
    fn lists(&mut self, lines: &[ListLine]) -> Vec<B> {
        let mut out: Vec<B> = Vec::new();
        let mut i = 0;
        while i < lines.len() {
            let indent = lines[i].indent;
            let ordered = matches!(lines[i].item, Item::Number(_));
            let start = if let Item::Number(n) = lines[i].item { u32::try_from(n).ok().filter(|n| *n != 1) } else { None };
            let mut items: Vec<ListItem> = Vec::new();
            while i < lines.len() && lines[i].indent >= indent && (lines[i].indent > indent || matches!(lines[i].item, Item::Number(_)) == ordered) {
                if lines[i].indent > indent {
                    // deeper lines belong to the item before them
                    let end = lines[i..].iter().position(|l| l.indent <= indent).map_or(lines.len(), |p| i + p);
                    let nested = self.lists(&lines[i..end]);
                    match items.last_mut() {
                        Some(item) => item.blocks.extend(nested),
                        None => items.push(ListItem { checked: None, blocks: nested }),
                    }
                    i = end;
                    continue;
                }
                let checked = if let Item::Task(done) = lines[i].item { Some(done) } else { None };
                items.push(ListItem { checked, blocks: vec![B::Paragraph { content: self.inlines(&lines[i].text) }] });
                i += 1;
            }
            out.push(B::List { ordered, start, items });
        }
        out
    }

    fn table(&mut self, t: &crate::table::Table, caption: Option<&str>) -> B {
        let align = t.aligns.iter().map(|a| match a {
            // `---` and `:---` read alike in the core's model: left is the default and says nothing
            crate::table::Col::Left => Align::None,
            crate::table::Col::Center => Align::Center,
            crate::table::Col::Right => Align::Right,
        });
        let header = Row { cells: t.header.iter().map(|c| Cell { header: true, colspan: 1, rowspan: 1, content: self.inlines(c) }).collect() };
        let mut rows = vec![header];
        for row in &t.rows {
            rows.push(Row { cells: row.iter().map(|c| Cell { header: false, colspan: 1, rowspan: 1, content: self.inlines(c) }).collect() });
        }
        B::Table { align: align.collect(), rows, caption: caption.map(|c| self.inlines(c)).unwrap_or_default() }
    }

    /// An embed alone on its line: a picture or a video is a figure (with the caption lines that follow), another file a link, a pushed note an include.
    fn embed_block(&mut self, link: &markdown::LinkSpan) -> B {
        if let Some(held) = self.t.held(&link.target) {
            return match held_inline(held, split_alias(link.alias.as_deref()).0) {
                Inline::Math { tex } => B::Math { tex },
                Inline::Text { text } if !text.is_empty() => B::Paragraph { content: vec![Inline::Text { text }] },
                _ => B::Paragraph { content: Vec::new() },
            };
        }
        if let Inline::Embed { key, url, alt, title, width } = self.embed_inline(link) {
            return B::Figure { key, url, alt, title, caption: Vec::new(), width };
        }
        if self.t.file(&link.target).is_none() && link.heading.is_none() {
            if let Some(key) = self.t.page(&link.target) {
                return B::Include { key };
            }
        }
        B::Paragraph { content: vec![self.embed_inline(link)] }
    }

    fn code(&mut self, lang: &str, lines: &[String]) -> B {
        if lang.split_whitespace().next() == Some("mermaid") {
            self.diagrams += 1;
            let n = self.diagrams;
            if self.t.drawn(n) {
                let alt = diagram_title(lines).unwrap_or_else(|| format!("Diagram {n}"));
                return B::Render { block: n, alt };
            }
            self.warn("a diagram that cannot be drawn stays a code block");
        }
        B::Code { language: lang.split_whitespace().next().unwrap_or("").to_string(), text: lines.join("\n") }
    }

    fn blocks(&mut self, nodes: &[Node]) -> Vec<B> {
        let mut stack: Vec<Frame> = vec![(Vec::new(), String::new(), Vec::new(), None)];
        let mut skip_caption = false;
        for (at, n) in nodes.iter().enumerate() {
            let mut made: Vec<B> = Vec::new();
            match &n.block {
                Block::Heading { level, text, .. } => made.push(B::Heading { level: (*level).clamp(1, 6) as u8, content: self.inlines(&markdown::heading_plain(text)) }),
                Block::Para(lines) => {
                    let lines = if std::mem::take(&mut skip_caption) { lines.get(1..).unwrap_or_default() } else { lines.as_slice() };
                    self.para(lines, &mut made);
                }
                Block::Quote(lines) => made.push(B::Quote { blocks: self.quote(lines, 1) }),
                Block::List(lines) => made.extend(self.lists(lines)),
                Block::Code { lang, lines } => made.push(self.code(lang, lines)),
                Block::Table(t) => made.push(self.table(&t.table, None)),
                Block::CaptionedTable { table, caption, .. } => made.push(self.table(&table.table, Some(caption))),
                Block::Math(tex) | Block::Equation { tex, .. } => made.push(B::Math { tex: tex.lines().collect::<Vec<_>>().join("\n").trim().to_string() }),
                Block::Embed(link) | Block::Figure { link, .. } => {
                    let mut b = self.embed_block(link);
                    // an italic line directly below a picture is its caption
                    if let (B::Figure { caption, .. }, Some(Node { block: Block::Para(lines), .. })) = (&mut b, nodes.get(at + 1)) {
                        if let Some(c) = lines.first().and_then(|l| italic_only(&l.text)) {
                            *caption = self.inlines(c);
                            skip_caption = true;
                        }
                    }
                    made.push(b);
                }
                Block::Rule => made.push(B::Rule),
                Block::CalloutStart { .. } => {
                    stack.push((Vec::new(), n.word.clone(), n.title.as_deref().map(|t| self.inlines(t)).unwrap_or_default(), n.open));
                    continue;
                }
                Block::CalloutEnd(_) => {
                    if stack.len() > 1 {
                        if let Some((blocks, kind, title, open)) = stack.pop() {
                            made.push(B::Callout { kind: if kind.is_empty() { "note".to_string() } else { kind }, open, title, blocks });
                        }
                    }
                }
                Block::Marker(_) => self.warn("a marker line for the PDF (bibliography, list of figures) has no form in the tree and is left out"),
                Block::PageBreak => self.warn("a page break has no form in the tree and is left out"),
                Block::AlignStart(_) | Block::AlignEnd(_) => self.warn("an alignment wrapper has no form in the tree: its blocks are written plainly"),
                Block::Anchor(_) => {}
            }
            if let Some(top) = stack.last_mut() {
                top.0.extend(made);
            }
        }
        // a callout that never closed ends with the note
        while stack.len() > 1 {
            if let Some((blocks, kind, title, open)) = stack.pop() {
                let c = B::Callout { kind: if kind.is_empty() { "note".to_string() } else { kind }, open, title, blocks };
                if let Some(top) = stack.last_mut() {
                    top.0.push(c);
                }
            }
        }
        stack.pop().map(|s| s.0).unwrap_or_default()
    }
}

/// The title of a mermaid diagram: the `title:` of its front matter (`---` lines at the top) or a line `title …` (a pie chart's, also after `pie`).
fn diagram_title(lines: &[String]) -> Option<String> {
    let clean = |t: &str| Some(t.trim().trim_matches(['"', '\'']).trim().to_string()).filter(|t| !t.is_empty());
    let mut at = 0;
    if lines.first().is_some_and(|l| l.trim() == "---") {
        for l in lines.iter().skip(1) {
            at += 1;
            if l.trim() == "---" {
                break;
            }
            if let Some(t) = l.trim().strip_prefix("title:").and_then(clean) {
                return Some(t);
            }
        }
        at += 1;
    }
    lines.iter().skip(at).find_map(|l| {
        let l = l.trim();
        l.strip_prefix("title ").or_else(|| l.strip_prefix("pie ").and_then(|r| r.split_once(" title ").map(|(_, t)| t).or_else(|| r.strip_prefix("title ")))).and_then(clean)
    })
}

/// The blocks with the heads of their callouts named: the n-th head is the n-th callout the model finds (both go through the note in order).
fn tag(found: &[crate::callout::model::Callout], parsed: Vec<Block>) -> Vec<Node> {
    let mut next = found.iter();
    parsed
        .into_iter()
        .map(|block| {
            let (word, title, open) = match &block {
                Block::CalloutStart { kind, .. } => match next.next() {
                    Some(c) if c.drawn_kind() == *kind => (c.word.clone(), c.title.clone(), c.fold.map(|f| f == crate::callout::Fold::Open)),
                    _ => (String::new(), None, None),
                },
                _ => (String::new(), None, None),
            };
            Node { block, word, title, open }
        })
        .collect()
}

/// One front-matter value as a page option: a switch, a whole number or a short text; anything else is left out with a warning.
fn property(key: &str, value: &str) -> Option<PropValue> {
    let v = value.trim();
    if v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("false") {
        return Some(PropValue::Bool(v.eq_ignore_ascii_case("true")));
    }
    if let Ok(n) = v.parse::<i64>() {
        return Some(PropValue::Int(n));
    }
    (!v.is_empty() && v.chars().count() <= 200 && !v.chars().any(char::is_control) && !key.is_empty()).then(|| PropValue::Text(v.to_string()))
}

/// A line of the front matter without its YAML comment: a `#` at the start of the line or after white space, outside quotes, ends it (`title: x # private`). The tree reads
/// only the values of the keys it needs, but a value is the text up to the end of the line, so the comment would be part of it (#1460).
fn cut_yaml_comment(line: &str) -> &str {
    let (mut quote, mut escaped, mut before, mut last) = (None::<char>, false, true, '\0');
    for (i, c) in line.char_indices() {
        match quote {
            Some('"') if escaped => escaped = false,
            Some('"') if c == '\\' => escaped = true,
            Some(q) if c == q => quote = None,
            Some(_) => {}
            // a quote opens a value only where a value can start
            None if (c == '"' || c == '\'') && matches!(last, '\0' | ':' | '-' | '[' | ',') => quote = Some(c),
            None if c == '#' && before => return line[..i].trim_end(),
            None => {}
        }
        before = c.is_whitespace();
        if !before {
            last = c;
        }
    }
    line
}

/// The text with the YAML comments of its front matter cut off, to read the properties from.
fn without_yaml_comments(text: &str) -> String {
    let front = markdown::front_matter_lines(text);
    text.split('\n').enumerate().map(|(i, l)| if i < front { cut_yaml_comment(l) } else { l }).collect::<Vec<_>>().join("\n")
}

/// The tree of the note `text` (with its front matter): `page_keys` are the front-matter keys the sink reads. The text is gated first (EXT-159): the check line, the
/// person's versions and the comments are not in the tree; a note the gate refuses has an empty tree and the words as its warning.
pub fn build(text: &str, page_keys: &[String], targets: &mut dyn Targets) -> Built {
    match crate::sinks::stripped::gate(text) {
        Ok(g) => build_gated(&g.text, g.left, page_keys, targets),
        // a marker without a partner or a comment that never closes: nothing of the note is read (the callers do not send it; this is the guard behind them)
        Err(why) => {
            let mut built = build_gated("", 0, page_keys, targets);
            built.warnings.push(why);
            built
        }
    }
}

/// [`build`] of a text the gate has passed (`left` is the number of versions it left out): it is not gated again, which could join two comment signs.
fn build_gated(text: &str, left_out: usize, page_keys: &[String], targets: &mut dyn Targets) -> Built {
    let parsed = blocks::parse_anchored(text, &Default::default());
    let fm = markdown::front_matter_values(&without_yaml_comments(text));
    let nodes = tag(&crate::callout::model::find(text), parsed);
    let mut cx = Ctx { t: targets, warnings: Vec::new(), notes: blocks::footnote_texts(text), used: Vec::new(), opened: HashSet::new(), files: Vec::new(), diagrams: 0 };
    let body = cx.blocks(&nodes);
    // the title: the `title` property, else the first level-1 heading
    let heading = nodes.iter().find_map(|n| match &n.block {
        Block::Heading { level: 1, text, .. } => Some(markdown::heading_plain(text)),
        _ => None,
    });
    // a value with a comment sign that never closes is left out, with the key named and never the text; the title is then the heading or the file name
    let title = first(&fm, "title").and_then(|v| crate::sinks::stripped::value(v).or_else(|| cx.warn_value("title"))).filter(|t| !t.is_empty()).or(heading);
    let mut footnotes: Vec<Footnote> = Vec::new();
    let mut at = 0;
    while at < cx.used.len() {
        let id = cx.used[at].clone();
        at += 1;
        if cx.opened.insert(id.clone()) {
            let note = cx.notes.get(&id).cloned().unwrap_or_default();
            let content = cx.inlines(&note);
            footnotes.push(Footnote { id, blocks: vec![B::Paragraph { content }] });
        }
    }
    let mut properties = Vec::new();
    for key in page_keys {
        if let Some(v) = first(&fm, key) {
            let Some(clean) = crate::sinks::stripped::value(v) else {
                cx.warn_value(key);
                continue;
            };
            match property(key, &clean) {
                Some(value) => properties.push(Property { key: key.clone(), value }),
                None => cx.warn(&format!("the value of {key} is not a switch, a number or a short text and is left out")),
            }
        }
    }
    let mut warnings = cx.warnings;
    warnings.extend(crate::sinks::stripped::words(left_out));
    Built { doc: Doc { version: DOC_VERSION, title, properties, blocks: body, footnotes, files: cx.files }, warnings }
}

/// The targets of a vault: a link names a note or file of the plan or nothing (SITE-007), and a diagram is drawn when its number is in `drawn`.
pub struct VaultTargets<'a> {
    pub vault: &'a Vault,
    pub from: &'a Path,
    /// The keys of the chosen notes.
    pub notes: &'a HashSet<String>,
    /// The keys of the files of the plan.
    pub files: &'a HashSet<String>,
    /// The keys of the files held back because a private note that is not sent links them (ADDON-044).
    pub held: &'a HashSet<String>,
    pub drawn: &'a HashSet<u32>,
}

impl Targets for VaultTargets<'_> {
    fn page(&mut self, target: &str) -> Option<String> {
        let rel = self.vault.resolve(target, Some(self.from))?;
        // a name that two notes share is no link one can be sure of (SITE-017)
        if self.vault.ambiguity(target, Some(self.from)).is_some() {
            return None;
        }
        let key = rel_to_string(&rel);
        self.notes.contains(&key).then_some(key)
    }

    fn file(&mut self, target: &str) -> Option<FileTarget> {
        let Shown::Vault(rel) = self.vault.resolve_media(target, Some(self.from)) else { return None };
        if self.vault.file(&rel).map(|f| f.kind) != Some(FileKind::Other) {
            return None;
        }
        let key = rel_to_string(&rel);
        let name = rel.file_name()?.to_string_lossy().into_owned();
        self.files.contains(&key).then(|| FileTarget { key, name, image: crate::media::is_image(&rel) })
    }

    fn drawn(&mut self, n: u32) -> bool {
        self.drawn.contains(&n)
    }

    fn held(&mut self, target: &str) -> Option<Held> {
        let Shown::Vault(rel) = self.vault.resolve_media(target, Some(self.from)) else { return None };
        if !self.held.contains(&rel_to_string(&rel)) {
            return None;
        }
        let formula = crate::math::svg::is_svg_target(target).then(|| crate::math::svg::cached(&self.vault.abs(&rel))).flatten().filter(|f| !f.tex.is_empty());
        Some(formula.map_or(Held::File, |f| Held::Formula { tex: f.tex.clone() }))
    }
}

/// The tree of one note of a vault as JSON, for `sinks::choose` (EXT-149): checked before it goes; a tree that is not valid is sent as one `protected` block of
/// the note's own Markdown with a warning, so nothing is lost. The text is gated once (EXT-159): what the fallback sends is the gated text too.
pub fn make_json(vault: &Vault, rel: &Path, text: &str, inputs: &crate::sinks::choose::DocInputs) -> (Vec<u8>, Vec<String>) {
    let gated = match crate::sinks::stripped::gate(text) {
        Ok(g) => g,
        // the callers refuse such a note before; this is the guard behind them
        Err(why) => return (serde_json::to_vec(&Doc { version: DOC_VERSION, ..Doc::default() }).unwrap_or_default(), vec![why]),
    };
    let mut targets = VaultTargets { vault, from: rel, notes: inputs.notes, files: inputs.files, held: inputs.held, drawn: inputs.drawn };
    let Built { mut doc, mut warnings } = build_gated(&gated.text, gated.left, inputs.page_keys, &mut targets);
    if let Err(why) = doc.validate() {
        warnings.push(format!("the tree of the note is not valid ({why}): it is sent as one block of its own Markdown"));
        doc = protected(doc.title, &gated.text);
    } else {
        // what the tree leaves out of the footnotes is told (ADDON-045); the protected form sends the whole Markdown, so nothing is left out there
        warnings.extend(crate::sinks::footnotes::warnings(text, &gated.text));
    }
    (serde_json::to_vec(&doc).unwrap_or_default(), warnings)
}

/// The tree that holds a note as one `protected` block of its own Markdown (what a tree that is not valid is replaced by): `text` is what the gate passed.
fn protected(title: Option<String>, text: &str) -> Doc {
    Doc { version: DOC_VERSION, title, blocks: vec![B::Protected { syntax: "markdown".into(), source: text.to_string() }], ..Doc::default() }
}

#[cfg(test)]
#[path = "sink_doc_tests.rs"]
mod tests;
