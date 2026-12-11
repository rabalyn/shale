//! The inline part of DokuWiki syntax to Markdown (IMP-092, IMP-093, IMP-094, IMP-096): emphasis, monospace, links of every kind,
//! images and files, footnotes and the plugin markup that can stand in a line. Links and images are lifted out of the line first
//! (so a `//` in an address is no italics and a `_` in a name no emphasis), the rest is converted, then they are put back.
//!
//! The add-on never writes a wiki link or an embed of the vault (EXT-147): a link to a page or a media file is a **reference** that
//! the host turns into a link once it has chosen the names: `{{note:<path>[#section][|label]}}`, `{{file:<media id>[|label]}}`
//! and `!{{file:<media id>[|width[|label]]}}` (an image is embedded, any other file becomes a link). The path of a note is relative
//! to the import folder, without `.md`; an empty path is the note itself (`{{note:#section}}`).

use super::names::{self, Names};
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

/// What a note of the import is called by a reference: its path below the import folder, no `.md`.
pub type PagePaths = HashMap<String, String>;

/// What the converter found that the person should know about (IMP-097).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Finding {
    /// markup of a plugin (or anything else) that is not known: it stays in the note as text
    Unknown(String),
    /// something that has no clean Markdown form and was written as well as it goes
    Lossy(String),
    /// a link or an image whose target is not in the source
    Broken(String),
}

/// What a page needs to know about the rest of the wiki.
pub struct Cx<'a> {
    /// the id of the page
    pub id: &'a str,
    pub names: &'a Names,
    pub pages: &'a PagePaths,
    /// the ids of the media files of the source (`ns:name.png`)
    pub media: &'a HashSet<String>,
    pub interwiki: &'a HashMap<String, String>,
}

/// The state of one page's conversion.
pub struct Inline<'a> {
    pub cx: &'a Cx<'a>,
    pub findings: Vec<Finding>,
    pub tags: Vec<String>,
    pub footnotes: Vec<String>,
    /// findings that are written once per page
    said: Vec<String>,
}

const OPEN: char = '\u{E000}';
const CLOSE: char = '\u{E001}';
/// stands for a forced line break (`\\ `) until the line is done
const FORCED_BREAK: char = '\u{E002}';

fn re(cell: &'static OnceLock<Regex>, pattern: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).expect("a fixed pattern"))
}

/// Tags that DokuWiki or the plugins we map know; every other `<name>` is reported.
const KNOWN_TAGS: &[&str] = &["code", "file", "nowiki", "php", "html", "del", "sub", "sup", "wrap", "note", "block", "div", "mermaid", "tag", "br", "u", "b", "i", "em", "strong", "span", "details", "summary"];

impl<'a> Inline<'a> {
    pub fn new(cx: &'a Cx<'a>) -> Self {
        Inline { cx, findings: Vec::new(), tags: Vec::new(), footnotes: Vec::new(), said: Vec::new() }
    }

    pub fn finding_once(&mut self, f: Finding) {
        let key = format!("{f:?}");
        if !self.said.contains(&key) {
            self.said.push(key);
            self.findings.push(f);
        }
    }

    /// One line of text as Markdown. `table`: the line is a cell, so a `|` is escaped.
    pub fn line(&mut self, raw: &str, table: bool) -> String {
        let mut stash: Vec<String> = Vec::new();
        let mut text: String = raw.chars().filter(|c| !matches!(*c, OPEN | CLOSE | FORCED_BREAK)).collect();
        // footnotes first: their text is converted on its own, as a line
        text = self.lift_footnotes(&text, &mut stash);
        // literal text: %%…%% and <nowiki>…</nowiki>
        text = lift(&text, "%%", "%%", &mut stash, code_or_escape);
        text = lift_tag(&text, "nowiki", &mut stash, code_or_escape);
        // monospace: ''…'' → `…`
        text = lift(&text, "''", "''", &mut stash, code_span);
        // `<code>x</code>` and `<file>x</file>` inside a line, `<html>`, `<php>`
        for t in ["code", "file", "php", "html"] {
            text = lift_tag(&text, t, &mut stash, code_span);
        }
        text = self.lift_images_and_links(&text, &mut stash);
        text = self.drop_macros(&text);
        // bare addresses
        text = lift_urls(&text, &mut stash);
        // forced line breaks: two backslashes and a space (or the end of the line)
        text = text.replace("\\\\ ", "\u{E002}").replace("\\\\", "\u{E002}");
        // the markup that stays text: <del>, <sub>, <sup> and underline
        text = text.replace("<del>", "~~").replace("</del>", "~~");
        if self.convert_underline(&mut text) {
            self.finding_once(Finding::Lossy("underlined text (`__x__`) is written as `<u>x</u>`, which Markdown has no syntax for".into()));
        }
        static WRAP: OnceLock<Regex> = OnceLock::new();
        let wrap = re(&WRAP, r"(?i)</?(?:wrap|block|div|box)\b[^>]*>");
        if wrap.is_match(&text) {
            text = wrap.replace_all(&text, "").into_owned();
            self.finding_once(Finding::Lossy("inline `<wrap …>` formatting (highlight, emphasis, size) is dropped, its text stays".into()));
        }
        self.report_unknown_tags(&text);
        text = escape_plain(&text);
        text = italics(&text);
        // put the lifted pieces back (a footnote may hold a link)
        let mut out = restore(&text, &stash);
        if table {
            out = out.replace('|', "\\|");
        }
        out.replace(FORCED_BREAK, "\\\n")
    }

    /// `__x__` → `<u>x</u>`; true when something was changed.
    fn convert_underline(&mut self, text: &mut String) -> bool {
        static U: OnceLock<Regex> = OnceLock::new();
        let r = re(&U, r"__([^\s_](?:[^\n_]*[^\s_])?)__");
        if r.is_match(text) {
            *text = r.replace_all(text, "<u>$1</u>").into_owned();
            true
        } else {
            false
        }
    }

    fn report_unknown_tags(&mut self, text: &str) {
        static TAG: OnceLock<Regex> = OnceLock::new();
        let mut unknown = Vec::new();
        for c in re(&TAG, r"</?([A-Za-z][A-Za-z0-9]*)").captures_iter(text) {
            let name = c[1].to_ascii_lowercase();
            if !KNOWN_TAGS.contains(&name.as_str()) && !unknown.contains(&name) {
                unknown.push(name);
            }
        }
        for name in unknown {
            self.finding_once(Finding::Unknown(format!("<{name}> markup (a plugin?) is kept as it is")));
        }
    }

    // ------------------------------------------------------------ links and images

    fn lift_images_and_links(&mut self, text: &str, stash: &mut Vec<String>) -> String {
        // `{{…}}` (an image, a file or a plugin call) and `[[…]]` (a link, whose label may be an image)
        let mut out = String::new();
        let mut rest = text;
        while let Some(at) = first_of(rest, &["{{", "[["]) {
            out.push_str(&rest[..at]);
            let open = &rest[at..at + 2];
            let close = if open == "{{" { "}}" } else { "]]" };
            let Some(end) = rest[at + 2..].find(close) else {
                out.push_str(open);
                rest = &rest[at + 2..];
                continue;
            };
            let inner = rest[at + 2..at + 2 + end].to_string();
            let piece = if open == "{{" { self.media(&inner) } else { self.link(&inner) };
            out.push_str(&hold(stash, piece));
            rest = &rest[at + 2 + end + 2..];
        }
        out.push_str(rest);
        out
    }

    /// `{{ns:img.png?200x100&nolink|caption}}` and `{{plugin>…}}`.
    fn media(&mut self, inner: &str) -> String {
        // a plugin or the include/tag syntax: `{{tag>a b}}`, `{{page>id}}`
        if let Some((name, arg)) = inner.split_once('>') {
            if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphabetic()) {
                return self.plugin_call(name, arg, inner);
            }
        }
        let aligned = inner.starts_with(' ') || inner.ends_with(' ');
        let inner = inner.trim();
        let (target, caption) = match inner.split_once('|') {
            Some((t, c)) => (t.trim(), c.trim()),
            None => (inner, ""),
        };
        let (target, params) = target.split_once('?').unwrap_or((target, ""));
        if aligned {
            self.finding_once(Finding::Lossy("the alignment of images (spaces inside `{{ }}`) is not kept".into()));
        }
        if !caption.is_empty() {
            self.finding_once(Finding::Lossy("the captions of images are not kept".into()));
        }
        if target.starts_with("http://") || target.starts_with("https://") {
            return format!("![]({})", encode_url(target));
        }
        let width = size_of(params);
        let id = names::resolve_id(self.cx.id, &self.cx.names.clean_id(target));
        match id.as_deref().filter(|i| self.cx.media.contains(*i)) {
            // the host embeds an image and writes any other file as a link with the caption (or the file's name)
            Some(id) => format!("!{{{{file:{id}|{}|{}}}}}", width.map(|w| w.to_string()).unwrap_or_default(), reference_label(caption)),
            None => {
                self.findings.push(Finding::Broken(format!("the media file `{target}` is not in the source")));
                escape_label(target.rsplit(':').next().unwrap_or(target))
            }
        }
    }

    /// `[[target|label]]`.
    fn link(&mut self, inner: &str) -> String {
        let (target, label) = match inner.split_once('|') {
            Some((t, l)) => (t.trim(), Some(l.trim())),
            None => (inner.trim(), None),
        };
        // an image as the label: the image and then the link
        let (image, label) = match label {
            Some(l) if l.starts_with("{{") => {
                let img = self.media(l.trim_start_matches("{{").trim_end_matches("}}"));
                self.finding_once(Finding::Lossy("an image that is a link is written as the image followed by the link".into()));
                (Some(img), None)
            }
            other => (None, other),
        };
        let link = self.link_to(target, label);
        match image {
            Some(img) => format!("{img} {link}"),
            None => link,
        }
    }

    fn link_to(&mut self, target: &str, label: Option<&str>) -> String {
        let text = |t: &str| label.filter(|l| !l.is_empty()).map_or_else(|| t.to_string(), String::from);
        if target.starts_with("http://") || target.starts_with("https://") || target.starts_with("ftp://") {
            return format!("[{}]({})", escape_label(&text(target)), encode_url(target));
        }
        if target.starts_with("\\\\") {
            self.finding_once(Finding::Lossy("links to Windows shares (`[[\\\\server\\share]]`) are kept as text".into()));
            return escape_label(&text(target));
        }
        if target.contains('@') && !target.contains(|c: char| c.is_whitespace() || matches!(c, ':' | '>' | '#' | '/')) {
            return format!("[{}](mailto:{target})", escape_label(&text(target)));
        }
        if let Some(rest) = target.strip_prefix('#') {
            return format!("{{{{note:#{}{}}}}}", rest.replace(['|', '{', '}'], " "), label.filter(|l| !l.is_empty()).map(|l| format!("|{}", reference_label(l))).unwrap_or_default());
        }
        // interwiki: `wp>Foo`
        if let Some((key, name)) = target.split_once('>') {
            if !key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_') {
                return match self.cx.interwiki.get(&key.to_lowercase()) {
                    Some(url) => {
                        let enc = encode_component(name);
                        let full = if url.contains("{NAME}") || url.contains("{URL}") || url.contains("{RAW}") { url.replace("{NAME}", &enc).replace("{URL}", &enc).replace("{RAW}", name) } else { format!("{url}{enc}") };
                        format!("[{}]({})", escape_label(&text(name)), encode_url(&full))
                    }
                    None => {
                        self.finding_once(Finding::Unknown(format!("the interwiki shortcut `{key}>` is not in conf/interwiki.conf: its links are kept as text")));
                        escape_label(&text(target))
                    }
                };
            }
        }
        // an internal link: a page or a media file, with an optional section
        let (page, section) = match target.split_once('#') {
            Some((p, s)) => (p, Some(s)),
            None => (target, None),
        };
        let cleaned = self.cx.names.clean_id(page);
        let Some(mut id) = names::resolve_id(self.cx.id, &cleaned) else {
            self.findings.push(Finding::Broken(format!("the link `{target}` climbs above the root of the wiki")));
            return escape_label(&text(target));
        };
        if id.ends_with(':') {
            // a namespace: its start page
            let ns = id.trim_end_matches(':').to_string();
            let start = self.cx.names.start.clone();
            let last = ns.rsplit(':').next().unwrap_or("").to_string();
            let candidates = if ns.is_empty() { vec![start] } else { vec![format!("{ns}:{start}"), format!("{ns}:{last}")] };
            id = candidates.iter().find(|c| self.cx.pages.contains_key(*c)).cloned().unwrap_or_else(|| candidates[0].clone());
        }
        if self.cx.media.contains(&id) {
            return format!("{{{{file:{id}|{}}}}}", label.filter(|l| !l.is_empty()).map(reference_label).unwrap_or_default());
        }
        let sec = section.filter(|s| !s.is_empty()).map(|s| format!("#{}", s.replace(['|', '[', ']', '{', '}'], " "))).unwrap_or_default();
        let label_part = label.filter(|l| !l.is_empty()).map(|l| format!("|{}", reference_label(l))).unwrap_or_default();
        match self.cx.pages.get(&id) {
            Some(path) => format!("{{{{note:{path}{sec}{label_part}}}}}"),
            None => {
                // nothing to link to: the label (or the name) as text; the report lists the broken link
                self.findings.push(Finding::Broken(format!("the page `{id}` (link `{target}`) is not in the source")));
                escape_label(&text(&names::file_name(id.rsplit(':').next().unwrap_or(&id))))
            }
        }
    }

    // ------------------------------------------------------------ footnotes, macros and plugins

    fn lift_footnotes(&mut self, text: &str, stash: &mut Vec<String>) -> String {
        let mut out = String::new();
        let mut rest = text;
        while let Some(at) = rest.find("((") {
            let Some(len) = rest[at + 2..].find("))") else { break };
            out.push_str(&rest[..at]);
            let note = rest[at + 2..at + 2 + len].trim().to_string();
            let converted = self.line(&note, false);
            self.footnotes.push(converted);
            out.push_str(&hold(stash, format!("[^{}]", self.footnotes.len())));
            rest = &rest[at + 2 + len + 2..];
        }
        out.push_str(rest);
        out
    }

    /// `~~NOTOC~~` and the other macros between `~~`: dropped, and reported when they mean something.
    fn drop_macros(&mut self, text: &str) -> String {
        static MACRO: OnceLock<Regex> = OnceLock::new();
        let r = re(&MACRO, r"~~([A-Za-z_:]+)~~");
        let mut out = String::new();
        let mut last = 0;
        for c in r.captures_iter(text) {
            let m = c.get(0).expect("whole match");
            out.push_str(&text[last..m.start()]);
            last = m.end();
            match &c[1] {
                "NOTOC" => self.finding_once(Finding::Lossy("`~~NOTOC~~` has no Markdown form and is dropped".into())),
                "NOCACHE" => {}
                other => self.finding_once(Finding::Unknown(format!("`~~{other}~~` (a macro of DokuWiki or a plugin) is dropped"))),
            }
        }
        out.push_str(&text[last..]);
        out
    }

    /// `{{name>argument}}`: the plugins whose syntax we map, and a report of every other.
    fn plugin_call(&mut self, name: &str, arg: &str, whole: &str) -> String {
        match name.to_ascii_lowercase().as_str() {
            "tag" => {
                for t in split_words(arg) {
                    let t = t.to_string();
                    if !self.tags.contains(&t) {
                        self.tags.push(t);
                    }
                }
                String::new()
            }
            "page" | "section" | "include" | "nspage" => {
                let id_part = arg.split('&').next().unwrap_or("").trim();
                let (page, _) = id_part.split_once('#').unwrap_or((id_part, ""));
                let cleaned = self.cx.names.clean_id(page);
                match names::resolve_id(self.cx.id, &cleaned).and_then(|i| self.cx.pages.get(&i).cloned()) {
                    Some(path) => format!("!{{{{note:{path}}}}}"),
                    None => {
                        self.findings.push(Finding::Broken(format!("the page `{page}` that `{{{{{name}>…}}}}` includes is not in the source")));
                        format!("`{{{{{}}}}}`", whole.replace('`', "'"))
                    }
                }
            }
            other => {
                self.finding_once(Finding::Unknown(format!("`{{{{{other}>…}}}}` (a plugin) is kept as text")));
                format!("`{{{{{}}}}}`", whole.replace('`', "'"))
            }
        }
    }
}

// ---------------------------------------------------------------- pieces

fn size_of(params: &str) -> Option<u32> {
    static SIZE: OnceLock<Regex> = OnceLock::new();
    re(&SIZE, r"^(\d{1,5})(?:x\d{1,5})?$").captures(params.split('&').next().unwrap_or("")).and_then(|c| c[1].parse().ok()).filter(|w| *w > 0)
}

/// A label inside a reference: no bar, brace or bracket in it (they end a reference or a link early), blanks instead; the host cleans it
/// again (EXT-116).
fn reference_label(s: &str) -> String {
    s.replace(['|', '{', '}', '[', ']'], " ")
}

/// A label inside `[ ]`: the characters that end it are escaped.
fn escape_label(s: &str) -> String {
    s.replace('\\', "\\\\").replace('[', "\\[").replace(']', "\\]").replace('|', "\\|")
}

/// An address for `( )`: spaces and brackets are encoded.
fn encode_url(u: &str) -> String {
    u.replace(' ', "%20").replace('(', "%28").replace(')', "%29").replace('<', "%3C").replace('>', "%3E")
}

fn encode_component(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~' | b'/' | b':' | b'#') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn first_of(s: &str, pats: &[&str]) -> Option<usize> {
    pats.iter().filter_map(|p| s.find(p)).min()
}

fn hold(stash: &mut Vec<String>, piece: String) -> String {
    stash.push(piece);
    format!("{OPEN}{}{CLOSE}", stash.len() - 1)
}

fn restore(text: &str, stash: &[String]) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(a) = rest.find(OPEN) {
        out.push_str(&rest[..a]);
        let after = &rest[a + OPEN.len_utf8()..];
        let Some(b) = after.find(CLOSE) else {
            rest = after;
            continue;
        };
        if let Some(piece) = after[..b].parse::<usize>().ok().and_then(|n| stash.get(n)) {
            out.push_str(piece);
        }
        rest = &after[b + CLOSE.len_utf8()..];
    }
    out.push_str(rest);
    out
}

/// Cut out `open … close` pieces of `text` and leave a placeholder; `make` writes the piece.
fn lift(text: &str, open: &str, close: &str, stash: &mut Vec<String>, make: impl Fn(&str) -> String) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(a) = rest.find(open) {
        let Some(len) = rest[a + open.len()..].find(close) else { break };
        out.push_str(&rest[..a]);
        let inner = &rest[a + open.len()..a + open.len() + len];
        if inner.is_empty() {
            // `''''` or `%%%%`: nothing between, so it is no pair
            out.push_str(open);
            rest = &rest[a + open.len()..];
            continue;
        }
        out.push_str(&hold(stash, make(inner)));
        rest = &rest[a + open.len() + len + close.len()..];
    }
    out.push_str(rest);
    out
}

/// [`lift`] for `<tag …>…</tag>` (the tag name in any case).
fn lift_tag(text: &str, tag: &str, stash: &mut Vec<String>, make: impl Fn(&str) -> String) -> String {
    let lower = text.to_ascii_lowercase();
    let (open, close) = (format!("<{tag}"), format!("</{tag}>"));
    let mut out = String::new();
    let mut at = 0;
    while let Some(a) = lower[at..].find(&open).map(|p| p + at) {
        let after = a + open.len();
        // `<codex>` is not `<code>`: the name ends at a space or `>`
        if !(lower[after..].starts_with(' ') || lower[after..].starts_with('>')) {
            out.push_str(&text[at..after]);
            at = after;
            continue;
        }
        let Some(gt) = lower[after..].find('>').map(|p| p + after) else { break };
        let Some(end) = lower[gt + 1..].find(&close).map(|p| p + gt + 1) else { break };
        out.push_str(&text[at..a]);
        out.push_str(&hold(stash, make(&text[gt + 1..end])));
        at = end + close.len();
    }
    out.push_str(&text[at..]);
    out
}

fn lift_urls(text: &str, stash: &mut Vec<String>) -> String {
    static URL: OnceLock<Regex> = OnceLock::new();
    let r = re(&URL, "(?:https?|ftp)://[^\\s<>\"'\u{E000}\u{E001}]+");
    let mut out = String::new();
    let mut last = 0;
    for m in r.find_iter(text) {
        out.push_str(&text[last..m.start()]);
        let mut url = m.as_str();
        // the punctuation of the sentence is no part of the address
        while let Some(c) = url.chars().last() {
            if matches!(c, '.' | ',' | ';' | ':' | '!' | '?' | ')' | ']') {
                url = &url[..url.len() - c.len_utf8()];
            } else {
                break;
            }
        }
        out.push_str(&hold(stash, format!("<{}>", url.replace(' ', "%20"))));
        last = m.start() + url.len();
    }
    out.push_str(&text[last..]);
    out
}

/// A code span that can hold a backtick.
fn code_span(s: &str) -> String {
    let longest = s.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat(longest + 1);
    let pad = if s.starts_with('`') || s.ends_with('`') { " " } else { "" };
    format!("{fence}{pad}{s}{pad}{fence}")
}

/// `%%text%%` and `<nowiki>`: shown as it is. Plain text with nothing special in it is written as it is; otherwise as code.
fn code_or_escape(s: &str) -> String {
    if s.chars().any(|c| matches!(c, '*' | '_' | '`' | '[' | ']' | '<' | '>' | '#' | '\\' | '|' | '~' | '/' | '{' | '}' | '\'' | '%')) {
        code_span(s)
    } else {
        s.to_string()
    }
}

/// Characters of plain text that Markdown would read as markup: `*` (but `**` is bold), a `_` at the edge of a word, a backtick and the `\` itself.
fn escape_plain(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let word = |x: Option<&char>| x.is_some_and(|c| c.is_alphanumeric());
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '*' && chars.get(i + 1) == Some(&'*') {
            out.push_str("**");
            i += 2;
            continue;
        }
        match c {
            '*' | '`' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            '_' if !(word(i.checked_sub(1).and_then(|p| chars.get(p))) && word(chars.get(i + 1))) => out.push_str("\\_"),
            c => out.push(c),
        }
        i += 1;
    }
    out
}

/// `//x//` → `*x*`.
fn italics(text: &str) -> String {
    static IT: OnceLock<Regex> = OnceLock::new();
    re(&IT, r"//([^\s/](?:[^\n]*?[^\s/])?)//").replace_all(text, "*$1*").into_owned()
}

/// The words of a `{{tag>…}}` argument: separated by spaces, a word may be quoted.
fn split_words(arg: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = arg.trim();
    while !rest.is_empty() {
        if let Some(q) = rest.strip_prefix('"') {
            let Some(end) = q.find('"') else { break };
            out.push(q[..end].trim());
            rest = q[end + 1..].trim_start();
        } else {
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            out.push(&rest[..end]);
            rest = rest[end..].trim_start();
        }
    }
    out.retain(|w| !w.is_empty());
    out
}
