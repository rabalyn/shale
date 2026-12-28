//! What a note may hold of a calendar event (CAL-055, CAL-056, #1725, #1726): the address `shale://event/<uid>[/<YYYY-MM-DD>]` that
//! jumps to the event, the text of an event made safe for Markdown, and the taking out of the event addresses where a note leaves
//! Shale. An event comes from other people's calendars: nothing here trusts it. Pure functions; the hover text of a link is the only
//! state, kept in the context of the window.

use std::borrow::Cow;

/// The start of an event address. Shale reads no other `shale://` address in a note, and none is registered with the system.
const PREFIX: &str = "shale://event/";
/// Most bytes of an event address, and of the uid in it.
const MAX_ADDRESS: usize = 2000;
const MAX_UID: usize = 1000;
/// Most characters of one text of an event in a note.
const MAX_TEXT: usize = 500;

/// The address of the event `uid`, with the date `(year, month, day)` of the occurrence for a repeating one; none for a uid that
/// no address can hold (empty, too long, with control characters).
pub fn address(uid: &str, date: Option<(i32, u32, u32)>) -> Option<String> {
    if uid.is_empty() || uid.len() > MAX_UID || uid.chars().any(char::is_control) {
        return None;
    }
    let mut out = String::from(PREFIX);
    for b in uid.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~' | b'@') {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    if let Some((y, m, d)) = date {
        out.push_str(&format!("/{y:04}-{m:02}-{d:02}"));
    }
    (out.len() <= MAX_ADDRESS).then_some(out)
}

/// What an event address names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub uid: String,
    /// the date of the occurrence of a repeating event
    pub date: Option<(i32, u32, u32)>,
}

/// The event an address names; none for anything that [`address`] does not write (no other host, no query, no second route).
pub fn parse(address: &str) -> Option<Target> {
    if address.len() > MAX_ADDRESS {
        return None;
    }
    let rest = address.strip_prefix(PREFIX)?;
    let (uid, date) = match rest.split_once('/') {
        Some((uid, date)) => (uid, Some(parse_date(date)?)),
        None => (rest, None),
    };
    let mut bytes = Vec::new();
    let mut it = uid.bytes();
    while let Some(b) = it.next() {
        match b {
            b'%' => {
                let hex = |c: u8| char::from(c).to_digit(16);
                let (a, b) = (hex(it.next()?)?, hex(it.next()?)?);
                bytes.push(u8::try_from(a * 16 + b).ok()?);
            }
            b if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~' | b'@') => bytes.push(b),
            _ => return None,
        }
    }
    let uid = String::from_utf8(bytes).ok()?;
    (!uid.is_empty() && uid.len() <= MAX_UID && !uid.chars().any(char::is_control)).then_some(Target { uid, date })
}

/// `YYYY-MM-DD` of a day that exists.
pub fn parse_date(text: &str) -> Option<(i32, u32, u32)> {
    let b = text.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' || !b.iter().enumerate().all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit()) {
        return None;
    }
    let (y, m, d): (i32, u32, u32) = (text[..4].parse().ok()?, text[5..7].parse().ok()?, text[8..].parse().ok()?);
    let days = crate::time::days_from_civil(y, m, d);
    (crate::time::civil_from_days(days) == (y, m, d)).then_some((y, m, d))
}

/// Is `address` an event address?
pub fn is_address(address: &str) -> bool {
    parse(address).is_some()
}

/// A character that turns text around or hides it.
fn hidden(c: char) -> bool {
    matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
}

/// One line of at most [`MAX_TEXT`] characters: line breaks and control characters become one space, hidden characters go.
pub fn one_line(text: &str) -> String {
    let spaced: String = text.chars().filter(|c| !hidden(*c)).map(|c| if c.is_control() { ' ' } else { c }).collect();
    let joined = spaced.split_whitespace().collect::<Vec<_>>().join(" ");
    match joined.char_indices().nth(MAX_TEXT) {
        Some((at, _)) => format!("{}…", &joined[..at]),
        None => joined,
    }
}

/// `text` of an event as words of a note line (CAL-055): one line, and no character of it starts a link, an embed, a placeholder,
/// front matter, HTML, a tag, code, emphasis, a formula or a comment.
pub fn inert(text: &str) -> String {
    let line: Vec<char> = one_line(text).chars().collect();
    let mut out = String::new();
    for (i, c) in line.iter().copied().enumerate() {
        let next = line.get(i + 1).copied();
        let before = i.checked_sub(1).and_then(|p| line.get(p)).copied();
        let escape = match c {
            '\\' | '`' | '*' | '[' | ']' | '<' | '>' | '{' | '}' | '$' | '|' => true,
            '_' => !(before.is_some_and(char::is_alphanumeric) && next.is_some_and(char::is_alphanumeric)),
            '#' => next.is_some_and(|n| n != ' '),
            '=' | '~' | '%' => next == Some(c) || before == Some(c),
            _ => false,
        };
        if escape {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// `text` as the words of a link: [`inert`], with round brackets for square ones, which the words of a link cannot hold.
pub fn label(text: &str) -> String {
    inert(&text.replace('[', "(").replace(']', ")"))
}

/// `address` when it is an `http` or `https` address that a note or a card may hold: one line, with a host, no name or password in
/// it and no longer than [`MAX_ADDRESS`].
pub fn web_address(address: &str) -> Option<&str> {
    let address = address.trim();
    let lower = address.get(..8.min(address.len()))?.to_ascii_lowercase();
    let skip = if lower.starts_with("https://") {
        8
    } else if lower.starts_with("http://") {
        7
    } else {
        return None;
    };
    if address.len() > MAX_ADDRESS || address.chars().any(|c| c.is_whitespace() || c.is_control() || hidden(c) || c == '\\') {
        return None;
    }
    let authority = address[skip..].split(['/', '?', '#']).next().unwrap_or("");
    (!authority.is_empty() && !authority.starts_with(':') && !authority.contains('@')).then_some(address)
}

/// A web address as a note writes it: what Markdown or a template could read as its own is percent-encoded. None for what
/// [`web_address`] refuses.
pub fn written_address(address: &str) -> Option<String> {
    let address: Vec<char> = web_address(address)?.chars().collect();
    let mut out = String::new();
    for (i, c) in address.iter().copied().enumerate() {
        let lone = c == '%' && !(address.get(i + 1).is_some_and(char::is_ascii_hexdigit) && address.get(i + 2).is_some_and(char::is_ascii_hexdigit));
        if lone || matches!(c, '<' | '>' | '[' | ']' | '{' | '}' | '"' | '`' | '|' | '*' | '$') {
            out.push_str(&format!("%{:02X}", u32::from(c)));
        } else {
            out.push(c);
        }
    }
    Some(out)
}

/// An event link of a line: `[words](address)`, as byte offsets.
struct Found {
    open: usize,
    words_end: usize,
    address: std::ops::Range<usize>,
    close: usize,
}

/// The event links of one line, not those in a code span.
fn found_in(line: &str) -> Vec<Found> {
    let mut out: Vec<Found> = Vec::new();
    let mut from = 0;
    while let Some(at) = line[from..].find(PREFIX).map(|p| from + p) {
        from = at + PREFIX.len();
        let angle = line[..at].ends_with('<');
        let Some(words_end) = line[..at - usize::from(angle)].strip_suffix("](").map(str::len) else { continue };
        let Some(open) = opening_bracket(&line[..words_end]) else { continue };
        let Some(end) = line[at..].find(')').map(|c| at + c) else { continue };
        if out.last().is_some_and(|f| open < f.close) || line[..open].matches('`').count() % 2 == 1 {
            continue;
        }
        let address = at..if angle && line[..end].ends_with('>') { end - 1 } else { end };
        out.push(Found { open, words_end, address, close: end + 1 });
        from = end + 1;
    }
    out
}

/// A link to an event in a text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    /// the whole link, and its words, as byte ranges of the text
    pub range: std::ops::Range<usize>,
    pub words: std::ops::Range<usize>,
    pub address: String,
}

/// The links to events in `text` (CAL-056), not those in code.
pub fn links(text: &str) -> Vec<Link> {
    if !text.contains(PREFIX) {
        return Vec::new();
    }
    let code = crate::markdown::fenced_code_lines(text);
    let mut out = Vec::new();
    for (i, (at, line)) in crate::markdown::lines_with_offsets(text).into_iter().enumerate() {
        if code.get(i).copied().unwrap_or(false) {
            continue;
        }
        for f in found_in(line) {
            let address = &line[f.address.clone()];
            if is_address(address) {
                out.push(Link { range: at + f.open..at + f.close, words: at + f.open + 1..at + f.words_end, address: address.to_string() });
            }
        }
    }
    out
}

/// `text` with every link `[words](shale://event/…)` as its words only (CAL-056): what leaves Shale has no address that nothing
/// else can open. Code stays as written; the lines stay the lines.
pub fn drop_links(text: &str) -> Cow<'_, str> {
    let found = links(text);
    if found.is_empty() {
        return Cow::Borrowed(text);
    }
    let mut out = String::new();
    let mut from = 0;
    for l in found {
        out.push_str(&text[from..l.range.start]);
        out.push_str(&text[l.words]);
        from = l.range.end;
    }
    out.push_str(&text[from..]);
    Cow::Owned(out)
}

/// Where the `[` of a link's words stands, for the words that end where `head` ends.
fn opening_bracket(head: &str) -> Option<usize> {
    let mut depth = 0usize;
    for (i, c) in head.char_indices().rev() {
        let escaped = head[..i].chars().rev().take_while(|c| *c == '\\').count() % 2 == 1;
        match c {
            ']' if !escaped => depth += 1,
            '[' if !escaped && depth == 0 => return Some(i),
            '[' if !escaped => depth -= 1,
            _ => {}
        }
    }
    None
}

/// Where the window keeps the address the pointer rests on, and what it says of it.
fn hover_id() -> eframe::egui::Id {
    eframe::egui::Id::unique("event-link-hover")
}

/// The tooltip of an event address: title and time of the event when the window knows them (it is asked for them by this call), else
/// the address. Nothing is fetched.
pub fn hover_ui(ui: &mut eframe::egui::Ui, address: &str) {
    let known = ui.ctx().data_mut(|d| {
        let kept: (String, Option<String>) = d.get_temp(hover_id()).unwrap_or_default();
        if kept.0 != address {
            d.insert_temp(hover_id(), (address.to_string(), None::<String>));
            return None;
        }
        kept.1
    });
    if known.is_none() {
        ui.ctx().request_repaint();
    }
    ui.label(known.unwrap_or_else(|| address.to_string()));
}

/// The address a tooltip asks about, if one does.
pub fn hovered(ctx: &eframe::egui::Context) -> Option<String> {
    let kept: Option<(String, Option<String>)> = ctx.data(|d| d.get_temp(hover_id()));
    kept.filter(|(address, known)| !address.is_empty() && known.is_none()).map(|k| k.0)
}

/// What the window says of the address [`hovered`] gave.
pub fn say(ctx: &eframe::egui::Context, address: &str, words: String) {
    ctx.data_mut(|d| d.insert_temp(hover_id(), (address.to_string(), Some(words))));
}

#[cfg(test)]
#[path = "event_link_tests.rs"]
mod tests;
