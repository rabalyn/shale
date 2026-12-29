//! `{{event:…}}`, the keys a note keeps of its event and what Update works out from them (TPL-081 to TPL-083, TPL-086, #1215): the
//! expander and the pure functions of `event`, without a window or a calendar.

use super::event::{self, reply_stamp_is_later, value_of, with_replies, Change, EventValues, Field, Invitee, DATA, REPLY_STAMP, STAMP};
use super::expand::*;
use super::model::Template;
use crate::properties::{self, Value};

fn template(text: &str) -> Template {
    Template::parse("x", text).unwrap()
}

fn at(day: u32, hour: u32, minute: u32) -> Stamp {
    Stamp { year: 2026, month: 12, day, hour, minute, second: 0 }
}

fn values() -> EventValues {
    EventValues {
        key: "u1@x".into(),
        stamp: "2/20261201T080000Z".into(),
        title: "Standup".into(),
        start: Some(at(14, 9, 30)),
        end: Some(at(14, 10, 0)),
        all_day: false,
        location: "Room 4".into(),
        organizer: "[[Ada]]".into(),
        attendees: vec!["[[Jane Doe]] (accepted)".into(), "Bob (declined)".into()],
        description: "Line one\nLine two".into(),
        url: "https://x.example/m".into(),
        calendar: "Work".into(),
        people: vec![],
        more: Default::default(),
    }
}

fn ctx(event: Option<EventValues>) -> Context {
    Context { title: "Plan".into(), now: at(3, 9, 5), selection: String::new(), clipboard: String::new(), link: String::new(), week_monday: true, sink_keys: vec![], off_keys: vec![], event }
}

fn made(text: &str, mode: Mode, event: Option<EventValues>) -> Expanded {
    let answer = if event.is_some() { "u1@x" } else { "" };
    expand(&template(text), mode, &[answer.to_string()], &ctx(event))
}

// spec: TPL-081
#[test]
fn tpl_081_each_event_value_is_filled_from_the_event_and_another_name_stays() {
    let text =
        "title {{event:title}}|start {{event:start}}|end {{event:end}}|date {{event:date}}|time {{event:time}}|where {{event:location}}|org {{event:organizer}}|url {{event:url}}|cal {{event:calendar}}|x {{event:bogus}}|{{event:title:x}}";
    let e = made(text, Mode::Insert, Some(values()));
    for part in ["title Standup", "start 2026-12-14 09:30", "end 2026-12-14 10:00", "date 2026-12-14", "time 09:30", "where Room 4", "org [[Ada]]", "url https://x.example/m", "cal Work", "x {{event:bogus}}", "{{event:title:x}}"] {
        assert!(e.text.contains(part), "{part} in {}", e.text);
    }
    assert!(e.text.contains("---"), "a note made with an event has the keys of TPL-083 in front");
    let formatted = made("{{event:start:DD.MM. HH:mm}} to {{event:end:HH:mm}}", Mode::Insert, Some(values())).text;
    assert!(formatted.contains("14.12. 09:30 to 10:00"), "{formatted}");
    let allday = EventValues { all_day: true, ..values() };
    let e = made("{{event:start}}|{{event:time}}|", Mode::Insert, Some(allday)).text;
    assert!(e.contains("2026-12-14||"), "an all-day event has a date and no time: {e}");
}

// spec: TPL-081
#[test]
fn tpl_081_a_value_is_safe_in_the_front_matter_a_heading_and_a_callout() {
    let hostile = EventValues { title: "Q&A: plan #1\nkey: injected".into(), description: "Line one\n\nLine three".into(), ..values() };
    let e = made("---\ntitle: {{event:title}}\n---\n# {{event:title}}\n> [!info] {{event:title}}\n> {{event:description}}\n", Mode::NewNote, Some(hostile));
    assert!(e.text.contains("title: \"Q&A: plan #1, key: injected\"\n"), "one safe scalar: {}", e.text);
    assert!(!e.text.contains("\nkey: injected"), "no key can come out of a value");
    assert!(e.text.contains("# Q&A: plan #1, key: injected\n"), "one line in a heading");
    assert!(e.text.contains("> [!info] Q&A: plan #1\n> key: injected\n"), "a line of a single-line value stays in the callout: {}", e.text);
    assert!(e.text.contains("> Line one\n>\n> Line three\n"), "every line of a multi-line value has the prefix of the callout: {}", e.text);
}

// spec: TPL-081
#[test]
fn tpl_081_no_event_leaves_every_event_value_but_the_title_empty_and_the_file_name_falls_back() {
    let t = template("---\ntemplate:\n  filename: \"{{event:date}} {{event:title}}\"\n---\nT:{{event:title}}|{{event:start}}|{{event:location}}|\n");
    let none = expand(&t, Mode::NewNote, &[String::new()], &ctx(None));
    assert_eq!(none.text, format!("T:{}|||\n", crate::i18n::tr("tpl-event-fallback-title")), "the title is the word for a meeting, the rest is empty (TPL-094): {:?}", none.text);
    assert_eq!(none.file_name, format!("2026-12-03 {}", crate::i18n::tr("tpl-event-fallback-title")), "today's date and the word for a meeting");
    let some = expand(&t, Mode::NewNote, &["u1@x".to_string()], &ctx(Some(values())));
    assert_eq!(some.file_name, "2026-12-14 Standup");
    assert_eq!(prompts(&t, Mode::NewNote).iter().filter(|p| p.event).count(), 1, "the template asks once for an event, whatever the number of placeholders");
}

// spec: TPL-082
#[test]
fn tpl_082_each_attendee_line_carries_the_reply_status() {
    let e = made("## Attendees\n- {{event:attendees}}\n\n## Notes\n", Mode::Insert, Some(values()));
    assert!(e.text.contains("## Attendees\n- [[Jane Doe]] (accepted)\n- Bob (declined)\n\n## Notes\n"), "one line per attendee with the prefix repeated: {}", e.text);
    let none = made("## Attendees\n- {{event:attendees}}\n\n## Notes\n", Mode::Insert, None);
    assert_eq!(none.text, "## Attendees\n\n## Notes\n", "no event: the whole line is left out");
}

// spec: TPL-083
#[test]
fn tpl_083_the_made_note_has_the_event_uid_in_its_front_matter() {
    let e = made("---\nlocation: {{event:location}}\n---\nBody {{cursor}}here\n", Mode::NewNote, Some(values()));
    assert!(e.text.starts_with("---\nlocation: Room 4\nevent: "), "{}", e.text);
    assert_eq!(event::key_of(&e.text).as_deref(), Some("u1@x"));
    assert_eq!(event::value_of(&e.text, event::STAMP).as_deref(), Some("2/20261201T080000Z"));
    let snapshot = event::read_snapshot(&e.text).entries;
    assert_eq!(snapshot, [event::Entry { key: "location".into(), field: "location".into(), value: "Room 4".into() }], "the values the template wrote into front matter keys");
    assert!(e.text[e.cursor..].starts_with("here"), "the cursor stays where {{cursor}} was: {:?}", &e.text[e.cursor..]);
    let bare = made("Body {{event:title}}\n", Mode::NewNote, Some(values()));
    assert!(bare.text.starts_with("---\nevent: u1@x\nevent-stamp: "), "a template with no front matter gets one: {}", bare.text);
}

// spec: TPL-083
#[test]
fn tpl_083_no_event_writes_no_event_key() {
    let e = made("---\nlocation: {{event:location}}\n---\nBody\n", Mode::NewNote, None);
    assert!(!e.text.contains("event"), "{}", e.text);
    let plain = expand(&template("Body {{date}}\n"), Mode::NewNote, &[], &ctx(Some(values())));
    assert!(!plain.text.contains("event"), "a template that names no event writes none: {}", plain.text);
}

// spec: TPL-086
#[test]
fn tpl_086_the_changes_are_the_snapshot_values_that_the_event_says_differently_now() {
    let note = made("---\nlocation: {{event:location}}\ntitle: {{event:title}}\ntopic: {{event:start:HH:mm}}\n---\nBody\n", Mode::NewNote, Some(values())).text;
    assert!(event::changes(&note, &values()).is_empty(), "nothing changed");
    let moved = EventValues { location: "Room 5".into(), start: Some(at(14, 11, 0)), ..values() };
    let changes = event::changes(&note, &moved);
    assert_eq!(changes.iter().map(|c| (c.key.as_str(), c.new.as_str())).collect::<Vec<_>>(), [("location", "Room 5"), ("topic", "11:00")], "{changes:?}");
    // a key the person removed is not asked about
    let removed = note.replace("location: Room 4\n", "");
    assert_eq!(event::changes(&removed, &moved).iter().map(|c| c.key.as_str()).collect::<Vec<_>>(), ["topic"]);
    // a value of the note that the person edited is no change of the event
    let edited = note.replace("title: Standup", "title: My title");
    assert!(event::changes(&edited, &values()).is_empty());
    let front = event::front_of(&changes);
    assert_eq!(front, "---\nlocation: Room 5\ntopic: \"11:00\"\n---\n".replace("\"11:00\"", &super::escape::yaml_value("11:00")));
}

// spec: TPL-086
#[test]
fn tpl_086_refreshing_writes_the_new_stamp_and_snapshot_and_nothing_else() {
    let note = made("---\nlocation: {{event:location}}\n---\nBody\n", Mode::NewNote, Some(values())).text;
    let moved = EventValues { location: "Room 5".into(), stamp: "3/20261205T080000Z".into(), ..values() };
    let after = event::refreshed(&note, &moved);
    assert_eq!(event::value_of(&after, event::STAMP).as_deref(), Some("3/20261205T080000Z"));
    assert_eq!(event::read_snapshot(&after).entries[0].value, "Room 5");
    assert!(after.contains("location: Room 4\n"), "the note's own value stays until the person says so");
    assert!(after.ends_with("Body\n"));
    let change = Change { key: "location".into(), new: "Room 5".into() };
    assert_eq!(event::changes(&note, &moved), [change]);
}

// spec: TPL-081
#[test]
fn tpl_081_a_field_is_known_by_its_name_only() {
    assert_eq!(Field::parse("start:HH:mm"), Some(Field::Start(Some("HH:mm".into()))));
    assert_eq!(Field::parse("start"), Some(Field::Start(None)));
    assert_eq!(Field::parse("title:x"), None);
    assert_eq!(Field::parse("bogus"), None);
    assert!(Field::Attendees.multi_line() && Field::Description.multi_line() && !Field::Title.multi_line());
}

fn invitee(key: &str, reply: &str) -> Invitee {
    Invitee { key: key.into(), who: key.into(), name: key.into(), reply: reply.into() }
}

// spec: TPL-088
#[test]
fn tpl_088_the_people_are_compared_with_the_snapshot_and_never_with_the_text_of_the_note() {
    let first = EventValues { people: vec![invitee("jane", "accepted"), invitee("bob", "declined")], ..values() };
    let note = made("## Attendees\n\n- {{event:attendees}}\n", Mode::NewNote, Some(first.clone())).text;
    assert_eq!(event::read_snapshot(&note).people, first.people, "the snapshot keeps the people of the event");
    assert_eq!(event::people_changes(&note, &first), event::PeopleChange::default(), "nothing changed");
    // the person wrote in the note, and removed a line: that is not a change of the event
    let edited = note.replace("Bob (declined)", "my own words").replace("- [[Jane Doe]] (accepted)\n", "");
    assert_eq!(event::people_changes(&edited, &first), event::PeopleChange::default());
    let later = EventValues { people: vec![invitee("jane", "declined"), invitee("carl", "accepted")], ..first };
    let change = event::people_changes(&note, &later);
    assert_eq!(change.added, [invitee("carl", "accepted")]);
    assert_eq!(change.removed, [invitee("bob", "declined")]);
    assert_eq!(change.replied, [(invitee("jane", "accepted"), invitee("jane", "declined"))]);
    let refreshed = event::refreshed(&note, &later);
    assert_eq!(event::read_snapshot(&refreshed).people, later.people, "refreshed after an update");
    assert_eq!(event::people_changes("---\ntitle: x\n---\n", &later), event::PeopleChange::default(), "a note with no snapshot has nothing to compare");
}

// spec: TPL-097
#[test]
fn tpl_097_only_a_later_readable_stamp_counts_by_the_time_first_and_then_the_number() {
    let note = |made: &str, answered: &str| format!("---\nevent: u\nevent-stamp: {made}\n{}---\n", if answered.is_empty() { String::new() } else { format!("event-reply-stamp: {answered}\n") });
    let made = note("2/20261201T080000Z", "");
    assert!(reply_stamp_is_later(&made, "2/20261201T080001Z"), "a later time");
    assert!(reply_stamp_is_later(&made, "3/20261201T080000Z"), "the same time, a larger number");
    assert!(reply_stamp_is_later(&made, "1/20261202T080000Z"), "the time comes first");
    for no in ["2/20261201T080000Z", "1/20261201T080000Z", "9/20261130T080000Z", "3/", "/", "", "3/2026-12-02", "3/20261202T0800Z", "x/20261202T080000Z"] {
        assert!(!reply_stamp_is_later(&made, no), "{no:?}");
    }
    assert!(reply_stamp_is_later(&made, "/20261202T080000Z"), "no number is 0");
    // the later of the two stamps of the note counts
    let answered = note("2/20261201T080000Z", "2/20261205T080000Z");
    assert!(!reply_stamp_is_later(&answered, "2/20261204T080000Z"));
    assert!(reply_stamp_is_later(&answered, "2/20261206T080000Z"));
    // no stamp that reads in the note: nothing is ever later
    for note in [note("2/", ""), "---\nevent: u\n---\n".to_string(), note("junk", "junk")] {
        assert!(!reply_stamp_is_later(&note, "9/20261206T080000Z"), "{note}");
    }
}

// spec: TPL-097
#[test]
fn tpl_097_the_replies_change_in_the_snapshot_and_the_reply_stamp_and_nothing_else() {
    let data = r#"{"keys":{"room":["location","Room 4"]},"people":[["jane","[[Jane]]","Jane","none"],["bob","Bob","Bob","declined"]],"later":true}"#;
    let note = properties::write("---\nevent: u\nevent-stamp: 1/20261201T080000Z\nroom: Room 4\n---\nBody\n", DATA, &Value::Text(data.into()));
    let new = with_replies(&note, &[("jane".into(), "accepted".into())], "1/20261202T080000Z");
    assert_eq!(value_of(&new, STAMP).as_deref(), Some("1/20261201T080000Z"), "{new}");
    assert_eq!(value_of(&new, REPLY_STAMP).as_deref(), Some("1/20261202T080000Z"), "{new}");
    let written: serde_json::Value = serde_json::from_str(&value_of(&new, DATA).unwrap()).unwrap();
    let mut want: serde_json::Value = serde_json::from_str(data).unwrap();
    want["people"][0][3] = "accepted".into();
    assert_eq!(written, want, "also what this build does not know");
    assert!(new.contains("room: Room 4\n") && new.ends_with("Body\n"), "{new}");
    assert_eq!(with_replies("no snapshot\n", &[("jane".into(), "accepted".into())], "1/20261202T080000Z"), "no snapshot\n");
}
