//! What the input box writes into a message: the Markdown as typed becomes `body` and `formatted_body` (CHAT-503,
//! #847). No SDK types and no network: [`convert`] is a function of the text.
//!
//! 1. [`shale_only`] takes out what stays with the writer (comments and the person's own versions, by `private`, CHAT-570)
//!    **first**, then rewrites what only Shale knows (callouts, `[[links]]`, embeds, CHAT-505) into plain
//!    Markdown, so `body` and the HTML agree and no marker, path or note content reaches the room.
//! 2. `pulldown-cmark` reads the result as CommonMark (tables and strikethrough on, nothing else), and
//!    [`Writer`] writes the HTML **from the parser's events**: it knows only the elements of the Matrix subset
//!    (CHAT-504), raw HTML of the input is escaped as text, and a link whose scheme the spec does not list is its
//!    text. There is no sanitizer: what is not written here cannot come out.

use super::private;
use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, LinkType, Options, Parser, Tag, TagEnd, TextMergeStream};
use regex::Regex;
use std::sync::OnceLock;

/// A message ready to be sent: `body` is the Markdown as typed (after CHAT-505), `html` the `formatted_body` of the
/// Matrix HTML subset, or `None` for a message with no markup at all (it goes as plain text).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Converted {
    pub body: String,
    pub html: Option<String>,
}

impl Converted {
    /// The HTML as it is shown in the preview and in the timeline: a plain message is one paragraph of its text.
    pub fn shown_html(&self) -> String {
        match &self.html {
            Some(h) => h.clone(),
            None => self.body.lines().map(str::trim).filter(|l| !l.is_empty()).map(|l| format!("<p>{}</p>", escape(l))).collect(),
        }
    }
}

/// The schemes a link may have in a message (the client-server spec's list for `org.matrix.custom.html`).
const SCHEMES: [&str; 5] = ["https", "http", "mailto", "ftp", "magnet"];

/// The text of the box as a message. `None` when nothing is left to send: it is empty or white space, or only
/// what CHAT-505 drops (a comment); and `None` when Shale cannot tell what is private (CHAT-570): nothing of such a text leaves.
pub fn convert(text: &str) -> Option<Converted> {
    let rewritten = shale_only(text)?;
    // a link to a calendar event goes out as its words (CAL-056)
    let body = strip_leading_blank_lines(crate::event_link::drop_links(&rewritten).trim_end()).to_string();
    if body.trim().is_empty() {
        return None;
    }
    let (html, plain) = to_html(&body);
    Some(Converted { body, html: if plain { None } else { Some(html) } })
}

fn strip_leading_blank_lines(s: &str) -> &str {
    let mut rest = s;
    while let Some((line, after)) = rest.split_once('\n') {
        if !line.trim().is_empty() {
            break;
        }
        rest = after;
    }
    rest
}

/// `&`, `<`, `>` and `"` written as entities: text and attribute values alike.
pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
    out
}

/// The HTML of a Markdown text, and whether the message is plain: paragraphs of text only, which a client shows the
/// same without the HTML.
fn to_html(md: &str) -> (String, bool) {
    let mut w = Writer::default();
    let mut plain = true;
    for event in TextMergeStream::new(Parser::new_ext(md, Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH)) {
        plain &= matches!(&event, Event::Start(Tag::Paragraph) | Event::End(TagEnd::Paragraph) | Event::Text(_));
        w.event(event);
    }
    let lines: Vec<&str> = md.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let inner: Vec<&str> = w.out.split("</p>").filter(|p| !p.is_empty()).map(|p| p.strip_prefix("<p>").unwrap_or(p)).collect();
    let same = lines.len() == inner.len() && lines.iter().zip(&inner).all(|(l, h)| escape(l) == *h);
    (w.out, plain && !w.out_has_link && same)
}

/// One link or picture that is open.
struct LinkCtx {
    /// the link is written (its address is allowed); else only its text is
    real: bool,
    /// a picture: its alt text is the link's text, else the address
    image: Option<String>,
    had_text: bool,
}

/// Writes the Matrix subset from the events of the parser.
#[derive(Default)]
struct Writer {
    out: String,
    links: Vec<LinkCtx>,
    out_has_link: bool,
    code_block: bool,
    html_block: bool,
    in_head: bool,
    body_open: bool,
}

impl Writer {
    fn event(&mut self, event: Event) {
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(t) => {
                if let Some(l) = self.links.last_mut() {
                    l.had_text = true;
                }
                self.text(&t);
            }
            Event::Code(c) => {
                if let Some(l) = self.links.last_mut() {
                    l.had_text = true;
                }
                self.out.push_str(&format!("<code>{}</code>", escape(&c)));
            }
            // raw HTML of the input is text: never passed through
            Event::Html(h) | Event::InlineHtml(h) => {
                let e = escape(&h);
                self.out.push_str(&if self.html_block { e.replace('\n', "<br>") } else { e });
            }
            Event::SoftBreak | Event::HardBreak => self.out.push_str("<br>"),
            Event::Rule => self.out.push_str("<hr>"),
            // not read: the options of these are off
            _ => {}
        }
    }

    fn text(&mut self, t: &str) {
        if self.code_block || !self.links.is_empty() {
            self.out.push_str(&escape(t));
            return;
        }
        let mut rest = t;
        while let Some((before, url, after)) = next_url(rest) {
            self.out.push_str(&escape(before));
            self.out.push_str(&format!("<a href=\"{0}\">{0}</a>", escape(url)));
            self.out_has_link = true;
            rest = after;
        }
        self.out.push_str(&escape(rest));
    }

    fn start(&mut self, tag: Tag) {
        match tag {
            Tag::Paragraph => self.out.push_str("<p>"),
            Tag::Heading { level, .. } => self.out.push_str(&format!("<h{}>", heading(level))),
            Tag::BlockQuote(_) => self.out.push_str("<blockquote>"),
            Tag::CodeBlock(kind) => {
                self.code_block = true;
                match kind {
                    CodeBlockKind::Fenced(info) => match language(&info) {
                        Some(l) => self.out.push_str(&format!("<pre><code class=\"language-{l}\">")),
                        None => self.out.push_str("<pre><code>"),
                    },
                    CodeBlockKind::Indented => self.out.push_str("<pre><code>"),
                }
            }
            Tag::HtmlBlock => {
                self.html_block = true;
                self.out.push_str("<p>");
            }
            Tag::List(None) => self.out.push_str("<ul>"),
            Tag::List(Some(1)) => self.out.push_str("<ol>"),
            Tag::List(Some(n)) => self.out.push_str(&format!("<ol start=\"{n}\">")),
            Tag::Item => self.out.push_str("<li>"),
            Tag::Emphasis => self.out.push_str("<em>"),
            Tag::Strong => self.out.push_str("<strong>"),
            Tag::Strikethrough => self.out.push_str("<del>"),
            Tag::Link { link_type, dest_url, .. } => self.open_link(link_type, &dest_url, None),
            Tag::Image { link_type, dest_url, .. } => self.open_link(link_type, &dest_url, Some(dest_url.to_string())),
            Tag::Table(_) => self.out.push_str("<table>"),
            Tag::TableHead => {
                self.in_head = true;
                self.out.push_str("<thead><tr>");
            }
            Tag::TableRow => {
                if !self.body_open {
                    self.body_open = true;
                    self.out.push_str("<tbody>");
                }
                self.out.push_str("<tr>");
            }
            Tag::TableCell => self.out.push_str(if self.in_head { "<th>" } else { "<td>" }),
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph => self.out.push_str("</p>"),
            TagEnd::Heading(level) => self.out.push_str(&format!("</h{}>", heading(level))),
            TagEnd::BlockQuote(_) => self.out.push_str("</blockquote>"),
            TagEnd::CodeBlock => {
                self.code_block = false;
                self.out.push_str("</code></pre>");
            }
            TagEnd::HtmlBlock => {
                self.html_block = false;
                while self.out.ends_with("<br>") {
                    self.out.truncate(self.out.len() - 4);
                }
                self.out.push_str("</p>");
            }
            TagEnd::List(ordered) => self.out.push_str(if ordered { "</ol>" } else { "</ul>" }),
            TagEnd::Item => self.out.push_str("</li>"),
            TagEnd::Emphasis => self.out.push_str("</em>"),
            TagEnd::Strong => self.out.push_str("</strong>"),
            TagEnd::Strikethrough => self.out.push_str("</del>"),
            TagEnd::Link | TagEnd::Image => {
                if let Some(l) = self.links.pop() {
                    if let (false, Some(url)) = (l.had_text, &l.image) {
                        self.out.push_str(&escape(url));
                    }
                    if l.real {
                        self.out.push_str("</a>");
                    }
                }
            }
            TagEnd::Table => {
                if self.body_open {
                    self.out.push_str("</tbody>");
                }
                self.body_open = false;
                self.out.push_str("</table>");
            }
            TagEnd::TableHead => {
                self.in_head = false;
                self.out.push_str("</tr></thead>");
            }
            TagEnd::TableRow => self.out.push_str("</tr>"),
            TagEnd::TableCell => self.out.push_str(if self.in_head { "</th>" } else { "</td>" }),
            _ => {}
        }
    }

    fn open_link(&mut self, kind: LinkType, dest: &str, image: Option<String>) {
        let href = allowed_href(kind, dest);
        if let Some(h) = &href {
            self.out.push_str(&format!("<a href=\"{}\">", escape(h)));
            self.out_has_link = true;
        }
        self.links.push(LinkCtx { real: href.is_some(), image, had_text: false });
    }
}

fn heading(level: HeadingLevel) -> u8 {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

/// The language of a fence's info string: its first word up to a character that is no letter, digit or one of
/// `-+#_.`; `None` when nothing is left.
fn language(info: &str) -> Option<String> {
    let lang: String = info.split_whitespace().next().unwrap_or("").chars().take_while(|c| c.is_ascii_alphanumeric() || "-+#_.".contains(*c)).collect();
    (!lang.is_empty()).then_some(lang)
}

/// The address of a link, when its scheme is one of [`SCHEMES`] (an e-mail autolink gets `mailto:`); anything else,
/// a relative address included, makes no link.
fn allowed_href(kind: LinkType, dest: &str) -> Option<String> {
    let dest = dest.trim();
    if dest.is_empty() || dest.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return None;
    }
    if kind == LinkType::Email {
        return Some(format!("mailto:{dest}"));
    }
    let (scheme, rest) = dest.split_once(':')?;
    let valid = scheme.starts_with(|c: char| c.is_ascii_alphabetic()) && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c));
    (valid && !rest.is_empty() && SCHEMES.contains(&scheme.to_ascii_lowercase().as_str())).then(|| dest.to_string())
}

/// The first bare `http://` or `https://` address of a text, with the text before and after it. It starts at a word
/// start and ends at white space; the punctuation that ends a sentence, and a bracket that has no opener, are not part of it.
fn next_url(text: &str) -> Option<(&str, &str, &str)> {
    let lower = text.to_ascii_lowercase();
    let mut from = 0;
    while let Some(i) = lower[from..].find("http") {
        let at = from + i;
        from = at + 4;
        let rest = &lower[at..];
        let scheme = if rest.starts_with("https://") {
            8
        } else if rest.starts_with("http://") {
            7
        } else {
            continue;
        };
        if text[..at].chars().next_back().is_some_and(|c| c.is_alphanumeric()) {
            continue;
        }
        let mut end = text[at..].find(|c: char| c.is_whitespace() || c.is_control() || c == '<' || c == '>').map_or(text.len(), |e| at + e);
        loop {
            let url = &text[at..end];
            let Some(last) = url.chars().next_back() else { break };
            let unbalanced = |open: char| last != open && url.matches(last).count() > url.matches(open).count();
            let strip = ".,;:!?'\"*_~".contains(last) || (last == ')' && unbalanced('(')) || (last == ']' && unbalanced('['));
            if !strip {
                break;
            }
            end -= last.len_utf8();
        }
        if end > at + scheme {
            return Some((&text[..at], &text[at..end], &text[end..]));
        }
    }
    None
}

// ---- CHAT-505: what only Shale knows ----

fn re(cell: &'static OnceLock<Regex>, pattern: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).expect("the pattern is fixed"))
}

/// A text in which the syntax that only Shale (and Obsidian) renders is written as the plain Markdown that a message
/// can carry (CHAT-505): a callout is a quote whose first line is its title in bold, a `[[link]]` is its alias or
/// its name, an embed `![[x]]` is the name and **never** the embedded text, a comment (`%%…%%`, `<!-- … -->`) and the person's own versions are dropped
/// **first** (CHAT-570, `private`: the one place that reads them; `None` when it cannot tell what is private). Code (fenced
/// or in a span) is left as typed. Math, `==highlight==`, footnotes, `#tags`, block ids and task boxes need nothing:
/// the converter does not read them, so they stay the text typed; front matter is not read as such.
pub fn shale_only(text: &str) -> Option<String> {
    let found = private::find(text).ok()?;
    let public = private::taken_out(text, &found.ranges);
    let callouts = rewrite_callouts(&public);
    let mut out = String::with_capacity(callouts.len());
    for (code, part) in split_code(&callouts) {
        if code {
            out.push_str(part);
        } else {
            out.push_str(&rewrite_inline(part));
        }
    }
    Some(out)
}

/// The kind of fence a line opens or closes: its character and length.
fn fence(line: &str) -> Option<(char, usize, &str)> {
    let t = line.trim_start_matches(' ');
    if line.len() - t.len() > 3 {
        return None;
    }
    let c = t.chars().next().filter(|c| *c == '`' || *c == '~')?;
    let n = t.chars().take_while(|x| *x == c).count();
    (n >= 3).then(|| (c, n, &t[n..]))
}

/// `> [!note] Title` and its nested forms as `> **Note: Title**`; the lines of fenced code are left alone.
fn rewrite_callouts(text: &str) -> String {
    static CALLOUT: OnceLock<Regex> = OnceLock::new();
    let re = re(&CALLOUT, r"^(?P<q>(?: {0,3}>[ \t]?)+)\[!(?P<kind>[A-Za-z][A-Za-z0-9_-]*)\][+-]?[ \t]*(?P<title>.*?)[ \t]*$");
    let mut out = String::with_capacity(text.len());
    let mut open: Option<(char, usize)> = None;
    for line in text.split_inclusive('\n') {
        let content = line.trim_end_matches(['\n', '\r']);
        let eol = &line[content.len()..];
        if let Some((c, n, rest)) = fence(content) {
            match open {
                None => open = Some((c, n)),
                Some((oc, on)) if oc == c && n >= on && rest.trim().is_empty() => open = None,
                _ => {}
            }
            out.push_str(line);
            continue;
        }
        match (open, re.captures(content)) {
            (None, Some(c)) => {
                let kind = &c["kind"];
                let kind = format!("{}{}", kind[..1].to_uppercase(), kind[1..].to_lowercase());
                let q = &c["q"];
                let sep = if q.ends_with(' ') || q.ends_with('\t') { "" } else { " " };
                match &c["title"] {
                    "" => out.push_str(&format!("{q}{sep}**{kind}**{eol}")),
                    title => out.push_str(&format!("{q}{sep}**{kind}: {title}**{eol}")),
                }
            }
            _ => out.push_str(line),
        }
    }
    out
}

/// The text cut into runs of code (a fenced block, a code span) and prose: `(is code, run)`.
pub(super) fn split_code(text: &str) -> Vec<(bool, &str)> {
    let mut runs = vec![];
    let (mut start, mut at) = (0, 0);
    let mut open: Option<(char, usize)> = None;
    let mut fence_start = 0;
    // fenced blocks, line by line
    for line in text.split_inclusive('\n') {
        let content = line.trim_end_matches(['\n', '\r']);
        if let Some((c, n, rest)) = fence(content) {
            match open {
                None => {
                    open = Some((c, n));
                    fence_start = at;
                }
                Some((oc, on)) if oc == c && n >= on && rest.trim().is_empty() => {
                    open = None;
                    spans(&text[start..fence_start], &mut runs);
                    runs.push((true, &text[fence_start..at + line.len()]));
                    start = at + line.len();
                }
                _ => {}
            }
        }
        at += line.len();
    }
    // an unclosed fence runs to the end
    match open {
        Some(_) => {
            spans(&text[start..fence_start], &mut runs);
            runs.push((true, &text[fence_start..]));
        }
        None => spans(&text[start..], &mut runs),
    }
    runs.into_iter().filter(|(_, s)| !s.is_empty()).collect()
}

/// The code spans of a stretch of prose (backtick runs of the same length open and close one).
fn spans<'a>(part: &'a str, runs: &mut Vec<(bool, &'a str)>) {
    let b = part.as_bytes();
    let (mut i, mut from) = (0, 0);
    while i < b.len() {
        if b[i] != b'`' {
            i += 1;
            continue;
        }
        let n = b[i..].iter().take_while(|c| **c == b'`').count();
        let mut j = i + n;
        let mut close = None;
        while j < b.len() {
            if b[j] == b'`' {
                let m = b[j..].iter().take_while(|c| **c == b'`').count();
                if m == n {
                    close = Some(j + m);
                    break;
                }
                j += m;
            } else {
                j += 1;
            }
        }
        match close {
            Some(end) => {
                runs.push((false, &part[from..i]));
                runs.push((true, &part[i..end]));
                from = end;
                i = end;
            }
            None => i += n,
        }
    }
    runs.push((false, &part[from..]));
}

/// Embeds and links inside prose.
fn rewrite_inline(prose: &str) -> String {
    static EMBED: OnceLock<Regex> = OnceLock::new();
    static LINK: OnceLock<Regex> = OnceLock::new();
    let no_embeds = re(&EMBED, r"!\[\[([^\[\]\n]*)\]\]").replace_all(prose, |c: &regex::Captures| name_of(&c[1]));
    re(&LINK, r"\[\[([^\[\]\n]*)\]\]")
        .replace_all(&no_embeds, |c: &regex::Captures| match crate::markdown::wiki_split(&c[1]) {
            (_, Some(alias)) if !alias.trim().is_empty() => alias.trim().replace("\\|", "|"),
            _ => name_of(&c[1]),
        })
        .into_owned()
}

/// A `[[target]]` or an embed `![[target]]` of the box's text that may be an attachment (CHAT-524): where it is, and what it names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkSpan {
    /// the whole `[[…]]`, or the whole `![[…]]` of an embed (its `!` included), in bytes of the text
    pub range: std::ops::Range<usize>,
    /// an embed `![[…]]`: when it is not an attachment it stays its plain name without a chip (#1061)
    pub embed: bool,
    /// the file it names: before `|` and before `#`, without the spaces around it
    pub target: String,
}

/// The file a link names, from what is between its brackets: before `|` and before `#`, without the spaces around it
/// (CHAT-524; the `[[` list of CHAT-540 asks the same).
pub fn link_target(inner: &str) -> String {
    crate::markdown::wiki_split(inner).0.split('#').next().unwrap_or("").trim().to_string()
}

/// The `[[links]]` and the embeds `![[x]]` of a text, not in code and not in what stays with the writer (a comment, a version of the person's: CHAT-505 and
/// CHAT-570 read these the same way, `private`); a link that reaches into one is no link. The links are found in the text with the private parts written as spaces, so
/// every range is in bytes of `text`. **A text in doubt has no link** (nothing of it is sent, so no file is offered). An embed's range starts at its `!` (#1061). In the
/// order of the text.
pub fn link_spans(text: &str) -> Vec<LinkSpan> {
    static LINK: OnceLock<Regex> = OnceLock::new();
    let link = re(&LINK, r"\[\[([^\[\]\n]*)\]\]");
    let Ok(found) = private::find(text) else { return vec![] };
    let masked = private::masked(text, &found.ranges);
    let mut out = vec![];
    for (code, part) in split_code(&masked) {
        if code {
            continue;
        }
        let base = part.as_ptr() as usize - masked.as_ptr() as usize;
        for c in link.captures_iter(part) {
            let whole = c.get(0).expect("the whole match");
            let embed = whole.start() > 0 && part.as_bytes()[whole.start() - 1] == b'!';
            let target = link_target(&c[1]);
            let start = if embed { whole.start() - 1 } else { whole.start() };
            let range = base + start..base + whole.end();
            if private::touches(&found.ranges, &range) {
                continue;
            }
            out.push(LinkSpan { range, embed, target });
        }
    }
    out
}

/// The text without some of its parts (the `[[links]]` that become attachments, CHAT-524). `ranges` are in bytes of `text`.
pub fn without(text: &str, ranges: &[std::ops::Range<usize>]) -> String {
    let mut sorted: Vec<_> = ranges.to_vec();
    sorted.sort_by_key(|r| r.start);
    let (mut out, mut at) = (String::with_capacity(text.len()), 0);
    for r in sorted {
        if r.start >= at {
            out.push_str(&text[at..r.start]);
            at = r.end;
        }
    }
    out.push_str(&text[at..]);
    // a line that only held a link is not left as a line of spaces
    out.lines().map(str::trim_end).collect::<Vec<_>>().join("\n")
}

/// The name a `[[target]]` is called by: the part before `|`, without the heading after `#` and without the folders
/// before the last `/` (the path of a note is not for the room); a link to a heading only is the heading.
fn name_of(target: &str) -> String {
    let target = crate::markdown::wiki_split(target).0;
    let (page, heading) = target.split_once('#').unwrap_or((target, ""));
    let page = page.rsplit(['/', '\\']).next().unwrap_or("").trim();
    if page.is_empty() {
        heading.trim().to_string()
    } else {
        page.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the preview and the timeline draw of a text.
    fn html(text: &str) -> String {
        convert(text).unwrap_or_else(|| panic!("{text:?} has nothing to send")).shown_html()
    }

    // spec: NBX-015
    #[test]
    fn nbx_015_the_html_of_a_link_in_a_table_row_shows_the_bar() {
        let h = html("| a |\n|---|\n| [A1\\|22](https://netbox.example.test/1/) |\n");
        assert!(h.contains(">A1|22</a>"), "{h}");
    }

    // spec: CHAT-503
    #[test]
    fn chat_503_markdown_becomes_body_and_html_and_a_plain_message_has_no_html() {
        let c = convert("Hello **world**, see https://example.org/a.").unwrap();
        assert_eq!(c.body, "Hello **world**, see https://example.org/a.", "body is the Markdown as typed");
        assert_eq!(c.html.as_deref(), Some("<p>Hello <strong>world</strong>, see <a href=\"https://example.org/a\">https://example.org/a</a>.</p>"));
        // a message with no markup is plain text
        for plain in ["just words", "one paragraph\n\nanother one", "a < b & c > \"d\"", "2 * 3 * 4", "  indented a little  \n", "100 % sure"] {
            let c = convert(plain).unwrap();
            assert_eq!(c.html, None, "{plain:?}");
            assert_eq!(c.body, plain.trim_end(), "{plain:?}");
        }
        // a line break, an escape, an entity or any element is markup
        assert_eq!(html("one\ntwo"), "<p>one<br>two</p>");
        assert_eq!(html("a \\* b"), "<p>a * b</p>");
        assert_eq!(html("fish &amp; chips"), "<p>fish &amp; chips</p>");
        assert_eq!(html("> quoted"), "<blockquote><p>quoted</p></blockquote>");
        // blank: nothing to send
        assert_eq!(convert(""), None);
        assert_eq!(convert("  \n\t\n"), None);
        assert_eq!(convert("%%only a note to myself%%"), None, "what is left after CHAT-505 is nothing");
        // a slash is text: no commands, no /me
        let c = convert("/me waves").unwrap();
        assert_eq!((c.body.as_str(), c.html), ("/me waves", None));
        assert_eq!(convert("/join #room").unwrap().html, None);
        // leading blank lines are not sent, the text inside is kept
        assert_eq!(convert("\n\n  first\n\nsecond\n\n").unwrap().body, "  first\n\nsecond");
        // the plain message in the preview is its text
        assert_eq!(convert("a < b\nc").unwrap().html.as_deref(), Some("<p>a &lt; b<br>c</p>"));
        assert_eq!(convert("one\n\ntwo <x>").unwrap().shown_html(), "<p>one</p><p>two &lt;x&gt;</p>");
        assert_eq!(Converted { body: "x <y>".into(), html: None }.shown_html(), "<p>x &lt;y&gt;</p>");
    }

    // spec: CHAT-503
    #[test]
    fn chat_503_raw_html_in_the_text_is_escaped_not_passed() {
        assert_eq!(html("a <b>x</b> <script>alert(1)</script>"), "<p>a &lt;b&gt;x&lt;/b&gt; &lt;script&gt;alert(1)&lt;/script&gt;</p>");
        assert_eq!(html("<div onclick=\"x()\">\nhi\n</div>"), "<p>&lt;div onclick=&quot;x()&quot;&gt;<br>hi<br>&lt;/div&gt;</p>");
        assert_eq!(html("<img src=x onerror=alert(1)>"), "<p>&lt;img src=x onerror=alert(1)&gt;</p>");
        assert_eq!(html("`<b>`"), "<p><code>&lt;b&gt;</code></p>");
        // the body keeps what was typed
        assert_eq!(convert("<b>x</b>").unwrap().body, "<b>x</b>");
    }

    // spec: CHAT-504
    #[test]
    fn chat_504_every_tag_and_attribute_of_the_output_is_in_the_matrix_subset() {
        let corpus = [
            "# One\n## Two\n### Three\n#### Four\n##### Five\n###### Six",
            "**b** *i* ~~s~~ `c` [a](https://example.org) <https://example.org> <me@example.org>",
            "> quote\n> > nested\n\n---\n\n***\n",
            "- a\n- b\n  - c\n\n1. x\n2. y\n\n7. start\n8. more\n",
            "```rust\nfn main() {}\n```\n\n    indented code\n\n~~~\nplain fence\n~~~",
            "| a | b |\n|---|:-:|\n| 1 | **2** |\n| 3 | [x](https://e.org) |",
            "| only | header |\n|---|---|",
            "![alt text](https://example.org/p.png) ![](https://example.org/q.png) ![x](data:image/png;base64,AAAA)",
            "<script>alert(1)</script> <iframe src=x></iframe> <a href=\"javascript:alert(1)\">x</a> <style>*{}</style>",
            "[x](javascript:alert(1)) [y](data:text/html,<b>) [z](file:///etc/passwd) [w](shale://x) [v](obsidian://open) [u](JaVaScRiPt:1) [t](vbscript:1)",
            "[ok](HTTPS://EXAMPLE.ORG) [m](mailto:a@b.c) [f](ftp://h/f) [g](magnet:?xt=urn:btih:1) [rel](foo/bar) [empty]() [sp](https://a b)",
            "[x](https://e.org \"title\") [y](<https://e.org/a b>) [\" onmouseover=\"x](https://e.org/\" onclick=\"y)",
            "line one\nline two  \nline three\\\nline four",
            "&lt;script&gt; &amp; &#60;b&#62; \\<b\\>",
            "```js onclick=\"x\"\ncode\n```\n```\"><script>\nx\n```\n```c++\nx\n```\n```a b c\nx\n```",
            "<details><summary>x</summary>y</details>\n\n<span style=\"color:red\">z</span>\n\n<font color=red>q</font>",
            "$x_1 + y_2$ $$\\frac{a}{b}$$ ==mark== [^1] ^id #tag\n\n[^1]: note",
            "- [ ] open\n- [x] done",
            "---\ntitle: x\nstyle: y\n---\n\ntext",
            "* a\n\n  para in item\n\n* b",
            "http://x.org/path?q=1&r=\"2\" https://x.org/<b> (https://x.org/a_(b)) https://x.org/a), https://",
            "\u{0}\u{7}ctrl \u{202e}bidi\u{202c} \u{feff}",
        ];
        for text in corpus {
            if let Some(c) = convert(text) {
                if let Some(h) = &c.html {
                    check_subset(h, text);
                }
                check_subset(&c.shown_html(), text);
            }
        }
        // a few outputs, exactly
        assert_eq!(html("| a | b |\n|---|:-:|\n| 1 | 2 |"), "<table><thead><tr><th>a</th><th>b</th></tr></thead><tbody><tr><td>1</td><td>2</td></tr></tbody></table>");
        assert_eq!(html("7. a\n8. b"), "<ol start=\"7\"><li>a</li><li>b</li></ol>");
        assert_eq!(html("1. a"), "<ol><li>a</li></ol>");
        assert_eq!(html("- a\n- b"), "<ul><li>a</li><li>b</li></ul>");
        assert_eq!(html("---"), "<hr>");
        assert_eq!(html("![alt](https://e.org/p.png)"), "<p><a href=\"https://e.org/p.png\">alt</a></p>", "no img: a picture is its link");
        assert_eq!(html("![x](javascript:1)"), "<p>x</p>");
        assert_eq!(html("[a](https://e.org \"t\")"), "<p><a href=\"https://e.org\">a</a></p>", "no title attribute");
        assert_eq!(html("<me@example.org>"), "<p><a href=\"mailto:me@example.org\">me@example.org</a></p>");
    }

    /// Every `<` of an output starts a tag of the subset, with only the attributes the subset names, and a link's
    /// address has an allowed scheme.
    fn check_subset(html: &str, input: &str) {
        const TAGS: [&str; 28] = ["h1", "h2", "h3", "h4", "h5", "h6", "p", "blockquote", "ul", "ol", "li", "pre", "code", "b", "strong", "i", "em", "del", "s", "a", "br", "hr", "table", "thead", "tbody", "tr", "th", "td"];
        let mut rest = html;
        while let Some(i) = rest.find('<') {
            let tag = &rest[i + 1..];
            let end = tag.find('>').unwrap_or_else(|| panic!("an open tag in {html:?} (from {input:?})"));
            let inner = &tag[..end];
            assert!(!inner.contains('<'), "a < inside a tag: {html:?} (from {input:?})");
            let (closing, inner) = match inner.strip_prefix('/') {
                Some(c) => (true, c),
                None => (false, inner),
            };
            let name_end = inner.find(' ').unwrap_or(inner.len());
            let (name, attrs) = (&inner[..name_end], inner[name_end..].trim());
            assert!(TAGS.contains(&name), "tag <{name}> is not in the subset: {html:?} (from {input:?})");
            assert!(!closing || attrs.is_empty(), "attributes on a closing tag: {html:?}");
            if !attrs.is_empty() {
                let (key, value) = attrs.split_once("=\"").unwrap_or_else(|| panic!("odd attribute {attrs:?} in {html:?}"));
                let value = value.strip_suffix('"').unwrap_or_else(|| panic!("odd attribute {attrs:?} in {html:?}"));
                assert!(!value.contains('"') && !value.contains('<') && !value.contains('>'), "unescaped value {value:?} in {html:?}");
                match (name, key) {
                    ("a", "href") => {
                        let scheme = value.split(':').next().unwrap().to_ascii_lowercase();
                        assert!(SCHEMES.contains(&scheme.as_str()), "scheme of {value:?} in {html:?} (from {input:?})");
                    }
                    ("ol", "start") => assert!(value.parse::<u64>().is_ok(), "{value:?}"),
                    ("code", "class") => {
                        let lang = value.strip_prefix("language-").unwrap_or_else(|| panic!("class {value:?}"));
                        assert!(!lang.is_empty() && lang.chars().all(|c| c.is_ascii_alphanumeric() || "-+#_.".contains(c)), "language {lang:?}");
                    }
                    _ => panic!("attribute {key} on <{name}> is not in the subset: {html:?} (from {input:?})"),
                }
            }
            rest = &tag[end + 1..];
        }
        // no entity that is no entity of ours
        for part in html.split('&').skip(1) {
            assert!(["amp;", "lt;", "gt;", "quot;"].iter().any(|e| part.starts_with(e)), "a bare & in {html:?} (from {input:?})");
        }
    }

    // spec: CHAT-504
    #[test]
    fn chat_504_a_link_with_another_scheme_is_text_not_a_link() {
        for scheme in ["javascript:alert(1)", "data:text/html,x", "file:///etc/passwd", "shale://note", "obsidian://open?vault=x", "vbscript:x", "JaVaScRiPt:x", "tel:123", "relative/path", "#anchor", "//host/x"] {
            let h = html(&format!("[the text]({scheme})"));
            assert_eq!(h, "<p>the text</p>", "{scheme}");
        }
        for ok in ["https://e.org/a", "http://e.org", "mailto:a@b.c", "ftp://e.org/f", "magnet:?xt=urn:btih:abc", "HTTPS://E.ORG"] {
            assert!(html(&format!("[t]({ok})")).starts_with(&format!("<p><a href=\"{ok}\">t</a>")), "{ok}");
        }
        // a bare address is a link, its end is not the punctuation after it, code is not linked
        assert_eq!(
            html("see https://e.org/a_b, and (https://e.org/x) or https://e.org/p_(q)."),
            "<p>see <a href=\"https://e.org/a_b\">https://e.org/a_b</a>, and (<a href=\"https://e.org/x\">https://e.org/x</a>) or <a href=\"https://e.org/p_(q)\">https://e.org/p_(q)</a>.</p>"
        );
        assert_eq!(html("`https://e.org`"), "<p><code>https://e.org</code></p>");
        assert_eq!(html("[https://e.org/x](https://e.org/y)"), "<p><a href=\"https://e.org/y\">https://e.org/x</a></p>", "no link inside a link");
        assert_eq!(html("javascript:alert(1) shale://x file:///x"), "<p>javascript:alert(1) shale://x file:///x</p>");
        assert_eq!(html("nothttps://e.org https://"), "<p>nothttps://e.org https://</p>");
    }

    // spec: CHAT-504
    #[test]
    fn chat_504_a_code_block_keeps_its_language_as_a_class() {
        assert_eq!(html("```rust\nlet a = 1 < 2;\n```"), "<pre><code class=\"language-rust\">let a = 1 &lt; 2;\n</code></pre>");
        assert_eq!(html("```c++ extra words\nx\n```"), "<pre><code class=\"language-c++\">x\n</code></pre>");
        assert_eq!(html("```rust,ignore\nx\n```"), "<pre><code class=\"language-rust\">x\n</code></pre>", "cut at the first character that is not allowed");
        assert_eq!(html("```\"><x\ny\n```"), "<pre><code>y\n</code></pre>", "nothing allowed is left: no class");
        assert_eq!(html("```\nplain\n```"), "<pre><code>plain\n</code></pre>");
        assert_eq!(html("    indented"), "<pre><code>indented</code></pre>");
        assert_eq!(html("`inline`"), "<p><code>inline</code></p>");
        // links are not made inside a code block
        assert_eq!(html("```\nhttps://e.org\n```"), "<pre><code>https://e.org\n</code></pre>");
    }

    // spec: CHAT-504
    #[test]
    fn chat_504_hostile_text_never_leaves_the_subset() {
        let alphabet = [
            "<",
            ">",
            "&",
            "\"",
            "'",
            "`",
            "*",
            "_",
            "~",
            "[",
            "]",
            "(",
            ")",
            "!",
            "#",
            "|",
            "-",
            ":",
            "\n",
            " ",
            "\\",
            "http://",
            "https://",
            "javascript:",
            "script",
            "a",
            "1",
            "=",
            "/",
            "%%",
            "[[",
            "]]",
            "![[",
            "> [!x] ",
            "```",
            "    ",
            "- ",
            "1. ",
            "&lt;",
            "&#x3c;",
        ];
        // a fixed pseudo-random walk (no crate, no clock): the same texts on every run
        let mut seed: u64 = 0x2545_f491_4f6c_dd1d;
        let mut next = move |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        for _ in 0..3000 {
            let text: String = (0..1 + next(40)).map(|_| alphabet[next(alphabet.len())]).collect();
            if let Some(c) = convert(&text) {
                if let Some(h) = &c.html {
                    check_subset(h, &text);
                }
            }
        }
    }

    // spec: CHAT-505
    #[test]
    fn chat_505_callouts_wikilinks_embeds_math_and_comments_do_not_leave_as_shale_syntax() {
        let cases: [(&str, &str); 23] = [
            // callouts
            ("> [!note] Title\n> text", "> **Note: Title**\n> text"),
            ("> [!WARNING]\n> careful", "> **Warning**\n> careful"),
            (">[!tip]- Folded title", "> **Tip: Folded title**"),
            ("> > [!bug]+ Nested", "> > **Bug: Nested**"),
            ("> [!note]", "> **Note**"),
            ("not > [!note] a callout", "not > [!note] a callout"),
            // links
            ("see [[Meeting notes]] now", "see Meeting notes now"),
            ("see [[Meeting notes|the meeting]] now", "see the meeting now"),
            ("see [[Private/Salary/Plan 2026]]", "see Plan 2026"),
            ("[[Note#Heading]] and [[#Only heading]]", "Note and Only heading"),
            ("[[folder\\Win note.md]]", "Win note.md"),
            ("a [[x|]] b", "a x b"),
            // embeds: the name, never the content
            ("![[Secret note]]", "Secret note"),
            ("![[Private/pic.png|300]]", "pic.png"),
            ("before ![[a]] and [[b]] after", "before a and b after"),
            // comments are dropped
            ("keep %%drop this%% keep", "keep  keep"),
            ("a\n%%\nmultiline\nnote\n%%\nb", "a\n\nb"),
            // what stays
            ("$x_1 + y_2$ and $$\\frac{a}{b}$$", "$x_1 + y_2$ and $$\\frac{a}{b}$$"),
            ("==highlight== #tag ^block-id", "==highlight== #tag ^block-id"),
            ("- [ ] open\n- [x] done", "- [ ] open\n- [x] done"),
            // code is left as typed
            ("`[[x]]` and `%%y%%` and [[z]]", "`[[x]]` and `%%y%%` and z"),
            ("```\n[[x]]\n> [!note] t\n%%c%%\n```\n[[y]]", "```\n[[x]]\n> [!note] t\n%%c%%\n```\ny"),
            ("---\ntitle: [[x]]\n---\ntext", "---\ntitle: x\n---\ntext"),
        ];
        for (input, want) in cases {
            assert_eq!(shale_only(input).as_deref(), Some(want), "{input:?}");
        }
        // an opener that nothing closes is a doubt, not text (CHAT-570): nothing is sent
        assert_eq!(shale_only("an unclosed %% comment"), None);
        // body and HTML agree: the callout is a quote with its title in bold, in both
        let c = convert("> [!note] Title\n> text").unwrap();
        assert_eq!(c.body, "> **Note: Title**\n> text");
        assert_eq!(c.html.as_deref(), Some("<blockquote><p><strong>Note: Title</strong><br>text</p></blockquote>"));
        // math is the text typed, in both
        let c = convert("$a + b$").unwrap();
        assert_eq!((c.body.as_str(), c.html), ("$a + b$", None));
        // front matter is no front matter: a rule and a heading
        assert!(html("---\ntitle: x\n---\ntext").contains("<hr>"));
        // a comment is gone from the HTML as well
        assert_eq!(html("**a** %%secret%%"), "<p><strong>a</strong></p>");
        assert!(!convert("**a** %%secret%%").unwrap().body.contains("secret"));
    }

    // spec: CHAT-505
    #[test]
    fn chat_505_an_embed_is_its_name_and_never_the_embedded_text() {
        let c = convert("look: ![[Salary 2026]] and ![[Private/diagram.png]]").unwrap();
        assert_eq!(c.body, "look: Salary 2026 and diagram.png");
        assert_eq!(c.html, None, "an embed makes no link, no image and no markup");
        // no path, no folder and no marker reaches either side
        let c = convert("[[Private/Salary/Plan]] ![[Private/Salary/Plan]]\n> [!secret] Hidden").unwrap();
        for side in [c.body.as_str(), c.html.as_deref().unwrap()] {
            assert!(!side.contains("Private") && !side.contains("Salary/") && !side.contains("[!") && !side.contains("[["), "{side}");
        }
    }

    /// A text that must not leak: the word SECRET is in no side of what is sent or shown.
    fn gone(text: &str) -> Converted {
        let c = convert(text).unwrap_or_else(|| panic!("{text:?} has something to send"));
        for side in [c.body.as_str(), c.shown_html().as_str(), c.html.as_deref().unwrap_or("")] {
            assert!(!side.contains("SECRET"), "{text:?}: {side:?}");
        }
        c
    }

    // spec: CHAT-505, CHAT-570
    #[test]
    fn chat_505_a_comment_of_either_kind_is_in_neither_the_body_nor_the_html() {
        assert_eq!(gone("a <!-- SECRET --> b").body, "a  b");
        assert_eq!(gone("a\n<!--\nSECRET\nmore\n-->\nb").body, "a\n\nb");
        assert_eq!(gone("**a** <!-- SECRET -->").shown_html(), "<p><strong>a</strong></p>");
        assert_eq!(gone("x %%SECRET%% y <!-- SECRET --> z").body, "x  y  z");
        // the markers of the program are comments in a message, and so is a person's word that starts like one
        for marker in ["<!-- shale-list -->", "<!-- shale: bibliography -->", "<!-- dataflow:begin x -->", "<!-- shale SECRET -->", "<!-- shale-list SECRETless -->"] {
            assert_eq!(gone(&format!("a\n{marker}\nb")).body, "a\n\nb", "{marker}");
        }
        // a version of the person's is theirs, and a message that is only that has nothing to send
        assert_eq!(gone("a\n<!-- shale: mine -->\nSECRET\n<!-- /shale: mine -->\nb").body, "a\nb");
        assert_eq!(convert("<!-- shale: mine -->\nSECRET\n<!-- /shale: mine -->"), None);
        // a message that looks like a note's front matter is read from its first line
        assert_eq!(gone("---\n%%SECRET%%\n---\ntext").body, "---\n\n---\ntext");
        assert_eq!(gone("---\nexcalidraw-plugin: parsed\n%%SECRET%%\n---\ntext").body, "---\nexcalidraw-plugin: parsed\n\n---\ntext");
        // code keeps its signs
        assert_eq!(html("`%%` and `<!-- x -->`"), "<p><code>%%</code> and <code>&lt;!-- x --&gt;</code></p>");
        assert_eq!(convert("```\n%% x\n<!-- y\n```").unwrap().body, "```\n%% x\n<!-- y\n```");
    }

    // spec: CHAT-505, CHAT-570, #1480
    #[test]
    fn chat_570_a_text_in_doubt_is_not_converted_by_any_path() {
        for text in ["50 %% x\n%%SECRET%%", "a %% SECRET", "b <!-- SECRET", "<!-- a <!-- b --> SECRET -->", "<!%%x%%-- SECRET -->", "<!-- shale: mine -->\nSECRET", "`p\n`q %% SECRET` s `t`"] {
            assert_eq!(convert(text), None, "{text:?}");
            assert_eq!(shale_only(text), None, "{text:?}");
            assert!(link_spans(&format!("{text} [[A.txt]]")).is_empty(), "{text:?}: a text in doubt offers no file");
        }
    }

    // spec: CHAT-570, #1485
    #[test]
    fn chat_570_a_percent_comment_that_holds_an_opener_nothing_closes_is_not_converted_by_any_path_and_a_lone_arrow_is_text() {
        for text in ["%% a <!-- b %% SECRET -->", "ok\n%% a\n<!-- b\n%% SECRET -->"] {
            assert_eq!(convert(text), None, "{text:?}");
            assert_eq!(shale_only(text), None, "{text:?}");
            assert!(link_spans(&format!("{text} [[A.txt]]")).is_empty(), "{text:?}: a text in doubt offers no file");
        }
        // a lone end is prose, sent as typed
        assert_eq!(convert("a --> b").unwrap().body, "a --> b");
        // a closed comment inside a `%%` comment is fine
        assert_eq!(convert("ok %% x <!-- y --> z %%").unwrap().body, "ok");
    }

    // spec: CHAT-524, CHAT-570
    #[test]
    fn chat_524_a_link_in_a_comment_or_reaching_into_one_is_no_link_and_a_live_link_keeps_its_range() {
        let spans = |t: &str| link_spans(t).into_iter().map(|s| (s.target, s.embed)).collect::<Vec<_>>();
        assert!(spans("%%[[A.txt]]%%").is_empty());
        assert!(spans("<!-- [[A.txt]] -->").is_empty());
        assert!(spans("<!--\n![[A.txt]]\n-->").is_empty());
        assert!(spans("[[A %%x%% .txt]]").is_empty(), "a link that holds a comment is none");
        assert!(spans("[[A.txt]]%%").is_empty(), "a text in doubt has no link");
        assert_eq!(spans("<!-- x --> [[A.txt]] %%y%% ![[B.txt]]"), [("A.txt".to_string(), false), ("B.txt".to_string(), true)]);
        // the range is in bytes of the typed text, with comments and multi-byte characters before it
        let text = "é日 <!-- ö --> %%ü%% see ![[Plan.pdf|x]] and [[Other]]";
        let found = link_spans(text);
        assert_eq!(found.len(), 2);
        assert_eq!(&text[found[0].range.clone()], "![[Plan.pdf|x]]");
        assert_eq!(&text[found[1].range.clone()], "[[Other]]");
        // code is no link, as before
        assert!(spans("`[[A.txt]]` and\n```\n[[B.txt]]\n```").is_empty());
    }
}
