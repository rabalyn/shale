//! A note as XWiki 2.1 syntax (XWIKI-030 to XWIKI-037, ADR-0062): the blocks the LaTeX and Typst writers read
//! (`pdf::tex::blocks::parse_anchored`), written as the syntax a stock XWiki shows without an extension. Pure text in, text out: what a
//! link or an embed points to is asked of a [`Resolver`], which the plan of the export implements.

use crate::callout::Kind;
use crate::markdown;
use crate::pdf::tex::blocks::{self, Block, Item, ListLine, QuoteLine};
use crate::table::Col;

/// What the writer asks of the export about the targets of links and embeds.
pub trait Resolver {
    /// The reference (`Space.Folder.Note.WebHome`) of the page of the note a link names, or `None` when that note is not pushed
    /// (the link is then its shown text, XWIKI-001).
    fn page(&mut self, target: &str) -> Option<String>;
    /// The file of the vault an embed or link names, as an attachment of this page, or `None` (not a file Shale may push).
    fn attachment(&mut self, target: &str) -> Option<Attachment>;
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

/// Write the note `text` (with its front matter).
pub fn write(text: &str, res: &mut dyn Resolver) -> Output {
    let mut blocks = blocks::parse_anchored(text, &Default::default());
    let fm = markdown::front_matter_values(text);
    let first = blocks.iter().position(|b| matches!(b, Block::Heading { .. })).filter(|i| matches!(blocks[*i], Block::Heading { level: 1, .. }));
    let mut title = fm.iter().find(|(k, _)| k == "title").and_then(|(_, v)| v.first().cloned()).filter(|t| !t.trim().is_empty());
    if let Some(i) = first {
        let heading = if let Block::Heading { text, .. } = &blocks[i] { markdown::heading_plain(text) } else { String::new() };
        match &title {
            None => {
                title = Some(heading);
                blocks.remove(i);
            }
            Some(t) if heading.to_lowercase() == t.to_lowercase() => {
                blocks.remove(i);
            }
            _ => {}
        }
    }
    let mut w = Writer { res, notes: blocks::footnote_texts(text), warnings: Vec::new(), out: String::new(), callouts: Vec::new() };
    w.blocks(&blocks);
    let mut text = w.out;
    while text.ends_with("\n\n") {
        text.pop();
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
    fn warn(&mut self, m: &str) {
        if !self.warnings.iter().any(|w| w == m) {
            self.warnings.push(m.to_string());
        }
    }

    fn blocks(&mut self, blocks: &[Block]) {
        for b in blocks {
            match b {
                Block::Heading { level, text, .. } => {
                    let marks = "=".repeat((*level).clamp(1, 6));
                    let line = self.inline(&markdown::heading_plain(text), false);
                    self.out.push_str(&format!("{marks} {line} {marks}\n\n"));
                }
                Block::Para(lines) => {
                    let line = self.inline(&lines.join("\n"), false);
                    self.out.push_str(&format!("{line}\n\n"));
                }
                Block::Quote(lines) => self.quote(lines),
                Block::List(lines) => self.list(lines),
                Block::Code { lang, lines } => self.code(lang, lines),
                Block::Table(t) => self.table(&t.table),
                Block::CaptionedTable { table, caption, .. } => {
                    self.table(&table.table);
                    let c = self.inline(caption, false);
                    self.out.push_str(&format!("//{c}//\n\n"));
                }
                Block::Math(tex) | Block::Equation { tex, .. } => {
                    self.warn("formulas are written as their TeX in a code block: the stock XWiki has no formula macro");
                    self.code("latex", &[tex.clone()]);
                }
                Block::Embed(link) | Block::Figure { link, .. } => {
                    let line = self.embed(link);
                    self.out.push_str(&format!("{line}\n\n"));
                }
                Block::Rule => self.out.push_str("----\n\n"),
                Block::CalloutStart { kind, title } => {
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
        match self.res.attachment(&link.target) {
            Some(a) if a.image => match link.alias.as_deref().and_then(|w| w.trim().parse::<u32>().ok()).filter(|w| *w > 0) {
                Some(w) => format!("[[image:{}||width=\"{w}\"]]", a.name),
                None => format!("[[image:{}]]", a.name),
            },
            Some(a) => format!("[[{}>>attach:{}]]", escape_label(&link.display()), a.name),
            None => {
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
            if let Some(a) = self.res.attachment(&l.target).filter(|_| l.heading.is_none()) {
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
        // `![alt](https://…)`
        if let Some(r) = rest.strip_prefix("![") {
            let close = r.find("](")?;
            let url_end = r[close + 2..].find(')')?;
            let url = &r[close + 2..close + 2 + url_end];
            if url.starts_with("http://") || url.starts_with("https://") {
                return Some((format!("[[image:{url}]]"), 2 + close + 2 + url_end + 1));
            }
            return None;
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
    let alone = matches!(c, '~' | '\\');
    let start = line_start && (matches!(c, '=' | '*' | '>' | '|' | ';' | ':' | '#') || (c.is_ascii_digit() && next == Some('.')) || (c == '-' && next == Some('-')));
    // a macro or an address can start with a single bracket pair half: `{{` and `[[` are caught as pairs
    if pair || alone || start {
        format!("~{c}")
    } else {
        c.to_string()
    }
}
