//! A note as XWiki 2.1 syntax (XWIKI-030 to XWIKI-037, ADR-0062): the blocks the LaTeX and Typst writers read
//! (`pdf::blocks::parse_anchored`), written as the syntax a stock XWiki shows without an extension. Pure text in, text out: what a
//! link or an embed points to is asked of a [`Resolver`], which the plan of the export implements.

use super::layout::{self, Layout};
use crate::callout::model::Callout;
use crate::callout::Kind;
use crate::markdown;
use crate::pdf::blocks::{self, Block, Item, ListLine, QuoteLine};
use crate::table::Col;
use std::collections::HashSet;

/// What the writer asks of the export about the targets of links and embeds.
pub trait Resolver {
    /// The reference (`Space.Folder.Note.WebHome`) of the page of the note a link names, or `None` when that note is not pushed
    /// (the link is then its shown text, XWIKI-001).
    fn page(&mut self, target: &str) -> Option<String>;
    /// The file of the vault an embed or link names, as an attachment of this page, or `None` (not a file Shale may push).
    fn attachment(&mut self, target: &str) -> Option<Attachment>;
    /// The picture of the `n`-th mermaid diagram of the page (`code` is the text of its block), as an attachment of this page named
    /// `mermaid-<n>.png`, or why it cannot be drawn (the block then stays a code block, XWIKI-070). The drawing is the resolver's,
    /// so this module stays text in, text out (XWIKI-069).
    fn diagram(&mut self, n: usize, code: &str) -> Result<Attachment, String>;
}

/// A file attached to the page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attachment {
    /// the name it has in the XWiki
    pub name: String,
    pub image: bool,
}

/// The page and what went wrong without stopping it.
#[derive(Debug, Default, PartialEq)]
pub struct Output {
    pub text: String,
    /// the title: the `title` property, else the first `#` heading (which is then not repeated), else none
    pub title: Option<String>,
    /// what was written plainly because XWiki 2.1 has no form for it (XWIKI-037)
    pub warnings: Vec<String>,
}

/// One block of the note, with the type word and the written title when it is the head of a callout (the blocks keep only the kind).
#[derive(Clone)]
struct Node {
    block: Block,
    word: String,
    title: Option<String>,
}

/// A callout taken out of the flow of the note to the place a layout has for it (XWIKI-075).
struct Placed {
    word: String,
    title: Option<String>,
    body: Vec<Node>,
}

/// The first value of a front matter key.
fn first<'a>(fm: &'a [(String, Vec<String>)], key: &str) -> Option<&'a str> {
    fm.iter().find(|(k, _)| k == key).and_then(|(_, v)| v.first()).map(|v| v.trim())
}

/// Whether a front matter key says `true`.
fn flag(fm: &[(String, Vec<String>)], key: &str) -> bool {
    first(fm, key).is_some_and(|v| v.eq_ignore_ascii_case("true"))
}

/// The blocks with the heads of their callouts named: the n-th head is the n-th callout the model finds (both go through the note in order).
fn tag(blocks: Vec<Block>, found: &[Callout]) -> Vec<Node> {
    let mut next = found.iter();
    blocks
        .into_iter()
        .map(|block| {
            let (word, title) = match &block {
                Block::CalloutStart { kind, .. } => match next.next() {
                    Some(c) if c.drawn_kind() == *kind => (c.word.clone(), c.title.clone()),
                    _ => (String::new(), None),
                },
                _ => (String::new(), None),
            };
            Node { block, word, title }
        })
        .collect()
}

/// The first callout of each of `words` on the top level, taken out of the nodes with its body (a second one stays where it is, XWIKI-075).
fn take_placed(nodes: Vec<Node>, words: &[&str]) -> (Vec<Node>, Vec<Placed>) {
    let mut rest = Vec::new();
    let mut taken: Vec<Placed> = Vec::new();
    let mut current: Option<Placed> = None;
    let (mut depth, mut inner) = (0usize, 0usize);
    for n in nodes {
        if current.is_some() {
            if matches!(n.block, Block::CalloutEnd(_)) && inner == 0 {
                taken.extend(current.take());
                continue;
            }
            match n.block {
                Block::CalloutStart { .. } => inner += 1,
                Block::CalloutEnd(_) => inner -= 1,
                _ => {}
            }
            if let Some(c) = current.as_mut() {
                c.body.push(n);
            }
            continue;
        }
        match n.block {
            Block::CalloutStart { .. } if depth == 0 && words.contains(&n.word.as_str()) && !taken.iter().any(|t| t.word == n.word) => {
                current = Some(Placed { word: n.word.clone(), title: n.title.clone(), body: Vec::new() });
            }
            Block::CalloutStart { .. } => {
                depth += 1;
                rest.push(n);
            }
            Block::CalloutEnd(_) => {
                depth = depth.saturating_sub(1);
                rest.push(n);
            }
            _ => rest.push(n),
        }
    }
    taken.extend(current);
    (rest, taken)
}

/// The index of the end of the callout whose head is `nodes[start]`.
fn matching_end(nodes: &[Node], start: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (k, n) in nodes.iter().enumerate().skip(start + 1) {
        match n.block {
            Block::CalloutStart { .. } => depth += 1,
            Block::CalloutEnd(_) if depth == 0 => return Some(k),
            Block::CalloutEnd(_) => depth -= 1,
            _ => {}
        }
    }
    None
}

/// The text of a line that is italic from its first to its last character (`*text*`, `_text_`): the caption of the picture above it (XWIKI-087).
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
    // a title in quotes may hold a `)`
    if let Some(q) = s.find(" \"").filter(|q| *q < end) {
        let t = &s[q + 2..];
        let t_end = t.find("\")")?;
        let src = s[..q].trim();
        return (!src.is_empty() && !src.contains(' ')).then(|| (src, Some(t[..t_end].to_string()), q + 2 + t_end + 2));
    }
    let src = s[..end].trim();
    (!src.is_empty() && !src.contains(' ')).then_some((src, None, end + 1))
}

/// A value of an image parameter (`alt="…"`): no quote, bracket or bar that would end it.
fn param(s: &str) -> String {
    s.replace('"', "'").replace(['|', '[', ']', '\n', '\r'], " ").trim().to_string()
}

/// The alt text and the width of the part after the `|` of an embed: `200`, `alt text` or `alt text|200`.
fn split_alias(alias: Option<&str>) -> (Option<&str>, Option<u32>) {
    let Some(a) = alias.map(str::trim).filter(|a| !a.is_empty()) else { return (None, None) };
    let width = |w: &str| w.trim().parse::<u32>().ok().filter(|w| *w > 0);
    if let Some(w) = width(a) {
        return (None, Some(w));
    }
    match a.rsplit_once('|') {
        Some((alt, w)) if width(w).is_some() => (Some(alt.trim()), width(w)),
        _ => (Some(a), None),
    }
}

/// The titles of the pictures `![alt](src "title")` of a note, by their `src`: the parser of the blocks keeps no title (XWIKI-087).
fn picture_titles(text: &str) -> std::collections::HashMap<String, String> {
    let mut out = std::collections::HashMap::new();
    for line in text.lines() {
        let mut rest = line;
        while let Some(at) = rest.find("![") {
            rest = &rest[at + 2..];
            if rest.starts_with('[') {
                continue;
            }
            let Some(close) = rest.find("](") else { break };
            if let Some((src, Some(title), _)) = split_target(&rest[close + 2..]) {
                out.entry(src.to_string()).or_insert(title);
            }
        }
    }
    out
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
        // `title Words` on a line of its own, or after `pie` on the first line
        l.strip_prefix("title ").or_else(|| l.strip_prefix("pie ").and_then(|r| r.split_once(" title ").map(|(_, t)| t).or_else(|| r.strip_prefix("title ")))).and_then(clean)
    })
}

/// Write the note `text` (with its front matter).
pub fn write(text: &str, res: &mut dyn Resolver) -> Output {
    let mut blocks = blocks::parse_anchored(text, &Default::default());
    let fm = markdown::front_matter_values(text);
    let mut warnings: Vec<String> = Vec::new();
    // the layout (XWIKI-073): an unknown value is said and the page is plain
    let chosen = first(&fm, "xwiki-layout").filter(|w| !w.is_empty()).and_then(|w| {
        let l = Layout::parse(w);
        if l.is_none() {
            warnings.push(format!("the layout “{w}” is not known ({}): the page is written plain", layout::NAMES));
        }
        l
    });
    let toc_start = first(&fm, "toc-start").filter(|v| !v.is_empty()).and_then(|v| {
        let n = v.parse::<u8>().ok().filter(|n| (1..=6).contains(n));
        if n.is_none() {
            warnings.push("toc-start must be a heading level from 1 to 6: the table of contents starts at the first level".to_string());
        }
        n
    });
    let first_heading = blocks.iter().position(|b| matches!(b, Block::Heading { .. })).filter(|i| matches!(blocks[*i], Block::Heading { level: 1, .. }));
    let mut title = first(&fm, "title").map(String::from).filter(|t| !t.trim().is_empty());
    if let Some(i) = first_heading {
        let heading = if let Block::Heading { text, .. } = &blocks[i] { markdown::heading_plain(text) } else { String::new() };
        let repeats = title.as_ref().is_none_or(|t| heading.to_lowercase() == t.to_lowercase());
        if title.is_none() {
            title = Some(heading);
        }
        if repeats && !chosen.is_some_and(Layout::keeps_title_heading) {
            blocks.remove(i);
        }
    }
    // a hard line break is two spaces at the end of a line, which the blocks have cut off (XWIKI-086)
    let hard: HashSet<String> = text.lines().filter(|l| l.ends_with("  ") && !l.trim().is_empty()).map(|l| l.trim().to_string()).collect();
    let mut w = Writer {
        res,
        notes: blocks::footnote_texts(text),
        warnings,
        out: String::new(),
        callouts: Vec::new(),
        hard,
        skip_line: false,
        grid: flag(&fm, "xwiki-grid"),
        captions: flag(&fm, "xwiki-captions"),
        side_figures: None,
        titles: picture_titles(text),
        diagrams: 0,
        attached: Vec::new(),
    };
    let nodes = tag(blocks, &crate::callout::model::find(text));
    let mut page = match chosen {
        None => {
            let body = w.render(&nodes);
            let toc = if flag(&fm, "toc") { format!("{}\n\n", layout::toc(toc_start)) } else { String::new() };
            format!("{toc}{}", body.trim_end())
        }
        Some(l) => {
            let mut words: Vec<&str> = Vec::new();
            if l.has_lead_and_infobox() {
                words.extend(["lead", "infobox"]);
            }
            if l.has_summary() {
                words.push("summary");
            }
            let (nodes, placed) = take_placed(nodes, &words);
            let written_title = title.clone().map(|t| w.inline(&t, false)).filter(|t| !t.is_empty());
            let mut parts = layout::Parts { toc_start, title: written_title, ..Default::default() };
            for p in placed {
                let text = w.render(&p.body);
                match p.word.as_str() {
                    "lead" => parts.lead = Some(text),
                    "infobox" => parts.infobox = Some(text),
                    _ => parts.summary = Some((p.title.map(|t| w.inline(&t, false)), text)),
                }
            }
            if l.moves_figures_aside() {
                w.side_figures = Some(Vec::new());
            }
            parts.body = w.render(&nodes);
            parts.figures = w.side_figures.take().unwrap_or_default();
            if l == Layout::Techdoc {
                parts.properties = layout::PROPERTIES.iter().map(|(key, _)| fm.iter().find(|(k, _)| k == *key).map(|(_, v)| w.inline(&v.join(", "), true)).unwrap_or_default()).collect();
            }
            layout::wrap(l, &parts)
        }
    };
    // what goes at the end of the page: the children macro (XWIKI-089), the plain list of the page's attachments (XWIKI-090)
    if flag(&fm, "xwiki-children") {
        // with the list of attachments, the tree must not show its own Attachments node (XWIKI-102)
        let tree = if flag(&fm, "xwiki-attachments") { layout::CHILDREN_WITHOUT_ATTACHMENTS } else { layout::CHILDREN };
        page = format!("{}\n\n{tree}", page.trim_end());
    }
    if flag(&fm, "xwiki-attachments") {
        let mut names = std::mem::take(&mut w.attached);
        names.sort();
        let links: Vec<String> = names.iter().map(|n| format!("[[{}>>attach:{n}]]", escape_label(n))).collect();
        if let Some(list) = layout::attachment_list(&links) {
            page = format!("{}\n\n{list}", page.trim_end());
        }
    }
    let mut text = page.trim().to_string();
    if !text.is_empty() {
        text.push('\n');
    }
    Output { text, title, warnings: w.warnings }
}

struct Writer<'a> {
    res: &'a mut dyn Resolver,
    notes: std::collections::HashMap<String, String>,
    warnings: Vec<String>,
    out: String,
    /// the macros of the callouts that are open
    callouts: Vec<&'static str>,
    /// the lines of the note that end with two spaces (XWIKI-086)
    hard: HashSet<String>,
    /// the first line of the next paragraph is the caption of the picture just written
    skip_line: bool,
    /// `xwiki-grid: true` (XWIKI-092)
    grid: bool,
    /// `xwiki-captions: true`: the title of a picture is its caption (XWIKI-087)
    captions: bool,
    /// the pictures with a caption are collected here, for the side column of the article (XWIKI-080)
    side_figures: Option<Vec<String>>,
    /// the titles of the pictures written `![alt](src "title")`, by `src`
    titles: std::collections::HashMap<String, String>,
    /// the names of the files this page attaches, as the resolver gave them, in the order they were first used (XWIKI-090)
    attached: Vec<String>,
    /// how many mermaid blocks the page has had so far: the n-th one is the picture `mermaid-<n>.png` (XWIKI-071)
    diagrams: usize,
}

/// The macro of a callout kind (XWIKI-034): the four boxes of the stock XWiki.
fn macro_of(kind: Kind) -> &'static str {
    match kind {
        Kind::Tip | Kind::Success => "success",
        Kind::Warning => "warning",
        Kind::Failure | Kind::Danger | Kind::Bug => "error",
        _ => "info",
    }
}

impl Writer<'_> {
    /// The resolver's attachment for a target, remembering its name for the list of attachments (XWIKI-090).
    fn attachment(&mut self, target: &str) -> Option<Attachment> {
        let a = self.res.attachment(target)?;
        self.note_attached(&a.name);
        Some(a)
    }

    fn note_attached(&mut self, name: &str) {
        if !self.attached.iter().any(|n| n == name) {
            self.attached.push(name.to_string());
        }
    }

    fn warn(&mut self, m: &str) {
        if !self.warnings.iter().any(|w| w == m) {
            self.warnings.push(m.to_string());
        }
    }

    /// The text of `nodes`, apart from what has been written so far.
    fn render(&mut self, nodes: &[Node]) -> String {
        let saved = std::mem::take(&mut self.out);
        self.blocks(nodes);
        std::mem::replace(&mut self.out, saved).trim_end().to_string()
    }

    fn blocks(&mut self, nodes: &[Node]) {
        let mut at = 0;
        while at < nodes.len() {
            let n = &nodes[at];
            at += 1;
            match &n.block {
                Block::Heading { level, text, .. } => {
                    let marks = "=".repeat((*level).clamp(1, 6));
                    let line = self.inline(&markdown::heading_plain(text), false);
                    self.out.push_str(&format!("{marks} {line} {marks}\n\n"));
                }
                Block::Para(lines) => self.para(lines),
                Block::Quote(lines) => self.quote(lines),
                Block::List(lines) => self.list(lines),
                Block::Code { lang, lines } if lang.split_whitespace().next() == Some("mermaid") => self.diagram(lang, lines),
                Block::Code { lang, lines } => self.code(lang, lines),
                Block::Table(t) => self.table(&t.table),
                Block::CaptionedTable { table, caption, .. } => {
                    self.table(&table.table);
                    let c = self.inline(caption, false);
                    self.out.push_str(&format!("//{c}//\n\n"));
                }
                Block::Math(tex) | Block::Equation { tex, .. } => {
                    self.warn("formulas are written as their TeX in a code block: the stock XWiki has no formula macro");
                    self.code("latex", std::slice::from_ref(tex));
                }
                Block::Embed(link) | Block::Figure { link, .. } => self.embed_block(link, nodes.get(at)),
                Block::Rule => self.out.push_str("----\n\n"),
                Block::CalloutStart { kind, title } => {
                    // a gallery of pictures only is the gallery macro (XWIKI-091)
                    if n.word == "gallery" {
                        if let Some(end) = matching_end(nodes, at - 1) {
                            if let Some(pictures) = self.gallery(&nodes[at..end]) {
                                self.out.push_str(&format!("{{{{gallery}}}}\n{}\n{{{{/gallery}}}}\n\n", pictures.join("\n\n")));
                                at = end + 1;
                                continue;
                            }
                        }
                    }
                    let m = macro_of(*kind);
                    self.callouts.push(m);
                    self.out.push_str(&format!("{{{{{m}}}}}\n"));
                    if !title.trim().is_empty() {
                        let t = self.inline(title, false);
                        self.out.push_str(&format!("**{t}**\n\n"));
                    }
                }
                Block::CalloutEnd(_) => {
                    if let Some(m) = self.callouts.pop() {
                        self.out.push_str(&format!("{{{{/{m}}}}}\n\n"));
                    }
                }
                Block::Marker(_) | Block::Anchor(_) | Block::PageBreak | Block::AlignStart(_) | Block::AlignEnd(_) => {}
            }
        }
        while let Some(m) = self.callouts.pop() {
            self.out.push_str(&format!("{{{{/{m}}}}}\n\n"));
        }
    }

    /// The pictures of a `[!gallery]` callout, or `None` when it holds anything else (it is then an ordinary callout, XWIKI-091).
    fn gallery(&mut self, inner: &[Node]) -> Option<Vec<String>> {
        let mut pictures = Vec::new();
        for n in inner {
            match &n.block {
                Block::Embed(link) | Block::Figure { link, .. } => {
                    let picture = self.embed(link);
                    if !picture.starts_with("[[image:") {
                        return None;
                    }
                    pictures.push(picture);
                }
                Block::Para(lines) => {
                    for l in lines {
                        match self.picture(l.trim()) {
                            Some((picture, _, used)) if used == l.trim().len() => pictures.push(picture),
                            _ => return None,
                        }
                    }
                }
                _ => return None,
            }
        }
        (!pictures.is_empty()).then_some(pictures)
    }

    /// A picture alone on its line (`![[pic.png]]`): with an italic line directly below it is a figure with that caption (XWIKI-087).
    fn embed_block(&mut self, link: &markdown::LinkSpan, next: Option<&Node>) {
        let line = self.embed(link);
        if line.starts_with("[[image:") {
            if let Some(Node { block: Block::Para(lines), .. }) = next {
                if let Some(caption) = lines.first().and_then(|l| italic_only(l)) {
                    self.skip_line = true;
                    let caption = self.inline(caption, false);
                    self.figure(&line, &caption);
                    return;
                }
            }
            // with `xwiki-captions: true` the title of a picture is its caption
            if let Some(title) = self.titles.get(&link.target).cloned().filter(|t| self.captions && !t.trim().is_empty()) {
                let caption = self.inline(&title, false);
                self.figure(&line, &caption);
                return;
            }
        }
        self.out.push_str(&format!("{line}\n\n"));
    }

    /// A picture with its caption (XWIKI-087). In the article the captioned pictures go to the side column.
    fn figure(&mut self, image: &str, caption: &str) {
        let text = format!("{}\n\n", layout::figure(image, caption));
        match self.side_figures.as_mut() {
            Some(figures) => figures.push(text),
            None => self.out.push_str(&text),
        }
    }

    /// A paragraph: its pictures with a caption are figures, its hard line breaks are `\\` (XWIKI-086), a term and its definitions are a
    /// definition list (XWIKI-085).
    fn para(&mut self, lines: &[String]) {
        let lines = if std::mem::take(&mut self.skip_line) { lines.get(1..).unwrap_or_default() } else { lines };
        if lines.is_empty() {
            return;
        }
        if !lines[0].starts_with(": ") && lines.iter().skip(1).any(|l| l.starts_with(": ")) {
            return self.definitions(lines);
        }
        let mut text: Vec<&str> = Vec::new();
        let mut i = 0;
        while i < lines.len() {
            let line = lines[i].as_str();
            if let Some((image, title, _)) = self.picture(line).filter(|p| p.2 == line.len()) {
                let caption = match (lines.get(i + 1).and_then(|l| italic_only(l)), title) {
                    (Some(c), _) => {
                        i += 1;
                        Some(self.inline(c, false))
                    }
                    (None, Some(t)) if self.captions && !t.trim().is_empty() => Some(self.inline(&t, false)),
                    _ => None,
                };
                if let Some(caption) = caption {
                    self.flush(&mut text);
                    self.figure(&image, &caption);
                    i += 1;
                    continue;
                }
            }
            text.push(line);
            i += 1;
        }
        self.flush(&mut text);
    }

    /// The lines of a paragraph as one paragraph, a hard break (a backslash or two spaces at the end of a line) as `\\`.
    fn flush(&mut self, text: &mut Vec<&str>) {
        if text.is_empty() {
            return;
        }
        let mut pieces: Vec<String> = Vec::new();
        let mut current: Vec<&str> = Vec::new();
        for (k, line) in text.iter().enumerate() {
            let backslash = line.ends_with('\\') && !line.ends_with("\\\\");
            let hard = k + 1 < text.len() && (backslash || self.hard.contains(*line));
            current.push(if backslash { line.trim_end_matches('\\').trim_end() } else { *line });
            if hard {
                pieces.push(self.inline(&current.join("\n"), false));
                current.clear();
            }
        }
        if !current.is_empty() {
            pieces.push(self.inline(&current.join("\n"), false));
        }
        self.out.push_str(&format!("{}\n\n", pieces.join("\\\\\n")));
        text.clear();
    }

    /// `Term` and `: definition` lines as `; Term` and `: definition` (XWIKI-085). A line that is no term and no definition is a paragraph.
    fn definitions(&mut self, lines: &[String]) {
        let mut open = false;
        for (i, line) in lines.iter().enumerate() {
            if let Some(definition) = line.strip_prefix(": ") {
                let t = self.inline(definition, false);
                self.out.push_str(&format!(": {t}\n"));
                open = true;
            } else if lines.get(i + 1).is_some_and(|next| next.starts_with(": ")) {
                let t = self.inline(line, false);
                self.out.push_str(&format!("; {t}\n"));
                open = true;
            } else {
                if open {
                    self.out.push('\n');
                    open = false;
                }
                let t = self.inline(line, false);
                self.out.push_str(&format!("{t}\n\n"));
            }
        }
        if open {
            self.out.push('\n');
        }
    }

    /// `![alt](src "title")` at the start of `rest`: the picture as `[[image:…]]` with its alt and title, the title as written, and the bytes
    /// it takes. Only an address or a file of the vault that is pushed (XWIKI-087).
    fn picture(&mut self, rest: &str) -> Option<(String, Option<String>, usize)> {
        let r = rest.strip_prefix("![")?;
        if r.starts_with('[') {
            return None;
        }
        let close = r.find("](")?;
        let (src, title, len) = split_target(&r[close + 2..])?;
        let name = if src.starts_with("http://") || src.starts_with("https://") {
            if src.contains(['|', '[', ']', '"']) {
                return None;
            }
            src.to_string()
        } else {
            self.attachment(src).filter(|a| a.image)?.name
        };
        let mut params: Vec<String> = Vec::new();
        let alt = param(&r[..close]);
        if !alt.is_empty() {
            params.push(format!("alt=\"{alt}\""));
        }
        if let Some(t) = title.as_deref().map(param).filter(|t| !t.is_empty()) {
            params.push(format!("title=\"{t}\""));
        }
        let image = if params.is_empty() { format!("[[image:{name}]]") } else { format!("[[image:{name}||{}]]", params.join(" ")) };
        Some((image, title, 2 + close + 2 + len))
    }

    fn quote(&mut self, lines: &[QuoteLine]) {
        for q in lines {
            if q.text.is_empty() {
                self.out.push_str(&format!("{}\n", ">".repeat(q.depth.max(1))));
            } else {
                let t = self.inline(&q.text, false);
                self.out.push_str(&format!("{} {t}\n", ">".repeat(q.depth.max(1))));
            }
        }
        self.out.push('\n');
    }

    /// Nested lists by indentation: `*` bullets and `1.` numbers, a level more is a character more (`**`, `11.`, `1*`, `*1.`).
    fn list(&mut self, lines: &[ListLine]) {
        let mut open: Vec<(usize, char)> = Vec::new();
        for l in lines {
            while open.last().is_some_and(|(i, _)| *i > l.indent) {
                open.pop();
            }
            let kind = if matches!(l.item, Item::Number(_)) { '1' } else { '*' };
            if open.last().is_none_or(|(i, _)| *i < l.indent) {
                open.push((l.indent, kind));
            } else if let Some(last) = open.last_mut() {
                last.1 = kind;
            }
            let marker: String = open.iter().map(|(_, k)| *k).collect::<String>() + if kind == '1' { "." } else { "" };
            let text = self.inline(&l.text, false);
            let task = match l.item {
                Item::Task(true) => "☑ ",
                Item::Task(false) => "☐ ",
                _ => "",
            };
            self.out.push_str(&format!("{marker} {task}{text}\n"));
        }
        self.out.push('\n');
    }

    /// A mermaid block: the picture the resolver draws, at its normal size and with an alt text (XWIKI-069, XWIKI-072); a diagram it cannot
    /// draw stays the code block with a warning that says why (XWIKI-070). Every block counts, so a diagram that fails does not
    /// rename the pictures after it.
    fn diagram(&mut self, lang: &str, lines: &[String]) {
        self.diagrams += 1;
        let n = self.diagrams;
        let code = lines.join("\n");
        match self.res.diagram(n, &code) {
            Ok(a) => {
                self.note_attached(&a.name);
                let alt = diagram_title(lines).map(|t| param(&t)).filter(|t| !t.is_empty()).unwrap_or_else(|| format!("Diagram {n}"));
                self.out.push_str(&format!("[[image:{}||alt=\"{alt}\"]]\n\n", a.name));
            }
            Err(why) => {
                self.warn(&format!("{}: {why}", crate::mermaid::export::PRINTED_AS_CODE));
                self.code(lang, lines);
            }
        }
    }

    fn code(&mut self, lang: &str, lines: &[String]) {
        let lang: String = lang.split_whitespace().next().unwrap_or("").chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '#')).collect();
        let attr = if lang.is_empty() { String::new() } else { format!(" language=\"{lang}\"") };
        // the text may hold the end of the macro: a zero width space keeps it from ending the block
        let body = lines.join("\n").replace("{{/code}}", "{{/\u{200b}code}}");
        self.out.push_str(&format!("{{{{code{attr}}}}}\n{body}\n{{{{/code}}}}\n\n"));
    }

    fn table(&mut self, t: &crate::table::Table) {
        if t.aligns.iter().any(|a| !matches!(a, Col::Left)) {
            self.warn("the alignment of table columns is not kept");
        }
        if self.grid {
            self.out.push_str("(% class=\"grid\" %)\n");
        }
        let head: Vec<String> = t.header.iter().map(|c| self.inline(c, true)).collect();
        self.out.push_str(&format!("|={}\n", head.join("|=")));
        for row in &t.rows {
            let cells: Vec<String> = row.iter().map(|c| self.inline(c, true)).collect();
            self.out.push_str(&format!("|{}\n", cells.join("|")));
        }
        self.out.push('\n');
    }

    /// An embed alone on its line.
    fn embed(&mut self, link: &markdown::LinkSpan) -> String {
        if link.target.starts_with("http://") || link.target.starts_with("https://") {
            return format!("[[image:{}]]", link.target);
        }
        match self.attachment(&link.target) {
            Some(a) if a.image => {
                // `![[pic.png|200]]`, `![[pic.png|alt text|200]]`, `![alt](pic.png "title")` (XWIKI-036, XWIKI-087)
                let (alt, width) = split_alias(link.alias.as_deref());
                let mut params: Vec<String> = Vec::new();
                if let Some(alt) = alt.map(param).filter(|a| !a.is_empty()) {
                    params.push(format!("alt=\"{alt}\""));
                }
                if let Some(title) = self.titles.get(&link.target).map(|t| param(t)).filter(|t| !t.is_empty()) {
                    params.push(format!("title=\"{title}\""));
                }
                if let Some(w) = width {
                    params.push(format!("width=\"{w}\""));
                }
                if params.is_empty() {
                    format!("[[image:{}]]", a.name)
                } else {
                    format!("[[image:{}||{}]]", a.name, params.join(" "))
                }
            }
            Some(a) => format!("[[{}>>attach:{}]]", escape_label(&link.display()), a.name),
            None => {
                // a note that is pushed is included whole (XWIKI-088); a part of it (`![[note#heading]]`) is not
                if link.heading.is_none() {
                    if let Some(reference) = self.res.page(&link.target).filter(|r| !r.contains(['"', '}'])) {
                        return format!("{{{{include reference=\"{reference}\"/}}}}");
                    }
                }
                self.warn("an embed of something that is not pushed is written as its text");
                escape(&link.display(), false)
            }
        }
    }

    // ------------------------------------------------------------ inline

    /// One piece of text with its markup. `cell`: it is in a table cell, so a bar is escaped.
    fn inline(&mut self, text: &str, cell: bool) -> String {
        let text = text.trim();
        let mut out = String::new();
        let mut at = 0;
        while at < text.len() {
            let rest = &text[at..];
            if let Some((piece, used)) = self.span(rest) {
                out.push_str(&piece);
                at += used;
                continue;
            }
            let c = rest.chars().next().unwrap_or(' ');
            out.push_str(&escape_char(c, at == 0 || out.ends_with('\n'), rest.chars().nth(1), out.chars().next_back()));
            at += c.len_utf8();
        }
        if cell {
            out = out.replace('|', "~|");
        }
        out
    }

    fn span(&mut self, rest: &str) -> Option<(String, usize)> {
        // inline code: verbatim
        if let Some(r) = rest.strip_prefix('`') {
            let end = r.find('`').filter(|e| *e > 0)?;
            let code = &r[..end];
            let piece = if code.contains("}}}") { format!("##{}##", escape(code, false)) } else { format!("{{{{{{{code}}}}}}}") };
            return Some((piece, end + 2));
        }
        // a formula in the line: its TeX, verbatim
        if rest.starts_with('$') {
            let (open, _) = if rest.starts_with("$$") { (2, true) } else { (1, false) };
            let end = rest[open..].find(&rest[..open])?;
            let tex = &rest[open..open + end];
            if tex.trim().is_empty() || (open == 1 && tex.starts_with(' ')) || tex.contains("}}}") {
                return None;
            }
            self.warn("formulas are written as their TeX in a code block: the stock XWiki has no formula macro");
            return Some((format!("{{{{{{${}$}}}}}}", tex.trim()), open + end + open));
        }
        // `[[note|text]]`, `![[file]]`
        if rest.starts_with("![[") || rest.starts_with("[[") {
            let l = markdown::find_links(rest).into_iter().find(|l| l.range.start == 0)?;
            let used = l.range.end;
            if l.embed {
                return Some((self.embed(&l), used));
            }
            let label = escape_label(&l.display());
            if let Some(a) = self.attachment(&l.target).filter(|_| l.heading.is_none()) {
                return Some((format!("[[{label}>>attach:{}]]", a.name), used));
            }
            return Some(match self.res.page(&l.target) {
                Some(reference) => (format!("[[{label}>>doc:{reference}]]"), used),
                None => (escape(&l.display(), false), used),
            });
        }
        // a footnote `[^label]`
        if let Some(r) = rest.strip_prefix("[^") {
            let end = r.find(']')?;
            let note = self.notes.get(&r[..end]).cloned()?;
            let inner = self.inline(&note, false);
            return Some((format!("{{{{footnote}}}}{inner}{{{{/footnote}}}}"), end + 3));
        }
        // `![alt](src "title")`
        if rest.starts_with("![") {
            let (image, _, used) = self.picture(rest)?;
            return Some((image, used));
        }
        // `<sub>x</sub>` and `<sup>x</sup>`: the only HTML that has a form in XWiki 2.1 (XWIKI-084)
        for (open, close, mark) in [("<sub>", "</sub>", ",,"), ("<sup>", "</sup>", "^^")] {
            if let Some(r) = rest.strip_prefix(open) {
                let end = r.find(close).filter(|e| *e > 0)?;
                let body = self.inline(&r[..end], false);
                return Some((format!("{mark}{body}{mark}"), open.len() + end + close.len()));
            }
        }
        // `[text](url)`
        if rest.starts_with('[') {
            let close = rest.find("](")?;
            let url_end = rest[close + 2..].find(')')?;
            let (label, url) = (&rest[1..close], &rest[close + 2..close + 2 + url_end]);
            let used = close + 2 + url_end + 1;
            if url.is_empty() || url.contains(' ') {
                return None;
            }
            if url.starts_with("http://") || url.starts_with("https://") || url.starts_with("mailto:") {
                let shown = self.inline(label, false);
                return Some((format!("[[{}>>{url}]]", shown.replace("]]", "~]~]").replace(">>", "~>~>")), used));
            }
            return Some((self.inline(label, false), used));
        }
        // `**bold**`, `__bold__`, `*italic*`, `_italic_`, `~~strike~~`, `==highlight==`
        for (mark, open, close) in [("**", "**", "**"), ("__", "**", "**"), ("~~", "--", "--"), ("==", "", ""), ("*", "//", "//"), ("_", "//", "//")] {
            let Some(r) = rest.strip_prefix(mark) else { continue };
            let end = r.find(mark).filter(|e| *e > 0)?;
            let inner = &r[..end];
            if inner.starts_with(char::is_whitespace) || inner.ends_with(char::is_whitespace) {
                return None;
            }
            let body = self.inline(inner, false);
            return Some((format!("{open}{body}{close}"), mark.len() * 2 + end));
        }
        None
    }
}

/// The label of a link `[[label>>target]]`: what would end it is escaped.
fn escape_label(s: &str) -> String {
    escape(s, false).replace(">>", "~>~>")
}

/// Plain text with what XWiki 2.1 would read as markup escaped with `~`.
pub fn escape(text: &str, cell: bool) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    for (i, c) in chars.iter().enumerate() {
        let esc = escape_char(*c, i == 0, chars.get(i + 1).copied(), i.checked_sub(1).and_then(|p| chars.get(p)).copied());
        out.push_str(&esc);
    }
    if cell {
        out = out.replace('|', "~|");
    }
    out
}

/// One character: escaped when it is the mark of a syntax by itself (`~`, a `\`, a bracket) or one of a pair (`**`, `//`, `__`, `--`, `##`,
/// `^^`, `,,`, `[[`, `{{`, `((`), or when it is the first of a line and would start a block (`=`, `*`, `>`, `|`, `;`, `:`, a number and a dot).
fn escape_char(c: char, line_start: bool, next: Option<char>, prev: Option<char>) -> String {
    let pair = matches!(c, '*' | '/' | '_' | '-' | '#' | '^' | ',' | '[' | ']' | '{' | '}' | '(' | ')') && (next == Some(c) || prev == Some(c));
    // `(%` starts the parameters of a group or of a span: only a layout writes one (XWIKI-074)
    let params = c == '(' && next == Some('%');
    let alone = matches!(c, '~' | '\\');
    let start = line_start && (matches!(c, '=' | '*' | '>' | '|' | ';' | ':' | '#') || (c.is_ascii_digit() && next == Some('.')) || (c == '-' && next == Some('-')));
    // a macro or an address can start with a single bracket pair half: `{{` and `[[` are caught as pairs
    if pair || params || alone || start {
        format!("~{c}")
    } else {
        c.to_string()
    }
}
