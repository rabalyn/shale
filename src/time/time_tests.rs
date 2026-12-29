//! Tests of the clock and the time zones (`time.rs`).

use super::*;

// spec: DEV-007
#[test]
fn dev_007_a_test_can_pin_the_clock_of_its_thread_just_before_a_second_boundary() {
    let real = now();
    {
        let _outer = pin_now(1_795_000_059);
        assert_eq!(now(), 1_795_000_059);
        std::thread::sleep(std::time::Duration::from_millis(1_100));
        assert_eq!(now(), 1_795_000_059, "a second boundary does not move it");
        assert_eq!(std::thread::spawn(now).join().unwrap() / 100_000, real / 100_000, "other threads keep the real clock");
        let stamped = crate::note_props::stamp(std::path::Path::new("Note.md"), "a\n", None, now()).unwrap();
        {
            let _inner = pin_now(1_795_000_060);
            assert_eq!(now(), 1_795_000_060);
        }
        assert_eq!(now(), 1_795_000_059, "the guard puts the previous pin back");
        assert_eq!(crate::note_props::stamp(std::path::Path::new("Note.md"), "a\n", None, now()).unwrap(), stamped);
    }
    assert!(now() >= real);
}

// spec: CAL-009
// spec: DEV-007
#[test]
fn dev_007_the_fake_now_parses_and_the_clock_is_real_unless_frozen() {
    assert_eq!(parse_fake_now("2026-11-15T10:00:00"), Some(days_from_civil(2026, 11, 15) * 86_400 + 36_000));
    assert_eq!(parse_fake_now("2026-11-15 10:30"), Some(days_from_civil(2026, 11, 15) * 86_400 + 37_800));
    assert_eq!(parse_fake_now("2026-11-15"), Some(days_from_civil(2026, 11, 15) * 86_400));
    for bad in ["", "yesterday", "2026-13-01", "2026-02-30", "2026-11-15T25:00", "2026-11-15T10:00:00:00"] {
        assert_eq!(parse_fake_now(bad), None, "{bad}");
    }
    // the tests never freeze the clock of the process: it is the real one
    assert_eq!(frozen(), None);
    assert!((now() - real_now()).abs() < 5);
}

// spec: CAL-009
#[test]
fn civil_round_trip() {
    assert_eq!(days_from_civil(1970, 1, 1), 0);
    assert_eq!(days_from_civil(2026, 11, 13), 20_770);
    for d in [-1000, 0, 59, 60, 10_000, 20_770, 40_000] {
        let (y, m, dd) = civil_from_days(d);
        assert_eq!(days_from_civil(y, m, dd), d);
    }
    assert_eq!(weekday(days_from_civil(2026, 11, 13)), 4, "13 Nov 2026 is a Friday");
    assert_eq!(days_in_month(2024, 2), 29);
    assert_eq!(days_in_month(2026, 2), 28);
    assert_eq!(add_months(2026, 12, 1), (2027, 1));
    assert_eq!(add_months(2026, 1, -1), (2025, 12));
    assert_eq!(long_date(days_from_civil(2026, 11, 12)), "Thu, 12 Nov 2026");
    assert_eq!(hhmm(14 * 3600 + 5 * 60), "14:05");
}

// spec: CAL-009
#[test]
fn named_zones_from_zoneinfo() {
    if zone("Europe/Berlin").is_none() {
        return; // no zoneinfo on this system
    }
    // 12:00 in Berlin in winter is 11:00 UTC, in summer 10:00 UTC
    let winter = zoned_to_utc("Europe/Berlin", days_from_civil(2026, 1, 15), 12 * 3600);
    assert_eq!(winter, days_from_civil(2026, 1, 15) * 86_400 + 11 * 3600);
    let summer = zoned_to_utc("Europe/Berlin", days_from_civil(2026, 7, 15), 12 * 3600);
    assert_eq!(summer, days_from_civil(2026, 7, 15) * 86_400 + 10 * 3600);
    let ny = zoned_to_utc("America/New_York", days_from_civil(2026, 1, 15), 9 * 3600);
    assert_eq!(ny, days_from_civil(2026, 1, 15) * 86_400 + 14 * 3600);
    assert!(zone("../etc/passwd").is_none());
}

// spec: CAL-009
#[test]
fn named_zones_come_from_the_bundled_database_too() {
    // the same answers as the system's zoneinfo gives in `named_zones_from_zoneinfo`
    let berlin = bundled_zone("Europe/Berlin").unwrap();
    let wall = |z: &Zone, y: i32, m: u32, d: u32, h: i64| wall_to_utc(days_from_civil(y, m, d) * 86_400 + h * 3600, |u| z.offset(u));
    assert_eq!(wall(&berlin, 2026, 1, 15, 12), days_from_civil(2026, 1, 15) * 86_400 + 11 * 3600);
    assert_eq!(wall(&berlin, 2026, 7, 15, 12), days_from_civil(2026, 7, 15) * 86_400 + 10 * 3600);
    let ny = bundled_zone("America/New_York").unwrap();
    assert_eq!(wall(&ny, 2026, 1, 15, 9), days_from_civil(2026, 1, 15) * 86_400 + 14 * 3600);
    assert!(bundled_zone("Europe/Nowhere").is_none());
    assert!(bundled_zone("../etc/passwd").is_none());
    assert!(bundled_zone("").is_none());
}

// spec: CAL-018
#[cfg(windows)]
#[test]
fn windows_knows_named_zones_without_any_zoneinfo_files() {
    assert!(zone_known("Europe/Berlin") && zone_known("\"America/New_York\""));
    assert_eq!(zone_offset("Europe/Berlin", days_from_civil(2030, 7, 15) * 86_400), Some(7200));
    assert!(!zone_known("Mars/Olympus_Mons") && !zone_known("../etc/passwd"));
}

/// Changes of the years 2030 and 2045, from a full (not slim) database: (UTC instant, before, after).
type Changes = [(i64, i64, i64); 2];
const CHANGES: [(&str, Changes, Changes); 4] = [
    ("Europe/Berlin", [(1_901_149_200, 3600, 7200), (1_919_293_200, 7200, 3600)], [(2_374_102_800, 3600, 7200), (2_392_851_600, 7200, 3600)]),
    ("America/New_York", [(1_899_356_400, -18_000, -14_400), (1_919_916_000, -14_400, -18_000)], [(2_372_914_800, -18_000, -14_400), (2_393_474_400, -14_400, -18_000)]),
    ("Australia/Sydney", [(1_901_721_600, 39_600, 36_000), (1_917_446_400, 36_000, 39_600)], [(2_374_675_200, 39_600, 36_000), (2_390_400_000, 36_000, 39_600)]),
    // a rule with a negative time: M3.5.0/-1
    ("America/Nuuk", [(1_901_149_200, -7200, -3600), (1_919_293_200, -3600, -7200)], [(2_374_102_800, -7200, -3600), (2_392_851_600, -3600, -7200)]),
];

fn year(y: i32) -> (i64, i64) {
    (days_from_civil(y, 1, 1) * 86_400, days_from_civil(y + 1, 1, 1) * 86_400)
}

// spec: CAL-023
#[test]
fn the_bundled_data_is_slim_and_the_footer_rule_covers_the_years_after_its_last_transition() {
    let berlin = bundled_zone("Europe/Berlin").unwrap();
    // the trap: the table ends in 1996, so without the rule every later time has the offset of its last entry
    assert!(berlin.transitions.last().unwrap().0 < year(2030).0, "the bundled database lists no transition from 2030 on");
    assert!(berlin.footer.is_some());
    let july = days_from_civil(2030, 7, 15) * 86_400 + 43_200;
    assert_eq!(berlin.offset(july), 7200);
    let table_only = Zone { transitions: berlin.transitions.clone(), initial: berlin.initial, footer: None, footer_text: None };
    let january = days_from_civil(2030, 1, 15) * 86_400 + 43_200;
    assert_eq!((berlin.offset(january), table_only.offset(january)), (3600, 7200), "the table alone ends in the summer of 1996 and keeps that offset for ever");
    assert!(table_only.changes(year(2030).0, year(2030).1).is_empty());

    for (name, y2030, y2045) in CHANGES {
        let z = bundled_zone(name).unwrap();
        for (y, expected) in [(2030, y2030), (2045, y2045)] {
            let (from, to) = year(y);
            assert_eq!(z.changes(from, to), expected, "{name} {y}");
            // the offset follows the changes: one second before and at each change
            for (at, before, after) in expected {
                assert_eq!((z.offset(at - 1), z.offset(at)), (before, after), "{name} {at}");
            }
        }
        // a range that cuts the year in two sees one change each
        let (from, to) = year(2030);
        assert_eq!(z.changes(from, y2030[1].0), vec![y2030[0]], "{name}");
        assert_eq!(z.changes(y2030[1].0, to), vec![y2030[1]], "{name}");
    }
    // no summer time: Tokyo has no change and the offset of the rule
    let tokyo = bundled_zone("Asia/Tokyo").unwrap();
    assert!(tokyo.changes(year(2030).0, year(2045).1).is_empty());
    assert_eq!(tokyo.offset(july), 32_400);
    // Dublin: the footer has standard time +1 and "summer time" 0 in winter (a negative saving)
    let dublin = bundled_zone("Europe/Dublin").unwrap();
    assert_eq!((dublin.offset(july), dublin.offset(days_from_civil(2030, 1, 15) * 86_400)), (3600, 0));
    assert_eq!(dublin.changes(year(2030).0, year(2030).1), vec![(1_901_149_200, 0, 3600), (1_919_293_200, 3600, 0)]);
    // a zone without any transition (UTC) has the rule only
    assert_eq!(bundled_zone("UTC").unwrap().offset(july), 0);
}

// spec: CAL-023
#[test]
fn the_public_functions_use_the_footer_rule_for_years_after_the_table() {
    if zone("Europe/Berlin").is_none() {
        return; // no zoneinfo on this system
    }
    // 2045-07-15 12:00 in Berlin is 10:00 UTC, on a system with a slim database too
    let d = days_from_civil(2045, 7, 15);
    assert_eq!(zoned_to_utc("Europe/Berlin", d, 12 * 3600), d * 86_400 + 10 * 3600);
    assert_eq!(utc_to_zoned("Europe/Berlin", d * 86_400 + 10 * 3600), (d, 12 * 3600));
    assert_eq!(zone_offset("Europe/Berlin", d * 86_400), Some(7200));
    assert_eq!(zone_changes("Europe/Berlin", year(2045).0, year(2045).1), CHANGES[0].2.to_vec());
}

/// A TZif version 2 file: the empty 32-bit part, then the 64-bit part with these transitions
/// (instant, index into `types`), these offsets and the footer.
fn tzif(transitions: &[(i64, u8)], types: &[i32], footer: &str) -> Vec<u8> {
    let header = |timecnt: usize, typecnt: usize, charcnt: usize| {
        let mut h = b"TZif2".to_vec();
        h.extend([0; 15]);
        for n in [0, 0, 0, timecnt, typecnt, charcnt] {
            h.extend((n as u32).to_be_bytes());
        }
        h
    };
    let mut out = header(0, 0, 0);
    out.extend(header(transitions.len(), types.len(), 1));
    out.extend(transitions.iter().flat_map(|t| t.0.to_be_bytes()));
    out.extend(transitions.iter().map(|t| t.1));
    out.extend(types.iter().flat_map(|t| t.to_be_bytes().into_iter().chain([0, 0])));
    out.push(0);
    out.extend(format!("\n{footer}\n").into_bytes());
    out
}

// spec: CAL-023
#[test]
fn the_footer_of_a_tzif_file_is_read_and_a_broken_one_keeps_the_last_offset() {
    let at = |y, m, d| days_from_civil(y, m, d) * 86_400;
    let table = [(at(2000, 7, 1), 1u8)];
    // summer time rule in the footer after a table that ends in 2000
    let z = parse_tzif(&tzif(&table, &[3600, 7200], "CET-1CEST,M3.5.0,M10.5.0/3")).unwrap();
    assert_eq!((z.offset(at(1999, 1, 1)), z.offset(at(2000, 7, 1))), (3600, 7200), "the table decides before its end");
    assert_eq!((z.offset(at(2030, 1, 15)), z.offset(at(2030, 7, 15))), (3600, 7200));
    assert_eq!(z.changes(year(2030).0, year(2030).1), CHANGES[0].1.to_vec());
    assert!(z.changes(year(1999).0, year(2000).0).is_empty());
    // no rule, an unreadable one and none at all: the last offset stays
    for footer in ["", "<>", "CET-1CEST,M3.5.0", "garbage"] {
        let z = parse_tzif(&tzif(&table, &[3600, 7200], footer)).unwrap();
        assert!(z.footer.is_none(), "{footer:?}");
        assert_eq!(z.offset(at(2030, 1, 15)), 7200, "{footer:?}");
        assert!(z.changes(year(2030).0, year(2030).1).is_empty());
    }
    let mut no_newline = tzif(&table, &[3600, 7200], "UTC0");
    no_newline.pop();
    assert!(parse_tzif(&no_newline).unwrap().footer.is_none());
    // a zone with no transitions at all is its rule
    let fixed = parse_tzif(&tzif(&[], &[0], "<+03>-3")).unwrap();
    assert_eq!(fixed.offset(at(2030, 1, 1)), 10_800);
}

// spec: CAL-009
#[cfg(not(windows))]
#[test]
fn the_bundled_database_and_the_system_zoneinfo_agree() {
    if system_zone("Europe/Berlin").is_none() {
        return; // no zoneinfo on this system to compare with
    }
    for name in ["Europe/Berlin", "America/New_York", "Australia/Sydney", "Asia/Tokyo", "Europe/Dublin", "America/Nuuk", "Asia/Kolkata", "Pacific/Auckland", "America/Sao_Paulo", "UTC"] {
        let (system, bundled) = (system_zone(name).unwrap(), bundled_zone(name).unwrap());
        // every 6 hours from 1970 to the end of 2025, and every change of 2010 to 2025. Only the
        // past: the two databases can be of different releases, and a new rule changes the years to
        // come (those are checked against fixed values above)
        let mut utc = 0;
        while utc < year(2026).0 {
            assert_eq!(system.offset(utc), bundled.offset(utc), "{name} at {utc}");
            utc += 6 * 3600;
        }
        assert_eq!(system.changes(year(2010).0, year(2026).0), bundled.changes(year(2010).0, year(2026).0), "{name}");
    }
}

// spec: CAL-009
#[test]
fn local_round_trip() {
    let d = days_from_civil(2026, 3, 10);
    let utc = local_to_utc(d, 9 * 3600 + 30 * 60);
    assert_eq!(utc_to_local(utc), (d, 9 * 3600 + 30 * 60));
}

// spec: CAL-018
#[test]
fn the_local_offset_is_a_real_zone_offset_and_local_time_round_trips() {
    for utc in [0, 1_000_000_000, days_from_civil(2026, 1, 15) * 86_400 + 43_200, days_from_civil(2026, 7, 15) * 86_400 + 43_200, days_from_civil(2026, 11, 15) * 86_400] {
        let off = local_offset(utc);
        assert!(off.abs() <= 14 * 3600 && off % 900 == 0, "{off} at {utc}");
        let (day, sod) = utc_to_local(utc);
        assert_eq!(local_to_utc(day, sod), utc, "{utc}");
    }
    // the same moment is one local calendar day at most away from its UTC day
    let utc = days_from_civil(2026, 11, 15) * 86_400 + 12 * 3600;
    assert!((utc_to_local(utc).0 - utc.div_euclid(86_400)).abs() <= 1);
    // the range the Windows call cannot take falls back to no offset instead of failing
    assert!(local_offset(-20_000_000_000).abs() <= 14 * 3600);
}

// spec: EXT-099
#[test]
fn ext_099_the_zone_of_this_computer_is_handed_on_as_a_posix_rule_that_gives_the_same_offsets_as_the_computer() {
    // a fixed offset is a complete rule of its own, for either side of UTC
    for (east, text) in [(3600, "<+0100>-1"), (-18_000, "<-0500>5"), (0, "<+0000>0"), (19_800, "<+0530>-5:30"), (-12_600, "<-0330>3:30")] {
        assert_eq!(fixed_rule(east), text);
        assert_eq!(Rule::parse(text).map(|r| r.offset(1_000_000_000)), Some(east), "{text}");
    }
    // the rule of the computer is a rule, and at the moments below it names the offset the computer has (a computer whose zone has
    // no zone file has only the offset of now, so only now is compared there)
    let rule = Rule::parse(&local_tz_rule()).expect("the rule of the computer is a POSIX TZ rule");
    let now = now();
    assert_eq!(rule.offset(now), local_offset(now));
    if local_zone_name().is_some() {
        for utc in [days_from_civil(2026, 1, 15) * 86_400, days_from_civil(2026, 7, 15) * 86_400, days_from_civil(2026, 10, 25) * 86_400 + 2 * 3600] {
            assert_eq!(rule.offset(utc), local_offset(utc), "{utc}");
        }
    }
}
