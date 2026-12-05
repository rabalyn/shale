// spec: EXT-109
//! The tests of the times (ZAM-007, ZAM-049, ZAM-050, EXT-099).

use super::*;

// spec: ZAM-007
#[test]
fn dates_are_read_and_written_in_the_forms_zammad_and_http_use() {
    assert_eq!(parse_http_date("Sat, 28 Nov 2026 17:28:00 GMT"), Some(1_795_886_880));
    assert_eq!(parse_iso_utc("2026-11-28T17:28:00.000Z"), Some(1_795_886_880));
    assert_eq!(parse_iso_utc("2026-11-28T17:28:00Z"), Some(1_795_886_880));
    assert_eq!(iso_utc(0), "1970-01-01T00:00:00Z");
    assert_eq!(iso_utc(1_795_886_880), "2026-11-28T17:28:00Z");
    for bad in ["", "yesterday", "Sat, 28 Nov 2026 17:28:00 CET", "Sat, 32 Nov 2026 17:28:00 GMT", "Sat, 28 Foo 2026 17:28:00 GMT", "Sat, 28 Nov 2026 25:28:00 GMT", "Sat, 28 Nov 2026 17:28 GMT", "Sat, 28 Nov 2026 17:28:00:01 GMT"] {
        assert_eq!(parse_http_date(bad), None, "{bad}");
    }
    for bad in ["", "2026-11-28", "2026-11-28 17:28:00Z", "2026-13-28T17:28:00Z", "2026-11-28T17:28:00+01:00", "2026-11-28T24:00:00Z", "2026-02-30T10:00:00Z"] {
        assert_eq!(parse_iso_utc(bad), None, "{bad}");
    }
}

// spec: ZAM-007
#[test]
fn zam_007_the_range_query_time_reads_back_as_written() {
    // (a spread of instants over 1970 to 2100 with a step that does not divide a day)
    let mut secs = 0;
    while secs < 4_102_444_800 {
        assert_eq!(parse_iso_utc(&iso_utc(secs)), Some(secs), "{secs}");
        secs += 86_413 * 37 + 5;
    }
}

#[test]
fn a_time_without_milliseconds_is_the_same_time_and_a_text_that_is_no_time_stays_as_it_is() {
    assert_eq!(iso_seconds("2026-10-14T08:00:00.000Z"), "2026-10-14T08:00:00Z");
    assert_eq!(iso_seconds(" later "), "later");
}

// spec: EXT-099
#[test]
fn ext_099_the_headings_and_the_month_follow_the_zone_the_host_sent() {
    let berlin = Zone::of(Some("CET-1CEST,M3.5.0,M10.5.0/3"));
    // 2026-10-14 is summer time (UTC+2), 2026-12-01 winter time (UTC+1)
    assert_eq!(berlin.heading_time("2026-10-14T08:00:00.000Z"), "2026-10-14 10:00");
    assert_eq!(berlin.heading_time("2026-12-01T08:00:00.000Z"), "2026-12-01 09:00");
    assert_eq!(Zone::utc().heading_time("2026-10-14T08:00:00.000Z"), "2026-10-14 08:00");
    assert_eq!(Zone::of(None).heading_time("2026-10-14T08:00:00.000Z"), "2026-10-14 08:00", "no rule: UTC");
    assert_eq!(Zone::of(Some("Europe/Berlin")).heading_time("2026-10-14T08:00:00.000Z"), "2026-10-14 08:00", "a text that is no rule: UTC");
    assert_eq!(berlin.heading_time("soon"), "soon");
    // the creation instant decides the month in the computer's zone, never the time of the sync
    assert_eq!(berlin.month_of_created("2026-10-31T23:30:00.000Z"), "2026-11");
    assert_eq!(Zone::utc().month_of_created("2026-10-31T23:30:00.000Z"), "2026-10");
    let new_york = Zone::of(Some("EST5EDT,M3.2.0,M11.1.0"));
    assert_eq!(new_york.month_of_created("2026-11-01T02:30:00.000Z"), "2026-10");
    assert_eq!(Zone::utc().month_of_created("junk").len(), 7, "a ticket without a creation time takes the month of now");
}

// spec: ZAM-049
#[test]
fn zam_049_months_before_goes_back_calendar_months_and_the_31st_becomes_the_last_day_of_a_shorter_month() {
    let t = days_from_civil(2026, 3, 31) * 86_400 + 3600;
    assert_eq!(months_before(t, 1), days_from_civil(2026, 2, 28) * 86_400 + 3600);
    assert_eq!(months_before(t, 12), days_from_civil(2025, 3, 31) * 86_400 + 3600);
    assert_eq!(months_before(t, 15), days_from_civil(2024, 12, 31) * 86_400 + 3600);
    assert_eq!(months_before(days_from_civil(2024, 3, 31) * 86_400, 1), days_from_civil(2024, 2, 29) * 86_400, "a leap year");
}
