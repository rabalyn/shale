//! Labels as plain runs (DIO-050 to DIO-055). The add-on reduces a label to text with a look; no markup reaches the host, which lays the text
//! out (EXT-347). No HTML crate and no tree: one pass over the text with a stack of looks, which tolerates broken HTML.
//!
//! - **Not HTML** (`html` is not `1` in the style): the text literally, with `\n` and tab; `\r` and other control characters are dropped.
//! - **HTML** is reduced like this. `<b> <strong>` bold, `<i> <em>` italic, `<u> <ins>` underline, `<s> <strike> <del>` strike-through,
//!   `<code> <tt> <kbd> <samp> <pre>` monospace (`<pre>` keeps its white space), `<font color size face>`, and the CSS of any `style` attribute
//!   (`color`, `font-size` in `px` and `pt`, `font-weight`, `font-style`, `text-decoration`, `font-family` for monospace, `display:none` and
//!   `visibility:hidden` which hide the content). `<br>` is a line break. `<div> <p> <h1>…<h6> <ul> <ol> <table> <tr> <blockquote>` and
//!   similar start and end a line; `<li>` starts a line with a bullet, `<th> <td>` are separated by a tab, `<hr>` is a line of dashes, headings and
//!   `<th>` are bold. `<sup> <sub> <a> <span>` and every tag not named here are dropped and their text is kept; `<img>` is dropped.
//!   `<script>` and `<style>` are dropped with everything inside, and so are comments, `<!…>` and `<?…>`.
//! - **Entities**: `&amp; &lt; &gt; &quot; &apos; &nbsp;` and a few more by name (see [`named_entity`]), and `&#n;` and `&#xh;` for a character that is
//!   not a control character; an unknown or broken one stays as written.
//! - **White space** in HTML is collapsed to one space and dropped at the start and end of a line, as a browser does; `&nbsp;` is kept.
//! - **Broken HTML**: a `<` that starts no tag is text; an end tag closes the nearest open tag of its name and ignores the ones in between
//!   (an end tag with no open tag is dropped); a tag or comment that does not end drops the rest of the label; tags nest to [`Limits::label_depth`],
//!   deeper ones add no look.
//! - **Bounds**: the source of a label is cut to [`Limits::label_source_chars`] characters (HTML pasted from a browser has far more markup than
//!   text) and the resulting text to [`Limits::text_chars`]; the result then says `truncated`.
//! - **Placeholders** (`placeholders="1"` on the wrapper): [`expand_placeholders`] puts the attribute `%name%` names in; an unknown name stays
//!   as written, the value is put in once and not expanded again.

use crate::limits::Limits;
use crate::model::Cell;
use crate::style::{parse_colour, Colour, Style};
use std::borrow::Cow;

/// A piece of text with one look.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    /// Text without control characters other than `\n` and tab.
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    /// The size in the units of the file, when the label or its style names one.
    pub size: Option<f64>,
    /// The colour, when the label or its style names one.
    pub colour: Option<Colour>,
    /// A monospace font.
    pub mono: bool,
}

/// The text of a label.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Label {
    pub runs: Vec<Run>,
    /// The label was longer than the limit and was cut.
    pub truncated: bool,
}

impl Label {
    /// All the text, without the looks.
    pub fn text(&self) -> String {
        self.runs.iter().map(|r| r.text.as_str()).collect()
    }
}

/// The look of a run, before it has text.
#[derive(Clone, Debug, Default, PartialEq)]
struct Look {
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
    size: Option<f64>,
    colour: Option<Colour>,
    mono: bool,
}

impl Look {
    fn is_of(&self, run: &Run) -> bool {
        run.bold == self.bold && run.italic == self.italic && run.underline == self.underline && run.strike == self.strike && run.size == self.size && run.colour == self.colour && run.mono == self.mono
    }

    fn run(&self, text: String) -> Run {
        Run { text, bold: self.bold, italic: self.italic, underline: self.underline, strike: self.strike, size: self.size, colour: self.colour, mono: self.mono }
    }
}

/// The text made so far.
struct Out {
    runs: Vec<Run>,
    chars: usize,
    max: usize,
    truncated: bool,
    /// White space was seen and a space is owed before the next character: the look of the text it was in.
    space: Option<Look>,
}

impl Out {
    fn new(max: usize) -> Out {
        Out { runs: Vec::new(), chars: 0, max, truncated: false, space: None }
    }

    fn last_char(&self) -> Option<char> {
        self.runs.last().and_then(|r| r.text.chars().next_back())
    }

    fn at_line_start(&self) -> bool {
        matches!(self.last_char(), None | Some('\n'))
    }

    /// Appends text up to the limit; what does not fit sets `truncated`.
    fn push_str(&mut self, text: &str, look: &Look) {
        if self.truncated || text.is_empty() {
            return;
        }
        let mut taken = String::new();
        for c in text.chars() {
            if self.chars >= self.max {
                self.truncated = true;
                break;
            }
            taken.push(c);
            self.chars += 1;
        }
        if taken.is_empty() {
            return;
        }
        if let Some(run) = self.runs.last_mut() {
            if look.is_of(run) {
                run.text.push_str(&taken);
                return;
            }
        }
        self.runs.push(look.run(taken));
    }

    fn push_char(&mut self, c: char, look: &Look) {
        let mut buf = [0u8; 4];
        self.push_str(c.encode_utf8(&mut buf), look);
    }

    /// A character that is text: first the space that white space before it owes.
    fn literal(&mut self, c: char, look: &Look) {
        if let Some(space_look) = self.space.take() {
            if !self.at_line_start() {
                self.push_char(' ', &space_look);
            }
        }
        self.push_char(c, look);
    }

    fn newline_if_needed(&mut self, look: &Look) {
        self.space = None;
        if !self.at_line_start() {
            self.push_char('\n', look);
        }
    }

    fn hard_newline(&mut self, look: &Look) {
        self.space = None;
        self.push_char('\n', look);
    }

    /// Takes white space off the end of the text.
    fn trim_end(&mut self) {
        while let Some(run) = self.runs.last_mut() {
            let keep = run.text.trim_end_matches([' ', '\n', '\t']).len();
            run.text.truncate(keep);
            if run.text.is_empty() {
                self.runs.pop();
            } else {
                break;
            }
        }
    }

    fn finish(self) -> Label {
        Label { runs: self.runs, truncated: self.truncated }
    }
}

/// The character for a named entity; the table is small on purpose.
pub fn named_entity(name: &str) -> Option<char> {
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        "copy" => '\u{a9}',
        "reg" => '\u{ae}',
        "trade" => '\u{2122}',
        "hellip" => '\u{2026}',
        "mdash" => '\u{2014}',
        "ndash" => '\u{2013}',
        "lsquo" => '\u{2018}',
        "rsquo" => '\u{2019}',
        "ldquo" => '\u{201c}',
        "rdquo" => '\u{201d}',
        "bull" => '\u{2022}',
        "middot" => '\u{b7}',
        "euro" => '\u{20ac}',
        "laquo" => '\u{ab}',
        "raquo" => '\u{bb}',
        "times" => '\u{d7}',
        "divide" => '\u{f7}',
        "deg" => '\u{b0}',
        "plusmn" => '\u{b1}',
        "para" => '\u{b6}',
        "sect" => '\u{a7}',
        "larr" => '\u{2190}',
        "rarr" => '\u{2192}',
        "uarr" => '\u{2191}',
        "darr" => '\u{2193}',
        _ => return None,
    })
}

/// The entity at the start of `rest` (which starts with `&`) and the bytes it takes; `None` when it is none, is too long or names a control
/// character other than a line feed or a tab.
fn decode_entity(rest: &str) -> Option<(char, usize)> {
    let end = rest.as_bytes().iter().take(12).position(|&b| b == b';')?;
    let name = rest.get(1..end)?;
    let ch = match name.strip_prefix('#') {
        Some(num) => {
            let code = match num.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => num.parse::<u32>().ok()?,
            };
            let ch = char::from_u32(code)?;
            if ch.is_control() && ch != '\n' && ch != '\t' {
                return None;
            }
            ch
        }
        None => named_entity(name)?,
    };
    Some((ch, end + 1))
}

/// The text of an attribute value with its entities decoded.
fn unescape(value: &str) -> String {
    let mut out = String::new();
    let mut rest = value;
    while let Some(c) = rest.chars().next() {
        if c == '&' {
            if let Some((ch, used)) = decode_entity(rest) {
                out.push(ch);
                rest = &rest[used..];
                continue;
            }
        }
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    out
}

/// A tag as the reader needs it.
struct Tag {
    name: String,
    closing: bool,
    self_closing: bool,
    style: Option<String>,
    color: Option<String>,
    size: Option<String>,
    face: Option<String>,
    /// The offset after the `>`.
    end: usize,
}

/// Reads the tag at the start of `rest` (which starts with `<`, then `/` or a letter); `None` when it does not end in `rest`.
fn parse_tag(rest: &str) -> Option<Tag> {
    let b = rest.as_bytes();
    let closing = b.get(1) == Some(&b'/');
    let name_start = if closing { 2 } else { 1 };
    let mut i = name_start;
    while i < b.len() && (b[i].is_ascii_alphanumeric() || matches!(b[i], b'-' | b':' | b'_')) {
        i += 1;
    }
    let mut tag = Tag { name: rest[name_start..i].to_ascii_lowercase(), closing, self_closing: false, style: None, color: None, size: None, face: None, end: 0 };
    loop {
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        match b.get(i) {
            None => return None,
            Some(b'>') => {
                tag.end = i + 1;
                return Some(tag);
            }
            Some(b'/') => {
                if b.get(i + 1) == Some(&b'>') {
                    tag.self_closing = true;
                    tag.end = i + 2;
                    return Some(tag);
                }
                i += 1;
                continue;
            }
            _ => {}
        }
        let start = i;
        while i < b.len() && !b[i].is_ascii_whitespace() && !matches!(b[i], b'=' | b'>' | b'/') {
            i += 1;
        }
        if i == start {
            i += 1;
            continue;
        }
        let attr = rest[start..i].to_ascii_lowercase();
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if b.get(i) != Some(&b'=') {
            continue;
        }
        i += 1;
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        let value = match b.get(i) {
            None => return None,
            Some(&q) if q == b'"' || q == b'\'' => {
                let from = i + 1;
                let len = rest[from..].find(q as char)?;
                i = from + len + 1;
                rest[from..from + len].to_string()
            }
            Some(_) => {
                let from = i;
                while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'>' {
                    i += 1;
                }
                rest[from..i].to_string()
            }
        };
        match attr.as_str() {
            "style" => tag.style = Some(unescape(&value)),
            "color" => tag.color = Some(unescape(&value)),
            "size" => tag.size = Some(unescape(&value)),
            "face" => tag.face = Some(unescape(&value)),
            _ => {}
        }
    }
}

/// The rest of `rest` after the first `end` from offset `from`; empty when there is none (the rest of the label is dropped).
fn after<'a>(rest: &'a str, end: &str, from: usize) -> &'a str {
    rest.get(from..).and_then(|s| s.find(end).map(|i| &rest[from + i + end.len()..])).unwrap_or("")
}

/// The rest after the end tag of a `<script>` or `<style>` that was just opened, empty when it never ends.
fn skip_raw<'a>(rest: &'a str, name: &str) -> &'a str {
    let needle = format!("</{name}");
    let (hay, pin) = (rest.as_bytes(), needle.as_bytes());
    let mut i = 0;
    while i + pin.len() <= hay.len() {
        if hay[i..i + pin.len()].eq_ignore_ascii_case(pin) {
            return rest[i..].find('>').map_or("", |g| &rest[i + g + 1..]);
        }
        i += 1;
    }
    ""
}

fn is_block(name: &str) -> bool {
    matches!(
        name,
        "div"
            | "p"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "ul"
            | "ol"
            | "li"
            | "table"
            | "tr"
            | "pre"
            | "blockquote"
            | "section"
            | "article"
            | "header"
            | "footer"
            | "dl"
            | "dt"
            | "dd"
            | "center"
            | "form"
            | "fieldset"
            | "address"
            | "caption"
            | "thead"
            | "tbody"
            | "tfoot"
    )
}

fn is_void(name: &str) -> bool {
    matches!(name, "br" | "hr" | "img" | "wbr" | "input" | "meta" | "link" | "area" | "base" | "col" | "embed" | "source" | "track")
}

/// Tags whose content is not text: it is dropped with the tag.
fn is_raw(name: &str) -> bool {
    matches!(name, "script" | "style")
}

fn is_mono_family(lower: &str) -> bool {
    lower.contains("mono") || lower.contains("courier") || lower.contains("consolas")
}

/// The size of a CSS `font-size` in `px` or `pt` (a point is 4/3 of a pixel); other units are relative and give none.
fn css_size(value: &str) -> Option<f64> {
    let (number, factor) = match value.strip_suffix("px") {
        Some(n) => (n, 1.0),
        None => (value.strip_suffix("pt")?, 4.0 / 3.0),
    };
    let size = number.trim().parse::<f64>().ok()? * factor;
    (size.is_finite() && (1.0..=200.0).contains(&size)).then_some(size)
}

/// The size of `<font size="1…7">`, in pixels as browsers have them.
fn font_size_keyword(value: &str) -> Option<f64> {
    Some(match value.trim() {
        "1" => 10.0,
        "2" => 13.0,
        "3" => 16.0,
        "4" => 18.0,
        "5" => 24.0,
        "6" => 32.0,
        "7" => 48.0,
        _ => return None,
    })
}

fn apply_css(css: &str, look: &mut Look, hidden: &mut bool) {
    for declaration in css.split(';') {
        let Some((name, value)) = declaration.split_once(':') else { continue };
        let value = value.trim().to_ascii_lowercase();
        match name.trim().to_ascii_lowercase().as_str() {
            "color" => {
                if let Some(c) = parse_colour(&value) {
                    look.colour = Some(c);
                }
            }
            "font-size" => {
                if let Some(s) = css_size(&value) {
                    look.size = Some(s);
                }
            }
            "font-weight" => match value.as_str() {
                "bold" | "bolder" => look.bold = true,
                "normal" | "lighter" => look.bold = false,
                number => {
                    if let Ok(w) = number.parse::<u32>() {
                        look.bold = w >= 600;
                    }
                }
            },
            "font-style" => match value.as_str() {
                "italic" | "oblique" => look.italic = true,
                "normal" => look.italic = false,
                _ => {}
            },
            "text-decoration" | "text-decoration-line" => {
                if value.contains("none") {
                    look.underline = false;
                    look.strike = false;
                }
                look.underline |= value.contains("underline");
                look.strike |= value.contains("line-through");
            }
            "font-family" => look.mono = is_mono_family(&value),
            "display" => *hidden |= value == "none",
            "visibility" => *hidden |= value == "hidden",
            _ => {}
        }
    }
}

fn apply_tag(tag: &Tag, look: &mut Look, pre: &mut bool, hidden: &mut bool) {
    match tag.name.as_str() {
        "b" | "strong" | "th" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => look.bold = true,
        "i" | "em" | "cite" | "dfn" | "var" => look.italic = true,
        "u" | "ins" => look.underline = true,
        "s" | "strike" | "del" => look.strike = true,
        "code" | "tt" | "kbd" | "samp" => look.mono = true,
        "pre" => {
            look.mono = true;
            *pre = true;
        }
        "font" => {
            if let Some(c) = tag.color.as_deref().and_then(parse_colour) {
                look.colour = Some(c);
            }
            if let Some(s) = tag.size.as_deref().and_then(font_size_keyword) {
                look.size = Some(s);
            }
            if tag.face.as_deref().is_some_and(|f| is_mono_family(&f.to_ascii_lowercase())) {
                look.mono = true;
            }
        }
        _ => {}
    }
    if let Some(css) = &tag.style {
        apply_css(css, look, hidden);
    }
}

/// One open tag of the stack.
struct Frame {
    name: String,
    look: Look,
    pre: bool,
    hidden: bool,
}

/// The reader of an HTML label.
struct Reader {
    out: Out,
    /// The base frame (name empty) and the open tags; never empty.
    stack: Vec<Frame>,
    max_depth: usize,
}

impl Reader {
    fn new(base: Look, limits: &Limits) -> Reader {
        let base = Frame { name: String::new(), look: base, pre: false, hidden: false };
        Reader { out: Out::new(limits.text_chars), stack: vec![base], max_depth: limits.label_depth }
    }

    fn state(&self) -> (Look, bool, bool) {
        match self.stack.last() {
            Some(f) => (f.look.clone(), f.pre, f.hidden),
            None => (Look::default(), false, false),
        }
    }

    /// Text between tags: white space collapses (not in `<pre>`), entities are decoded.
    fn text(&mut self, raw: &str) {
        let (look, pre, hidden) = self.state();
        if hidden {
            return;
        }
        let mut rest = raw;
        while let Some(c) = rest.chars().next() {
            if c == '&' {
                if let Some((ch, used)) = decode_entity(rest) {
                    self.out.literal(ch, &look);
                    rest = &rest[used..];
                    continue;
                }
            }
            rest = &rest[c.len_utf8()..];
            match c {
                '\r' => {}
                '\n' if pre => self.out.hard_newline(&look),
                '\t' | ' ' if pre => self.out.push_char(c, &look),
                c if c.is_whitespace() && c != '\u{a0}' => {
                    if self.out.space.is_none() {
                        self.out.space = Some(look.clone());
                    }
                }
                c if c.is_control() => {}
                c => self.out.literal(c, &look),
            }
        }
    }

    fn open(&mut self, tag: &Tag) {
        let (mut look, mut pre, mut hidden) = self.state();
        apply_tag(tag, &mut look, &mut pre, &mut hidden);
        let name = tag.name.as_str();
        if !hidden {
            self.start_effect(name, &look);
        }
        if !is_void(name) && !is_raw(name) && !tag.self_closing && self.stack.len() <= self.max_depth {
            self.stack.push(Frame { name: tag.name.clone(), look, pre, hidden });
        }
    }

    /// What a tag does to the lines at its start.
    fn start_effect(&mut self, name: &str, look: &Look) {
        if is_block(name) {
            self.out.newline_if_needed(look);
        }
        match name {
            "br" => self.out.hard_newline(look),
            "hr" => {
                self.out.newline_if_needed(look);
                self.out.push_str("\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}", look);
                self.out.hard_newline(look);
            }
            "li" => self.out.push_str("\u{2022} ", look),
            "td" | "th" => {
                self.out.space = None;
                if !self.out.at_line_start() && self.out.last_char() != Some('\t') {
                    self.out.push_char('\t', look);
                }
            }
            _ => {}
        }
    }

    /// An end tag closes the nearest open tag of its name; the tags opened after it close with it.
    fn close(&mut self, name: &str) {
        let Some(at) = self.stack.iter().rposition(|f| f.name == name) else { return };
        if at == 0 {
            return;
        }
        let (look, hidden) = (self.stack[at].look.clone(), self.stack[at].hidden);
        self.stack.truncate(at);
        if is_block(name) && !hidden {
            self.out.newline_if_needed(&look);
        }
    }
}

/// `text` cut to `max` characters, and whether it was cut.
fn cut_input(text: &str, max: usize) -> (&str, bool) {
    match text.char_indices().nth(max) {
        Some((at, _)) => (&text[..at], true),
        None => (text, false),
    }
}

fn read_html(text: &str, base: Look, limits: &Limits) -> Label {
    let (input, cut) = cut_input(text, limits.label_source_chars);
    let mut reader = Reader::new(base, limits);
    let mut rest = input;
    while !rest.is_empty() {
        let Some(lt) = rest.find('<') else {
            reader.text(rest);
            break;
        };
        reader.text(&rest[..lt]);
        rest = &rest[lt..];
        let bytes = rest.as_bytes();
        if rest.starts_with("<!--") {
            rest = after(rest, "-->", 4);
            continue;
        }
        if matches!(bytes.get(1), Some(b'!' | b'?')) {
            rest = after(rest, ">", 2);
            continue;
        }
        let name_at = if bytes.get(1) == Some(&b'/') { 2 } else { 1 };
        if !bytes.get(name_at).is_some_and(u8::is_ascii_alphabetic) {
            reader.text("<");
            rest = &rest[1..];
            continue;
        }
        let Some(tag) = parse_tag(rest) else { break };
        rest = &rest[tag.end..];
        if tag.closing {
            reader.close(&tag.name);
        } else {
            reader.open(&tag);
            if is_raw(&tag.name) && !tag.self_closing {
                rest = skip_raw(rest, &tag.name);
            }
        }
    }
    reader.out.trim_end();
    let mut label = reader.out.finish();
    label.truncated |= cut;
    label
}

fn read_plain(text: &str, base: &Look, limits: &Limits) -> Label {
    let (input, cut) = cut_input(text, limits.label_source_chars);
    let literal: String = input.chars().filter(|c| *c == '\n' || *c == '\t' || !c.is_control()).collect();
    let mut out = Out::new(limits.text_chars);
    out.push_str(&literal, base);
    let mut label = out.finish();
    label.truncated |= cut;
    label
}

/// A label that is not HTML: the text literally (DIO-050).
pub fn plain_label(text: &str, limits: &Limits) -> Label {
    read_plain(text, &Look::default(), limits)
}

/// An HTML label reduced to runs (DIO-051 to DIO-054).
pub fn html_label(text: &str, limits: &Limits) -> Label {
    read_html(text, Look::default(), limits)
}

/// The text with each `%name%` that `lookup` knows replaced by the value, at most `max_chars` characters in all; the flag says the result
/// was cut. A `%` that starts no known name stays (DIO-055). The name has at most 64 bytes and no white space, `<`, `>` or `&`.
pub fn expand_placeholders<R: AsRef<str>, F: Fn(&str) -> Option<R>>(text: &str, lookup: F, max_chars: usize) -> (String, bool) {
    let mut out = String::new();
    let mut count = 0usize;
    let mut cut = false;
    let mut add = |piece: &str, out: &mut String| -> bool {
        for c in piece.chars() {
            if count >= max_chars {
                cut = true;
                return false;
            }
            out.push(c);
            count += 1;
        }
        true
    };
    let mut rest = text;
    while let Some(start) = rest.find('%') {
        // nothing more can be added: the rest is not read and no further name is looked up
        if !add(&rest[..start], &mut out) {
            return (out, true);
        }
        let after_percent = &rest[start + 1..];
        let end = after_percent.as_bytes().iter().take(65).position(|&b| b == b'%');
        let found = end.and_then(|e| {
            let name = &after_percent[..e];
            let valid = !name.is_empty() && !name.chars().any(|c| c.is_whitespace() || matches!(c, '<' | '>' | '&'));
            valid.then(|| lookup(name)).flatten().map(|value| (value, e + 1))
        });
        match found {
            Some((value, used)) => {
                add(value.as_ref(), &mut out);
                rest = &after_percent[used..];
            }
            None => {
                add("%", &mut out);
                rest = after_percent;
            }
        }
    }
    add(rest, &mut out);
    (out, cut)
}

/// The look a style gives to a label before any tag does.
fn base_look(style: &Style) -> Look {
    let font = style.font_style();
    Look {
        bold: font.bold,
        italic: font.italic,
        underline: font.underline,
        strike: font.strike,
        size: style.number("fontSize", 1.0, 500.0),
        colour: style.colour("fontColor"),
        mono: style.get("fontFamily").is_some_and(|f| is_mono_family(&f.to_ascii_lowercase())),
    }
}

/// The label of a cell as runs: the value with its placeholders put in (when the wrapper asks for it), read as HTML when the style says
/// `html=1`, with the look of the style (`fontStyle`, `fontSize`, `fontColor`, `fontFamily`) under the tags.
pub fn cell_label(cell: &Cell, style: &Style, limits: &Limits) -> Label {
    cell_label_with(cell, style, limits, |_| None)
}

/// [`cell_label`] with a second place to look for a `%name%`: the attributes of the cell come first, then `elsewhere` (the parents of the cell up
/// to the root, then `page`, `pagenumber` and `pagecount`, DIO-077). A name neither knows stays as written.
pub fn cell_label_with<F: Fn(&str) -> Option<String>>(cell: &Cell, style: &Style, limits: &Limits, elsewhere: F) -> Label {
    label_of(cell, style, limits, |name| cell.attribute(name).map(Cow::Borrowed).or_else(|| elsewhere(name).map(Cow::Owned)))
}

/// [`cell_label`] with `lookup` as the only place a `%name%` is looked for.
pub(crate) fn label_of<'c, F: Fn(&str) -> Option<Cow<'c, str>>>(cell: &Cell, style: &Style, limits: &Limits, lookup: F) -> Label {
    let base = base_look(style);
    let expand = cell.wrapper.as_ref().is_some_and(|w| w.placeholders);
    let (text, cut) = if expand { expand_placeholders(&cell.value, lookup, limits.label_source_chars) } else { (cell.value.clone(), false) };
    let mut label = if style.boolean("html") == Some(true) { read_html(&text, base, limits) } else { read_plain(&text, &base, limits) };
    label.truncated |= cut;
    label
}
