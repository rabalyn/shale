//! Tests of `ical` (EXT-190) that need no real time zone: the module runs on a test zone service (the zone `Test/Plus1` is one hour
//! east of UTC all year, the computer's own clock is UTC). The cases that need the real zoneinfo (summer time) stay in the
//! host's `calendar/ics.rs` and `ics_tests.rs`, which run on the same code.

use crate::ical::*;
use crate::tzrule::days_from_civil;

struct TestZones;

const PLUS1: &str = "Test/Plus1";

impl Zones for TestZones {
    fn utc_to_zoned(&self, tzid: &str, utc: i64) -> (i64, i64) {
        let off = if tzid == PLUS1 { 3600 } else { 0 };
        let w = utc + off;
        (w.div_euclid(86_400), w.rem_euclid(86_400))
    }
    fn zoned_to_utc(&self, tzid: &str, days: i64, secs_of_day: i64) -> i64 {
        days * 86_400 + secs_of_day - if tzid == PLUS1 { 3600 } else { 0 }
    }
    fn utc_to_local(&self, utc: i64) -> (i64, i64) {
        (utc.div_euclid(86_400), utc.rem_euclid(86_400))
    }
    fn local_to_utc(&self, days: i64, secs_of_day: i64) -> i64 {
        days * 86_400 + secs_of_day
    }
    fn zone_offset(&self, tzid: &str, _utc: i64) -> Option<i64> {
        (tzid == PLUS1).then_some(3600)
    }
    fn zone_changes(&self, _tzid: &str, _from: i64, _to: i64) -> Vec<(i64, i64, i64)> {
        Vec::new()
    }
    fn now(&self) -> i64 {
        days_from_civil(2026, 3, 1) * 86_400 + 12 * 3600
    }
}

static TEST_ZONES: TestZones = TestZones;

/// Every test of this file runs on the same zones; the first to start sets them, the others find them set.
fn zones_set() {
    let _ = set_zones(&TEST_ZONES);
}

const SAMPLE: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:a1\r\nDTSTART:20261112T130000Z\r\nDTEND:20261112T143000Z\r\nSUMMARY:Planning\\, part 2\r\nLOCATION:Room 4\r\nDESCRIPTION:Line one\\nLine two that is quite long and is fol\r\n ded onto the next line\r\nORGANIZER;CN=Ada:mailto:ada@example.com\r\nATTENDEE;CN=\"Bob B\":mailto:bob@example.com\r\nX-KEEP:this property is not known\r\nBEGIN:VALARM\r\nTRIGGER:-PT15M\r\nDESCRIPTION:ignored\r\nEND:VALARM\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:a2\r\nDTSTART;VALUE=DATE:20261120\r\nDTEND;VALUE=DATE:20261123\r\nSUMMARY:Trip\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:a3\r\nDTSTART;TZID=Test/Plus1:20260105T090000\r\nDURATION:PT15M\r\nRRULE:FREQ=WEEKLY;BYDAY=MO,WE;COUNT=6\r\nEXDATE;TZID=Test/Plus1:20260107T090000\r\nSUMMARY:Standup\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

fn lines(text: &str) -> Vec<String> {
    unfold(text)
}

// spec: EXT-190
#[test]
fn ext_190_events_are_read_with_their_fields_times_and_zones() {
    zones_set();
    let ev = parse_ics(SAMPLE);
    assert_eq!(ev.len(), 3);
    let a = &ev[0];
    assert_eq!(a.summary, "Planning, part 2");
    assert_eq!(a.description, "Line one\nLine two that is quite long and is folded onto the next line");
    assert_eq!((a.organizer.as_str(), a.attendees.clone()), ("Ada <ada@example.com>", vec!["Bob B <bob@example.com>".to_string()]));
    assert_eq!(a.start, days_from_civil(2026, 11, 12) * 86_400 + 13 * 3600);
    assert_eq!(a.end - a.start, 90 * 60);
    assert_eq!(a.alarms.first().and_then(|x| x.before), Some(15 * 60));
    let trip = &ev[1];
    assert!(trip.all_day);
    assert_eq!((trip.start_day(), trip.end_day()), (days_from_civil(2026, 11, 20), days_from_civil(2026, 11, 22)), "DTEND of a date is exclusive");
    let standup = &ev[2];
    assert_eq!(standup.tzid.as_deref(), Some(PLUS1));
    assert_eq!(standup.start, days_from_civil(2026, 1, 5) * 86_400 + 8 * 3600, "09:00 in a zone one hour east is 08:00 UTC");
    assert_eq!(standup.wall(standup.start), (days_from_civil(2026, 1, 5), 9 * 3600));
    assert_eq!(standup.end - standup.start, 15 * 60, "DURATION");
}

// spec: EXT-190
#[test]
fn ext_190_an_event_that_was_not_changed_is_written_back_line_for_line() {
    zones_set();
    let cal = parse_calendar(SAMPLE);
    let out = to_ics_with("", &cal.events, &cal.other);
    let (before, after) = (lines(SAMPLE), lines(&out));
    for keep in ["X-KEEP:this property is not known", "UID:a1", "ORGANIZER;CN=Ada:mailto:ada@example.com", "TRIGGER:-PT15M", "EXDATE;TZID=Test/Plus1:20260107T090000", "RRULE:FREQ=WEEKLY;BYDAY=MO,WE;COUNT=6"] {
        assert!(before.iter().any(|l| l == keep) && after.iter().any(|l| l == keep), "{keep} in {out}");
    }
    let key = |events: &[Event]| events.iter().map(|e| (e.uid.clone(), e.start, e.end, e.summary.clone(), e.src.iter().filter(|l| !l.starts_with("DTSTAMP:")).cloned().collect::<Vec<_>>())).collect::<Vec<_>>();
    assert_eq!(key(&parse_calendar(&out).events), key(&cal.events), "what was written reads back as the same events (the stamp a writer adds to an event with none aside)");
    // a changed field is written anew and the rest stays
    let mut e = cal.events[0].clone();
    e.summary = "Review".into();
    let changed = lines(&to_ics("", &[e]));
    assert!(changed.iter().any(|l| l == "SUMMARY:Review") && changed.iter().any(|l| l == "X-KEEP:this property is not known"));
    assert!(!changed.iter().any(|l| l.starts_with("SUMMARY:Planning")));
}

// spec: EXT-190
#[test]
fn ext_190_an_event_made_here_is_written_and_read_back_and_every_line_is_folded_to_75_octets() {
    zones_set();
    let long = "Ä".repeat(120);
    let e = Event {
        uid: "n1".into(),
        summary: format!("{long}, with; odd\\chars"),
        description: "one\ntwo".into(),
        start: days_from_civil(2026, 6, 1) * 86_400 + 7 * 3600,
        end: days_from_civil(2026, 6, 1) * 86_400 + 8 * 3600,
        tzid: Some(PLUS1.into()),
        alarms: vec![Alarm::before_start(600)],
        ..Event::default()
    };
    let text = to_ics("Mine", std::slice::from_ref(&e));
    assert!(text.lines().all(|l| l.len() <= 75), "no line over 75 octets: {text}");
    assert!(text.contains("TZID:Test/Plus1") && text.contains("DTSTART;TZID=Test/Plus1:20260601T080000"), "{text}");
    assert!(text.contains("DTSTAMP:20260301T120000Z"), "the stamp is the clock of the zone service: {text}");
    let back = &parse_ics(&text)[0];
    assert_eq!((back.summary.as_str(), back.description.as_str(), back.start, back.end, back.tzid.as_deref()), (e.summary.as_str(), "one\ntwo", e.start, e.end, Some(PLUS1)));
    assert_eq!(back.alarms[0].before, Some(600));
}

// spec: EXT-190
#[test]
fn ext_190_repeats_expand_with_count_until_exdate_and_overrides() {
    zones_set();
    let ev = parse_ics(SAMPLE);
    let occ = occurrences(&ev[2], 0, i64::MAX / 2);
    assert_eq!(occ.len(), 5, "6 times Monday and Wednesday from 5 January, one excluded");
    let days: Vec<i64> = occ.iter().map(|o| o.start.div_euclid(86_400)).collect();
    assert_eq!((days[0], days[1]), (days_from_civil(2026, 1, 5), days_from_civil(2026, 1, 12)), "Wednesday 7 January is excluded");
    let from = days_from_civil(2026, 1, 1) * 86_400;
    let to = days_from_civil(2027, 1, 1) * 86_400;
    let rent = Event { uid: "r".into(), start: days_from_civil(2026, 1, 31) * 86_400, end: days_from_civil(2026, 2, 1) * 86_400, all_day: true, rrule: Some("FREQ=MONTHLY".into()), ..Event::default() };
    assert_eq!(occurrences(&rent, from, to).len(), 7, "the months with a 31st in 2026");
    let daily = Event { rrule: Some("FREQ=DAILY;INTERVAL=2;UNTIL=20260210".into()), ..rent.clone() };
    assert_eq!(occurrences(&daily, from, to).len(), 6, "31 January, then 2, 4, 6, 8 and 10 February");
    let leap = Event { start: days_from_civil(2024, 2, 29) * 86_400, end: days_from_civil(2024, 3, 1) * 86_400, rrule: Some("FREQ=YEARLY".into()), ..rent.clone() };
    assert_eq!(occurrences(&leap, days_from_civil(2024, 1, 1) * 86_400, days_from_civil(2033, 1, 1) * 86_400).len(), 3, "29 February only in leap years");
    // an override of one date moves only that date
    let series = Event { rrule: Some("FREQ=DAILY;COUNT=3".into()), ..rent.clone() };
    let one = series.override_at(series.start + 86_400, series.end + 86_400);
    assert_eq!((one.rrule.clone(), one.recurrence_id), (None, Some(series.start + 86_400)));
    // a huge interval is followed with checked numbers (SEC-046)
    for freq in ["DAILY", "WEEKLY", "MONTHLY", "YEARLY"] {
        for interval in ["2147483647", "99999999999999999999", "1000000"] {
            let e = Event { rrule: Some(format!("FREQ={freq};INTERVAL={interval}")), ..rent.clone() };
            assert!(occurrences(&e, from, to).len() <= 2, "{freq} {interval}");
        }
    }
}

// spec: EXT-190
#[test]
fn ext_190_the_simple_rules_are_read_for_editing_and_written_back() {
    zones_set();
    let base = Event { uid: "w".into(), start: days_from_civil(2026, 1, 5) * 86_400, end: days_from_civil(2026, 1, 6) * 86_400, all_day: true, ..Event::default() };
    let weekly = Event { rrule: Some("FREQ=WEEKLY;BYDAY=MO,WE;COUNT=6".into()), ..base.clone() };
    let r = parse_repeat(&weekly).expect("a simple rule");
    assert_eq!(r.freq, Freq::Weekly);
    assert_eq!(repeat_rule(&r, &weekly), "FREQ=WEEKLY;BYDAY=MO,WE;COUNT=6");
    let odd = Event { rrule: Some("FREQ=MONTHLY;BYSETPOS=-1;BYDAY=FR".into()), ..base };
    assert!(parse_repeat(&odd).is_none(), "a rule that is not simple is left alone");
}

// spec: EXT-190, SEC-059
#[test]
fn ext_190_the_caps_of_the_reader_hold_in_the_crate() {
    zones_set();
    let big = format!("BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:a\nSUMMARY:{}\nEND:VEVENT\nEND:VCALENDAR\n", "x".repeat(MAX_ICS_FILE_BYTES));
    assert!(parse_calendar(&big).events.is_empty(), "a text over the cap has nothing in it");
    let many = format!("BEGIN:VCALENDAR\n{}END:VCALENDAR\n", "BEGIN:VEVENT\nEND:VEVENT\n".repeat(MAX_ICS_EVENTS + 5));
    assert_eq!(parse_calendar(&many).events.len(), MAX_ICS_EVENTS);
    let exdates = (0..MAX_ICS_DATES_PER_EVENT + 50).map(|n| format!("{}", 20260101 + (n % 28))).collect::<Vec<_>>().join(",");
    let text = format!("BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:a\nDTSTART;VALUE=DATE:20260101\nRRULE:FREQ=DAILY\nEXDATE;VALUE=DATE:{exdates}\nEND:VEVENT\nEND:VCALENDAR\n");
    assert_eq!(parse_ics(&text)[0].exdates.len(), MAX_ICS_DATES_PER_EVENT, "the rest of the EXDATE values are dropped");
}

// spec: EXT-190
#[test]
fn ext_190_without_a_zone_service_everything_is_utc_and_no_zone_is_known() {
    // the trait's own fallback (the global one is set by the other tests of this process, so it is asked directly)
    let z = UtcZones;
    assert_eq!(z.utc_to_zoned("Europe/Berlin", 90_000), (1, 3_600));
    assert_eq!(z.zoned_to_utc("Europe/Berlin", 1, 3_600), 90_000);
    assert_eq!((z.zone_offset("Europe/Berlin", 0), z.zone_changes("Europe/Berlin", 0, 1_000_000), z.now()), (None, vec![], 0));
    assert_eq!(z.local_to_utc(2, 5), 2 * 86_400 + 5);
    assert_eq!(z.utc_to_local(-1), (-1, 86_399));
}

// spec: CAL-049, SEC-057
#[test]
fn cal_049_a_new_attendee_is_written_with_a_name_an_address_and_no_answer_and_a_kept_one_keeps_its_answer() {
    zones_set();
    let e = Event {
        uid: "u1".into(),
        summary: "Plan".into(),
        start: days_from_civil(2026, 3, 2) * 86_400 + 9 * 3600,
        end: days_from_civil(2026, 3, 2) * 86_400 + 10 * 3600,
        attendees: vec!["Jane Roe <jane@example.org>".into(), "Roe, Jim <jim@example.org>".into(), "evil;X=1:\" <x@example.org>".into()],
        ..Default::default()
    };
    let text = to_ics("x", std::slice::from_ref(&e));
    let lines: Vec<&str> = text.lines().filter(|l| l.starts_with("ATTENDEE")).collect();
    assert_eq!(lines[0], "ATTENDEE;CN=Jane Roe;PARTSTAT=NEEDS-ACTION:mailto:jane@example.org");
    assert_eq!(lines[1], "ATTENDEE;CN=\"Roe, Jim\";PARTSTAT=NEEDS-ACTION:mailto:jim@example.org");
    assert_eq!(lines.len(), 3, "a name with a semicolon, a colon or a quote adds no parameter and no line");
    assert!(lines[2].ends_with(":mailto:x@example.org") && lines[2].matches(';').count() == 2 && !lines[2].contains("X=1:"), "{}", lines[2]);
    // read back: every attendee is there with no answer
    let back = parse_ics(&text);
    assert_eq!(back[0].attendees[0], "Jane Roe <jane@example.org>");
    // an attendee that answered keeps the answer when another is added; the new one has none
    let answered = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:u2\r\nDTSTART:20260302T090000Z\r\nDTEND:20260302T100000Z\r\nSUMMARY:Plan\r\nATTENDEE;CN=Bob;PARTSTAT=ACCEPTED:mailto:Bob@example.org\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    let mut read = parse_ics(answered).remove(0);
    read.attendees.push("Jane Roe <jane@example.org>".into());
    let out = to_ics("x", &[read]);
    assert!(out.contains("ATTENDEE;CN=Bob;PARTSTAT=ACCEPTED:mailto:Bob@example.org"), "{out}");
    assert!(out.contains("ATTENDEE;CN=Jane Roe;PARTSTAT=NEEDS-ACTION:mailto:jane@example.org"), "{out}");
}
