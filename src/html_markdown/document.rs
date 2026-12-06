//! The body of a document section as Markdown (EXT-100, #1020, ZAM-024, ZAM-058, ZAM-087): an add-on sends the HTML of a
//! mail or a plain text, and the host converts it here, so no add-on keeps a copy of these helpers. A quote inside a
//! quote becomes a line with one `>` per level (`> > text`), so the reader and the editor preview (phase A of #834)
//! draw one bar per level. A plain-text body keeps its own `>` lines.
//!
//! The converter reads any text and gives text that is valid Markdown: the characters that mean something in Markdown
//! are escaped, a `>` the author typed at the start of a line is escaped too (it must not become a quote level), code is
//! fenced with a fence longer than any backtick run in it. An `<img>` that shows one of the section's files stands for
//! the file's link at its place.
//!
//! Built for the layout notes of the host (`addons::layout_note`), which are live with the first add-on that writes
//! notes (#1020), so the module is compiled for the tests only until then, like `extension::services`.

use super::{decode_entities, md_url, read_tag, Tag};
use shale_source_protocol::BodyKind;

/// The deepest quote level written; deeper quotes stay on this level.
const MAX_DEPTH: usize = 20;

/// A file of the section that an `<img>` of its HTML may show (ZAM-058, EXT-100).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Inline {
    /// The file's `Content-ID` without the `<>`, for `src="cid:..."`; empty when it has none.
    pub content_id: String,
    /// The end of the download path that an `src` ends in (`/api/v1/ticket_attachment/1/5/8`); empty when it has none.
    pub url_tail: String,
    /// What the picture becomes at its place in the text (the embed, or the link back to the source); None: the
    /// picture is left out.
    pub md: Option<String>,
}

/// A section body as Markdown and the files whose `<img>` it held.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Body {
    pub text: String,
    /// The indexes (in the `inline` list given) of the files that were put into the text: they are not listed below it
    /// again.
    pub used: Vec<usize>,
}

/// A section body as Markdown, by its kind: `html` is converted (and escaped by the converter), `text` keeps its own `>` lines, `markdown`
/// is kept as it is (line ends normalised); `text` and `markdown` are made inert like any text of a stranger (EXT-116, SEC-041).
pub fn body_to_markdown(body: &str, kind: &BodyKind, inline: &[Inline]) -> Body {
    match kind {
        BodyKind::Html => html_to_markdown(body, inline),
        BodyKind::Markdown => Body { text: markdown_text(body), used: Vec::new() },
        _ => Body { text: text_to_markdown(body), used: Vec::new() },
    }
}

/// A Markdown body: line ends normalised, the blank lines around it dropped, the rest as the author wrote it, made inert
/// (`remote_text::neutralise`, EXT-116): no `[[`, `![[` or `file:` address of it becomes a link or an embed.
fn markdown_text(text: &str) -> String {
    let normal = text.replace("\r\n", "\n").replace('\r', "\n").replace('\0', "");
    crate::remote_text::neutralise(normal.trim_matches('\n').trim_end())
}

/// The file an `src` names, as an index of `inline`: `cid:<content-id>` (percent-encoded or not), or an address that ends
/// in a file's `url_tail` (absolute or not, without its query).
fn inline_of(src: &str, inline: &[Inline]) -> Option<usize> {
    let src = src.trim();
    if src.len() > 4 && src.is_char_boundary(4) && src[..4].eq_ignore_ascii_case("cid:") {
        let wanted = src[4..].trim().trim_matches(['<', '>']);
        let decoded = percent_decode(src[4..].trim());
        let decoded = decoded.trim().trim_matches(['<', '>']);
        return inline.iter().position(|i| !i.content_id.is_empty() && (i.content_id == wanted || i.content_id == decoded));
    }
    let path = src.split(['?', '#']).next().unwrap_or("");
    inline.iter().position(|i| !i.url_tail.is_empty() && path.ends_with(i.url_tail.as_str()))
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = if bytes[i] == b'%' { s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok()) } else { None };
        if let Some(b) = hex {
            out.push(b);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A plain-text body: line ends are normalised and trailing spaces dropped; the author's own `>`
/// lines stay as they are (not doubled, not escaped). The text is made inert like any remote text
/// (`remote_text::neutralise`, EXT-116, SEC-041): `[[`, `![[`, `file:` addresses and raw HTML stay text.
pub fn text_to_markdown(text: &str) -> String {
    let normal = text.replace("\r\n", "\n").replace('\r', "\n").replace('\0', "");
    let mut lines: Vec<&str> = normal.split('\n').map(str::trim_end).collect();
    while lines.last() == Some(&"") {
        lines.pop();
    }
    let first = lines.iter().position(|l| !l.is_empty()).unwrap_or(lines.len());
    crate::remote_text::neutralise(&lines[first..].join("\n"))
}

/// The lines written so far: (quote level, text); an empty text is a blank line.
#[derive(Default)]
struct Lines(Vec<(usize, String)>);

impl Lines {
    fn push(&mut self, depth: usize, text: String) {
        if let Some((prev_depth, prev)) = self.0.last() {
            // a line of another level right after text would be read as part of that paragraph
            if !prev.is_empty() && *prev_depth != depth {
                let low = (*prev_depth).min(depth);
                self.0.push((low, String::new()));
            }
        }
        self.0.push((depth, text));
    }

    /// A blank line at `depth`. After a blank line of a deeper level it takes that one's place: a blank
    /// line of the outer level is the one that ends the inner quotes.
    fn blank(&mut self, depth: usize) {
        match self.0.last_mut() {
            Some((_, t)) if !t.is_empty() => self.0.push((depth, String::new())),
            Some((d, _)) if *d > depth => *d = depth,
            _ => {}
        }
    }

    fn render(mut self) -> String {
        while self.0.last().is_some_and(|(_, t)| t.is_empty()) {
            self.0.pop();
        }
        let start = self.0.iter().position(|(_, t)| !t.is_empty()).unwrap_or(self.0.len());
        let mut out = String::new();
        for (depth, text) in &self.0[start..] {
            if !out.is_empty() {
                out.push('\n');
            }
            let bars = "> ".repeat(*depth);
            if text.is_empty() {
                out.push_str(bars.trim_end());
            } else {
                out.push_str(&bars);
                out.push_str(text);
            }
        }
        out
    }
}

/// One open list: the next number of an ordered one, and how far its items' text is indented.
struct List {
    next: Option<usize>,
    indent: usize,
    marker_width: usize,
}

struct Converter {
    lines: Lines,
    /// the line being written
    cur: String,
    /// open `<blockquote>` elements (may be more than `MAX_DEPTH`)
    quotes: usize,
    lists: Vec<List>,
    /// the marker the next line of a list item starts with
    pending_marker: Option<String>,
    /// open emphasis: (marker, where its text starts in `cur`)
    marks: Vec<(&'static str, usize)>,
    /// open links: (where their text starts in `cur`, address)
    links: Vec<(usize, String)>,
    /// text of an open `<pre>`
    pre: Option<String>,
    /// inside an inline `<code>`: its text is not escaped
    in_code: bool,
    /// the files of the section that an `<img>` may show (ZAM-058)
    inline: Vec<Inline>,
    /// the indexes of those that were put into the text
    used: Vec<usize>,
}

impl Converter {
    fn depth(&self) -> usize {
        self.quotes.min(MAX_DEPTH)
    }

    /// Spaces in front of the lines of the current list item.
    fn indent(&self) -> String {
        self.lists.last().map(|l| " ".repeat(l.indent + l.marker_width)).unwrap_or_default()
    }

    /// End the line being written.
    fn flush(&mut self) {
        self.marks.clear();
        self.links.clear();
        let text = std::mem::take(&mut self.cur);
        let text = text.trim_end().to_string();
        if text.is_empty() {
            return;
        }
        let line = match self.pending_marker.take() {
            Some(marker) => format!("{marker}{}", escape_line_start(&text)),
            None => format!("{}{}", self.indent(), escape_line_start(&text)),
        };
        let depth = self.depth();
        self.lines.push(depth, line);
    }

    /// End the line and leave a blank one.
    fn paragraph(&mut self) {
        self.flush();
        let depth = self.depth();
        self.lines.blank(depth);
    }

    fn text(&mut self, s: &str) {
        if let Some(pre) = &mut self.pre {
            pre.push_str(s);
            return;
        }
        let chars: Vec<char> = s.chars().collect();
        for (i, &c) in chars.iter().enumerate() {
            if c.is_whitespace() || c == '\u{a0}' {
                if !self.cur.is_empty() && !self.cur.ends_with(' ') {
                    self.cur.push(' ');
                }
                continue;
            }
            if c.is_control() || c == '\u{200b}' || c == '\u{feff}' {
                continue;
            }
            match c {
                // a backtick cannot stand inside a code span
                '`' if self.in_code => self.cur.push('\''),
                _ if self.in_code => self.cur.push(c),
                '\\' | '*' | '`' | '[' | ']' | '<' => {
                    self.cur.push('\\');
                    self.cur.push(c);
                }
                // an underscore inside a word is plain text
                '_' => {
                    let inside = self.cur.chars().last().is_some_and(char::is_alphanumeric) && chars.get(i + 1).is_some_and(|n| n.is_alphanumeric());
                    if !inside {
                        self.cur.push('\\');
                    }
                    self.cur.push('_');
                }
                c => self.cur.push(c),
            }
        }
    }

    fn close_mark(&mut self, marker: &'static str) {
        let Some(at) = self.marks.iter().rposition(|m| m.0 == marker) else { return };
        let (_, start) = self.marks.remove(at);
        if start > self.cur.len() || !self.cur.is_char_boundary(start) {
            return;
        }
        let text = self.cur.split_off(start);
        let inner = text.trim();
        if inner.is_empty() {
            self.cur.push_str(&text);
        } else {
            let lead = &text[..text.len() - text.trim_start().len()];
            let trail = &text[text.trim_end().len()..];
            self.cur.push_str(&format!("{lead}{marker}{inner}{marker}{trail}"));
        }
    }

    fn close_link(&mut self) {
        let Some((start, href)) = self.links.pop() else { return };
        if start > self.cur.len() || !self.cur.is_char_boundary(start) {
            return;
        }
        let text = self.cur.split_off(start);
        let shown = text.trim();
        match md_url(&href) {
            Some(url) if !shown.is_empty() && shown != url && shown != href.trim() => self.cur.push_str(&format!("[{shown}]({url})")),
            Some(url) if shown.is_empty() => self.cur.push_str(&url),
            Some(url) => self.cur.push_str(&url),
            None => self.cur.push_str(&text),
        }
    }

    fn open_item(&mut self) {
        self.flush();
        self.pending_marker = None;
        let Some(level) = self.lists.len().checked_sub(1) else {
            return;
        };
        let (indent, marker) = {
            let l = &mut self.lists[level];
            let marker = match &mut l.next {
                Some(n) => {
                    let m = format!("{n}. ");
                    *n += 1;
                    m
                }
                None => "- ".to_string(),
            };
            l.marker_width = marker.len();
            (l.indent, marker)
        };
        self.pending_marker = Some(format!("{}{marker}", " ".repeat(indent)));
    }

    fn end_pre(&mut self) {
        let Some(code) = self.pre.take() else { return };
        self.flush();
        let code = code.replace("\r\n", "\n").replace('\r', "\n").replace('\0', "");
        let code = code.trim_matches('\n');
        if code.trim().is_empty() {
            return;
        }
        let longest = code.split(|c| c != '`').map(str::len).max().unwrap_or(0);
        let fence = "`".repeat((longest + 1).max(3));
        let depth = self.depth();
        self.lines.blank(depth);
        let indent = self.indent();
        self.lines.push(depth, format!("{indent}{fence}"));
        for l in code.lines() {
            self.lines.push(depth, format!("{indent}{}", l.trim_end()));
        }
        self.lines.push(depth, format!("{indent}{fence}"));
        self.lines.blank(depth);
    }

    fn tag(&mut self, tag: &Tag) {
        let name = tag.name.as_str();
        if self.pre.is_some() {
            match (name, tag.closing) {
                ("pre", true) => self.end_pre(),
                ("br", _) => self.text("\n"),
                _ => {}
            }
            return;
        }
        match (name, tag.closing) {
            // Zammad's mark of where a signature starts becomes the line `-- ` that EDIT-083 folds (ZAM-052)
            ("span" | "div", false) if tag.attr("class").is_some_and(|c| c.split_whitespace().any(|w| w == "js-signatureMarker")) => {
                self.paragraph();
                let depth = self.depth();
                self.lines.push(depth, "-- ".to_string());
            }
            ("blockquote", false) => {
                self.paragraph();
                self.quotes += 1;
            }
            ("blockquote", true) => {
                self.flush();
                self.quotes = self.quotes.saturating_sub(1);
                self.paragraph();
            }
            ("pre", false) => {
                self.flush();
                self.pre = Some(String::new());
            }
            ("br", _) => self.flush(),
            ("p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "table" | "hr", _) => self.paragraph(),
            ("div" | "tr" | "section" | "article" | "header" | "footer", _) => self.flush(),
            ("td" | "th", true) => self.text(" "),
            ("ul" | "ol", false) => {
                self.flush();
                if self.lists.is_empty() {
                    let depth = self.depth();
                    self.lines.blank(depth);
                }
                let indent = self.lists.last().map_or(0, |l| l.indent + l.marker_width);
                self.lists.push(List { next: (name == "ol").then_some(1), indent, marker_width: 2 });
            }
            ("ul" | "ol", true) => {
                self.flush();
                self.lists.pop();
                self.pending_marker = None;
                if self.lists.is_empty() {
                    let depth = self.depth();
                    self.lines.blank(depth);
                }
            }
            ("li", false) => self.open_item(),
            ("li", true) => {
                self.flush();
                self.pending_marker = None;
            }
            ("b" | "strong", false) => self.marks.push(("**", self.cur.len())),
            ("b" | "strong", true) => self.close_mark("**"),
            ("i" | "em", false) => self.marks.push(("*", self.cur.len())),
            ("i" | "em", true) => self.close_mark("*"),
            ("del" | "s" | "strike", false) => self.marks.push(("~~", self.cur.len())),
            ("del" | "s" | "strike", true) => self.close_mark("~~"),
            ("code", false) if !self.in_code => {
                self.in_code = true;
                self.marks.push(("`", self.cur.len()));
            }
            ("code", true) if self.in_code => {
                self.in_code = false;
                self.close_mark("`");
            }
            ("a", false) => self.links.push((self.cur.len(), tag.attr("href").unwrap_or("").to_string())),
            ("a", true) => self.close_link(),
            ("img", _) => {
                // the picture of the article stands where it was pasted; one that is left out leaves nothing (ZAM-058)
                if let Some(found) = tag.attr("src").and_then(|s| inline_of(s, &self.inline)) {
                    if !self.used.contains(&found) {
                        self.used.push(found);
                    }
                    if let Some(md) = self.inline[found].md.clone() {
                        if !self.cur.is_empty() && !self.cur.ends_with(' ') {
                            self.cur.push(' ');
                        }
                        self.cur.push_str(&md);
                    }
                } else if let Some(alt) = tag.attr("alt").map(str::trim).filter(|a| !a.is_empty()) {
                    self.text(alt);
                }
            }
            _ => {}
        }
    }
}

/// The HTML of a section as Markdown; an `<img>` that shows one of `inline` becomes its `md` at its place.
pub fn html_to_markdown(html: &str, inline: &[Inline]) -> Body {
    let mut c = Converter { lines: Lines::default(), cur: String::new(), quotes: 0, lists: Vec::new(), pending_marker: None, marks: Vec::new(), links: Vec::new(), pre: None, in_code: false, inline: inline.to_vec(), used: Vec::new() };
    let mut rest = html;
    while let Some(p) = rest.find('<') {
        c.text(&decode_entities(&rest[..p]));
        rest = &rest[p..];
        if let Some(r) = rest.strip_prefix("<!--") {
            rest = r.find("-->").map_or("", |e| &r[e + 3..]);
            continue;
        }
        if rest.starts_with("<!") || rest.starts_with("<?") {
            rest = rest.find('>').map_or("", |e| &rest[e + 1..]);
            continue;
        }
        let Some((tag, used)) = read_tag(&rest[1..]) else {
            c.text("<");
            rest = &rest[1..];
            continue;
        };
        rest = &rest[1 + used..];
        if !tag.closing && (tag.name == "script" || tag.name == "style") {
            // its content is no text
            let close = format!("</{}", tag.name);
            let lower = rest.to_ascii_lowercase();
            rest = match lower.find(&close) {
                Some(e) => rest[e..].find('>').map_or("", |g| &rest[e + g + 1..]),
                None => "",
            };
            continue;
        }
        c.tag(&tag);
    }
    c.text(&decode_entities(rest));
    c.end_pre();
    c.flush();
    Body { text: c.lines.render(), used: c.used }
}

/// A line of text that would be read as a block (a quote, a heading, a list item) gets its first
/// character escaped: the author's `> ` is not a quote level, a `#` is not a heading.
fn escape_line_start(line: &str) -> String {
    let mut chars = line.chars();
    let first = chars.next().unwrap_or(' ');
    let second = chars.next();
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    let after_digits = line[digits..].chars();
    let numbered = digits > 0 && {
        let mut a = after_digits;
        matches!(a.next(), Some('.' | ')')) && a.next().is_none_or(char::is_whitespace)
    };
    let escape = match first {
        '>' => true,
        '#' => second.is_none_or(|s| s == '#' || s == ' '),
        '-' | '+' => second.is_none_or(|s| s == ' ' || s == '-'),
        '=' => line.chars().all(|c| c == '='),
        '~' => line.starts_with("~~~"),
        _ => false,
    };
    if escape {
        format!("\\{line}")
    } else if numbered {
        let (n, rest) = line.split_at(digits);
        format!("{n}\\{rest}")
    } else {
        line.to_string()
    }
}

#[cfg(test)]
#[path = "document_tests.rs"]
mod tests;
