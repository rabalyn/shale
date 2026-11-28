//! The layout of an archive note as a chat transcript (CHAT-426): the messages in time order, each
//! with a header of its time and sender (`**14:05** Ada Demo · @ada:demo.test ^m-…`), a message that
//! follows one of the same sender within [`GROUP_MINUTES`] with only its time (`*14:07* ^m-…`), a
//! heading per day in a note of more than one day, and the line to the neighbouring days of a
//! daily note at the top and the bottom.
//!
//! A note is read into a [`Doc`] (the text above the messages, the messages, the line of
//! neighbours) and written from it again, so a message that arrives late, or an older page, lands
//! at its place in time. Pure: the text in, the text out. Reading what [`render`] wrote and
//! writing it again gives the same text, which is what makes the archive idempotent (CHAT-410).

use super::render::{anchor_of_line, Msg};
use crate::calendar::time as t;

/// A message follows the one before it under the same header when it is by the same sender, on
/// the same day, and at most this many minutes later.
pub const GROUP_MINUTES: i64 = 5;

/// A note read into its parts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Doc {
    /// everything above the first message (front matter, title, what a person wrote), without the
    /// line of neighbours and without trailing blank lines
    pub pre: String,
    pub msgs: Vec<Msg>,
    /// the line to the neighbouring days (CHAT-427), kept at the top and the bottom
    pub nav: Option<String>,
}

/// The date of a day heading (`## 2026-11-20 Fri`), when the line is one.
pub fn day_heading(line: &str) -> Option<&str> {
    let rest = line.strip_prefix("## ")?;
    let date = rest.get(..10)?;
    let ok = date.bytes().enumerate().all(|(i, b)| if i == 4 || i == 7 { b == b'-' } else { b.is_ascii_digit() });
    (ok && (rest.len() == 10 || rest[10..].starts_with(' '))).then_some(date)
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

/// The message a header line starts. `day`: the day the message is on when the header names only the
/// time; `before`: the message above it, whose sender a header of only the time continues.
fn parse_head(line: &str, id: &str, day: &str, before: Option<&Msg>) -> Msg {
    let head = line.trim_end().rsplit_once(" ^").map_or(line, |h| h.0);
    let make = |stamp: String, name: &str, user: &str| Msg { anchor: id.to_string(), stamp, sec: 0, name: name.to_string(), user: user.to_string(), body: String::new() };
    // `*14:07*`: the time only, the sender is the one above
    if let Some(time) = head.strip_prefix('*').and_then(|h| h.strip_suffix('*')).filter(|h| valid_hhmm(h)) {
        let (name, user) = before.map(|b| (b.name.as_str(), b.user.as_str())).unwrap_or(("", ""));
        return make(format!("{day} {time}"), name, user);
    }
    let inner = head.strip_prefix("**").unwrap_or(head);
    // the first form: `**Name** · 2026-11-20 14:05 · @user`
    let mut parts = inner.rsplit(" · ");
    let (user, stamp) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    if stamp.len() == 16 && crate::thread::date_key(stamp).len() == 16 {
        let name = inner.rsplit_once(" · ").and_then(|h| h.0.rsplit_once(" · ")).map_or("", |h| h.0);
        return make(stamp.to_string(), name.strip_suffix("**").unwrap_or(name), user);
    }
    // `**14:05** Name · @user`
    if let Some((time, rest)) = inner.split_once("** ").filter(|(t, _)| valid_hhmm(t)) {
        let (name, user) = rest.rsplit_once(" · ").unwrap_or((rest, ""));
        return make(format!("{day} {time}"), name, user);
    }
    make(format!("{day} 00:00"), inner.trim_end_matches("**"), "")
}

/// Read a note.
pub fn parse(text: &str) -> Doc {
    let first_day = super::notes::front_value(text, "date").and_then(|d| d.get(..10).map(String::from)).filter(|d| t::parse_ymd(d).is_some()).unwrap_or_else(|| "0000-00-00".into());
    let mut day = first_day;
    let mut pre_end: Option<usize> = None;
    let mut msgs: Vec<Msg> = vec![];
    let mut open: Option<(Msg, usize)> = None;
    let close = |open: &mut Option<(Msg, usize)>, msgs: &mut Vec<Msg>, end: usize| {
        if let Some((mut m, from)) = open.take() {
            m.body = text[from..end.max(from)].trim().to_string();
            msgs.push(m);
        }
    };
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let l = line.trim_end_matches(['\n', '\r']);
        if let Some(d) = day_heading(l) {
            close(&mut open, &mut msgs, at);
            pre_end.get_or_insert(at);
            day = d.to_string();
        } else if let Some(id) = anchor_of_line(l) {
            close(&mut open, &mut msgs, at);
            pre_end.get_or_insert(at);
            let m = parse_head(l, id, &day, msgs.last());
            open = Some((m, at + line.len()));
        }
        at += line.len();
    }
    close(&mut open, &mut msgs, text.len());
    let mut nav = None;
    if let Some(last) = msgs.last_mut() {
        let lines: Vec<&str> = last.body.lines().collect();
        if lines.last().is_some_and(|l| is_nav(l)) {
            nav = Some(lines[lines.len() - 1].trim().to_string());
            last.body = lines[..lines.len() - 1].join("\n").trim().to_string();
        }
    }
    let mut pre: Vec<&str> = text[..pre_end.unwrap_or(text.len())].lines().collect();
    if let Some(i) = pre.iter().position(|l| is_nav(l)) {
        nav.get_or_insert_with(|| pre[i].trim().to_string());
        pre.remove(i);
        if i > 0 && i < pre.len() && pre[i - 1].trim().is_empty() && pre[i].trim().is_empty() {
            pre.remove(i);
        }
    }
    Doc { pre: pre.join("\n").trim_end().to_string(), msgs, nav }
}

/// The header line of a message.
fn head(m: &Msg, continues: bool) -> String {
    let time = m.stamp.get(11..16).unwrap_or("00:00");
    if continues {
        format!("*{time}* ^{}", m.anchor)
    } else if m.user.is_empty() {
        format!("**{time}** {} ^{}", m.name, m.anchor)
    } else {
        format!("**{time}** {} · {} ^{}", m.name, m.user, m.anchor)
    }
}

/// The text of a note from its parts. `by_day`: a heading before the first message of each day (a
/// note that is not of one day: a saved range, a thread).
pub fn render(doc: &Doc, by_day: bool) -> String {
    let mut out = match (&doc.nav, doc.pre.lines().position(|l| l.starts_with("# "))) {
        (Some(nav), Some(i)) => {
            let mut lines: Vec<&str> = doc.pre.lines().collect();
            lines.insert(i + 1, "");
            lines.insert(i + 2, nav);
            lines.join("\n")
        }
        (Some(nav), None) => format!("{}\n\n{nav}", doc.pre),
        (None, _) => doc.pre.clone(),
    };
    if doc.msgs.is_empty() {
        out.push('\n');
        return out;
    }
    out.push_str("\n\n");
    let mut before: Option<&Msg> = None;
    for m in &doc.msgs {
        let date = m.stamp.get(..10).unwrap_or("");
        let new_day = before.is_none_or(|b| b.stamp.get(..10) != Some(date));
        if by_day && new_day {
            let days = t::parse_ymd(date).unwrap_or(0);
            out.push_str(&format!("## {date} {}\n\n", t::WEEKDAYS[t::weekday(days) as usize]));
        }
        let continues = before.is_some_and(|b| !new_day && !m.user.is_empty() && b.user == m.user && (0..=GROUP_MINUTES).contains(&(minutes(&m.stamp) - minutes(&b.stamp))));
        out.push_str(&head(m, continues));
        out.push_str("\n\n");
        if !m.body.is_empty() {
            out.push_str(&m.body);
            out.push_str("\n\n");
        }
        before = Some(m);
    }
    if let Some(nav) = &doc.nav {
        out.push_str(nav);
        out.push('\n');
    } else {
        out.truncate(out.trim_end().len());
        out.push('\n');
    }
    out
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
        Msg { anchor: format!("m-{id:0>16}"), stamp: stamp.into(), sec: 0, name: user.trim_start_matches('@').into(), user: user.into(), body: body.into() }
    }

    fn doc(msgs: Vec<Msg>) -> Doc {
        Doc { pre: "---\ndate: 2026-11-27\n---\n\n# Room".into(), msgs, nav: None }
    }

    // spec: CHAT-426, CHAT-427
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

    // spec: CHAT-426
    #[test]
    fn one_sender_within_a_few_minutes_is_one_header_and_a_pause_or_another_sender_starts_a_new_one() {
        let d = doc(vec![
            msg("1", "2026-11-27 09:12", "@ada:x", "Good morning"),
            msg("2", "2026-11-27 09:14", "@ada:x", "and a second thought"),
            msg("3", "2026-11-27 09:16", "@ben:x", "Hello Ada"),
            msg("4", "2026-11-27 09:17", "@ada:x", "Hi Ben"),
            msg("5", "2026-11-27 09:30", "@ada:x", "after a pause"),
        ]);
        let t = render(&d, false);
        let heads: Vec<&str> = t.lines().filter(|l| anchor_of_line(l).is_some()).collect();
        assert_eq!(
            heads,
            ["**09:12** ada:x · @ada:x ^m-0000000000000001", "*09:14* ^m-0000000000000002", "**09:16** ben:x · @ben:x ^m-0000000000000003", "**09:17** ada:x · @ada:x ^m-0000000000000004", "**09:30** ada:x · @ada:x ^m-0000000000000005"],
            "{t}"
        );
        assert!(!t.contains("## "), "a note of one day has no day heading: {t}");
        // what was written reads back as it was, and writes the same text again
        let back = parse(&t);
        assert_eq!(back.msgs, d.msgs);
        assert_eq!(render(&back, false), t);
    }

    // spec: CHAT-426
    #[test]
    fn a_note_of_several_days_has_a_heading_per_day_and_a_new_day_never_continues_a_header() {
        let mut d = doc(vec![msg("1", "2026-11-27 23:58", "@ada:x", "late"), msg("2", "2026-11-28 00:01", "@ada:x", "after midnight")]);
        d.pre = "---\ndate: 2026-11-27 23:58\n---\n\n# Room".into();
        let t = render(&d, true);
        assert!(t.contains("\n## 2026-11-27 Fri\n\n**23:58** ") && t.contains("\n## 2026-11-28 Sat\n\n**00:01** "), "{t}");
        let back = parse(&t);
        assert_eq!(back.msgs, d.msgs, "the day of a message comes from its heading");
        assert_eq!(render(&back, true), t);
    }

    // spec: CHAT-426, CHAT-427
    #[test]
    fn the_line_to_the_neighbours_is_at_the_top_and_the_bottom_and_stays_out_of_the_last_message() {
        let mut d = doc(vec![msg("1", "2026-11-27 09:12", "@ada:x", "one"), msg("2", "2026-11-27 10:12", "@ben:x", "two")]);
        d.nav = nav_line(Some("Room 2026-11-26"), Some("Room 2026-11-28"));
        let t = render(&d, false);
        assert!(t.contains("# Room\n\n← [[Room 2026-11-26]] · [[Room 2026-11-28]] →\n\n**09:12**"), "{t}");
        assert!(t.ends_with("two\n\n← [[Room 2026-11-26]] · [[Room 2026-11-28]] →\n"), "{t}");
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

    // spec: CHAT-426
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

    // spec: CHAT-426, CHAT-427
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
        }
        assert_eq!(seen, 11);
    }

    // spec: CHAT-426
    #[test]
    fn the_first_form_of_the_header_is_read_with_its_full_time_and_text_around_the_messages_is_kept() {
        let text = "---\ntype: chat-archive\ndate: 2026-11-20\nmonth: 2026-11\n---\n\n# Dev – 2026-11\n\nMy own paragraph.\n\n**Ada** · 2026-11-20 14:05 · @ada:x ^m-0000000000000001\n\nfirst\n\n**Ben** · 2026-11-21 08:00 · @ben:x ^m-0000000000000002\n\nsecond\n";
        let d = parse(text);
        assert!(d.pre.ends_with("# Dev – 2026-11\n\nMy own paragraph."), "{:?}", d.pre);
        assert_eq!(d.msgs.len(), 2);
        assert_eq!((d.msgs[0].stamp.as_str(), d.msgs[0].name.as_str(), d.msgs[0].user.as_str(), d.msgs[0].body.as_str()), ("2026-11-20 14:05", "Ada", "@ada:x", "first"));
        assert_eq!((d.msgs[1].stamp.as_str(), d.msgs[1].name.as_str()), ("2026-11-21 08:00", "Ben"));
        let t = render(&d, true);
        assert!(t.contains("My own paragraph.\n\n## 2026-11-20 Fri\n\n**14:05** Ada · @ada:x ^m-0000000000000001\n\nfirst"), "{t}");
    }
}
