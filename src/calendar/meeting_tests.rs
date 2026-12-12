//! Events for the meeting notes (CAL-043 to CAL-047, #1215) on a seeded store: no network, no timing.

use super::ics::{parse_ics, Event};
use super::meeting::{self, MeetingEvent, Reply};
use super::store::{CalendarSource, CalendarStore, SourceKind};
use crate::time as t;

/// The `.ics` line of a UTC time, `hour` o'clock on the local day `day`.
fn at(day: i64, hour: i64) -> String {
    let utc = t::local_to_utc(day, hour * 3600);
    let (days, secs) = (utc.div_euclid(86_400), utc.rem_euclid(86_400));
    let (y, m, d) = t::civil_from_days(days);
    format!("{y:04}{m:02}{d:02}T{:02}{:02}{:02}Z", secs / 3600, secs % 3600 / 60, secs % 60)
}

fn vevent(uid: &str, day: i64, hour: i64, extra: &str) -> String {
    format!("BEGIN:VEVENT\r\nUID:{uid}\r\nDTSTART:{}\r\nDTEND:{}\r\nSUMMARY:{uid}\r\n{extra}END:VEVENT\r\n", at(day, hour), at(day, hour + 1))
}

fn calendar(text: &str) -> String {
    format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\n{text}END:VCALENDAR\r\n")
}

fn dav(id: &str, user: &str) -> CalendarSource {
    CalendarSource {
        id: id.into(),
        name: format!("Cal {id}"),
        color: "#1971c2".into(),
        enabled: true,
        sync_minutes: 15,
        kind: SourceKind::Caldav { url: "https://dav.example.com/cal/".into(), username: user.into(), password: Default::default() },
    }
}

/// A store with the calendar `id` of the user `user` holding `text`; nothing is loaded from a server.
fn store_with(dir: &std::path::Path, id: &str, user: &str, text: &str) -> CalendarStore {
    let mut store = CalendarStore::new(vec![], dir.to_path_buf());
    store.sources = vec![dav(id, user)];
    store.events.insert(id.to_string(), parse_ics(&calendar(text)));
    store.generation += 1;
    store
}

fn attendee(mail: &str, status: &str) -> String {
    format!("ATTENDEE;CN=Person;PARTSTAT={status}:mailto:{mail}\r\n")
}

// spec: CAL-043
#[test]
fn cal_043_events_of_a_day_come_from_every_shown_calendar_as_occurrences() {
    // one clock for the whole test (DEV-130): a run across midnight or a slow machine sees the same day and time throughout
    let _clock = t::pin_now(t::local_to_utc(t::today(), 12 * 3600));
    let dir = test_dir::TestDir::new("cal-043");
    let today = t::today();
    let text = format!("{}{}", vevent("late", today, 15, ""), vevent("weekly", today - 7, 10, "RRULE:FREQ=WEEKLY;COUNT=4\r\n"));
    let mut store = store_with(&dir, "a", "ada", &text);
    let hidden = CalendarSource { enabled: false, ..dav("b", "ada") };
    store.sources.push(hidden);
    store.events.insert("b".into(), parse_ics(&calendar(&vevent("hidden", today, 9, ""))));
    store.generation += 1;
    let found = store.meeting_events(today, today);
    let uids: Vec<&str> = found.iter().map(|m| m.uid.as_str()).collect();
    assert_eq!(uids, ["weekly", "late"], "by start, the repeat as one occurrence of this day, no event of a hidden calendar");
    assert!(found[0].recurring && !found[1].recurring);
    assert_eq!(found[0].day, today);
    let (y, m, d) = t::civil_from_days(today);
    assert_eq!(found[0].key(), format!("weekly#{y:04}-{m:02}-{d:02}"), "a repeating event is keyed with its date");
    assert_eq!(found[1].key(), "late");
    assert_eq!(meeting::split_key(&found[0].key()), ("weekly".to_string(), Some(today)));
    assert_eq!(meeting::split_key("plain"), ("plain".to_string(), None));
}

// spec: CAL-043
#[test]
fn cal_043_a_declined_event_is_marked_and_no_request_is_made() {
    // one clock for the whole test (DEV-130): a run across midnight or a slow machine sees the same day and time throughout
    let _clock = t::pin_now(t::local_to_utc(t::today(), 12 * 3600));
    let dir = test_dir::TestDir::new("cal-043-declined");
    let today = t::today();
    let text = format!("{}{}", vevent("no", today, 9, &attendee("ada@example.com", "DECLINED")), vevent("yes", today, 10, &attendee("ada@example.com", "ACCEPTED")));
    let store = store_with(&dir, "a", "ada@example.com", &text);
    let found = store.meeting_events(today, today);
    assert_eq!(found.iter().map(|m| (m.uid.as_str(), m.declined)).collect::<Vec<_>>(), [("no", true), ("yes", false)]);
    assert!(!store.is_loading(), "reading the events starts no load of a calendar");
}

// spec: CAL-044
#[test]
fn cal_044_the_attendees_come_with_name_address_and_reply_status() {
    let e = parse_ics(&calendar(&vevent("x", t::today(), 9, "ORGANIZER;CN=Boss:mailto:boss@example.com\r\nATTENDEE;CN=\"Doe, Jane\";PARTSTAT=ACCEPTED:mailto:Jane@Example.com\r\nATTENDEE;CN=Bob;PARTSTAT=tentative:MAILTO:bob@example.com\r\nATTENDEE;PARTSTAT=DECLINED:mailto:carl@example.com\r\nBEGIN:VALARM\r\nATTENDEE:mailto:alarm@example.com\r\nEND:VALARM\r\n")));
    let people = meeting::attendees(&e[0]);
    assert_eq!(people.len(), 3, "an attendee inside a reminder is none");
    assert_eq!((people[0].name.as_str(), people[0].address.as_str(), people[0].reply), ("Doe, Jane", "Jane@Example.com", Reply::Accepted));
    assert_eq!((people[1].address.as_str(), people[1].reply), ("bob@example.com", Reply::Tentative));
    assert_eq!((people[2].shown(), people[2].reply), ("carl@example.com", Reply::Declined));
    let boss = meeting::organizer(&e[0]).unwrap();
    assert_eq!((boss.name.as_str(), boss.address.as_str()), ("Boss", "boss@example.com"));
}

// spec: CAL-044
#[test]
fn cal_044_a_missing_status_is_no_answer() {
    let e = parse_ics(&calendar(&vevent("x", t::today(), 9, "ATTENDEE;PARTSTAT=NEEDS-ACTION:mailto:a@example.com\r\nATTENDEE:mailto:b@example.com\r\n")));
    assert!(meeting::attendees(&e[0]).iter().all(|p| p.reply == Reply::NoAnswer));
    let made = Event { attendees: vec!["Ann <ann@example.com>".into()], ..Default::default() };
    let people = meeting::attendees(&made);
    assert_eq!((people[0].name.as_str(), people[0].address.as_str(), people[0].reply), ("Ann", "ann@example.com", Reply::NoAnswer), "an event made here has no replies");
}

// spec: CAL-044
#[test]
fn cal_044_the_stamp_is_the_sequence_and_the_last_modification() {
    let e = parse_ics(&calendar(&vevent("x", t::today(), 9, "SEQUENCE:3\r\nLAST-MODIFIED:20261201T080000Z\r\n")));
    assert_eq!(meeting::stamp(&e[0]), "3/20261201T080000Z");
    let bare = parse_ics(&calendar(&vevent("y", t::today(), 9, "")));
    assert_eq!(meeting::stamp(&bare[0]), "", "no stamp, so Update compares the values");
}

// spec: TPL-084
#[test]
fn tpl_084_the_stale_time_is_known_only_for_a_calendar_that_was_loaded_longer_ago_than_its_interval() {
    let dir = test_dir::TestDir::new("cal-046-stale");
    let store = store_with(&dir, "a", "ada", "");
    assert_eq!(store.stale_as_of(), None, "a calendar that was not loaded says nothing");
}

// spec: CAL-047
#[test]
fn cal_047_a_shared_address_that_declined_while_the_main_address_accepted_leaves_the_event_shown() {
    // one clock for the whole test (DEV-130): a run across midnight or a slow machine sees the same day and time throughout
    let _clock = t::pin_now(t::local_to_utc(t::today(), 12 * 3600));
    let dir = test_dir::TestDir::new("cal-047-shared");
    let today = t::today();
    let invited = format!("{}{}", attendee("ada@example.com", "ACCEPTED"), attendee("team@example.com", "DECLINED"));
    let mut store = store_with(&dir, "a", "ada@example.com", &vevent("mixed", today, 9, &invited));
    store.own_extra.insert(super::store::account_key("https://dav.example.com/cal/", "ada@example.com"), vec!["Team@Example.com".into()]);
    let found: Vec<MeetingEvent> = store.meeting_events(today, today);
    assert!(!found[0].declined, "one own address did not decline");
    assert_eq!(found[0].own.iter().map(|p| p.reply).collect::<Vec<_>>(), [Reply::Accepted, Reply::Declined], "each own address shows its reply");
}

// spec: CAL-047
#[test]
fn cal_047_when_all_invited_own_addresses_declined_the_event_is_declined() {
    // one clock for the whole test (DEV-130): a run across midnight or a slow machine sees the same day and time throughout
    let _clock = t::pin_now(t::local_to_utc(t::today(), 12 * 3600));
    let dir = test_dir::TestDir::new("cal-047-all");
    let today = t::today();
    let invited = format!("{}{}{}", attendee("ada@example.com", "DECLINED"), attendee("team@example.com", "DECLINED"), attendee("other@example.com", "ACCEPTED"));
    let mut store = store_with(&dir, "a", "ada@example.com", &vevent("gone", today, 9, &invited));
    store.own_extra.insert(super::store::account_key("https://dav.example.com/cal/", "ada@example.com"), vec!["team@example.com".into(), "unused@example.com".into()]);
    assert!(store.meeting_events(today, today)[0].declined);
    // a user name that is no address and no extra address: nothing is known to be the person's own
    let anon = store_with(&dir, "b", "ada", &vevent("who", today, 9, &attendee("ada@example.com", "DECLINED")));
    assert!(!anon.meeting_events(today, today)[0].declined);
}

// spec: TPL-084
#[test]
fn tpl_084_a_calendar_loaded_longer_ago_than_its_interval_gives_the_stamp_of_that_load() {
    // one clock for the whole test (DEV-130): a run across midnight or a slow machine sees the same day and time throughout
    let _clock = t::pin_now(t::local_to_utc(t::today(), 12 * 3600));
    let dir = test_dir::TestDir::new("tpl-084-stale");
    let mut store = store_with(&dir, "a", "ada", "");
    let old = t::now() - 7200;
    store.loaded.insert("a".into(), old);
    assert_eq!(store.stale_as_of(), Some(old), "the same value on every call, whatever the time is");
    store.loaded.insert("a".into(), t::now());
    assert_eq!(store.stale_as_of(), None, "a load that is done makes it fresh");
}
