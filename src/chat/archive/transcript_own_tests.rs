//! A person's lines in a note of the archive, at every place of it (CHAT-432, #1897): nothing that Shale does to a neighbouring message loses one.

use super::render::{anchor, Msg};
use super::transcript::{self, Doc};
use super::{follow, notes, owned};
use crate::own::line::Entry;

const DAYS: [&str; 3] = ["2026-11-20", "2026-11-21", "2026-11-23"];

fn event(n: u32) -> String {
    format!("$event{n}")
}

fn msg(n: u32, stamp: &str, who: &str, body: &str) -> Msg {
    Msg { anchor: anchor(&event(n)), stamp: stamp.into(), sec: 0, name: who.into(), user: format!("@{who}:x"), body: body.into(), blocks: vec![] }
}

fn written(kind: notes::Kind, date: &str, msgs: Vec<Msg>, nav: Option<&str>, by_day: bool) -> String {
    let line = msgs.iter().map(|m| Entry::new(m.anchor.clone(), crate::own::canon::value(&owned::hashed(m)))).collect();
    transcript::render(&Doc { pre: format!("---\ntype: {}\ndate: {date}\n---\n\n# Room\n\nabove", kind.type_name()), msgs, own: vec![], nav: nav.map(String::from), line, foreign: None }, by_day)
}

/// A saved range of three days, of which the middle one has one message.
fn range() -> String {
    let [a, b, c] = DAYS;
    let msgs = vec![
        msg(1, &format!("{a} 09:00"), "ada", "one"),
        msg(2, &format!("{a} 09:02"), "ada", "two\n\nmore"),
        msg(3, &format!("{b} 08:00"), "ben", "three"),
        msg(4, &format!("{c} 10:00"), "ada", "four"),
        msg(5, &format!("{c} 10:30"), "ben", "five"),
    ];
    written(notes::Kind::Messages, "2026-11-20 09:00", msgs, None, true)
}

fn daily(nav: Option<&str>) -> String {
    let msgs = vec![msg(1, "2026-11-20 09:00", "ada", "one"), msg(2, "2026-11-20 09:02", "ada", "two"), msg(3, "2026-11-20 10:00", "ben", "three")];
    written(notes::Kind::Archive, "2026-11-20", msgs, nav, false)
}

fn read_and_written(text: &str) -> String {
    transcript::render(&transcript::parse(text), !notes::is_daily(text))
}

fn ids(text: &str) -> Vec<String> {
    transcript::parse(text).msgs.into_iter().map(|m| m.anchor).collect()
}

/// `new` was written from a note with the person's words in it: they are there, the note reads back and a second write changes nothing.
fn check(new: &str, words: &[&str], what: &str) {
    for w in words {
        assert!(new.contains(w), "{w} is lost: {what}\n{new}");
    }
    assert_eq!(read_and_written(new), new, "a second write changes nothing: {what}");
}

/// Everything that Shale does to a note, done to `text`, which holds the person's `words`.
fn every_write(text: &str, words: &[&str], what: &str) {
    let by_day = !notes::is_daily(text);
    check(&read_and_written(text), words, what);
    let all = transcript::parse(text).msgs;
    // (a heading of the person's with a block id under it is the heading of a message: its words are the name of the sender, which the source gives)
    if all.iter().any(|m| words.iter().any(|w| m.name.contains(w))) {
        return;
    }
    for n in 1..=all.len() as u32 {
        let old = all.iter().find(|m| m.anchor == anchor(&event(n))).expect("every message is read");
        let mut with_file = old.clone();
        with_file.body = "text\n\n![[z_media/2026/11/a.png]]".into();
        with_file.blocks = vec![];
        let (new, _) = notes::replace_message_owned(text, &with_file).expect("the file is added");
        check(&new, words, &format!("a file added to message {n}, {what}"));
        let gone = follow::redact_keeping(text, &event(n)).expect("the message is deleted");
        check(&gone, words, &format!("message {n} deleted, {what}"));
        // the message is taken out altogether: what is not in its text stays
        let mut doc = transcript::parse(text);
        let taken = doc.msgs.remove(doc.msgs.iter().position(|m| m.anchor == anchor(&event(n))).unwrap());
        let left: Vec<&str> = words.iter().copied().filter(|w| !taken.body.contains(w)).collect();
        check(&transcript::render(&doc, by_day), &left, &format!("message {n} taken out, {what}"));
    }
    for stamp in ["2026-11-19 07:00", "2026-11-20 07:00", "2026-11-20 09:01", "2026-11-22 07:00", "2026-11-24 07:00"] {
        if !by_day && !stamp.starts_with("2026-11-20") {
            continue;
        }
        let m = owned::merge(text, &[msg(9, stamp, "cy", "new")], by_day);
        assert_eq!(m.added, 1);
        check(&m.text, words, &format!("a message of {stamp} added, {what}"));
        assert_eq!(ids(&m.text).len(), all.len() + 1, "{what}\n{}", m.text);
    }
}

// spec: CHAT-432, OWN-005
#[test]
fn chat_432_a_line_of_the_persons_at_every_place_of_a_note_survives_every_write() {
    let lines = [
        "MINE",
        "# MINE",
        "- MINE",
        "    MINE",
        "> MINE",
        "## MINE",
        "## 2026-11-20 MINE",
        "## 2026-11-20 Fri MINE",
        "## 2026-11-21 MINE",
        "## 2025-01-01 MINE",
        "## 2026-11-22 MINE",
        "## 2027-01-01 MINE",
        "## 2026-99-99 MINE",
        "#### 09:12 · MINE",
        "← [[MINE]]",
    ];
    for note in [range(), daily(None), daily(Some("← [[A]] · [[B]] →"))] {
        assert_eq!(read_and_written(&note), note, "a note without a person's line is written as it is");
        let have: Vec<&str> = note.lines().collect();
        let below_title = have.iter().position(|l| *l == "# Room").expect("the title") + 1;
        for at in below_title..=have.len() {
            for line in lines {
                for put in [vec![line], vec!["", line, ""], vec![line, "", "MORE"]] {
                    let text = [&have[..at], &put[..], &have[at..]].concat().join("\n") + "\n";
                    let words: &[&str] = if put.contains(&"MORE") { &["MINE", "MORE"] } else { &["MINE"] };
                    let what = format!("{put:?} at line {at} of\n{note}");
                    assert_eq!(ids(&text), ids(&note), "the messages are the same: {what}");
                    every_write(&text, words, &what);
                }
            }
        }
    }
}

// spec: CHAT-432
#[test]
fn chat_432_what_stands_below_a_day_heading_is_written_back_byte_for_byte() {
    let note = range();
    let day = "## 2026-11-21 Sat\n\n";
    for mine in [
        "## 2026-11-21 Sat\nmy line\n\n",
        "## 2026-11-21 Sat\n\n\nmy line  \n\n\n\n- and one more\n\n",
        // a heading that the person changed is not Shale's any more, and no second one is written above the messages
        "## 2026-11-21 Sat – workshop\n\n",
        "## 2026-11-21 Trip\n\nmy line\n\n",
        // a second heading of the same day, and days without a message
        "## 2026-11-21 Sat\n\nmy line\n\n## 2026-11-21 Sat\n\nmore\n\n",
        "## 2026-11-20 Fri\n\nmy line\n\n## 2026-11-21 Sat\n\n",
        "## 2026-11-21 Sat\n\n## 2025-01-01 long ago\n\nmy line\n\n",
        // a start of a message that has no block id is text
        "## 2026-11-21 Sat\n\n#### 07:00 · Nobody\n\nmy line\n\n",
    ] {
        let text = note.replacen(day, mine, 1);
        assert_ne!(text, note);
        assert_eq!(read_and_written(&text), text);
        let (old, new) = (transcript::parse(&note).msgs, transcript::parse(&text).msgs);
        assert_eq!(old, new, "every message has its day and its text: {mine}");
    }
    // below the last heading, with nothing after it
    let check = note.lines().last().unwrap();
    let last = note.replacen(check, &format!("## 2026-11-24 Tue\n\nplans for the day\n\n{check}"), 1);
    assert_eq!(read_and_written(&last), last);
    // the line ends of Windows change nothing of what is read
    let text = note.replacen(day, "## 2026-11-21 Sat\nmy line\n\n", 1);
    assert_eq!(transcript::parse(&text.replace('\n', "\r\n")).own, transcript::parse(&text).own);
}

// spec: CHAT-432
#[test]
fn chat_432_a_day_whose_messages_are_gone_keeps_its_heading_only_when_the_person_wrote_below_it() {
    let without = |text: &str| {
        let mut doc = transcript::parse(text);
        doc.msgs.retain(|m| !m.stamp.starts_with(DAYS[1]));
        transcript::render(&doc, true)
    };
    let note = range();
    assert!(!without(&note).contains("## 2026-11-21"), "Shale's own heading goes with the last message of the day");
    let mine = without(&note.replacen("## 2026-11-21 Sat\n\n", "## 2026-11-21 Sat\n\nmy line\n\n", 1));
    let at = |w: &str| mine.find(w).unwrap_or_else(|| panic!("{w}: {mine}"));
    assert!(at("## 2026-11-20 Fri") < at("## 2026-11-21 Sat") && at("## 2026-11-21 Sat") < at("my line") && at("my line") < at("## 2026-11-23 Mon"), "{mine}");
    // every message gone: what the person wrote is still there
    let mut doc = transcript::parse(&mine);
    doc.msgs.clear();
    assert!(transcript::render(&doc, true).contains("## 2026-11-21 Sat\n\nmy line\n"));
}
