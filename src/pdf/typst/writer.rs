//! A note as Typst markup (TYP-001, ADR-0053, #705): the same blocks the LaTeX writer reads
//! (`pdf::blocks::parse_anchored`), written as Typst instead of TeX. Headings, emphasis, lists,
//! quotes, code, tables, equations with labels, figures, citations through a `.bib` file, references
//! and callouts; what a kind of template needs around them comes from `template`.
//!
//! This is pure text in, text out: no vault, no window, no Typst compiler (`compile.rs` runs that, under
//! the cargo feature `typst`). The inline reader is a small scanner of its own: the LaTeX writer takes
//! its styled pieces from the reading view's painter (`reader::inline_painted`), which needs a vault
//! and a font set, so the prototype does not reuse it (see the report, "what a real writer would share").

use super::template::{Kind, Template};
use crate::callout::palette;
use crate::markdown::citations::{self, Group, Kind as RefKind, Target, Token};
use crate::markdown::{self, Align};
use crate::pdf::blocks::{self, Block, Item, ListLine, Marker, QuoteLine};
use crate::table::Col;
use crate::thesis::glossary::Glossary;
use crate::thesis::Lang;
use std::collections::HashSet;

/// What the writer needs to know besides the note.
pub struct Options<'a> {
    pub template: &'a Template,
    /// The name of the `.bib` file in the compile's file set (`refs.bib`), written into `#bibliography`.
    pub bib_file: &'a str,
    /// The keys of the bibliography in effect; `None`: there is none, and `[@key]` stays text (ADR-0039 §4).
    pub bib_keys: Option<&'a HashSet<String>>,
}

/// The Typst document and what went wrong without stopping it.
#[derive(Debug, Default, PartialEq)]
pub struct Output {
    pub source: String,
    pub warnings: Vec<String>,
    /// The files of the vault the document includes (images), by the name it writes them with.
    pub files: Vec<String>,
    /// The pictures from the web that the export has fetched (EDIT-186): the name the document writes and the `file://` address of the
    /// file in the cache, outside the vault.
    pub web: Vec<(String, String)>,
    /// The SVG files of the diagrams (MERM-012): the name the document writes and the text of the file.
    pub diagrams: Vec<(String, String)>,
}

/// Write `text` (a note with its front matter) for `opts.template`.
#[cfg(test)]
pub fn write(text: &str, opts: &Options) -> Output {
    write_with(text, opts, None)
}

/// [`write`] where a link to a person note has the colour `people` gives (PPL-019, PPL-020).
pub fn write_with(text: &str, opts: &Options, people: Option<People>) -> Output {
    let lang = Lang::property(text).unwrap_or_default();
    let fm = markdown::front_matter_values(text);
    let mut blocks = blocks::parse_anchored(text, &Default::default());
    let mut w = Writer::new(opts, lang);
    w.people = people;
    // a footnote in a footnote is written into the outer one (EDIT-318)
    w.notes = markdown::footnote_nest::nested_texts(text).texts;
    w.glossary = Glossary::of_texts(&[text]);
    for m in citations::malformed_labels(text) {
        w.warn(m.warning(text, None));
    }
    // the title: the property, else the first `#` heading, which then does not repeat it (PDF-008)
    let first_h1 = blocks.iter().position(|b| matches!(b, Block::Heading { .. })).filter(|i| matches!(blocks[*i], Block::Heading { level: 1, .. }));
    let title = fm.iter().find(|(k, _)| k == "title").and_then(|(_, v)| v.first().cloned()).or_else(|| first_h1.and_then(|i| if let Block::Heading { text, .. } = &blocks[i] { Some(markdown::heading_plain(text)) } else { None }));
    if let (Some(i), Some(t)) = (first_h1, &title) {
        if matches!(&blocks[i], Block::Heading { text, .. } if markdown::heading_plain(text).to_lowercase() == t.to_lowercase()) {
            blocks.remove(i);
        }
    }
    let body = w.blocks(&blocks);
    let mut head = String::new();
    head.push_str(&opts.template.call(&fm, title.as_deref(), lang, &mut w.out.warnings));
    if !w.callouts.is_empty() {
        head.push_str(&callout_helper(&w.callouts));
    }
    w.out.source = format!("{head}\n{body}");
    w.out
}

/// The functions that draw a callout (TYP-006): the three print colours of each type the note uses, from the
/// fixed print palette of ADR-0044 (the one of the LaTeX export, TEX-068), and a box with a bar at the left,
/// the tint and the title in bold in the colour of its type.
pub(super) fn callout_helper(kinds: &[crate::callout::Kind]) -> String {
    let colour = |c| format!("rgb(\"{}\")", palette::hex(c));
    let mut out = String::from("#let shale-callout-colours = (\n");
    // two types may be drawn alike (a group block and an attendee list): Typst refuses a key twice
    let mut given = HashSet::new();
    for kind in kinds {
        let word = kind_word(*kind);
        if given.insert(word.clone()) {
            let t = palette::print(*kind);
            out.push_str(&format!("  {word}: (bar: {}, tint: {}, title: {}),\n", colour(t.bar), colour(t.tint), colour(t.title)));
        }
    }
    out.push_str(")\n");
    out.push_str("#let shale-callout(kind, title, body) = {\n  let c = shale-callout-colours.at(kind)\n  block(width: 100%, inset: 8pt, radius: 2pt, fill: c.tint, stroke: (left: 3pt + c.bar), breakable: true)[#text(weight: \"bold\", fill: c.title)[#title] #parbreak() #body]\n}\n");
    out
}

/// The writer of one note, or of the notes of a book one after the other (`book.rs`): what the book sets between two notes is the
/// `ns` of its labels, the `base` depth of its headings and the folder `image_prefix` of its pictures (TYP-005).
pub(super) struct Writer<'a> {
    pub(super) opts: &'a Options<'a>,
    pub(super) lang: Lang,
    pub(super) notes: std::collections::HashMap<String, String>,
    pub(super) out: Output,
    /// the types of the callouts the note has (drawn as), in the order of their first use
    pub(super) callouts: Vec<crate::callout::Kind>,
    /// the abbreviations and the terms of the note's blocks, of a book (TYP-007)
    pub(super) glossary: Glossary,
    /// the abbreviations that were written out in full already
    pub(super) seen: HashSet<String>,
    /// put before the id of every label and reference: a book of its own has labels of its own (BOOK-026)
    pub(super) ns: String,
    /// added to the depth of every heading: the notes of a chapter are below its heading
    pub(super) base: usize,
    /// put before the name of every picture: the notes of a book are in different folders
    pub(super) image_prefix: String,
    /// in a book: the vault, the note that is written now and the label of the heading of each note of the book, so that a `[[Note]]`
    /// link to a note of the book is a link to its chapter (TYP-013)
    pub(super) book_links: Option<BookLinks<'a>>,
    /// The paper colour of the person a link target points to (PPL-019, PPL-020): the writer has no vault, the export gives it this.
    /// In a book `book_links` answers instead.
    pub(super) people: Option<People<'a>>,
}

/// Asks for the paper colour of the person note a wiki link target resolves to; none for a link to anything else.
pub type People<'a> = &'a dyn Fn(&str) -> Option<[u8; 3]>;

/// Where the wiki links of a book go (TYP-013): the label of the heading of every note of the book.
pub(super) struct BookLinks<'a> {
    pub(super) vault: &'a crate::vault::Vault,
    /// the note that is written now: a link is found from it
    pub(super) from: Option<std::path::PathBuf>,
    /// note -> its heading's label, as written (`<sec:intro>`)
    pub(super) labels: std::collections::HashMap<std::path::PathBuf, String>,
}

impl BookLinks<'_> {
    /// The label a wiki link goes to: that of the note's chapter, none for a note outside the book or for nothing.
    fn label(&self, target: &str) -> Option<&str> {
        let to = self.vault.resolve(target, self.from.as_deref())?;
        self.labels.get(&to).map(String::as_str)
    }
}

impl<'a> Writer<'a> {
    pub(super) fn new(opts: &'a Options<'a>, lang: Lang) -> Self {
        Writer {
            opts,
            lang,
            notes: Default::default(),
            out: Output::default(),
            callouts: Vec::new(),
            glossary: Glossary::default(),
            seen: HashSet::new(),
            ns: String::new(),
            base: 0,
            image_prefix: String::new(),
            book_links: None,
            people: None,
        }
    }

    /// The Typst that colours `shown` as a link to a person: `#text(fill: rgb("#rrggbb"))[…]` with the paper form Shale computed
    /// (PPL-019, PPL-020); `shown` unchanged for a link to anything else.
    fn person_text(&self, target: &str, shown: String) -> String {
        let paper = match (&self.people, &self.book_links) {
            (Some(ask), _) => ask(target),
            (None, Some(b)) => crate::people::colour::export::paper_of_resolved(b.vault, target, b.from.as_deref()),
            (None, None) => None,
        };
        match paper {
            Some(c) => format!("#text(fill: rgb(\"{}\"))[{shown}]", crate::people::colour::palette::hex_of(c)),
            None => shown,
        }
    }

    /// The label `<kind:id>` with the namespace of the book of its own.
    fn label(&self, kind: RefKind, id: &str) -> String {
        format!("<{}:{}{id}>", kind.prefix(), self.ns)
    }

    /// The name of a picture from the web in the file set, remembered with its address for the caller to read; as a Typst string.
    fn web(&mut self, uri: &str) -> String {
        let name = match self.out.web.iter().find(|(_, u)| u == uri) {
            Some((name, _)) => name.clone(),
            None => {
                let ext = uri.rsplit_once('.').map(|(_, e)| e).filter(|e| !e.is_empty() && e.len() <= 4 && e.chars().all(|c| c.is_ascii_alphanumeric())).unwrap_or("png");
                let name = format!("{}web-{}.{ext}", self.image_prefix, self.out.web.len() + 1);
                self.out.web.push((name.clone(), uri.to_string()));
                name
            }
        };
        string(&name)
    }

    /// The name of a picture in the file set, remembered for the caller to read; as a Typst string.
    fn picture(&mut self, target: &str) -> String {
        // a picture from the web that the export fetched is a file of the cache, outside the vault (EDIT-186)
        if target.starts_with("file://") {
            return self.web(target);
        }
        let name = format!("{}{target}", self.image_prefix);
        if !self.out.files.contains(&name) {
            self.out.files.push(name.clone());
        }
        string(&name)
    }

    /// A `mermaid` block (MERM-012): an `image` of the diagram's SVG file, as wide as it is on paper and no wider than the
    /// text, or, when it cannot be drawn, the code block with a line that says why and a warning. Nothing of the diagram is
    /// markup: the file is a file, the line is a string.
    fn diagram(&mut self, lines: &[String]) -> String {
        let text = lines.join("\n");
        match crate::mermaid::export::draw(&text) {
            Ok(list) => {
                let name = crate::mermaid::export::file_name(&text);
                if !self.out.diagrams.iter().any(|(n, _)| *n == name) {
                    self.out.diagrams.push((name.clone(), crate::mermaid::svg::write(&list)));
                }
                let width = list.width * crate::pdf::diagram::POINTS_PER_UNIT;
                format!("#layout(size => align(center, image({}, width: calc.min(size.width, {width:.2}pt))))\n\n", string(&name))
            }
            Err(why) => {
                let at = self.book_links.as_ref().and_then(|b| b.from.as_ref()).map(|f| format!("{}: ", crate::vault::rel_to_string(f))).unwrap_or_default();
                self.warn(format!("{at}{}: {why}", crate::mermaid::export::PRINTED_AS_CODE));
                format!("{}#text(size: 0.8em, fill: luma(110), {})\n\n", code("mermaid", lines).trim_end(), string(&format!("Not drawn as a diagram: {why}.")))
            }
        }
    }

    pub(super) fn warn(&mut self, m: String) {
        if !self.out.warnings.contains(&m) {
            self.out.warnings.push(m);
        }
    }

    pub(super) fn blocks(&mut self, blocks: &[Block]) -> String {
        // the depth of each heading by nesting from `#`, as the LaTeX writer counts it
        let levels: Vec<usize> = blocks.iter().filter_map(|b| if let Block::Heading { level, .. } = b { Some(*level) } else { None }).collect();
        let mut depths = nested_levels(&levels);
        // slides: a slide is a heading of depth 2 (the template starts a page at it); a note whose slides are `#` headings gets them one deeper, as the LaTeX writer's frames are H1 when there is no H2
        if self.opts.template.kind == Kind::Beamer && !depths.contains(&2) {
            depths.iter_mut().for_each(|d| *d += 1);
        }
        let mut depths = depths.into_iter();
        let mut out = String::new();
        for b in blocks {
            match b {
                Block::Heading { text, .. } => {
                    let depth = depths.next().unwrap_or(1) + self.base;
                    out.push_str(&self.heading(depth, text));
                }
                b => out.push_str(&self.block(b)),
            }
        }
        out
    }

    /// `= Title <sec:id>`: a label `{#sec:id}` at the end of the heading becomes the Typst label. In slides, a level 2 heading is one slide
    /// (the template starts a page at it) and a level 1 heading is a section.
    fn heading(&mut self, depth: usize, text: &str) -> String {
        let (plain, label) = split_label(text, RefKind::Section);
        let marks = "=".repeat(depth);
        let label = label.map(|id| format!(" {}", self.label(RefKind::Section, &id))).unwrap_or_default();
        format!("{marks} {}{label}\n\n", self.inline(&plain))
    }

    pub(super) fn block(&mut self, b: &Block) -> String {
        match b {
            Block::Heading { .. } => String::new(),
            Block::Para(lines) => format!("{}\n\n", lines.iter().map(|l| self.inline(&l.text)).collect::<Vec<_>>().join(" \\\n")),
            Block::Quote(lines) => self.quote(lines),
            Block::List(lines) => self.list(lines),
            Block::Code { lang, lines } if lang.trim() == "mermaid" => self.diagram(lines),
            Block::Code { lang, lines } => code(lang, lines),
            Block::Table(t) => self.table(&t.table, None),
            Block::Math(tex) => format!("$ {} $\n\n", self.math(tex)),
            Block::Equation { tex, id } => {
                let math = self.math(tex);
                format!("$ {math} $ {}\n\n", self.label(RefKind::Equation, id))
            }
            Block::Embed(link) => self.embed(link, None),
            Block::Figure { link, id } => self.embed(link, Some(id)),
            Block::CaptionedTable { table, caption, id } => self.table(&table.table, Some((caption, id))),
            Block::Marker(m) => self.marker(*m),
            Block::Anchor(name) => format!("#metadata(none) <{name}>\n"),
            Block::Rule => "#line(length: 100%, stroke: 0.5pt)\n\n".into(),
            Block::PageBreak => "#pagebreak()\n\n".into(),
            Block::AlignStart(a) => match a {
                Align::Center => "#align(center)[\n".into(),
                Align::Right => "#align(right)[\n".into(),
                Align::Left | Align::Justify => "#[\n".into(),
            },
            Block::AlignEnd(_) => "]\n\n".into(),
            Block::CalloutStart { kind, title } => {
                if !self.callouts.contains(kind) {
                    self.callouts.push(*kind);
                }
                format!("#shale-callout({}, [{}])[\n", string(&kind_word(*kind)), self.inline(title))
            }
            Block::CalloutEnd(_) => "]\n\n".into(),
        }
    }

    fn marker(&mut self, m: Marker) -> String {
        let title = |k| self.lang.list_heading(k);
        match m {
            Marker::Bibliography => format!("#bibliography({}, title: {})\n\n", string(self.opts.bib_file), string(self.lang.bibliography_heading())),
            Marker::ListOfFigures => format!("#outline(title: {}, target: figure.where(kind: image))\n\n", string(title(RefKind::Figure))),
            Marker::ListOfTables => format!("#outline(title: {}, target: figure.where(kind: table))\n\n", string(title(RefKind::Table))),
            Marker::ListOfAbbreviations => self.list_of(RefKind::Abbreviation),
            Marker::ListOfGlossary => self.list_of(RefKind::Glossary),
        }
    }

    /// The list of the abbreviations or of the glossary (TYP-007): an unnumbered heading in the document's language and a
    /// two column grid of every entry of the blocks, sorted by name; no entry is a warning and nothing.
    fn list_of(&mut self, kind: RefKind) -> String {
        let entries: Vec<(String, String)> = self.glossary.list(kind).iter().map(|t| (escape(&t.name), escape(&t.text))).collect();
        if entries.is_empty() {
            self.warn(format!("The {} has no entries: the abbreviations and glossary blocks define none", self.lang.list_heading(kind)));
            return String::new();
        }
        let cells: Vec<String> = entries.iter().map(|(name, text)| format!("  [#strong[{name}]], [{text}],\n")).collect();
        format!("#heading(numbering: none)[{}]\n#grid(columns: (auto, 1fr), column-gutter: 1em, row-gutter: 0.6em,\n{})\n\n", escape(self.lang.list_heading(kind)), cells.concat())
    }

    fn quote(&mut self, lines: &[QuoteLine]) -> String {
        let (mut out, mut depth) = (String::new(), 0);
        let mut first = true;
        for q in lines {
            while depth < q.depth {
                if !out.is_empty() && !out.ends_with('\n') {
                    out.push('\n');
                }
                out.push_str("#quote(block: true)[\n");
                depth += 1;
                first = true;
            }
            while depth > q.depth {
                out.push_str("\n]\n");
                depth -= 1;
                first = false;
            }
            if q.text.is_empty() {
                out.push_str("\n\n");
                first = true;
            } else {
                if !first {
                    out.push_str(" \\\n");
                }
                out.push_str(&self.inline(&q.text));
                first = false;
            }
        }
        for _ in 0..depth {
            out.push_str("\n]\n");
        }
        out.push('\n');
        out
    }

    /// Nested lists by the indentation of their lines; a Typst list item is a marker at the column of its text.
    fn list(&mut self, lines: &[ListLine]) -> String {
        let mut out = String::new();
        // the indentations of the open lists
        let mut open: Vec<usize> = Vec::new();
        for l in lines {
            while open.last().is_some_and(|i| *i > l.indent) {
                open.pop();
            }
            if open.last().is_none_or(|i| *i < l.indent) {
                open.push(l.indent);
            }
            let pad = "  ".repeat(open.len() - 1);
            let text = self.inline(&l.text);
            let line = match l.item {
                Item::Bullet => format!("{pad}- {text}"),
                Item::Number(n) => format!("{pad}{n}. {text}"),
                Item::Task(done) => format!("{pad}- {} {text}", if done { "☒" } else { "☐" }),
                Item::Present(true) => format!("{pad}- #text(fill: rgb(\"{}\"))[☒] {text}", crate::callout::palette::hex(crate::callout::palette::print(crate::callout::Kind::Success).bar)),
                Item::Present(false) => format!("{pad}- ☐ #text(fill: luma(110))[{text}]"),
            };
            out.push_str(&line);
            out.push('\n');
        }
        out.push('\n');
        out
    }

    /// A pipe table as `#table(…)`; with a caption and a label, a `#figure` of it that the references and the list of tables find.
    fn table(&mut self, t: &crate::table::Table, caption: Option<(&String, &String)>) -> String {
        let align = |c: &Col| match c {
            Col::Left => "left",
            Col::Center => "center",
            Col::Right => "right",
        };
        let cols = t.aligns.len().max(t.header.len());
        let mut out =
            format!("table(\n  columns: {cols},\n  align: ({}),\n  table.header({}),\n", t.aligns.iter().map(align).collect::<Vec<_>>().join(", "), t.header.iter().map(|c| format!("[{}]", self.inline(c))).collect::<Vec<_>>().join(", "));
        for row in &t.rows {
            out.push_str(&format!("  {},\n", row.iter().map(|c| format!("[{}]", self.inline(c))).collect::<Vec<_>>().join(", ")));
        }
        out.push(')');
        match caption {
            Some((caption, id)) => {
                let caption = self.inline(caption);
                format!("#figure(\n{out},\n  caption: [{caption}],\n  kind: table,\n) {}\n\n", self.label(RefKind::Table, id))
            }
            None => format!("#{out}\n\n"),
        }
    }

    /// An embed alone on its line: a picture, centred; with a label a `#figure` with the alias as its caption. Another note is no picture and stays its link text.
    fn embed(&mut self, link: &markdown::LinkSpan, id: Option<&String>) -> String {
        // a picture from the web that was not fetched (the box is off, or it could not be had) stays a link (EDIT-186)
        if link.target.starts_with("http://") || link.target.starts_with("https://") {
            return format!("#link({})[{}]\n\n", string(&link.target), escape(&link.display()));
        }
        if !crate::media::is_image(std::path::Path::new(&link.target)) {
            self.warn(format!("The embed of {} is no picture: it stays text", link.target));
            return format!("{}\n\n", escape(&link.display()));
        }
        let image = format!("image({}, width: 80%)", self.picture(&link.target));
        match id {
            Some(id) => {
                let caption = if link.alias.is_some() { format!(",\n  caption: [{}]", self.inline(&crate::caption::text(link))) } else { String::new() };
                format!("#figure(\n  {image}{caption},\n) {}\n\n", self.label(RefKind::Figure, id))
            }
            None => format!("#align(center, {image})\n\n"),
        }
    }

    /// TeX math as Typst math (the subset of `math_of`); what it cannot read is a warning and text.
    fn math(&mut self, tex: &str) -> String {
        let (typst, unknown) = math_of(&crate::math::one_line(tex));
        for u in unknown {
            self.warn(format!("The formula uses \\{u}, which is not translated to Typst"));
        }
        typst
    }

    // ------------------------------------------------------------ inline

    fn inline(&mut self, text: &str) -> String {
        let text = text.trim();
        let pred = |k: &str| self.opts.bib_keys.is_some_and(|b| b.contains(k));
        let pred: Option<&dyn Fn(&str) -> bool> = self.opts.bib_keys.is_some().then_some(&pred);
        // the groups and labels of the line by their place; a label is not text
        let tokens: Vec<Token> = citations::scan(text, pred);
        let mut out = String::new();
        let (mut at, mut start_of_line) = (0, true);
        while at < text.len() {
            if let Some(t) = tokens.iter().find(|t| t.range().start == at) {
                match t {
                    Token::Label(_) => {}
                    Token::Group(g) => match self.group(g) {
                        Some(s) => out.push_str(&s),
                        None => out.push_str(&escape(&text[g.range.clone()])),
                    },
                }
                at = t.range().end;
                start_of_line = false;
                continue;
            }
            let rest = &text[at..];
            let (piece, used) = self.span(rest).unwrap_or_else(|| {
                let c = rest.chars().next().unwrap_or(' ');
                (escape_char(c, start_of_line, rest.chars().nth(1), out.chars().next_back()), c.len_utf8())
            });
            // a call written in front of `(` or `[` would take it as more arguments
            if piece.starts_with('#') && !piece.starts_with("#footnote") && text[at + used..].starts_with(['(', '[']) {
                out.push_str(&piece);
                out.push_str("#[]");
            } else {
                out.push_str(&piece);
            }
            at += used;
            start_of_line = false;
        }
        out
    }

    /// The Typst of a group of citations or references; none when it stays text.
    fn group(&mut self, g: &Group) -> Option<String> {
        if g.items.iter().all(|i| matches!(i.target, Target::Citation(_))) {
            if g.items.iter().any(|i| i.known == Some(false)) || self.opts.bib_keys.is_none() {
                if self.opts.bib_keys.is_some() {
                    self.warn("A citation names a key that the bibliography does not hold: it stays text".into());
                }
                return None;
            }
            let mut parts = Vec::new();
            for i in &g.items {
                let Target::Citation(key) = &i.target else { return None };
                let form = if !g.bracketed {
                    ", form: \"prose\""
                } else if i.suppress_author {
                    ", form: \"year\""
                } else {
                    ""
                };
                let supplement = if i.suffix.is_empty() { String::new() } else { format!(", supplement: [{}]", self.inline(&i.suffix)) };
                let prefix = if i.prefix.is_empty() { String::new() } else { format!("{} ", self.inline(&i.prefix)) };
                parts.push(format!("{prefix}#cite({}{form}{supplement})", cite_target(key)));
            }
            return Some(parts.join(" "));
        }
        if g.items.iter().all(|i| matches!(&i.target, Target::Reference { kind, .. } if kind.is_labelled())) {
            let refs: Vec<String> = g.items.iter().filter_map(|i| if let Target::Reference { kind, id } = &i.target { Some(format!("#ref({})", self.label(*kind, id))) } else { None }).collect();
            return Some(refs.join(", "));
        }
        if g.items.iter().all(|i| matches!(&i.target, Target::Reference { kind, .. } if !kind.is_labelled())) {
            return self.terms(g);
        }
        None
    }

    /// `@abbr:ml` and `@gls:entropy` (TYP-007): the long form with the short one in brackets at the first use of an
    /// abbreviation, then the short form; `[-@abbr:ml]` is always the short form; a term is its name. A key no block
    /// defines stays text, with a warning.
    fn terms(&mut self, g: &Group) -> Option<String> {
        let mut out = Vec::new();
        for i in &g.items {
            let Target::Reference { kind, id } = &i.target else { return None };
            let Some(term) = self.glossary.get(*kind, id) else {
                self.warn(format!("The reference @{}:{id} has no entry in the abbreviations and glossary blocks: it stays text", kind.prefix()));
                return None;
            };
            let first = *kind == RefKind::Abbreviation && !i.suppress_author && self.seen.insert(id.clone());
            let shown = if first { format!("{} ({})", term.text, term.name) } else { term.name.clone() };
            out.push(escape(&shown));
        }
        Some(out.join(", "))
    }

    /// A piece of markup at the start of `rest`: its Typst and how many bytes it used.
    fn span(&mut self, rest: &str) -> Option<(String, usize)> {
        // inline code: the text as it is, in a raw span long enough to hold it
        if let Some(r) = rest.strip_prefix('`') {
            let end = r.find('`').filter(|e| *e > 0)?;
            return Some((raw(&r[..end]), end + 2));
        }
        // a formula `$…$` or `$$…$$` in the line
        if rest.starts_with('$') {
            let (open, display) = if rest.starts_with("$$") { (2, true) } else { (1, false) };
            let end = rest[open..].find(&rest[..open])?;
            let tex = rest[open..open + end].trim();
            if tex.is_empty() || (!display && rest[open..open + end].starts_with(' ')) {
                return None;
            }
            let body = self.math(tex);
            return Some((if display { format!("$ {body} $") } else { format!("${body}$") }, open + end + open));
        }
        // an embed or a link of the vault: `![[a.png]]`, `[[note|text]]`
        if rest.starts_with("![[") || rest.starts_with("[[") {
            let links = markdown::find_links(rest);
            let l = links.into_iter().find(|l| l.range.start == 0)?;
            let used = l.range.end;
            if l.embed && crate::media::is_image(std::path::Path::new(&l.target)) {
                return Some((format!("#box(height: 1em, image({}))", self.picture(&l.target)), used));
            }
            // a link to a note of the book is a link to its chapter (TYP-013); another one prints its text
            if let Some(label) = self.book_links.as_ref().filter(|_| !l.embed).and_then(|b| b.label(&l.target)) {
                let link = format!("#link({label})[{}]", escape(&l.display()));
                return Some((self.person_text(&l.target, link), used));
            }
            return Some((self.person_text(&l.target, escape(&l.display())), used));
        }
        // a footnote `[^label]`: its text is where its mark is
        if let Some(r) = rest.strip_prefix("[^") {
            let end = r.find(']')?;
            let note = self.notes.get(&r[..end]).cloned()?;
            // the text of a footnote is written with no footnote in reach (#1492): a mark inside it, one that names its own footnote or one
            // of a pair that name each other, is no call and stays as characters, so that no text can recurse; the notes are back after it
            let kept = std::mem::take(&mut self.notes);
            let inner = self.inline(&note);
            self.notes = kept;
            return Some((format!("#footnote[{inner}]"), end + 3));
        }
        // a picture from the web that the export fetched: `![alt](<file:///…>)`
        if let Some((_, uri, used)) = web_picture(rest) {
            return Some((format!("#box(height: 1em, image({}))", self.web(uri)), used));
        }
        // `[text](url)`
        if rest.starts_with('[') {
            let close = rest.find("](")?;
            let url_end = rest[close + 2..].find(')')?;
            let (label, url) = (&rest[1..close], &rest[close + 2..close + 2 + url_end]);
            if url.is_empty() || url.contains(' ') {
                return None;
            }
            let used = close + 2 + url_end + 1;
            // only a web, mail or phone address, or a place of the document, is a link in the PDF (SEC-088): any other target is text
            if !is_link_target(url) {
                self.warn(format!("The link to {url} is printed as text: only http, https, mailto, tel and in-document addresses are links in the PDF"));
                return Some((self.inline(label), used));
            }
            return Some((format!("#link({})[{}]", string(url), self.inline(label)), used));
        }
        // `**strong**`, `*emphasis*`, `_emphasis_`, `~~strike~~`, `==highlight==`
        for (mark, call) in [("**", "strong"), ("__", "strong"), ("~~", "strike"), ("==", "highlight"), ("*", "emph"), ("_", "emph")] {
            let Some(r) = rest.strip_prefix(mark) else { continue };
            let end = r.find(mark).filter(|e| *e > 0)?;
            let inner = &r[..end];
            if inner.starts_with(char::is_whitespace) || inner.ends_with(char::is_whitespace) {
                return None;
            }
            return Some((format!("#{call}[{}]", self.inline(inner)), mark.len() * 2 + end));
        }
        None
    }
}

/// Whether a link destination may become a link of the PDF: `http:`, `https:`, `mailto:` and `tel:` addresses and `#` places of the
/// document (SEC-088). A `file:` address, a UNC path, `javascript:` and every other scheme are not.
fn is_link_target(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    ["http://", "https://", "mailto:", "tel:", "#"].iter().any(|p| lower.starts_with(p)) && !url.chars().any(char::is_control)
}

/// A key as the target of a citation: `<key>` when the key is a label of Typst as it is, else `label("key")`, so that no character of a
/// key is read as code.
fn cite_target(key: &str) -> String {
    if !key.is_empty() && key.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | ':' | '.')) {
        format!("<{key}>")
    } else {
        format!("label({})", string(key))
    }
}

/// A picture from the web at the start of `text`, as the export writes it once it is fetched (`![alt](<file:///…>)`, EDIT-186): its
/// alt text, its address and how many bytes it takes.
fn web_picture(text: &str) -> Option<(&str, &str, usize)> {
    let r = text.strip_prefix("![")?;
    let close = r.find("](<file://")?;
    let rest = &r[close + 3..];
    let end = rest.find(">)")?;
    Some((&r[..close], &rest[..end], 2 + close + 3 + end + 2))
}

/// The depth of each heading by nesting from `#`: a heading below a shallower one is one level down from it, however many marks it has.
fn nested_levels(levels: &[usize]) -> Vec<usize> {
    let mut open: Vec<usize> = Vec::new();
    levels
        .iter()
        .map(|&l| {
            while open.last().is_some_and(|&o| o >= l) {
                open.pop();
            }
            open.push(l);
            open.len()
        })
        .collect()
}

/// The text of a heading without its label `{#sec:id}`, and the id.
pub(super) fn split_label(text: &str, kind: RefKind) -> (String, Option<String>) {
    if let Some(at) = text.rfind("{#") {
        if let Some((k, id, len)) = citations::parse_label(&text[at..]) {
            if k == kind && at + len == text.trim_end().len() {
                return (text[..at].trim_end().to_string(), Some(id));
            }
        }
    }
    (text.to_string(), None)
}

/// The type of a callout as the word the helper gets: the English name of the built-in type it is drawn as.
fn kind_word(kind: crate::callout::Kind) -> String {
    // a custom type has colours of its own, so a key of its own: not the one of the built-in type of its icon
    match kind {
        crate::callout::Kind::Custom(i) => format!("custom-{i}"),
        k => k.shape().label(Lang::En).to_lowercase(),
    }
}

/// A fenced block as a raw block: a fence longer than any run of backticks inside.
fn code(lang: &str, lines: &[String]) -> String {
    let longest = lines.iter().map(|l| l.chars().fold((0, 0), |(run, max), c| if c == '`' { (run + 1, max.max(run + 1)) } else { (0, max) }).1).max().unwrap_or(0);
    let fence = "`".repeat(longest.max(2) + 1);
    // the language tag is the first word of the info string, with the characters of a name only: nothing that could end the fence
    let tag: String = lang.split_whitespace().next().unwrap_or_default().chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '+' | '.' | '#')).collect();
    format!("{fence}{tag}\n{}\n{fence}\n\n", lines.join("\n"))
}

/// Inline code as a raw span; one with a backtick inside gets a longer fence.
fn raw(code: &str) -> String {
    let fence = "`".repeat(code.chars().filter(|c| *c == '`').count().max(1) + usize::from(code.contains('`')));
    format!("{fence}{code}{fence}")
}

/// A Typst string literal: `"…"` with `\` and `"` escaped.
pub fn string(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '\\' | '"' => {
                out.push('\\');
                out.push(c);
            }
            '\n' => out.push_str("\\n"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Text for markup mode: nothing of it is read as a command, a label, a reference, a list or a comment.
pub fn escape(text: &str) -> String {
    let mut out = String::new();
    let mut prev = None;
    let chars: Vec<char> = text.chars().collect();
    for (i, c) in chars.iter().enumerate() {
        out.push_str(&escape_char(*c, i == 0, chars.get(i + 1).copied(), prev));
        prev = Some(*c);
    }
    out
}

/// One character of text; `start` is the first of its line (where `=`, `-`, `+`, `/` and `1.` start a block), `next` the one after it, `prev` the one before.
fn escape_char(c: char, start: bool, next: Option<char>, prev: Option<char>) -> String {
    let plain = match c {
        '\\' | '#' | '$' | '*' | '_' | '`' | '<' | '>' | '@' | '[' | ']' | '~' | '/' => false,
        '-' => !(next == Some('-') || prev == Some('-')) && !(start && next.is_none_or(char::is_whitespace)),
        '=' | '+' => !start,
        '.' | ':' | '\'' | '"' => true,
        _ => true,
    };
    if plain {
        c.to_string()
    } else {
        format!("\\{c}")
    }
}

// ---------------------------------------------------------------- math

/// The Typst of a TeX formula for the commands most notes use, and the names of the commands that were not translated. Letters stand
/// apart (`xy` is a variable named `xy` in Typst, two in TeX); `\frac`, `\sqrt`, `^`, `_`, the Greek letters, the big operators, the
/// relations and the font commands are covered; the rest is a warning. A real engine would take a converter (`mitex`, `tex2typst-rs`).
pub fn math_of(tex: &str) -> (String, Vec<String>) {
    let mut unknown = Vec::new();
    let chars: Vec<char> = tex.chars().collect();
    let mut pos = 0;
    let typst = math_run(&chars, &mut pos, false, &mut unknown);
    (typst.split_whitespace().collect::<Vec<_>>().join(" "), unknown)
}

fn word_of(name: &str) -> Option<&'static str> {
    Some(match name {
        "alpha" => "alpha",
        "beta" => "beta",
        "gamma" => "gamma",
        "delta" => "delta",
        "epsilon" | "varepsilon" => "epsilon",
        "zeta" => "zeta",
        "eta" => "eta",
        "theta" => "theta",
        "lambda" => "lambda",
        "mu" => "mu",
        "nu" => "nu",
        "xi" => "xi",
        "pi" => "pi",
        "rho" => "rho",
        "sigma" => "sigma",
        "tau" => "tau",
        "phi" | "varphi" => "phi",
        "chi" => "chi",
        "psi" => "psi",
        "omega" => "omega",
        "Gamma" => "Gamma",
        "Delta" => "Delta",
        "Theta" => "Theta",
        "Lambda" => "Lambda",
        "Sigma" => "Sigma",
        "Phi" => "Phi",
        "Psi" => "Psi",
        "Omega" => "Omega",
        "sum" => "sum",
        "prod" => "product",
        "int" => "integral",
        "oint" => "integral.cont",
        "infty" => "infinity",
        "partial" => "partial",
        "nabla" => "nabla",
        "cdot" => "dot",
        "times" => "times",
        "pm" => "plus.minus",
        "leq" | "le" => "<=",
        "geq" | "ge" => ">=",
        "neq" | "ne" => "!=",
        "approx" => "approx",
        "sim" => "tilde.op",
        "equiv" => "equiv",
        "to" | "rightarrow" => "->",
        "leftarrow" => "<-",
        "Rightarrow" => "=>",
        "Leftrightarrow" => "<=>",
        "in" => "in",
        "subset" => "subset",
        "cup" => "union",
        "cap" => "inter",
        "forall" => "forall",
        "exists" => "exists",
        "ldots" | "dots" | "cdots" => "...",
        _ => return None,
    })
}

/// A named function of TeX that Typst writes as itself.
fn is_function(name: &str) -> bool {
    matches!(name, "sin" | "cos" | "tan" | "log" | "ln" | "exp" | "min" | "max" | "lim" | "det" | "sup" | "inf")
}

fn font_of(name: &str) -> Option<&'static str> {
    Some(match name {
        "mathbf" | "boldsymbol" | "bm" => "bold",
        "mathit" => "italic",
        "mathrm" => "upright",
        "mathbb" => "bb",
        "mathcal" => "cal",
        "mathfrak" => "frak",
        "mathsf" => "sans",
        "mathtt" => "mono",
        "vec" => "arrow",
        "hat" => "hat",
        "bar" | "overline" => "overline",
        "tilde" => "tilde",
        "dot" => "dot",
        "ddot" => "dot.double",
        _ => return None,
    })
}

/// One group `{…}` or a single token after a command, as an argument (`None` at the end).
fn argument(c: &[char], pos: &mut usize, unknown: &mut Vec<String>) -> Option<String> {
    while c.get(*pos).is_some_and(|x| x.is_whitespace()) {
        *pos += 1;
    }
    match c.get(*pos)? {
        '{' => {
            *pos += 1;
            let inner = math_run(c, pos, true, unknown);
            Some(inner)
        }
        _ => Some(math_atom(c, pos, unknown)),
    }
}

/// An argument that is needed: an empty one (none there, or a group with nothing in it) is an empty string, so that no call has an empty place.
fn required(c: &[char], pos: &mut usize, unknown: &mut Vec<String>) -> String {
    nonempty(argument(c, pos, unknown).unwrap_or_default())
}

fn nonempty(arg: String) -> String {
    if arg.trim().is_empty() {
        "\"\"".to_string()
    } else {
        arg
    }
}

/// The text inside `\text{…}`, as written.
fn text_argument(c: &[char], pos: &mut usize) -> String {
    while c.get(*pos).is_some_and(|x| x.is_whitespace()) {
        *pos += 1;
    }
    if c.get(*pos) != Some(&'{') {
        return String::new();
    }
    *pos += 1;
    let mut depth = 1;
    let mut s = String::new();
    while let Some(&x) = c.get(*pos) {
        *pos += 1;
        match x {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            _ => {}
        }
        s.push(x);
    }
    s
}

/// One atom: a command with its arguments, a letter, a digit run or a symbol.
fn math_atom(c: &[char], pos: &mut usize, unknown: &mut Vec<String>) -> String {
    let x = c[*pos];
    *pos += 1;
    if x.is_ascii_digit() {
        let mut s = x.to_string();
        while c.get(*pos).is_some_and(|d| d.is_ascii_digit() || (*d == '.' && c.get(*pos + 1).is_some_and(|n| n.is_ascii_digit()))) {
            s.push(c[*pos]);
            *pos += 1;
        }
        return s;
    }
    if x.is_alphabetic() {
        return x.to_string();
    }
    if x != '\\' {
        return match x {
            '{' | '}' => String::new(),
            '&' | '|' | '=' | '<' | '>' | '+' | '-' | ',' | ';' | '!' | '\'' | '.' | '*' => x.to_string(),
            // brackets are text until `pair_brackets` finds their partner in the run, a `/` is a slash, a `:` could make a named argument
            _ => string(&x.to_string()),
        };
    }
    // a command: letters, or one symbol
    let mut name = String::new();
    while c.get(*pos).is_some_and(|l| l.is_ascii_alphabetic()) {
        name.push(c[*pos]);
        *pos += 1;
    }
    if name.is_empty() {
        let s = c.get(*pos).copied().unwrap_or(' ');
        *pos += 1;
        return match s {
            // a line break is made by `math_run`; as an argument or a script it is a backslash as text
            '\\' => string("\\"),
            ',' | ';' | ':' | '!' | ' ' => "thin".into(),
            '{' | '}' | '%' | '&' | '#' | '_' | '$' => format!("\\{s}"),
            _ => string(&s.to_string()),
        };
    }
    match name.as_str() {
        "frac" | "dfrac" | "tfrac" => {
            let (a, b) = (required(c, pos, unknown), required(c, pos, unknown));
            format!("frac({a}, {b})")
        }
        "binom" => {
            let (a, b) = (required(c, pos, unknown), required(c, pos, unknown));
            format!("binom({a}, {b})")
        }
        "sqrt" => {
            if c.get(*pos) == Some(&'[') {
                let end = c[*pos..].iter().position(|x| *x == ']').map_or(c.len(), |e| *pos + e);
                // the index is math like any argument, never copied as it is
                let n = math_part(&c[*pos + 1..end], unknown);
                *pos = (end + 1).min(c.len());
                let (n, a) = (nonempty(n), required(c, pos, unknown));
                return format!("root({n}, {a})");
            }
            format!("sqrt({})", argument(c, pos, unknown).unwrap_or_default())
        }
        "text" | "mbox" | "textrm" | "operatorname" => format!("\"{}\"", text_argument(c, pos).replace('\\', "\\\\").replace('"', "\\\"")),
        "left" | "right" => {
            // the delimiter that follows is an atom like any other; `\left.` is none
            while c.get(*pos).is_some_and(|x| x.is_whitespace()) {
                *pos += 1;
            }
            match c.get(*pos) {
                None => String::new(),
                Some('.') => {
                    *pos += 1;
                    String::new()
                }
                Some(_) => math_atom(c, pos, unknown),
            }
        }
        "begin" => {
            let env = text_argument(c, pos);
            environment(c, pos, &env, unknown)
        }
        "end" => {
            let env = text_argument(c, pos);
            unknown.push(format!("end{{{env}}}"));
            String::new()
        }
        // the number of an equation: the label as text at the end of the line (the numbers of Typst are the figure's, `<eq:id>`)
        "tag" => {
            let starred = c.get(*pos) == Some(&'*');
            *pos += usize::from(starred);
            let label = text_argument(c, pos).replace('\\', "\\\\").replace('"', "\\\"");
            if starred {
                format!("quad \"{label}\"")
            } else {
                format!("quad \"({label})\"")
            }
        }
        "nonumber" | "notag" => String::new(),
        "label" => {
            text_argument(c, pos);
            String::new()
        }
        n if font_of(n).is_some() => format!("{}({})", font_of(n).unwrap_or(""), argument(c, pos, unknown).unwrap_or_default()),
        n if is_function(n) => n.to_string(),
        n if word_of(n).is_some() => word_of(n).unwrap_or("").to_string(),
        n => {
            unknown.push(n.to_string());
            format!("\"\\\\{n}\"")
        }
    }
}

/// The position of the `\end{name}` that closes the `\begin{name}` whose body starts at `from`, and the position after it.
fn env_end(c: &[char], from: usize, name: &str) -> Option<(usize, usize)> {
    let tags: [(Vec<char>, i32); 2] = [(format!("\\begin{{{name}}}").chars().collect(), 1), (format!("\\end{{{name}}}").chars().collect(), -1)];
    let (mut depth, mut i) = (1, from);
    while i < c.len() {
        if let Some((tag, step)) = tags.iter().find(|(t, _)| c[i..].starts_with(t)) {
            depth += step;
            if depth == 0 {
                return Some((i, i + tag.len()));
            }
            i += tag.len();
        } else {
            i += 1;
        }
    }
    None
}

/// The body of an environment as rows (`\\`) of cells (`&`) of its own level: what is inside a group or a nested environment is not
/// split. A last row with nothing in it (a `\\` before the `\end`) is no row.
fn cells(body: &[char]) -> Vec<Vec<Vec<char>>> {
    let (mut rows, mut row, mut cell) = (Vec::new(), Vec::new(), Vec::new());
    let (mut braces, mut envs, mut i) = (0i32, 0i32, 0);
    let starts = |at: usize, w: &str| body[at..].starts_with(&w.chars().collect::<Vec<_>>());
    while i < body.len() {
        if starts(i, "\\begin{") {
            envs += 1;
        } else if starts(i, "\\end{") {
            envs -= 1;
        }
        match body[i] {
            '{' => braces += 1,
            '}' => braces -= 1,
            _ => {}
        }
        let top = braces == 0 && envs == 0;
        if top && starts(i, "\\\\") {
            row.push(std::mem::take(&mut cell));
            rows.push(std::mem::take(&mut row));
            i += 2;
        } else if top && body[i] == '&' {
            row.push(std::mem::take(&mut cell));
            i += 1;
        } else {
            cell.push(body[i]);
            i += 1;
        }
    }
    if !(row.is_empty() && cell.iter().all(|x| x.is_whitespace())) {
        row.push(cell);
        rows.push(row);
    }
    rows
}

/// A piece of a formula as Typst math.
fn math_part(c: &[char], unknown: &mut Vec<String>) -> String {
    let mut pos = 0;
    math_run(c, &mut pos, false, unknown).split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `\begin{env}` to `\end{env}`, the opening read already (#815, EDIT-177): the matrices are `mat(…)`, `cases` is `cases(…)`, the
/// environments that stack lines (`aligned`, `align`, `gather`, `split`, `equation`, `multline`: how Shale's math draws them) are
/// their lines with Typst's own `&` and `\`. Any other environment is a warning and its body.
fn environment(c: &[char], pos: &mut usize, env: &str, unknown: &mut Vec<String>) -> String {
    let name = env.trim_end_matches('*');
    if name == "alignat" {
        // the number of column pairs: `\begin{alignat}{2}`
        text_argument(c, pos);
    }
    let Some((end, after)) = env_end(c, *pos, env) else {
        unknown.push(format!("begin{{{env}}}"));
        return String::new();
    };
    let body = &c[*pos..end];
    *pos = after;
    let delim = match name {
        "matrix" => Some("#none"),
        "pmatrix" => Some("\"(\""),
        "bmatrix" => Some("\"[\""),
        "Bmatrix" => Some("\"{\""),
        "vmatrix" => Some("\"|\""),
        "Vmatrix" => Some("\"||\""),
        _ => None,
    };
    if let Some(delim) = delim {
        let rows: Vec<String> = cells(body).iter().map(|r| r.iter().map(|x| nonempty(math_part(x, unknown))).collect::<Vec<_>>().join(", ")).collect();
        return format!("mat(delim: {delim}, {})", rows.join("; "));
    }
    match name {
        "cases" => {
            let rows: Vec<String> = cells(body).iter().map(|r| r.iter().map(|x| math_part(x, unknown)).collect::<Vec<_>>().join(" quad ")).collect();
            format!("cases({})", rows.join(", "))
        }
        "aligned" | "align" | "alignat" | "gather" | "equation" | "split" | "multline" => math_part(body, unknown),
        _ => {
            unknown.push(format!("begin{{{env}}}"));
            math_part(body, unknown)
        }
    }
}

/// A run of atoms up to the `}` that closes the group (when `group`), with the scripts `^` and `_` attached to the atom before them.
fn math_run(c: &[char], pos: &mut usize, group: bool, unknown: &mut Vec<String>) -> String {
    let mut parts: Vec<String> = Vec::new();
    while *pos < c.len() {
        match c[*pos] {
            '}' if group => {
                *pos += 1;
                break;
            }
            w if w.is_whitespace() => *pos += 1,
            // a line break of an environment that stacks lines (`aligned`)
            '\\' if c.get(*pos + 1) == Some(&'\\') => {
                *pos += 2;
                parts.push("\\".to_string());
            }
            '^' | '_' => {
                let script = c[*pos];
                *pos += 1;
                let arg = required(c, pos, unknown);
                let arg = if arg.chars().count() > 1 && !arg.starts_with('(') { format!("({arg})") } else { arg };
                match parts.last_mut() {
                    Some(last) if !last.is_empty() => last.push_str(&format!("{script}{arg}")),
                    _ => parts.push(format!("\"\"{script}{arg}")),
                }
            }
            '{' => {
                *pos += 1;
                let inner = math_run(c, pos, true, unknown);
                parts.push(if inner.contains(' ') { format!("({inner})") } else { inner });
            }
            _ => parts.push(math_atom(c, pos, unknown)),
        }
    }
    // a line break at the end of a run would escape what Typst writes after it
    while parts.last().is_some_and(|p| p == "\\") {
        parts.pop();
    }
    pair_brackets(&mut parts);
    parts.join(" ")
}

/// `math_atom` writes every bracket as text (`"("`); the ones that have a partner of their kind in the same run become the brackets of
/// Typst again, so that they grow with what they hold. One without a partner stays text: it could never unbalance a call around it.
fn pair_brackets(parts: &mut [String]) {
    let mut open: Vec<(usize, char)> = Vec::new();
    for i in 0..parts.len() {
        let Some(b) = ['(', ')', '[', ']'].into_iter().find(|b| parts[i].starts_with(&format!("\"{b}\""))) else { continue };
        if matches!(b, '(' | '[') {
            open.push((i, b));
        } else if let Some(&(j, o)) = open.last().filter(|(_, o)| (*o == '(') == (b == ')')) {
            open.pop();
            for (at, ch) in [(j, o), (i, b)] {
                parts[at].replace_range(..3, &ch.to_string());
            }
        }
    }
}
