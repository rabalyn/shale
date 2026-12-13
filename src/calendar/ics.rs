//! iCalendar (RFC 5545) events for the host: the reader, the writer and the expansion of repeats are the pure module
//! `shale_source_protocol::ical` (EXT-190), re-exported here so the code of the host keeps its paths. What stays here is what
//! touches the computer: the capped read of a calendar file, and the zone service ([`register_zones`]) that gives the module the
//! system's time zones and the clock from `time.rs`.
//!
//! **Nothing that was read is lost when an event is written back (CAL-012)**: see the module for how.

use shale_source_protocol::ical::{self, Zones};

pub use shale_source_protocol::ical::*;

/// The text of a calendar file: a file over [`crate::limits::MAX_ICS_FILE_BYTES`] is refused before it is read (SEC-059).
pub fn read_file(file: &std::path::Path) -> std::io::Result<String> {
    crate::limits::read_capped_to_string(file, crate::limits::MAX_ICS_FILE_BYTES as u64)
}

/// The zones and the clock of this computer, from `time.rs`.
struct HostZones;

impl Zones for HostZones {
    fn utc_to_zoned(&self, tzid: &str, utc: i64) -> (i64, i64) {
        crate::time::utc_to_zoned(tzid, utc)
    }
    fn zoned_to_utc(&self, tzid: &str, days: i64, secs_of_day: i64) -> i64 {
        crate::time::zoned_to_utc(tzid, days, secs_of_day)
    }
    fn utc_to_local(&self, utc: i64) -> (i64, i64) {
        crate::time::utc_to_local(utc)
    }
    fn local_to_utc(&self, days: i64, secs_of_day: i64) -> i64 {
        crate::time::local_to_utc(days, secs_of_day)
    }
    fn zone_offset(&self, tzid: &str, utc: i64) -> Option<i64> {
        crate::time::zone_offset(tzid, utc)
    }
    fn zone_changes(&self, tzid: &str, from: i64, to: i64) -> Vec<(i64, i64, i64)> {
        crate::time::zone_changes(tzid, from, to)
    }
    fn now(&self) -> i64 {
        crate::time::now()
    }
}

static HOST_ZONES: HostZones = HostZones;

/// Give the iCalendar module this computer's time zones and clock (EXT-190). It is done once and cheaply; the functions below
/// that read or write times do it first, so the code of the host does not have to remember.
pub fn register_zones() {
    let _ = ical::set_zones(&HOST_ZONES);
}

/// All VEVENTs of an iCalendar text.
pub fn parse_ics(text: &str) -> Vec<Event> {
    register_zones();
    ical::parse_ics(text)
}

/// The events and the other lines of an iCalendar text (SEC-059: a text over the cap has nothing in it).
pub fn parse_calendar(text: &str) -> Calendar {
    register_zones();
    ical::parse_calendar(text)
}

/// A complete iCalendar file with these events.
pub fn to_ics(name: &str, events: &[Event]) -> String {
    register_zones();
    ical::to_ics(name, events)
}

/// A complete iCalendar file with these events and the `other` lines of the file they came from.
pub fn to_ics_with(name: &str, events: &[Event], other: &[String]) -> String {
    register_zones();
    ical::to_ics_with(name, events, other)
}

/// The occurrences of an event (repeats expanded) that start in [from, to).
pub fn occurrences(e: &Event, from: i64, to: i64) -> Vec<Occurrence> {
    register_zones();
    ical::occurrences(e, from, to)
}

/// The simple repeat rule of an event, as the dialog edits it; none for a rule that is not simple.
pub fn parse_repeat(e: &Event) -> Option<Repeat> {
    register_zones();
    ical::parse_repeat(e)
}

/// The RRULE text of a repeat.
pub fn repeat_rule(r: &Repeat, e: &Event) -> String {
    register_zones();
    ical::repeat_rule(r, e)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::time::{self as t, civil_from_days, days_from_civil};

    const SAMPLE: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:a1\r\nDTSTART:20261112T130000Z\r\nDTEND:20261112T143000Z\r\nSUMMARY:Planning\\, part 2\r\nLOCATION:Room 4\r\nDESCRIPTION:Line one\\nLine two that is quite long and is fol\r\n ded onto the next line\r\nORGANIZER;CN=Ada:mailto:ada@example.com\r\nATTENDEE;CN=\"Bob B\":mailto:bob@example.com\r\nBEGIN:VALARM\r\nTRIGGER:-PT15M\r\nDESCRIPTION:ignored\r\nEND:VALARM\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:a2\r\nDTSTART;VALUE=DATE:20261120\r\nDTEND;VALUE=DATE:20261123\r\nSUMMARY:Trip\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:a3\r\nDTSTART;TZID=Europe/Berlin:20260105T090000\r\nDURATION:PT15M\r\nRRULE:FREQ=WEEKLY;BYDAY=MO,WE;COUNT=6\r\nEXDATE;TZID=Europe/Berlin:20260107T090000\r\nSUMMARY:Standup\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

    // spec: CAL-006
    #[test]
    fn parses_events() {
        let ev = parse_ics(SAMPLE);
        assert_eq!(ev.len(), 3);
        let a = &ev[0];
        assert_eq!(a.summary, "Planning, part 2");
        assert_eq!(a.location, "Room 4");
        assert_eq!(a.description, "Line one\nLine two that is quite long and is folded onto the next line");
        assert_eq!(a.organizer, "Ada <ada@example.com>");
        assert_eq!(a.attendees, vec!["Bob B <bob@example.com>".to_string()]);
        // written back with the real addresses (CalDAV servers keep what we send)
        let again = parse_ics(&to_ics("x", std::slice::from_ref(a)));
        assert_eq!(again[0].organizer, "Ada <ada@example.com>");
        assert_eq!(again[0].attendees, a.attendees);
        let odd = Event { organizer: "Müller, Hans <h@x.de>".into(), attendees: vec!["solo@x.de".into(), "Nur Name".into()], ..a.clone() };
        let back = parse_ics(&to_ics("x", &[odd]));
        assert_eq!(back[0].organizer, "Müller, Hans <h@x.de>");
        assert_eq!(back[0].attendees[0], "solo@x.de");
        assert!(back[0].attendees[1].starts_with("Nur Name"));
        assert_eq!(a.end - a.start, 90 * 60);
        assert_eq!(a.start, days_from_civil(2026, 11, 12) * 86_400 + 13 * 3600);
        let trip = &ev[1];
        assert!(trip.all_day);
        assert_eq!(trip.start_day(), days_from_civil(2026, 11, 20));
        assert_eq!(trip.end_day(), days_from_civil(2026, 11, 22), "DTEND date is exclusive");
        assert_eq!(ev[2].end - ev[2].start, 15 * 60, "DURATION");
    }

    // spec: CAL-006
    #[test]
    fn weekly_repeats_with_exdate_and_count() {
        let ev = parse_ics(SAMPLE);
        let standup = &ev[2];
        let occ = occurrences(standup, 0, i64::MAX / 2);
        // 6 occurrences (Mon/Wed from 5 Jan), one excluded
        assert_eq!(occ.len(), 5);
        let days: Vec<i64> = occ.iter().map(|o| t::utc_to_local(o.start).0).collect();
        assert_eq!(days[0], days_from_civil(2026, 1, 5));
        assert_eq!(days[1], days_from_civil(2026, 1, 12), "Wed 7 Jan is excluded");
    }

    // spec: SEC-046
    #[test]
    fn sec_046_a_huge_interval_is_followed_with_checked_numbers() {
        let from = days_from_civil(2026, 1, 1) * 86_400;
        let to = days_from_civil(2027, 1, 1) * 86_400;
        for freq in ["DAILY", "WEEKLY", "MONTHLY", "YEARLY"] {
            for interval in ["2147483647", "99999999999999999999", "4000000000", "1000000"] {
                let e = Event { uid: "x".into(), start: days_from_civil(2026, 1, 5) * 86_400, end: days_from_civil(2026, 1, 6) * 86_400, all_day: true, rrule: Some(format!("FREQ={freq};INTERVAL={interval}")), ..Default::default() };
                let occ = occurrences(&e, from, to);
                assert_eq!(occ.first().map(|o| o.start), Some(e.start), "{freq} {interval}: the first event stays");
                assert!(occ.len() <= 2, "{freq} {interval}: {}", occ.len());
            }
        }
    }

    // spec: CAL-006
    #[test]
    fn other_frequencies_and_ranges() {
        let base = Event { uid: "x".into(), summary: "Pay rent".into(), start: days_from_civil(2026, 1, 31) * 86_400, end: days_from_civil(2026, 2, 1) * 86_400, all_day: true, rrule: Some("FREQ=MONTHLY".into()), ..Default::default() };
        let from = days_from_civil(2026, 1, 1) * 86_400;
        let to = days_from_civil(2027, 1, 1) * 86_400;
        let occ = occurrences(&base, from, to);
        assert_eq!(occ.len(), 7, "months with a 31st in 2026");
        let daily = Event { rrule: Some("FREQ=DAILY;INTERVAL=2;UNTIL=20260210".into()), ..base.clone() };
        let d = occurrences(&daily, from, to);
        assert_eq!(d.len(), 6, "31 Jan, 2, 4, 6, 8, 10 Feb");
        let yearly = Event { start: days_from_civil(2024, 2, 29) * 86_400, end: days_from_civil(2024, 3, 1) * 86_400, rrule: Some("FREQ=YEARLY".into()), ..base.clone() };
        assert_eq!(occurrences(&yearly, days_from_civil(2024, 1, 1) * 86_400, days_from_civil(2033, 1, 1) * 86_400).len(), 3, "29 Feb only in leap years");
        let single = Event { rrule: None, ..base.clone() };
        assert_eq!(occurrences(&single, from, to).len(), 1);
        assert!(occurrences(&single, to, to + 86_400).is_empty());
    }

    // spec: CAL-005, DATA-005
    #[test]
    fn writes_and_reads_back() {
        let ev = parse_ics(SAMPLE);
        let text = to_ics("Test, cal", &ev);
        assert!(text.contains("X-WR-CALNAME:Test\\, cal"));
        assert!(text.lines().all(|l| l.trim_end_matches('\r').len() <= 75), "lines are folded");
        let back = parse_ics(&text);
        assert_eq!(back.len(), 3);
        assert_eq!(back[0].summary, ev[0].summary);
        assert_eq!(back[0].description, ev[0].description);
        assert_eq!(back[0].start, ev[0].start);
        assert!(back[1].all_day);
        assert_eq!(back[1].end, ev[1].end);
        assert_eq!(back[2].rrule, ev[2].rrule);
        assert_eq!(occurrences(&back[2], 0, i64::MAX / 2).len(), 5);
    }

    // spec: CAL-006
    #[test]
    fn durations() {
        assert_eq!(parse_duration("PT45M"), Some(2700));
        assert_eq!(parse_duration("P1DT2H"), Some(93_600));
        assert_eq!(parse_duration("P2W"), Some(1_209_600));
        assert_eq!(parse_duration("-PT15M"), Some(-900));
    }

    /// An event as another program writes it: a named zone with its definition, a rule, an excluded and an
    /// extra date, people with their answers, two reminders Shale would not make, properties Shale does not
    /// know, a changed single date, and a task in the same file.
    pub(crate) const RICH: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Other//EN\r\nCALSCALE:GREGORIAN\r\nBEGIN:VTIMEZONE\r\nTZID:Europe/Berlin\r\nX-LIC-LOCATION:Europe/Berlin\r\nBEGIN:DAYLIGHT\r\nTZOFFSETFROM:+0100\r\nTZOFFSETTO:+0200\r\nTZNAME:CEST\r\nDTSTART:19700329T020000\r\nRRULE:FREQ=YEARLY;BYMONTH=3;BYDAY=-1SU\r\nEND:DAYLIGHT\r\nBEGIN:STANDARD\r\nTZOFFSETFROM:+0200\r\nTZOFFSETTO:+0100\r\nTZNAME:CET\r\nDTSTART:19701025T030000\r\nRRULE:FREQ=YEARLY;BYMONTH=10;BYDAY=-1SU\r\nEND:STANDARD\r\nEND:VTIMEZONE\r\nBEGIN:VEVENT\r\nUID:rich-1\r\nDTSTAMP:20260101T000000Z\r\nCREATED:20251201T080000Z\r\nLAST-MODIFIED:20251202T080000Z\r\nSEQUENCE:3\r\nDTSTART;TZID=Europe/Berlin:20260105T090000\r\nDTEND;TZID=Europe/Berlin:20260105T093000\r\nSUMMARY;LANGUAGE=de:Standup\r\nLOCATION;ALTREP=\"http://x.example/room\":Room 4\r\nDESCRIPTION:Daily\\, short\r\nRRULE:FREQ=WEEKLY;BYDAY=MO,WE;WKST=MO\r\nEXDATE;TZID=Europe/Berlin:20260107T090000\r\nRDATE;TZID=Europe/Berlin:20260110T090000\r\nSTATUS:TENTATIVE\r\nTRANSP:TRANSPARENT\r\nCLASS:PRIVATE\r\nCATEGORIES:Work,Team\r\nORGANIZER;CN=Ada:mailto:ada@example.com\r\nATTENDEE;CN=Bob;PARTSTAT=ACCEPTED;ROLE=REQ-PARTICIPANT:mailto:bob@example.com\r\nX-APPLE-TRAVEL-ADVISORY-BEHAVIOR:AUTOMATIC\r\nBEGIN:VALARM\r\nACTION:EMAIL\r\nTRIGGER:-PT15M\r\nSUMMARY:Soon\r\nDESCRIPTION:Standup soon\r\nATTENDEE:mailto:ada@example.com\r\nX-WR-ALARMUID:abc\r\nEND:VALARM\r\nBEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER;VALUE=DATE-TIME:20260105T080000Z\r\nDESCRIPTION:fixed\r\nEND:VALARM\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:rich-1\r\nDTSTAMP:20260101T000000Z\r\nRECURRENCE-ID;TZID=Europe/Berlin:20260112T090000\r\nDTSTART;TZID=Europe/Berlin:20260112T100000\r\nDTEND;TZID=Europe/Berlin:20260112T103000\r\nSUMMARY:Standup (late)\r\nEND:VEVENT\r\nBEGIN:VTODO\r\nUID:todo-1\r\nSUMMARY:Buy milk\r\nEND:VTODO\r\nEND:VCALENDAR\r\n";

    /// The lines of a file that carry content (not the frame Shale writes itself), sorted.
    fn content(text: &str) -> Vec<String> {
        let mut v: Vec<String> = unfold(text).into_iter().filter(|l| !matches!(l.as_str(), "BEGIN:VCALENDAR" | "END:VCALENDAR" | "VERSION:2.0") && !l.starts_with("PRODID:") && !l.starts_with("X-WR-CALNAME:")).collect();
        v.sort();
        v
    }

    /// What is in `a` and not in `b`, counting repeats.
    fn missing(a: &[String], b: &[String]) -> Vec<String> {
        let mut b = b.to_vec();
        a.iter().filter(|l| b.iter().position(|x| x == *l).map(|i| b.remove(i)).is_none()).cloned().collect()
    }

    // spec: CAL-012
    #[test]
    fn an_event_that_was_not_changed_is_written_back_line_for_line() {
        let cal = parse_calendar(RICH);
        assert_eq!(cal.events.len(), 2);
        assert_eq!(cal.other, vec!["CALSCALE:GREGORIAN", "BEGIN:VTODO", "UID:todo-1", "SUMMARY:Buy milk", "END:VTODO"]);
        let e = &cal.events[0];
        assert_eq!((e.tzid.as_deref(), e.floating, e.status.as_str(), e.transparent), (Some("Europe/Berlin"), false, "TENTATIVE", true));
        assert_eq!(e.categories, vec!["Work", "Team"]);
        assert_eq!(e.alarms.iter().map(|a| a.before).collect::<Vec<_>>(), vec![Some(900), None], "15 minutes before, and one at a fixed time");
        assert_eq!((e.exdates.len(), e.rdates.len(), e.zones.len()), (1, 1, 1));
        assert!(cal.events[1].recurrence_id.is_some() && cal.events[1].rrule.is_none());
        let out = to_ics_with("x", &cal.events, &cal.other);
        assert_eq!(content(&out), content(RICH), "every line is there again, and nothing else");
        // also when it is written on its own, as a CalDAV save does
        let alone = to_ics("", &cal.events);
        assert!(missing(&content(RICH), &content(&alone)).iter().all(|l| cal.other.contains(l)), "{:?}", missing(&content(RICH), &content(&alone)));
        // and reading what was written gives the same events
        let again = parse_calendar(&out);
        assert_eq!(again.events, cal.events);
        assert_eq!(again.other, cal.other);
    }

    // spec: CAL-012
    #[test]
    fn changing_a_field_rewrites_that_field_only() {
        let cal = parse_calendar(RICH);
        let mut e = cal.events[0].clone();
        e.summary = "Daily".into();
        e.status.clear();
        e.alarms.push(Alarm::before_start(2 * 3600));
        let out = to_ics("", &[e.clone(), cal.events[1].clone()]);
        let (before, after) = (content(RICH), content(&out));
        let gone = missing(&before, &after);
        let expect_gone = ["SUMMARY;LANGUAGE=de:Standup", "STATUS:TENTATIVE", "DTSTAMP:20260101T000000Z", "LAST-MODIFIED:20251202T080000Z", "CALSCALE:GREGORIAN", "BEGIN:VTODO", "UID:todo-1", "SUMMARY:Buy milk", "END:VTODO"];
        assert_eq!(gone.len(), expect_gone.len(), "{gone:?}");
        assert!(expect_gone.iter().all(|l| gone.iter().any(|g| g == l)), "{gone:?}");
        let new = missing(&after, &before);
        assert!(new.contains(&"SUMMARY:Daily".to_string()) && new.contains(&"TRIGGER:-PT2H".to_string()) && new.contains(&"ACTION:DISPLAY".to_string()), "{new:?}");
        assert!(new.iter().any(|l| l.starts_with("DTSTAMP:")) && new.iter().any(|l| l.starts_with("LAST-MODIFIED:")), "{new:?}");
        // the people with their answers, the foreign reminders, the unknown properties and the changed single date are untouched
        for keep in [
            "ATTENDEE;CN=Bob;PARTSTAT=ACCEPTED;ROLE=REQ-PARTICIPANT:mailto:bob@example.com",
            "ACTION:EMAIL",
            "X-WR-ALARMUID:abc",
            "CLASS:PRIVATE",
            "SEQUENCE:3",
            "LOCATION;ALTREP=\"http://x.example/room\":Room 4",
            "RECURRENCE-ID;TZID=Europe/Berlin:20260112T090000",
            "TRIGGER;VALUE=DATE-TIME:20260105T080000Z",
        ] {
            assert!(after.iter().any(|l| l == keep), "{keep} in {out}");
        }
        let back = parse_ics(&out);
        assert_eq!((back[0].summary.as_str(), back[0].status.as_str()), ("Daily", ""));
        assert_eq!(back[0].alarms.iter().map(|a| a.before).collect::<Vec<_>>(), vec![Some(900), None, Some(7200)]);
        // a reminder that was changed is written anew, one that was removed is gone
        let mut e2 = cal.events[0].clone();
        e2.alarms[0].before = Some(600);
        e2.alarms.remove(1);
        let out = to_ics("", &[e2]);
        assert!(out.contains("TRIGGER:-PT10M") && !out.contains("ACTION:EMAIL") && !out.contains("DESCRIPTION:fixed"), "{out}");
    }

    // spec: CAL-012, CAL-009, CAL-006
    #[test]
    fn times_keep_their_zone_and_repeats_keep_their_clock_time() {
        if !t::zone_known("Europe/Berlin") {
            return; // no zoneinfo on this system
        }
        let cal = parse_calendar(RICH);
        let mut e = cal.events[0].clone();
        // 09:00 in Berlin in winter and in summer, whatever this computer's zone is
        let jan = occurrences(&e, days_from_civil(2026, 1, 19) * 86_400, days_from_civil(2026, 1, 20) * 86_400);
        let jul = occurrences(&e, days_from_civil(2026, 7, 6) * 86_400, days_from_civil(2026, 7, 7) * 86_400);
        assert_eq!(jan[0].start, days_from_civil(2026, 1, 19) * 86_400 + 8 * 3600);
        assert_eq!(jul[0].start, days_from_civil(2026, 7, 6) * 86_400 + 7 * 3600);
        // the extra date happens, the excluded one does not
        let first = occurrences(&e, days_from_civil(2026, 1, 5) * 86_400, days_from_civil(2026, 1, 12) * 86_400);
        assert_eq!(first.iter().map(|o| e.wall(o.start).0 - days_from_civil(2026, 1, 5)).collect::<Vec<_>>(), vec![0, 5]);
        // an hour later: written in the same zone, with the definition that was read, and the excluded date as given
        e.start += 3600;
        e.end += 3600;
        e.exdates.push(e.at_wall(days_from_civil(2026, 1, 14), 10 * 3600));
        let out = to_ics("", std::slice::from_ref(&e));
        assert!(out.contains("DTSTART;TZID=Europe/Berlin:20260105T100000\r\n") && out.contains("DTEND;TZID=Europe/Berlin:20260105T103000\r\n"), "{out}");
        assert!(out.contains("EXDATE;TZID=Europe/Berlin:20260114T100000\r\n") && out.contains("X-LIC-LOCATION:Europe/Berlin"), "{out}");
        assert_eq!(out.matches("BEGIN:VTIMEZONE").count(), 1);
        // an event made here in a named zone gets a definition, with the yearly change as a rule
        let new = Event { uid: "n1".into(), summary: "New".into(), start: e.start, end: e.end, tzid: Some("Europe/Berlin".into()), rrule: Some("FREQ=WEEKLY".into()), ..Default::default() };
        let out = to_ics("", std::slice::from_ref(&new));
        for l in [
            "BEGIN:VTIMEZONE",
            "TZID:Europe/Berlin",
            "DTSTART:20260329T020000",
            "TZOFFSETFROM:+0100",
            "TZOFFSETTO:+0200",
            "RRULE:FREQ=YEARLY;BYMONTH=3;BYDAY=-1SU",
            "RRULE:FREQ=YEARLY;BYMONTH=10;BYDAY=-1SU",
            "DTSTART;TZID=Europe/Berlin:20260105T100000",
        ] {
            assert!(out.contains(&format!("{l}\r\n")), "{l} in {out}");
        }
        assert_eq!(parse_ics(&out)[0].start, new.start);
        // one date of the series as an event of its own: everything the series says, no repeat
        let one = cal.events[0].override_at(jan[0].start, jan[0].end);
        let out = to_ics("", std::slice::from_ref(&one));
        assert!(out.contains("RECURRENCE-ID;TZID=Europe/Berlin:20260119T090000\r\n") && out.contains("DTSTART;TZID=Europe/Berlin:20260119T090000\r\n"), "{out}");
        assert!(!out.contains("RRULE:FREQ=WEEKLY") && !out.contains("EXDATE") && out.contains("PARTSTAT=ACCEPTED") && out.contains("ACTION:EMAIL"), "{out}");
    }

    // spec: CAL-013
    #[test]
    fn simple_rules_are_read_for_editing_and_others_are_left_alone() {
        let ev = |rule: &str, all_day: bool| Event { start: days_from_civil(2026, 1, 5) * 86_400, end: days_from_civil(2026, 1, 6) * 86_400, all_day, rrule: Some(rule.into()), ..Default::default() };
        let r = parse_repeat(&ev("FREQ=WEEKLY;BYDAY=MO,WE;COUNT=6", true)).unwrap();
        assert_eq!(r, Repeat { freq: Freq::Weekly, interval: 1, days: [true, false, true, false, false, false, false], end: RepeatEnd::Count(6) });
        assert_eq!(repeat_rule(&r, &ev("x", true)), "FREQ=WEEKLY;BYDAY=MO,WE;COUNT=6");
        let r = parse_repeat(&ev("FREQ=DAILY;INTERVAL=2;UNTIL=20260210", true)).unwrap();
        assert_eq!((r.freq, r.interval, r.end), (Freq::Daily, 2, RepeatEnd::Until(days_from_civil(2026, 2, 10))));
        assert_eq!(repeat_rule(&r, &ev("x", true)), "FREQ=DAILY;INTERVAL=2;UNTIL=20260210");
        // a timed event: the last day is that whole day on the event's clock, written as UTC
        let timed = Event { tzid: None, ..ev("x", false) };
        let rule = repeat_rule(&Repeat { freq: Freq::Monthly, interval: 1, days: [false; 7], end: RepeatEnd::Until(days_from_civil(2026, 6, 30)) }, &timed);
        assert!(rule.starts_with("FREQ=MONTHLY;UNTIL=2026") && rule.ends_with('Z'), "{rule}");
        assert_eq!(parse_repeat(&Event { rrule: Some(rule), ..timed.clone() }).unwrap().end, RepeatEnd::Until(days_from_civil(2026, 6, 30)));
        // rules with parts the dialog has no field for
        for other in ["FREQ=MONTHLY;BYDAY=2TU", "FREQ=MONTHLY;BYMONTHDAY=5", "FREQ=YEARLY;BYMONTH=3;BYDAY=-1SU", "FREQ=WEEKLY;WKST=SU", "FREQ=HOURLY", "INTERVAL=2", "FREQ=DAILY;BYDAY=MO"] {
            assert_eq!(parse_repeat(&ev(other, true)), None, "{other}");
        }
        assert_eq!(parse_repeat(&Event::default()), None);
        assert_eq!((fmt_trigger(900), fmt_trigger(86_400), fmt_trigger(0), fmt_trigger(-600), fmt_trigger(90)), ("-PT15M".into(), "-P1D".into(), "PT0M".into(), "PT10M".into(), "-PT90S".into()));
    }

    // spec: CAL-012, DATA-005
    #[test]
    fn random_changes_never_lose_a_line_that_was_not_changed() {
        struct Rng(u64);
        impl Rng {
            fn next(&mut self) -> u64 {
                self.0 ^= self.0 << 13;
                self.0 ^= self.0 >> 7;
                self.0 ^= self.0 << 17;
                self.0
            }
            fn pick(&mut self, n: u64) -> u64 {
                self.next() % n
            }
        }
        let mut rng = Rng(0x2545_F491_4F6C_DD1D);
        let mut pool: Vec<Event> = parse_ics(RICH).into_iter().chain(parse_ics(SAMPLE)).collect();
        pool.push(Event { uid: "made-here".into(), summary: "New".into(), start: 1_800_000_000, end: 1_800_003_600, ..Default::default() });
        let words = ["Plan", "A, b; c", "Zeile 1\nZeile 2", "", "ünïcode ✓", "back\\slash"];
        for round in 0..400 {
            let i = rng.pick(pool.len() as u64) as usize;
            let before = pool[i].clone();
            let mut e = before.clone();
            let mut touched: Vec<&str> = vec![];
            for _ in 0..1 + rng.pick(3) {
                match rng.pick(11) {
                    0 => {
                        e.summary = words[rng.pick(6) as usize].into();
                        touched.push("SUMMARY");
                    }
                    1 => {
                        e.location = words[rng.pick(6) as usize].into();
                        touched.push("LOCATION");
                    }
                    2 => {
                        e.description = words[rng.pick(6) as usize].into();
                        touched.push("DESCRIPTION");
                    }
                    3 => {
                        // whole days, so the clock time stays (and never falls into a summer-time gap)
                        let days = (1 + rng.pick(5) as i64) * 86_400;
                        (e.start, e.end) = (e.shift(e.start, days), e.shift(e.end, days));
                        touched.push("DTSTART");
                    }
                    4 => {
                        e.status = ["", "CONFIRMED", "CANCELLED"][rng.pick(3) as usize].into();
                        touched.push("STATUS");
                    }
                    5 => {
                        e.transparent = !e.transparent;
                        touched.push("TRANSP");
                    }
                    6 => {
                        e.categories = (0..rng.pick(3)).map(|k| format!("Cat {k}, x")).collect();
                        touched.push("CATEGORIES");
                    }
                    7 if e.recurrence_id.is_none() => {
                        e.rrule = [None, Some("FREQ=DAILY;COUNT=3".to_string()), Some("FREQ=WEEKLY;BYDAY=TU".to_string())][rng.pick(3) as usize].clone();
                        touched.push("RRULE");
                    }
                    8 if e.rrule.is_some() => {
                        e.exdates.push(e.shift(e.start, 7 * 86_400 * (1 + rng.pick(4) as i64)));
                        touched.push("EXDATE");
                    }
                    9 => e.alarms.push(Alarm::before_start(60 * rng.pick(600) as i64)),
                    10 if !e.alarms.is_empty() => {
                        e.alarms.remove(rng.pick(e.alarms.len() as u64) as usize);
                    }
                    _ => {}
                }
            }
            let out = to_ics("", std::slice::from_ref(&e));
            assert!(out.lines().all(|l| l.len() <= 75), "round {round}: lines are folded");
            let back = parse_ics(&out).pop().unwrap_or_else(|| panic!("round {round}: no event in {out}"));
            // 1. the event reads back as it was written
            let fields = |x: &Event| (x.uid.clone(), x.summary.clone(), x.location.clone(), x.description.clone(), x.start, x.end, x.all_day, x.tzid.clone(), x.floating, x.status.clone(), x.transparent, x.categories.clone());
            assert_eq!(fields(&back), fields(&e), "round {round}: {out}");
            assert_eq!((&back.rrule, &back.exdates, &back.rdates, back.recurrence_id, &back.organizer, &back.attendees), (&e.rrule, &e.exdates, &e.rdates, e.recurrence_id, &e.organizer, &e.attendees), "round {round}: {out}");
            assert_eq!(back.alarms.iter().map(|a| a.before).collect::<Vec<_>>(), e.alarms.iter().map(|a| a.before).collect::<Vec<_>>(), "round {round}: {out}");
            // 2. every line of a field that was not touched, and every line Shale does not know, is there as it was
            let written = unfold(&out);
            let mut k = 0;
            while k < before.src.len() {
                let line = &before.src[k];
                let (name, _, value) = split_line(line);
                if name == "BEGIN" {
                    let end = block_end(&before.src, k);
                    if !value.eq_ignore_ascii_case("VALARM") {
                        assert!(before.src[k..end].iter().all(|l| written.contains(l)), "round {round}: a part inside the event was lost: {out}");
                    }
                    k = end;
                    continue;
                }
                k += 1;
                let changed = !same_field("", &e, &before) || e != before;
                let stamp = matches!(name.as_str(), "DTSTAMP" | "LAST-MODIFIED") && changed;
                if !stamp && !field_of(&name).is_some_and(|f| touched.contains(&f)) {
                    assert!(written.contains(line), "round {round}: lost {line:?} (touched {touched:?}) in {out}");
                }
            }
            // 3. reminders that were not removed are the ones that were read
            for a in e.alarms.iter().filter(|a| !a.raw.is_empty()) {
                assert!(a.raw.iter().all(|l| written.contains(l)), "round {round}: a reminder was rewritten: {out}");
            }
            // 4. writing what was read again changes nothing more
            let stable = |text: &str| content(text).into_iter().filter(|l| !l.starts_with("DTSTAMP:") && !l.starts_with("LAST-MODIFIED:")).collect::<Vec<_>>();
            assert_eq!(stable(&to_ics("", std::slice::from_ref(&back))), stable(&out), "round {round}");
            pool[i] = back;
        }
    }

    // spec: SEC-059
    #[test]
    fn sec_059_a_calendar_over_the_size_cap_has_no_events_and_one_with_too_many_events_is_cut() {
        let big = format!("BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:a\nSUMMARY:{}\nEND:VEVENT\nEND:VCALENDAR\n", "x".repeat(crate::limits::MAX_ICS_FILE_BYTES));
        assert!(parse_calendar(&big).events.is_empty());
        let many = format!("BEGIN:VCALENDAR\n{}END:VCALENDAR\n", "BEGIN:VEVENT\nEND:VEVENT\n".repeat(MAX_ICS_EVENTS + 5));
        assert_eq!(parse_calendar(&many).events.len(), MAX_ICS_EVENTS);
        let dir = test_dir::TestDir::new("ics-cap");
        let file = dir.join("big.ics");
        std::fs::File::create(&file).unwrap().set_len(crate::limits::MAX_ICS_FILE_BYTES as u64 + 1).unwrap();
        assert!(read_file(&file).unwrap_err().to_string().contains("larger than"));
        std::fs::write(&file, SAMPLE).unwrap();
        assert_eq!(read_file(&file).unwrap(), SAMPLE);
    }

    // spec: SEC-059
    #[test]
    fn sec_059_an_event_keeps_at_most_the_cap_of_rdate_and_exdate_values_and_occurrences_are_linear() {
        let cap = MAX_ICS_DATES_PER_EVENT;
        let dates = |from: i64, n: usize| {
            (0..n as i64)
                .map(|i| {
                    let (y, m, d) = civil_from_days(from + i);
                    format!("{y:04}{m:02}{d:02}T000000Z")
                })
                .collect::<Vec<_>>()
                .join(",")
        };
        let text = format!(
            "BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:a\nDTSTART:20260101T000000Z\nDTEND:20260101T010000Z\nRDATE:{}\nEXDATE:{}\nEND:VEVENT\nEND:VCALENDAR\n",
            dates(days_from_civil(2026, 2, 1), cap + 500),
            dates(days_from_civil(2026, 2, 1) + 3, cap + 500)
        );
        let ev = parse_ics(&text);
        assert_eq!(ev[0].rdates.len(), cap);
        assert_eq!(ev[0].exdates.len(), cap);
        let started = std::time::Instant::now();
        let occ = occurrences(&ev[0], 0, i64::MAX / 4);
        assert!(started.elapsed() < std::time::Duration::from_secs(5), "occurrences took {:?}", started.elapsed());
        assert_eq!(occ.len(), 1 + 3);
    }
}
