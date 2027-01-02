//! The layout of an archive note as a chat transcript (CHAT-432): the messages in time order, each
//! sender's group starting with a small heading of the time and the sender (`#### 09:12 · Ben Weber`,
//! a muted line under it with the user id), a message that follows one of the same sender within
//! [`GROUP_MINUTES`] with only its time (`*09:14*`), the block id `^m-…` of every message at the end
//! of its last line, a heading per day in a note of more than one day, and the line to the
//! neighbouring days of a daily note at the top and the bottom. The two layouts before it (the
//! header lines `**09:12** Ben Weber · @ben:x ^m-…` and the first version's `**Ben** · 2026-11-20
//! 09:12 · @ben:x ^m-…`) are read as well.
//!
//! A note is read into a [`Doc`] (the text above the messages, the messages, the line of
//! neighbours, and what a person wrote below a day heading) and written from it again, so a message that arrives late, or an older page, lands
//! at its place in time and no line of the person's is lost. Pure: the text in, the text out. Reading what [`render`] wrote and
//! writing it again gives the same text, which is what makes the archive idempotent (CHAT-410).

use super::render::{anchor_of_line, Msg};
use crate::own::blocks;
use crate::own::line::{self, attach, Entry, State};
use crate::time as t;
use std::collections::HashSet;

/// What starts the heading of a group: level 4, under the title of the day (and the day headings of
/// a note of several days).
pub const HEAD_MARK: &str = "#### ";

/// A message follows the one before it under the same header when it is by the same sender, on
/// the same day, and at most this many minutes later.
pub const GROUP_MINUTES: i64 = 5;

/// The day of a message when the note says none.
const NO_DAY: &str = "0000-00-00";

/// A note read into its parts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Doc {
    /// everything above the first message (front matter, title, what a person wrote), without the
    /// line of neighbours and without trailing blank lines
    pub pre: String,
    pub msgs: Vec<Msg>,
    /// what a person wrote below a day heading, which is no message's (CHAT-432, #1897), in the order of the note
    pub own: Vec<Own>,
    /// the line to the neighbouring days (CHAT-433), kept at the top and the bottom
    pub nav: Option<String>,
    /// the check values of the note's line (OWN-003): what Shale wrote for each message, written last again by [`render`]; empty for a note without one
    pub line: Vec<Entry>,
    /// the note's line is of a format this Shale does not know (a newer Shale wrote it): nothing may be written into the note, and the line is kept whole and written last
    /// again, where it stood is no matter (OWN-003, OWN-027)
    pub foreign: Option<String>,
}

/// What stands between a day heading and the message after it, or the end of the note (#1897): a line of the person's, a heading they changed or made. It is kept as it is and
/// written back at its place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Own {
    /// the day of the messages it stands with
    pub day: String,
    /// the block id of the message above it, if there is one
    pub after: Option<String>,
    /// the heading's line and every line below it, blank ones too
    pub text: String,
}

/// The date of a day heading (`## 2026-11-20 Fri`), when the line is one.
pub fn day_heading(line: &str) -> Option<&str> {
    let rest = line.strip_prefix("## ")?;
    let date = rest.get(..10)?;
    let ok = date.bytes().enumerate().all(|(i, b)| if i == 4 || i == 7 { b == b'-' } else { b.is_ascii_digit() });
    (ok && (rest.len() == 10 || rest[10..].starts_with(' '))).then_some(date)
}

/// The day heading that [`render`] writes.
fn heading_of(date: &str) -> String {
    let days = t::parse_ymd(date).unwrap_or(0);
    format!("## {date} {}", t::WEEKDAYS[t::weekday(days) as usize])
}

/// Is the day heading `line` one that Shale wrote, with nothing of the person's in it?
fn is_plain_heading(line: &str, date: &str) -> bool {
    let line = line.trim_end();
    line == heading_of(date) || line.len() == "## ".len() + date.len()
}

/// Are the messages below the day heading in line `i` of its day, `date`? Those below a heading that Shale wrote are. One in the person's own words is Shale's heading that they
/// changed, or a line about some day that they typed between two messages; it is the second, and gives no message another day, when it is
/// - earlier than the day of the headings above it (`now`), or right below another heading (`below`),
/// - in the middle of the messages of one sender (a line of only the time follows), or
/// - not earlier than a heading of Shale's further down: the messages are in time order.
fn gives_day(lines: &[&str], i: usize, date: &str, now: Option<&str>, below: bool) -> bool {
    if t::parse_ymd(date).is_none() {
        return false;
    }
    if is_plain_heading(lines[i], date) {
        return true;
    }
    let rest = &lines[i + 1..];
    let follows = rest.iter().find_map(|l| start_of(l)).is_some_and(|s| matches!(s, Start::Follow));
    let later = rest.iter().any(|l| day_heading(l).is_some_and(|d| is_plain_heading(l, d) && d <= date));
    !below && now.is_none_or(|now| date >= now) && !follows && !later
}

/// Is line `i` inside the text of the message that is open: does a line with a block id come before the next message starts?
fn is_inside(lines: &[&str], i: usize) -> bool {
    lines[i + 1..].iter().find_map(|l| if start_of(l).is_some() { Some(false) } else { anchor_of_line(l).map(|_| true) }).unwrap_or(false)
}

/// Is the line the one to the neighbouring days (`← [[A]] · [[B]] →`)?
pub fn is_nav(line: &str) -> bool {
    let l = line.trim();
    let body = l.strip_prefix("← ").unwrap_or(l);
    let body = body.strip_suffix(" →").unwrap_or(body);
    let Some(inner) = body.strip_prefix("[[").and_then(|b| b.strip_suffix("]]")) else { return false };
    let parts: Vec<&str> = inner.split("]] · [[").collect();
    let marked = l.starts_with("← ") || l.ends_with(" →");
    marked && parts.len() <= 2 && parts.iter().all(|p| !p.is_empty() && !p.contains("[[") && !p.contains("]]") && !p.contains('\\'))
}

/// The line to the previous and the next day: `← [[prev]] · [[next]] →`; None for a note with no
/// neighbour.
pub fn nav_line(prev: Option<&str>, next: Option<&str>) -> Option<String> {
    match (prev, next) {
        (None, None) => None,
        (Some(p), None) => Some(format!("← [[{p}]]")),
        (None, Some(n)) => Some(format!("[[{n}]] →")),
        (Some(p), Some(n)) => Some(format!("← [[{p}]] · [[{n}]] →")),
    }
}

/// The minutes of "2026-11-20 14:05" since the epoch of the calendar, for the gap between two messages.
pub fn minutes(stamp: &str) -> i64 {
    let day = stamp.get(..10).and_then(t::parse_ymd).unwrap_or(0);
    let num = |r: std::ops::Range<usize>| stamp.get(r).and_then(|s| s.parse::<i64>().ok()).unwrap_or(0);
    day * 1440 + num(11..13) * 60 + num(14..16)
}

fn valid_hhmm(s: &str) -> bool {
    s.len() == 5 && s.bytes().enumerate().all(|(i, b)| if i == 2 { b == b':' } else { b.is_ascii_digit() })
}

/// The heading that starts a sender's group (`#### 09:12 · Ben Weber`): its text after the hashes
/// (the time and the name, with the counter that makes the heading unique when it has one) and the
/// text after the time.
fn group_heading(line: &str) -> Option<(&str, &str)> {
    let text = line.trim_end().strip_prefix(HEAD_MARK)?;
    text.get(..5).filter(|t| valid_hhmm(t))?;
    match &text[5..] {
        "" => Some((text, "")),
        tail => tail.strip_prefix(" · ").map(|name| (text, name)),
    }
}

/// The time of a message that follows one of the same sender: `*09:14*` on a line of its own.
fn follow_marker(line: &str) -> Option<&str> {
    line.trim_end().strip_prefix('*')?.strip_suffix('*').filter(|t| valid_hhmm(t))
}

/// The user id of the muted line under a heading: `*@ben:demo.test*`.
fn user_line(line: &str) -> Option<&str> {
    let id = line.trim_end().strip_prefix('*')?.strip_suffix('*')?;
    (id.starts_with('@') && id.len() > 1 && !id.contains(['*', ' ', '\t'])).then_some(id)
}

/// The line that holds a user id, when the id can be read back from it.
fn user_line_of(user: &str) -> Option<String> {
    let line = format!("*{user}*");
    (user_line(&line) == Some(user)).then_some(line)
}

/// A header of the earlier layouts: `**14:05** Name · @user ^m-…`, `*14:07* ^m-…` (a message of the
/// same sender) and the first version's `**Name** · 2026-11-20 14:05 · @user ^m-…`. `day`: the day
/// of a header that names only the time; `before`: the message above it, whose sender a header of
/// only the time continues.
fn legacy_msg(line: &str, id: &str, day: &str, before: Option<&Msg>) -> Option<Msg> {
    let head = line.trim_end().rsplit_once(" ^").map_or(line, |h| h.0);
    let make = |stamp: String, name: &str, user: &str| Msg { anchor: id.to_string(), stamp, sec: 0, name: name.to_string(), user: user.to_string(), body: String::new(), blocks: vec![] };
    if let Some(time) = follow_marker(head) {
        let (name, user) = before.map(|b| (b.name.as_str(), b.user.as_str())).unwrap_or(("", ""));
        return Some(make(format!("{day} {time}"), name, user));
    }
    let inner = head.strip_prefix("**")?;
    // the first form: `**Name** · 2026-11-20 14:05 · @user`
    let mut parts = inner.rsplit(" · ");
    let (user, stamp) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    if stamp.len() == 16 && crate::thread::date_key(stamp).len() == 16 {
        let name = inner.rsplit_once(" · ").and_then(|h| h.0.rsplit_once(" · ")).map_or("", |h| h.0);
        return Some(make(stamp.to_string(), name.strip_suffix("**").unwrap_or(name), user));
    }
    // `**14:05** Name · @user`
    let (time, rest) = inner.split_once("** ").filter(|(t, _)| valid_hhmm(t))?;
    let (name, user) = rest.rsplit_once(" · ").unwrap_or((rest, ""));
    Some(make(format!("{day} {time}"), name, user))
}

/// Would the line be read as a header of an earlier layout if it ended in a block id?
fn looks_like_legacy_head(line: &str) -> bool {
    legacy_msg(&format!("{line} ^m-0000000000000000"), "m-0000000000000000", "0000-00-00", None).is_some()
}

/// Would the line be read as a part of the layout (a day, the heading or the time of a message, the
/// line of a user id or the header of an earlier layout)? Text of a message must not be (CHAT-405).
pub fn is_structure(line: &str) -> bool {
    day_heading(line).is_some() || group_heading(line).is_some() || follow_marker(line).is_some() || user_line(line).is_some() || looks_like_legacy_head(line)
}

/// Is the line the start of a message (the line a search jumps to)?
pub fn starts_message(line: &str) -> bool {
    start_of(line).is_some()
}

/// How a message starts in the text.
enum Start {
    /// a header of an earlier layout, which has the block id and the sender in it
    Legacy(String),
    /// `#### 09:12 · Ben Weber`
    Group,
    /// `*09:14*`
    Follow,
}

fn start_of(line: &str) -> Option<Start> {
    if let Some(id) = anchor_of_line(line) {
        if legacy_msg(line, id, "0000-00-00", None).is_some() {
            return Some(Start::Legacy(id.to_string()));
        }
    }
    if group_heading(line).is_some() {
        Some(Start::Group)
    } else {
        follow_marker(line).map(|_| Start::Follow)
    }
}

/// A message that has begun, until the next one begins.
struct Open {
    start: Start,
    line: String,
    day: String,
    /// where its line starts, and where the text under it
    at: usize,
    from: usize,
}

/// The heading text without the counter that [`unique`] added, when it had one (the heading it
/// counts is above).
fn without_counter<'a>(text: &'a str, seen: &HashSet<String>) -> &'a str {
    let base = text.strip_suffix(')').and_then(|t| t.rsplit_once(" (")).filter(|(_, n)| n.parse::<u32>().is_ok_and(|n| n >= 2)).map(|(b, _)| b);
    base.filter(|b| seen.contains(*b)).unwrap_or(text)
}

/// The text of a message without the block id that ends its last line (or is a line of its own),
/// and that id; None when it has none.
fn take_id(body: &str) -> Option<(String, String)> {
    let mut lines: Vec<&str> = body.lines().collect();
    let i = lines.iter().rposition(|l| anchor_of_line(l).is_some())?;
    let id = anchor_of_line(lines[i])?.to_string();
    let line = lines[i].trim_end();
    let cut = line[..line.len() - id.len() - 1].trim_end();
    if cut.is_empty() {
        lines.remove(i);
    } else {
        lines[i] = cut;
    }
    Some((id, lines.join("\n")))
}

/// The message that begins with `open` and ends at `end` is added to `msgs`; false when it is none (what starts like a message but has no block id).
fn resolve(text: &str, open: &Open, end: usize, msgs: &mut Vec<Msg>, seen: &mut HashSet<String>) -> bool {
    // the person's blocks below the message are not its text and no reader sees their inside (OWN-006, OWN-008)
    let (clean, found) = blocks::extract(&text[open.from..end.max(open.from)], &|l| anchor_of_line(l).is_some());
    let persons: Vec<String> = found.into_iter().map(|b| b.inner).collect();
    let under = clean.trim();
    let line = open.line.as_str();
    if let Start::Legacy(id) = &open.start {
        if let Some(mut m) = legacy_msg(line, id, &open.day, msgs.last()) {
            m.body = under.to_string();
            m.blocks = persons;
            msgs.push(m);
            return true;
        }
        return false;
    }
    let (name, user) = msgs.last().map(|b| (b.name.clone(), b.user.clone())).unwrap_or_default();
    let (time, name, user, found) = match group_heading(line) {
        Some((h, _)) => {
            // headings are unique in a note: a counter tells a second one from the first
            let base = without_counter(h, seen).to_string();
            seen.insert(h.to_string());
            let name = base[5..].strip_prefix(" · ").unwrap_or("").to_string();
            let found = take_id(under).map(|(id, rest)| {
                // the muted line under the heading holds the user id
                let rest = rest.trim_start().to_string();
                let (first, tail) = rest.split_once('\n').unwrap_or((rest.as_str(), ""));
                match user_line(first) {
                    Some(u) => (id, tail.to_string(), u.to_string()),
                    None => (id, rest.clone(), String::new()),
                }
            });
            (base[..5].to_string(), name, found.as_ref().map(|f| f.2.clone()).unwrap_or_default(), found.map(|f| (f.0, f.1)))
        }
        None => (follow_marker(line).unwrap_or("00:00").to_string(), name, user, take_id(under)),
    };
    let Some((anchor, rest)) = found else { return false };
    msgs.push(Msg { anchor, stamp: format!("{} {time}", open.day), sec: 0, name, user, body: rest.trim().to_string(), blocks: persons });
    true
}

/// What [`parse`] has read of the messages so far.
struct Reader<'a> {
    text: &'a str,
    msgs: Vec<Msg>,
    own: Vec<Own>,
    seen: HashSet<String>,
    /// where the first message or day heading starts: what is above it is `pre`
    pre_end: Option<usize>,
    open: Option<Open>,
    /// the day heading (where it starts, its day, the message above it) below which no message came yet
    heading: Option<(usize, String, Option<String>)>,
}

impl Reader<'_> {
    /// Is a message open whose block id has not come before `end`?
    fn has_no_id(&self, end: usize) -> bool {
        self.open.as_ref().is_some_and(|o| !matches!(o.start, Start::Legacy(_)) && !self.text[o.from..end].lines().any(|l| anchor_of_line(l).is_some()))
    }

    /// The message that is open ends at `end`.
    fn close(&mut self, end: usize) {
        let Some(open) = self.open.take() else { return };
        if resolve(self.text, &open, end, &mut self.msgs, &mut self.seen) {
            self.close_heading(open.at);
        } else if self.heading.is_some() {
            // no message: its text stays below the day heading
        } else if let Some(last) = self.msgs.last_mut() {
            // its text stays where it is, with the message above it (or above all of them)
            last.body = format!("{}\n\n{}", last.body, self.text[open.at..end.max(open.at)].trim()).trim().to_string();
        } else if self.pre_end == Some(open.at) {
            self.pre_end = None;
        }
    }

    /// What stands below the last day heading ends at `end`.
    fn close_heading(&mut self, end: usize) {
        let Some((at, day, after)) = self.heading.take() else { return };
        let text: String = self.text[at..end].lines().flat_map(|l| [l, "\n"]).collect();
        self.own.push(Own { day, after, text });
    }
}

impl Own {
    /// Is there anything of the person's in it, or only the heading that Shale writes? `daily`: a note of one day, in which Shale writes none.
    fn is_persons(&self, msgs: &[Msg], daily: bool) -> bool {
        let (line, below) = self.text.split_once('\n').unwrap_or((self.text.as_str(), ""));
        daily || !below.trim().is_empty() || !day_heading(line).is_some_and(|d| is_plain_heading(line, d)) || !msgs.iter().any(|m| day_of(m) == self.day)
    }
}

fn day_of(m: &Msg) -> &str {
    m.stamp.get(..10).unwrap_or("")
}

/// Read a note.
pub fn parse(text: &str) -> Doc {
    // the note's check line is last, or where the person's typing left it (OWN-003); a message never contains it
    let (taken, judged) = line::take_at(text, &|l| anchor_of_line(l).is_some());
    let mut foreign = None;
    let without_foreign: String;
    let is_foreign = taken.state == State::Foreign;
    let entries = match taken.state {
        State::Entries(e) => e,
        _ => vec![],
    };
    // the line that `take` judged foreign, not any line of that shape: a shaped line in a block of the person's stays in it (OWN-027)
    let text = match judged.filter(|_| is_foreign) {
        Some(at) => {
            let lines: Vec<&str> = taken.text.split('\n').collect();
            foreign = Some(lines[at].to_string());
            without_foreign = lines.iter().enumerate().filter(|(k, _)| *k != at).map(|(_, l)| *l).collect::<Vec<_>>().join("\n");
            without_foreign.as_str()
        }
        None => taken.text.as_str(),
    };
    let first_day = super::notes::front_value(text, "date").and_then(|d| d.get(..10).map(String::from)).filter(|d| t::parse_ymd(d).is_some()).unwrap_or_else(|| NO_DAY.into());
    // the line to the neighbours at the bottom is no part of the last message
    let (main, mut nav) = match text.trim_end().rsplit_once('\n') {
        Some((above, last)) if is_nav(last) => (&text[..above.len() + 1], Some(last.trim().to_string())),
        _ => (text, None),
    };
    // a daily note has no day heading of Shale's: one in it is the person's, and its messages are all of the day of the note
    let daily = super::notes::is_daily(text) && first_day != NO_DAY;
    let plain: Vec<&str> = main.split_inclusive('\n').map(|l| l.trim_end_matches(['\n', '\r'])).collect();
    let blocks = blocks::spans(&plain, &|l| anchor_of_line(l).is_some());
    let mut now: Option<String> = None;
    let mut read = Reader { text: main, msgs: vec![], own: vec![], seen: HashSet::new(), pre_end: None, open: None, heading: None };
    let mut at = 0;
    for (i, line) in main.split_inclusive('\n').enumerate() {
        let l = plain[i];
        // (a heading in a block of the person's is a line of the block, OWN-006, and one within the text of a message is text)
        let heading = day_heading(l).filter(|_| !blocks.iter().any(|b| b.0 < i && i < b.1) && !(read.has_no_id(at) && is_inside(&plain, i)));
        let start = if heading.is_some() { None } else { start_of(l) };
        if heading.is_some() || start.is_some() {
            read.close(at);
            read.pre_end.get_or_insert(at);
        }
        if let Some(d) = heading {
            let gives = !daily && gives_day(&plain, i, d, now.as_deref(), read.heading.is_some());
            if gives {
                now = Some(d.to_string());
            }
            // (one that gives no day is a line like any other below the heading above it)
            if gives || read.heading.is_none() {
                read.close_heading(at);
                read.heading = Some((at, now.clone().unwrap_or_else(|| first_day.clone()), read.msgs.last().map(|m| m.anchor.clone())));
            }
        }
        if let Some(start) = start {
            read.open = Some(Open { start, line: l.to_string(), day: now.clone().unwrap_or_else(|| first_day.clone()), at, from: at + line.len() });
        }
        at += line.len();
    }
    read.close(main.len());
    read.close_heading(main.len());
    let Reader { msgs, mut own, pre_end, .. } = read;
    own.retain(|o| o.is_persons(&msgs, daily));
    let mut pre: Vec<&str> = main[..pre_end.unwrap_or(main.len())].lines().collect();
    // (a line of the person's that only looks like it is not the one at the bottom, and stays)
    if let Some(i) = pre.iter().position(|l| is_nav(l) && nav.as_deref().is_none_or(|n| n == l.trim())) {
        nav.get_or_insert_with(|| pre[i].trim().to_string());
        pre.remove(i);
        if i > 0 && i < pre.len() && pre[i - 1].trim().is_empty() && pre[i].trim().is_empty() {
            pre.remove(i);
        }
    }
    Doc { pre: pre.join("\n").trim_end().to_string(), msgs, own, nav, line: entries, foreign }
}

/// A line of a message's text that would be read as a part of the layout is changed so that it is not
/// (CHAT-405): a backslash before it, before the `^` of a block id, or before the `[[` of the line to
/// the neighbours.
pub fn defang(line: &str) -> String {
    let line = match anchor_of_line(line) {
        Some(id) => {
            let at = line.trim_end().len() - id.len() - 1;
            format!("{}\\{}", &line[..at], &line[at..])
        }
        None => line.to_string(),
    };
    if is_nav(&line) {
        line.replace("[[", "\\[[")
    } else if is_structure(&line) {
        format!("\\{line}")
    } else {
        line
    }
}

/// The text of a message with its block id at the end of its last line (Obsidian's convention, so
/// that `[[Note#^m-…]]` finds it); on a line of its own after a blank line when the last line cannot
/// take it (a quote, a code block, a table, an embedded or linked file) or there is no text.
fn with_id(body: &str, anchor: &str) -> String {
    let last = body.lines().last().unwrap_or("");
    let file = last.starts_with("![[") || (last.starts_with("[[") && last.ends_with("]]"));
    let own = last.starts_with(['>', '|', ' ', '\t']) || last.starts_with("```") || last.starts_with("~~~") || file;
    match (body.is_empty(), own) {
        (true, _) => format!("^{anchor}"),
        (false, true) => format!("{body}\n\n^{anchor}"),
        (false, false) => format!("{body} ^{anchor}"),
    }
}

/// The heading text of a group that no heading of the note has: `09:12 · Ben Weber`, and
/// `09:12 · Ben Weber (2)`, `(3)` … for the same time and sender again, so that a link to a heading
/// has one place to go to.
fn unique(time: &str, name: &str, used: &mut HashSet<String>) -> String {
    let base = if name.is_empty() { time.to_string() } else { format!("{time} · {name}") };
    let mut text = base.clone();
    let mut n = 2;
    while used.contains(&text) {
        text = format!("{base} ({n})");
        n += 1;
    }
    used.insert(text.clone());
    text
}

/// The text of a note from its parts. `by_day`: a heading before the first message of each day (a
/// note that is not of one day: a saved range, a thread).
pub fn render(doc: &Doc, by_day: bool) -> String {
    let out = render_messages(doc, by_day);
    match &doc.foreign {
        // the line of a newer Shale, whole and last (OWN-027)
        Some(line) => format!("{}\n\n{line}\n", out.trim_end_matches('\n')),
        None => out,
    }
}

/// Where each text of [`Doc::own`] goes: before which message (the number of messages: after the last), in the order they are written. It stays after the message it was below when that
/// is of its day, else it is at the start of its day; a text whose day has no message any more stands where the day would.
fn places(doc: &Doc, by_day: bool) -> Vec<(usize, &Own)> {
    let mut out: Vec<(usize, bool, &Own)> = doc
        .own
        .iter()
        .map(|o| {
            let above = doc.msgs.iter().position(|m| Some(&m.anchor) == o.after.as_ref() && (!by_day || day_of(m) == o.day));
            let day = || doc.msgs.iter().position(|m| day_of(m) == o.day).or_else(|| doc.msgs.iter().position(|m| day_of(m) > o.day.as_str())).unwrap_or(doc.msgs.len());
            (above.map_or_else(day, |i| i + 1), above.is_none(), o)
        })
        .collect();
    out.sort_by(|a, b| {
        let days = || if a.1 { a.2.day.cmp(&b.2.day) } else { std::cmp::Ordering::Equal };
        (a.0, a.1).cmp(&(b.0, b.1)).then_with(days)
    });
    out.into_iter().map(|(i, _, o)| (i, o)).collect()
}

/// Writes the texts of `own` that go before the message `i`; `shown` is the day the headings above give, as [`parse`] reads it.
fn write_own(out: &mut String, own: &[(usize, &Own)], i: usize, shown: &mut Option<String>) {
    for (_, o) in own.iter().filter(|(at, _)| *at == i) {
        let line = o.text.lines().next().unwrap_or("");
        if let Some(d) = day_heading(line).filter(|d| t::parse_ymd(d).is_some() && (is_plain_heading(line, d) || *d == o.day)) {
            *shown = Some(d.to_string());
        }
        out.push_str(&o.text);
    }
}

fn render_messages(doc: &Doc, by_day: bool) -> String {
    let mut out = match (&doc.nav, doc.pre.lines().position(|l| l.starts_with("# "))) {
        (Some(nav), Some(i)) => {
            let mut lines: Vec<&str> = doc.pre.lines().collect();
            lines.insert(i + 1, "");
            lines.insert(i + 2, nav);
            // (a person's line right under the title gets a blank line, or the next write would)
            if lines.get(i + 3).is_some_and(|l| !l.trim().is_empty()) {
                lines.insert(i + 3, "");
            }
            lines.join("\n")
        }
        (Some(nav), None) => format!("{}\n\n{nav}", doc.pre),
        (None, _) => doc.pre.clone(),
    };
    if doc.msgs.is_empty() && doc.own.is_empty() {
        out.push('\n');
        return out;
    }
    out.push_str("\n\n");
    let mut before: Option<&Msg> = None;
    let mut used: HashSet<String> = HashSet::new();
    let own = places(doc, by_day);
    let mut shown: Option<String> = None;
    for (i, m) in doc.msgs.iter().enumerate() {
        write_own(&mut out, &own, i, &mut shown);
        let date = day_of(m);
        let time = m.stamp.get(11..16).unwrap_or("00:00");
        let new_day = before.is_none_or(|b| day_of(b) != date);
        if by_day && shown.as_deref() != Some(date) {
            out.push_str(&format!("{}\n\n", heading_of(date)));
            shown = Some(date.to_string());
        }
        let continues = before.is_some_and(|b| !new_day && !m.user.is_empty() && b.user == m.user && (0..=GROUP_MINUTES).contains(&(minutes(&m.stamp) - minutes(&b.stamp))));
        if continues {
            out.push_str(&format!("*{time}*\n\n"));
        } else {
            out.push_str(&format!("{HEAD_MARK}{}\n\n", unique(time, &m.name, &mut used)));
            if let Some(line) = user_line_of(&m.user) {
                out.push_str(&line);
                out.push_str("\n\n");
            }
        }
        // (a line of a message that would be read as the layout gets a backslash, whoever wrote it: else it would be a message of its own the next time the note is read, OWN-005)
        let body: Vec<String> = m.body.lines().map(defang).collect();
        out.push_str(&with_id(&body.join("\n"), &m.anchor));
        m.blocks.iter().for_each(|b| out.push_str(&format!("\n\n{}", blocks::wrap(b))));
        out.push_str("\n\n");
        before = Some(m);
    }
    write_own(&mut out, &own, doc.msgs.len(), &mut shown);
    if let Some(nav) = &doc.nav {
        if !out.ends_with("\n\n") {
            out.push('\n');
        }
        out.push_str(nav);
        out.push('\n');
    } else {
        out.truncate(out.trim_end().len());
        out.push('\n');
    }
    let entries: Vec<Entry> = doc.msgs.iter().filter_map(|m| doc.line.iter().find(|e| e.id == m.anchor).cloned()).collect();
    if entries.is_empty() {
        out
    } else {
        attach(&out, &entries)
    }
}

/// Put the messages in time order: by the minute of the header, then by the seconds a message
/// carries; messages of one time keep the order they have.
pub fn sort(msgs: &mut [Msg]) {
    msgs.sort_by(|a, b| (&a.stamp, a.sec).cmp(&(&b.stamp, b.sec)));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(id: &str, stamp: &str, user: &str, body: &str) -> Msg {
        Msg { anchor: format!("m-{id:0>16}"), stamp: stamp.into(), sec: 0, name: user.trim_start_matches('@').into(), user: user.into(), body: body.into(), blocks: vec![] }
    }

    fn doc(msgs: Vec<Msg>) -> Doc {
        Doc { pre: "---\ndate: 2026-11-27\n---\n\n# Room".into(), msgs, own: vec![], nav: None, line: vec![], foreign: None }
    }

    /// The lines of a note that start a message, or a group.
    fn starts(t: &str) -> Vec<&str> {
        t.lines().filter(|l| starts_message(l)).collect()
    }

    // spec: CHAT-432, CHAT-433
    #[test]
    fn day_headings_and_the_line_to_the_neighbours_are_recognised_exactly() {
        assert_eq!(day_heading("## 2026-11-27 Fri"), Some("2026-11-27"));
        assert_eq!(day_heading("## 2026-11-27"), Some("2026-11-27"));
        assert_eq!(day_heading("## 2026-11-271"), None);
        assert_eq!(day_heading("# 2026-11-27"), None);
        assert_eq!(day_heading("## Plans 2026-11-27"), None);
        assert_eq!(nav_line(Some("A"), Some("B")).as_deref(), Some("← [[A]] · [[B]] →"));
        assert_eq!(nav_line(Some("A"), None).as_deref(), Some("← [[A]]"));
        assert_eq!(nav_line(None, Some("B")).as_deref(), Some("[[B]] →"));
        assert_eq!(nav_line(None, None), None);
        for l in ["← [[A]] · [[B]] →", "← [[A]]", "[[B]] →"] {
            assert!(is_nav(l), "{l}");
        }
        assert!(!is_nav("see [[A]]") && !is_nav("← back") && !is_nav("a → b"));
    }

    // spec: CHAT-432
    #[test]
    fn a_new_sender_starts_a_small_heading_and_a_message_of_the_same_sender_within_minutes_only_its_time() {
        let d = doc(vec![
            msg("1", "2026-11-27 09:12", "@ada:x", "Good morning"),
            msg("2", "2026-11-27 09:14", "@ada:x", "and a second thought"),
            msg("3", "2026-11-27 09:16", "@ben:x", "Hello Ada"),
            msg("4", "2026-11-27 09:17", "@ada:x", "Hi Ben"),
            msg("5", "2026-11-27 09:30", "@ada:x", "after a pause"),
        ]);
        let t = render(&d, false);
        assert_eq!(starts(&t), ["#### 09:12 · ada:x", "*09:14*", "#### 09:16 · ben:x", "#### 09:17 · ada:x", "#### 09:30 · ada:x"][..], "{t}");
        assert!(t.contains("#### 09:12 · ada:x\n\n*@ada:x*\n\nGood morning ^m-0000000000000001\n\n*09:14*\n\nand a second thought ^m-0000000000000002\n\n"), "{t}");
        assert!(!t.contains("## 2026") && !t.lines().any(|l| l.starts_with("#### ") && l.contains('^')), "a note of one day has no day heading and no id is on a heading: {t}");
        // what was written reads back as it was, and writes the same text again
        let back = parse(&t);
        assert_eq!(back.msgs, d.msgs);
        assert_eq!(render(&back, false), t);
    }

    // spec: CHAT-432
    #[test]
    fn the_block_id_ends_the_last_line_of_a_message_or_stands_on_a_line_of_its_own_when_that_line_cannot_take_it() {
        let d = doc(vec![
            msg("1", "2026-11-27 09:00", "@ada:x", "one line"),
            msg("2", "2026-11-27 09:01", "@ada:x", "first\n\nlast paragraph\nlast line\n\nReactions: 👍 1 (Ben)"),
            msg("3", "2026-11-27 09:02", "@ada:x", "text\n\n![[z_media/2026/11/a.png]]"),
            msg("4", "2026-11-27 09:03", "@ada:x", "> [!warning] Unable to decrypt"),
            msg("5", "2026-11-27 09:04", "@ada:x", "```\ncode\n```"),
            msg("6", "2026-11-27 09:05", "@ada:x", ""),
            msg("7", "2026-11-27 09:06", "@ada:x", "[[z_media/2026/11/a.pdf]]"),
        ]);
        let t = render(&d, false);
        for want in [
            "one line ^m-0000000000000001\n",
            "last paragraph\nlast line\n\nReactions: 👍 1 (Ben) ^m-0000000000000002\n",
            "![[z_media/2026/11/a.png]]\n\n^m-0000000000000003\n",
            "> [!warning] Unable to decrypt\n\n^m-0000000000000004\n",
            "```\ncode\n```\n\n^m-0000000000000005\n",
            "*09:05*\n\n^m-0000000000000006\n",
            "[[z_media/2026/11/a.pdf]]\n\n^m-0000000000000007\n",
        ] {
            assert!(t.contains(want), "{want:?} in {t}");
        }
        let back = parse(&t);
        assert_eq!(back.msgs, d.msgs, "{t}");
        assert_eq!(render(&back, false), t);
        assert_eq!(notes_anchors(&t).len(), 7);
    }

    fn notes_anchors(t: &str) -> Vec<String> {
        super::super::notes::anchors(t)
    }

    // spec: CHAT-432
    #[test]
    fn the_same_time_and_sender_again_gets_a_counter_so_that_a_heading_link_has_one_place() {
        let d = doc(vec![
            msg("1", "2026-11-27 09:12", "@ben:x", "one"),
            msg("2", "2026-11-27 09:12", "@ada:x", "two"),
            msg("3", "2026-11-27 09:12", "@ben:x", "three"),
            msg("4", "2026-11-27 09:12", "@ada:x", "four"),
            msg("5", "2026-11-27 09:12", "@ben:x", "five"),
        ]);
        let t = render(&d, false);
        let heads: Vec<&str> = t.lines().filter(|l| l.starts_with("#### ")).collect();
        assert_eq!(heads, ["#### 09:12 · ben:x", "#### 09:12 · ada:x", "#### 09:12 · ben:x (2)", "#### 09:12 · ada:x (2)", "#### 09:12 · ben:x (3)"]);
        for want in ["09:12 · ben:x", "09:12 · ben:x (2)", "09:12 · ada:x (2)", "09:12 · ben:x (3)"] {
            let at = crate::markdown::find_heading(&t, want).unwrap_or_else(|| panic!("{want}: {t}"));
            assert_eq!(t.lines().nth(at), Some(format!("#### {want}").as_str()), "a heading link has one place");
        }
        let back = parse(&t);
        assert_eq!(back.msgs, d.msgs, "the counter is no part of the name");
        assert_eq!(render(&back, false), t);
        // a sender whose name ends so, with nothing above it, keeps the name
        let own = doc(vec![msg("1", "2026-11-27 09:12", "@x:y", "a")]);
        let mut named = own.clone();
        named.msgs[0].name = "Ben (2)".into();
        assert_eq!(parse(&render(&named, false)).msgs[0].name, "Ben (2)");
    }

    // spec: CHAT-432
    #[test]
    fn a_note_of_several_days_has_a_heading_per_day_and_a_new_day_never_continues_a_heading() {
        let mut d = doc(vec![msg("1", "2026-11-27 23:58", "@ada:x", "late"), msg("2", "2026-11-28 00:01", "@ada:x", "after midnight")]);
        d.pre = "---\ndate: 2026-11-27 23:58\n---\n\n# Room".into();
        let t = render(&d, true);
        assert!(t.contains("\n## 2026-11-27 Fri\n\n#### 23:58 · ada:x\n") && t.contains("\n## 2026-11-28 Sat\n\n#### 00:01 · ada:x\n"), "{t}");
        let back = parse(&t);
        assert_eq!(back.msgs, d.msgs, "the day of a message comes from its heading");
        assert_eq!(render(&back, true), t);
    }

    // spec: CHAT-432, CHAT-433
    #[test]
    fn the_line_to_the_neighbours_is_at_the_top_and_the_bottom_and_stays_out_of_the_last_message() {
        let mut d = doc(vec![msg("1", "2026-11-27 09:12", "@ada:x", "one"), msg("2", "2026-11-27 10:12", "@ben:x", "two")]);
        d.nav = nav_line(Some("Room 2026-11-26"), Some("Room 2026-11-28"));
        let t = render(&d, false);
        assert!(t.contains("# Room\n\n← [[Room 2026-11-26]] · [[Room 2026-11-28]] →\n\n#### 09:12"), "{t}");
        assert!(t.ends_with("two ^m-0000000000000002\n\n← [[Room 2026-11-26]] · [[Room 2026-11-28]] →\n"), "{t}");
        let back = parse(&t);
        assert_eq!(back.nav, d.nav);
        assert_eq!(back.msgs[1].body, "two");
        assert_eq!(back.pre, d.pre);
        assert_eq!(render(&back, false), t);
        // no neighbour: no line
        let mut none = back;
        none.nav = None;
        assert!(!render(&none, false).contains('←'));
    }

    // spec: CHAT-432
    #[test]
    fn messages_are_put_in_time_order_and_those_of_one_minute_by_their_seconds() {
        let mut a = msg("1", "2026-11-27 09:12", "@ada:x", "a");
        a.sec = 40;
        let mut b = msg("2", "2026-11-27 09:12", "@ben:x", "b");
        b.sec = 5;
        let c = msg("3", "2026-11-27 08:00", "@ada:x", "c");
        let mut all = vec![a, b, c];
        sort(&mut all);
        assert_eq!(all.iter().map(|m| m.body.as_str()).collect::<Vec<_>>(), ["c", "b", "a"]);
    }

    // spec: CHAT-432, CHAT-433
    #[test]
    fn the_notes_of_the_screenshot_are_what_the_archive_writes() {
        let dir = ["docs", "screenshots", "fixtures", "chat-archive-vault", "Chat", "ada.example.org", "Development", "2026-11"].iter().fold(std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")), |p, part| p.join(part));
        let mut seen = 0;
        for day in ["26", "27", "28"] {
            let text = std::fs::read_to_string(dir.join(format!("Development 2026-11-{day}.md"))).unwrap().replace("\r\n", "\n");
            let doc = parse(&text);
            assert!(doc.nav.is_some() && !doc.msgs.is_empty());
            assert_eq!(render(&doc, false), text, "the note of the 2026-11-{day} reads back and is written as it is");
            assert_eq!(super::super::notes::refresh(&text), text, "its counters are right");
            seen += doc.msgs.len();
            // a link to a sender's heading finds it (LINK-015)
            if day == "27" {
                let line = crate::markdown::find_heading(&text, "09:12 · ben weber").expect("the heading of Ben at 09:12");
                assert_eq!(text.lines().nth(line), Some("#### 09:12 · Ben Weber"));
            }
        }
        assert_eq!(seen, 11);
    }

    // spec: CHAT-432
    #[test]
    fn the_merged_daily_layout_with_bold_headers_and_the_first_form_are_read_and_written_in_the_new_layout() {
        // the daily layout before the headings: `**09:12** Name · @user ^m-…` and `*09:14* ^m-…` under it
        let daily = "---\ndate: 2026-11-27\n---\n\n# Room\n\n← [[Room 2026-11-26]]\n\n**09:12** Ben Weber · @ben:x ^m-0000000000000001\n\nfirst ^m-fake\n\n*09:14* ^m-0000000000000002\n\nsecond\n\n**09:20** Ada · @ada:x ^m-0000000000000003\n\n> ↩ **Ben**: first\n\nthird\n\n← [[Room 2026-11-26]]\n";
        let d = parse(daily);
        assert_eq!(d.nav.as_deref(), Some("← [[Room 2026-11-26]]"));
        assert_eq!(d.msgs.len(), 3, "{:?}", d.msgs);
        assert_eq!((d.msgs[1].stamp.as_str(), d.msgs[1].name.as_str(), d.msgs[1].user.as_str(), d.msgs[1].body.as_str()), ("2026-11-27 09:14", "Ben Weber", "@ben:x", "second"));
        assert_eq!(d.msgs[0].body, "first ^m-fake", "text that is no header stays text");
        assert_eq!(d.msgs[2].user, "@ada:x");
        let t = render(&d, false);
        assert_eq!(starts(&t), ["#### 09:12 · Ben Weber", "*09:14*", "#### 09:20 · Ada"][..], "{t}");
        assert_eq!(parse(&t), d, "{t}");
        assert_eq!(render(&parse(&t), false), t);
        // the first version: `**Name** · 2026-11-20 14:05 · @user ^m-…`, with text around the messages
        let text = "---\ntype: chat-archive\ndate: 2026-11-20\nmonth: 2026-11\n---\n\n# Dev – 2026-11\n\nMy own paragraph.\n\n**Ada** · 2026-11-20 14:05 · @ada:x ^m-0000000000000001\n\nfirst\n\n**Ben** · 2026-11-21 08:00 · @ben:x ^m-0000000000000002\n\nsecond\n";
        let d = parse(text);
        assert!(d.pre.ends_with("# Dev – 2026-11\n\nMy own paragraph."), "{:?}", d.pre);
        assert_eq!(d.msgs.len(), 2);
        assert_eq!((d.msgs[0].stamp.as_str(), d.msgs[0].name.as_str(), d.msgs[0].user.as_str(), d.msgs[0].body.as_str()), ("2026-11-20 14:05", "Ada", "@ada:x", "first"));
        assert_eq!((d.msgs[1].stamp.as_str(), d.msgs[1].name.as_str()), ("2026-11-21 08:00", "Ben"));
        let t = render(&d, true);
        assert!(t.contains("My own paragraph.\n\n## 2026-11-20 Fri\n\n#### 14:05 · Ada\n\n*@ada:x*\n\nfirst ^m-0000000000000001"), "{t}");
        assert!(starts_message("**Ada** · 2026-11-20 14:05 · @ada:x ^m-0000000000000001") && !starts_message("**Ada** · 2026-11-20 14:05 · @ada:x"));
    }

    // spec: CHAT-405, CHAT-432
    #[test]
    fn text_that_looks_like_the_layout_is_not_taken_for_it_and_a_start_without_an_id_is_text() {
        for line in ["#### 09:12 · Ben", "*09:14*", "*@ben:x*", "## 2026-11-27 Fri", "**09:12** Ben · @ben:x", "**Ben** · 2026-11-20 14:05 · @ben:x"] {
            assert!(is_structure(line), "{line}");
        }
        for line in ["#### Notes", "####", "*09:1*", "**Release plan**: see [the plan](https://x)", "*@*", "just text"] {
            assert!(!is_structure(line), "{line}");
        }
        // by hand: a heading with no id under the last message stays with it, one above all of them stays above
        let text = "---\ndate: 2026-11-27\n---\n\n# Room\n\n#### 08:00 · Nobody\n\nnotes\n\n#### 09:12 · Ben\n\n*@ben:x*\n\nhello ^m-0000000000000001\n\n#### 09:30 · Ada\n\nunfinished\n";
        let d = parse(text);
        assert_eq!(d.msgs.len(), 1);
        assert_eq!(d.msgs[0].body, "hello\n\n#### 09:30 · Ada\n\nunfinished");
        assert!(d.pre.ends_with("#### 08:00 · Nobody\n\nnotes"), "{:?}", d.pre);
        let again = render(&d, false);
        assert_eq!(render(&parse(&again), false), again, "{again}");
        assert!(again.contains("hello\n\n\\#### 09:30 · Ada\n\nunfinished ^m-0000000000000001"), "{again}");
    }
}
