//! The properties Shale keeps in a note's front matter: `created:`, `modified:` and `priority:`
//! (VAULT-045 to VAULT-047, ADR-0034).
//!
//! * [`stamp`] is what a save from Shale does to the text: `created:` once, `modified:` when the
//!   body changed.
//! * [`created`], [`modified`] and [`priority`] read them, with the fallbacks of the board sort
//!   (BOARD-016): the `YYMMDD_` name prefix (VAULT-025) and the file time.
//!
//! Times are UTC seconds; they are written as ISO 8601 with the time zone, `2026-11-23T14:05:09+01:00`.

use std::path::Path;

use crate::markdown;
use crate::time::{civil_from_days, days_from_civil, days_in_month, local_offset, local_to_utc};

/// The priority of a note, the five levels of Obsidian Tasks. The order is by importance:
/// `Lowest < Low < Medium < High < Highest`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Priority {
    Lowest,
    Low,
    Medium,
    High,
    Highest,
}

impl Priority {
    /// The levels, the most important first.
    pub const ALL: [Priority; 5] = [Priority::Highest, Priority::High, Priority::Medium, Priority::Low, Priority::Lowest];

    /// The level a value names (any case); another value is none (VAULT-047).
    pub fn parse(value: &str) -> Option<Priority> {
        match value.trim().to_lowercase().as_str() {
            "highest" => Some(Priority::Highest),
            "high" => Some(Priority::High),
            "medium" => Some(Priority::Medium),
            "low" => Some(Priority::Low),
            "lowest" => Some(Priority::Lowest),
            _ => None,
        }
    }

    /// The word as written in the front matter.
    pub fn name(self) -> &'static str {
        match self {
            Priority::Highest => "highest",
            Priority::High => "high",
            Priority::Medium => "medium",
            Priority::Low => "low",
            Priority::Lowest => "lowest",
        }
    }
}

/// The first non-empty value of a front matter property (`key` in lower case).
fn value(text: &str, key: &str) -> Option<String> {
    markdown::front_matter_values(text).into_iter().find(|(k, _)| k == key).and_then(|(_, v)| v.into_iter().map(|x| x.trim().to_string()).find(|x| !x.is_empty()))
}

/// The `priority:` of a note's text; none when it has none or the value is not one of the levels.
pub fn priority(text: &str) -> Option<Priority> {
    value(text, "priority").and_then(|v| Priority::parse(&v))
}

/// The time a property holds (`key` in lower case); none when it has none or the value is no date.
fn time_of(text: &str, key: &str) -> Option<i64> {
    value(text, key).and_then(|v| parse_timestamp(&v))
}

/// An import (a note with a `type:`: a mail, an event, a file, a text, a web clip, a chat archive, a ticket) keeps when its thing happened in
/// `date:` (the mail sent, the page clipped, the day of the chat archive) or `start:` (an event), and that comes before `created:`: a
/// save used to stamp `created:` with the day of the first save into a note that has none, so a mail of 2019 edited today would be of
/// today (VAULT-067). A mail whose date could not be read keeps its raw text there, which is no date and falls to the next key.
/// The one rule of [`known_created`] and [`created_day`], so the rings, the boards and the file list agree.
fn created_keys(text: &str) -> &'static [&'static str] {
    if value(text, "type").is_some() {
        &["date", "start", "created"]
    } else {
        &["created"]
    }
}

/// The best known creation time of a note, without the file time (VAULT-067): the first of [`created_keys`] that reads as a date, else
/// the `YYMMDD_` prefix of the name (VAULT-025), else the first day of the month folder of an add-on note ([`month_day`]). None for a
/// note that has no date at all.
pub fn known_created(rel: &Path, text: &str) -> Option<i64> {
    created_keys(text).iter().find_map(|k| time_of(text, k)).or_else(|| prefix_time(rel)).or_else(|| month_day(rel, text).map(|d| local_to_utc(d, 0)))
}

/// The creation time of a note: [`known_created`], else the file time (UTC seconds).
pub fn created(rel: &Path, text: &str, file_time: Option<i64>) -> Option<i64> {
    known_created(rel, text).or(file_time)
}

/// The time a source says a note's thing was last changed, when it keeps it under an older key than `modified:`: the `updated:` of an
/// import, a ticket (VAULT-068).
fn source_modified(text: &str) -> Option<i64> {
    value(text, "type").is_some().then(|| time_of(text, "updated")).flatten()
}

/// The best known time of the last change of a note's body, without the file time (VAULT-068): `modified:`, else the `updated:` of an import.
pub fn known_modified(text: &str) -> Option<i64> {
    time_of(text, "modified").or_else(|| source_modified(text))
}

/// The time of the last change of a note's body: [`known_modified`], else the file time.
pub fn modified(text: &str, file_time: Option<i64>) -> Option<i64> {
    known_modified(text).or(file_time)
}

/// The day number of the first day of the month folder an add-on made a note in (`<source>/<YYYY>/<MM>/Note.md`, ADDON-009), for a note
/// that names its `source:` (a Zammad contact has no date of its own but its month, VAULT-069); none for any other note.
fn month_day(rel: &Path, text: &str) -> Option<i64> {
    value(text, "source")?;
    let mut dirs = rel.parent()?.components().rev().map(|c| c.as_os_str().to_string_lossy().into_owned());
    let (month, year) = (dirs.next()?, dirs.next()?);
    let digits = |s: &str, n: usize| s.len() == n && s.bytes().all(|b| b.is_ascii_digit());
    if !digits(&month, 2) || !digits(&year, 4) {
        return None;
    }
    let (y, m): (i32, u32) = (year.parse().ok()?, month.parse().ok()?);
    ((1..=12).contains(&m) && DAY_YEARS.contains(&y)).then(|| days_from_civil(y, m, 1))
}

/// Midnight of the day a name's `YYMMDD_` prefix says (20YY), local time.
fn prefix_time(rel: &Path) -> Option<i64> {
    prefix_day(rel).map(|days| local_to_utc(days, 0))
}

/// The `created:` value for the day a name's `YYMMDD_` prefix says (VAULT-025, PPL-024): that day at 00:00 local time, written as
/// VAULT-045 writes `created:` (`2026-11-23T00:00:00+01:00`). None for a name without a valid prefix.
pub fn prefix_created(rel: &Path) -> Option<String> {
    prefix_time(rel).map(format_timestamp)
}

/// The day number of the day a name's `YYMMDD_` prefix says (20YY).
fn prefix_day(rel: &Path) -> Option<i64> {
    let name = rel.file_name()?.to_string_lossy();
    let p = crate::vault::date_prefix_of(&name)?;
    let n = |a: usize| p[a..a + 2].parse::<u32>().ok();
    let (y, m, d) = (2000 + n(0)? as i32, n(2)?, n(4)?);
    ((1..=12).contains(&m) && d >= 1 && d <= days_in_month(y, m)).then(|| days_from_civil(y, m, d))
}

/// The years a `created:` day may lie in to count as a date: a placeholder such as `0001-01-01` is none.
const DAY_YEARS: std::ops::RangeInclusive<i32> = 1900..=2999;

/// The calendar day a note's body was last changed, for the year rings that go by the modified date (LINK-056): the date part of `modified:`
/// as written (no time zone is applied), for an import (a note with a `type:`) else its `updated:` ([`known_modified`] has the same order),
/// else the local day of the file time (`file_time`, UTC seconds): unlike a creation day, a file time is a fair answer to when a note last
/// changed. A value that cannot be read falls to the next; a year before 1900 or after 2999 is none.
pub fn modified_day(text: &str, file_time: Option<i64>) -> Option<i64> {
    let ok = |d: &i64| DAY_YEARS.contains(&civil_from_days(*d).0);
    let day_of = |key: &str| value(text, key).and_then(|v| crate::time::parse_ymd(v.split(['T', ' ']).next().unwrap_or(""))).filter(ok);
    let updated = value(text, "type").is_some().then(|| day_of("updated")).flatten();
    day_of("modified").or(updated).or_else(|| file_time.map(|t| crate::time::utc_to_local(t).0).filter(ok))
}

/// The calendar day a note was created, as the person wrote it (the day number of its date, no time zone is applied): the date
/// part of `created:` (`2026-11-23` of `2026-11-23T23:50:00-08:00`), for an import (a note with a `type:`) first its `date:`, else its `start:`
/// (an event), then `created:` (the keys of [`created_keys`]), else the `YYMMDD_` prefix of the name, else the month folder of an add-on
/// note ([`month_day`]); a value that cannot be read falls to the next. Never the file
/// time, which says when a file was copied, not when the note was made. None for a note without either, and for a year before
/// 1900 or after 2999.
pub fn created_day(rel: &Path, text: &str) -> Option<i64> {
    let ok = |d: &i64| DAY_YEARS.contains(&civil_from_days(*d).0);
    let day_of = |key: &str| value(text, key).and_then(|v| crate::time::parse_ymd(v.split(['T', ' ']).next().unwrap_or(""))).filter(ok);
    created_keys(text).iter().find_map(|k| day_of(k)).or_else(|| prefix_day(rel).filter(ok)).or_else(|| month_day(rel, text).filter(ok))
}

/// The time of `2026-11-23T14:05:09+01:00`; `Z`, `+0100` and `+01` zones, a space for the `T`, no
/// seconds, and a fraction are read too. Without a zone it is local time, a date alone is midnight.
pub fn parse_timestamp(s: &str) -> Option<i64> {
    let s = s.trim();
    let (date, rest) = match s.split_once(['T', ' ']) {
        Some((d, r)) => (d, Some(r.trim())),
        None => (s, None),
    };
    let mut ymd = date.splitn(3, '-');
    let y: i32 = ymd.next()?.parse().ok()?;
    let (m, d): (u32, u32) = (ymd.next()?.parse().ok()?, ymd.next()?.parse().ok()?);
    if !(1..=12).contains(&m) || d < 1 || d > days_in_month(y, m) {
        return None;
    }
    let days = days_from_civil(y, m, d);
    let Some(rest) = rest else { return Some(local_to_utc(days, 0)) };
    let zone_at = rest.find(['Z', 'z', '+', '-']).unwrap_or(rest.len());
    let (clock, zone) = rest.split_at(zone_at);
    let mut hms = clock.trim().splitn(3, ':');
    let h: i64 = hms.next()?.parse().ok()?;
    let min: i64 = hms.next()?.parse().ok()?;
    let sec: i64 = match hms.next() {
        Some(x) => x.split('.').next()?.parse().ok()?,
        None => 0,
    };
    if h > 23 || min > 59 || sec > 60 {
        return None;
    }
    let sod = h * 3600 + min * 60 + sec;
    let zone = zone.trim();
    if zone.is_empty() {
        return Some(local_to_utc(days, sod));
    }
    if zone.eq_ignore_ascii_case("z") {
        return Some(days * 86_400 + sod);
    }
    let sign = if zone.starts_with('-') { -1 } else { 1 };
    let digits: String = zone[1..].chars().filter(|c| *c != ':').collect();
    if !digits.chars().all(|c| c.is_ascii_digit()) || !matches!(digits.len(), 2 | 4) {
        return None;
    }
    let (zh, zm): (i64, i64) = (digits[..2].parse().ok()?, if digits.len() == 4 { digits[2..].parse().ok()? } else { 0 });
    Some(days * 86_400 + sod - sign * (zh * 3600 + zm * 60))
}

/// `2026-11-23T14:05:09+01:00` for a UTC time, in the computer's time zone.
pub fn format_timestamp(utc: i64) -> String {
    let off = local_offset(utc);
    let wall = utc + off;
    let (y, m, d) = civil_from_days(wall.div_euclid(86_400));
    let sod = wall.rem_euclid(86_400);
    let (sign, a) = if off < 0 { ('-', -off) } else { ('+', off) };
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}{sign}{:02}:{:02}", sod / 3600, sod % 3600 / 60, sod % 60, a / 3600, a % 3600 / 60)
}

/// The text after the front matter.
fn body_of(text: &str) -> &str {
    let n = markdown::front_matter_lines(text);
    let at: usize = text.split_inclusive('\n').take(n).map(str::len).sum();
    &text[at..]
}

/// `text` with the property `key: val` set: the line is replaced, or added at the end of the front
/// matter, which a note without one gets (`---`, the line, `---`, at the top).
pub fn set_property(text: &str, key: &str, val: &str) -> String {
    crate::properties::write(text, key, &crate::properties::Value::Raw(val.to_string()))
}

/// `text` without the property `key` of its front matter: its line, and the list lines under it. The
/// rest of the text is as it was.
pub fn remove_property(text: &str, key: &str) -> String {
    let n = markdown::front_matter_lines(text);
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut out = String::with_capacity(text.len());
    let mut skipping = false;
    for (i, line) in lines.iter().enumerate() {
        let inside = i > 0 && i + 1 < n;
        let is_key = inside && line.split_once(':').is_some_and(|(k, _)| k.trim_end().eq_ignore_ascii_case(key) && !k.starts_with(char::is_whitespace));
        let continues = skipping && inside && (line.starts_with(char::is_whitespace) || line.starts_with('-'));
        skipping = is_key || continues;
        if !skipping {
            out.push_str(line);
        }
    }
    out
}

/// `text` with `priority:` set to `p`, or without the property when it is none (VAULT-047). It
/// changes the front matter only, so `modified:` stays (VAULT-046).
pub fn with_priority(text: &str, p: Option<Priority>) -> String {
    match p {
        Some(p) => crate::properties::write(text, "priority", &crate::properties::Value::Text(p.name().to_string())),
        None => remove_property(text, "priority"),
    }
}

/// Whether a save writes `text` as it is (VAULT-045): it begins with an opening `---` without a closing line, and either a block is being typed
/// ([`markdown::block_being_typed`]) or what stands under the `---` was not yet so on disk. The second holds back the save that falls between typing a
/// `---` above the text of a note and typing the first key under it.
fn waits_for_its_block(text: &str, disk: Option<&str>) -> bool {
    let Some(head) = markdown::unclosed_head(text) else { return false };
    markdown::block_being_typed(text) || !disk.is_some_and(|d| d.split('\n').map(str::trim_end).take(head.len()).eq(head))
}

/// What a save from Shale writes for the note `rel` with `text` (VAULT-045, VAULT-046): `disk` is the note as it is on
/// disk now (none for a new file), `now` the time of the save. `created:` is the one on disk, else
/// the one in `text`, else the best known date of the note ([`known_created`]: the `date:` of its source, the `YYMMDD_` name prefix, the
/// month folder of an add-on note), else `now` (VAULT-067); it is never changed. `modified:` is `now` when the body differs from
/// the one on disk (for a new file the `updated:` of its source, else its best known creation date, VAULT-070), else it stays. The front matter alone never moves it. `None`: nothing to change,
/// also for a blank text, and for an opening `---` without its closing line that may still become front matter ([`waits_for_its_block`]).
pub fn stamp(rel: &Path, text: &str, disk: Option<&str>, now: i64) -> Option<String> {
    if text.trim().is_empty() || waits_for_its_block(text, disk) {
        return None;
    }
    let at = format_timestamp(now);
    let best = || known_created(rel, text).or_else(|| disk.and_then(|d| known_created(rel, d))).map(format_timestamp);
    let created = disk.and_then(|d| value(d, "created")).or_else(|| value(text, "created")).or_else(best).unwrap_or_else(|| at.clone());
    let modified = if body_of(text) != disk.map_or("", body_of) {
        Some(if disk.is_none() { source_modified(text).or_else(|| known_created(rel, text)).map_or(at, format_timestamp) } else { at })
    } else {
        value(text, "modified").or_else(|| disk.and_then(|d| value(d, "modified")))
    };
    let mut out = set_property(text, "created", &created);
    if let Some(m) = modified {
        out = set_property(&out, "modified", &m);
    }
    (out != text).then_some(out)
}

/// `text` without its `created:` and `modified:` lines (a front matter that holds nothing else goes too):
/// a note made from the text of another is a new note (VAULT-045), and tests of other features read what a
/// save added back off.
pub(crate) fn unstamped(text: &str) -> String {
    let n = markdown::front_matter_lines(text);
    if n == 0 {
        return text.to_string();
    }
    let is_stamp = |l: &str| l.split_once(':').is_some_and(|(k, _)| matches!(k.trim().to_lowercase().as_str(), "created" | "modified") && !k.starts_with(char::is_whitespace));
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let kept: Vec<&str> = lines[..n].iter().copied().enumerate().filter(|(i, l)| *i == 0 || *i == n - 1 || !is_stamp(l)).map(|(_, l)| l).collect();
    let rest: String = lines[n..].concat();
    if kept.len() == 2 {
        rest
    } else {
        kept.concat() + rest.as_str()
    }
}

/// Tests only: a note that was just made (VAULT-070) has one `created:` and one `modified:` line, both the
/// same full timestamp; this is the text without them, to be compared exactly.
#[cfg(test)]
pub(crate) fn without_new_dates(text: &str) -> String {
    let block = markdown::front_matter_lines(text);
    let dates = |key: &str| text.lines().take(block).filter_map(|l| l.strip_prefix(key)).collect::<Vec<_>>();
    let (created, modified) = (dates("created: "), dates("modified: "));
    assert!(created.len() == 1 && created == modified, "one created: and one modified: of the same moment: {text:?}");
    let shape: String = created[0].chars().map(|c| if c.is_ascii_digit() { '0' } else { c }).collect();
    assert!(matches!(shape.as_str(), "0000-00-00T00:00:00+00:00" | "0000-00-00T00:00:00-00:00"), "a full timestamp: {text:?}");
    unstamped(text)
}

#[cfg(test)]
mod writers_tests;

#[cfg(test)]
mod tests {
    use super::*;

    // spec: VAULT-045
    #[test]
    fn the_test_helper_takes_the_stamp_off_again() {
        let text = "---\ntitle: x\ncreated: a\nmodified: b\n---\nbody\n";
        assert_eq!(unstamped(text), "---\ntitle: x\n---\nbody\n");
        assert_eq!(unstamped(&stamp(n(), "body\n", None, NOW).unwrap()), "body\n");
        assert_eq!(unstamped("plain\n"), "plain\n");
    }

    // spec: VAULT-045
    #[test]
    fn vault_045_a_block_that_is_being_typed_is_saved_as_it_is_and_dated_when_closed() {
        let typed = [
            "---",
            "---\n",
            "---  \n",
            "---\r\n",
            "---\n\n",
            "---\nstat",
            "---\nstatus:",
            "---\nstatus: open\n",
            "---\r\nstatus: open\r\n",
            "---  \nstatus: open  \n",
            "---\n# mine\ndue date: today\nand more text\n",
            "---\ntitle: x\n...\nBody\n",
            "---\n...\n",
            "---\nstatus: open\n\nBody text of the note.\n",
        ];
        for text in typed {
            // neither a new file nor one that already holds these words gets a block in front
            for disk in [None, Some(text), Some("Body text of the note.\n")] {
                assert_eq!(stamp(n(), text, disk, NOW), None, "{text:?} over {disk:?}");
            }
        }
        let closed = stamp(n(), "---\nstatus: open\n---\nBody\n", Some("---\nstatus: open\n"), NOW).unwrap();
        let t = format_timestamp(NOW);
        assert_eq!(closed, format!("---\nstatus: open\ncreated: {t}\nmodified: {t}\n---\nBody\n"));
        // a first line that only starts with the three characters is text
        assert!(stamp(n(), "--- text\n", None, NOW).unwrap().ends_with("---\n--- text\n"));
    }

    // spec: VAULT-045
    #[test]
    fn vault_045_a_horizontal_rule_that_is_never_closed_is_dated_once_it_was_saved_so() {
        let t = format_timestamp(NOW);
        for text in ["---\n\nSome words.\n", "---\nSome words.\n", "---\n- an item\n", "---\r\n\r\nSome words.\r\n"] {
            // the save that may fall right after the `---` was typed above the words
            assert_eq!(stamp(n(), text, None, NOW), None, "{text:?}");
            assert_eq!(stamp(n(), text, Some("Some words.\n"), NOW), None, "{text:?}");
            let out = stamp(n(), &format!("{text}more\n"), Some(text), NOW).unwrap();
            assert!(out.contains(&format!("created: {t}")) && out.ends_with(&format!("{text}more\n")), "{out:?}");
        }
    }

    // spec: VAULT-045, EDIT-180
    #[test]
    fn vault_045_no_property_writer_puts_front_matter_in_front_of_a_block_being_typed() {
        for text in ["---", "---\nstatus: open\n", "---\r\ntitle: x\r\n...\r\n"] {
            assert_eq!(with_priority(text, Some(Priority::High)), text);
            assert_eq!(set_property(text, "type", "person"), text);
            assert_eq!(crate::board::blockers::add(text, "[[A]]", "a").unwrap_or_else(|| text.to_string()), text);
            assert!(!crate::properties::editable(text, "status"), "{text:?}");
        }
        // a horizontal rule is text: the block goes in front of it, the rule stays one
        assert_eq!(with_priority("---\n\nwords\n", Some(Priority::High)), "---\npriority: high\n---\n---\n\nwords\n");
    }

    // spec: VAULT-047
    #[test]
    fn a_priority_is_set_and_taken_out_in_the_front_matter_only() {
        let text = "---\ntitle: x\npriority: low\nstatus: doing\n---\nbody\n";
        assert_eq!(with_priority(text, Some(Priority::Highest)), "---\ntitle: x\npriority: highest\nstatus: doing\n---\nbody\n");
        assert_eq!(with_priority(text, None), "---\ntitle: x\nstatus: doing\n---\nbody\n");
        assert_eq!(with_priority("body\n", Some(Priority::Medium)), "---\npriority: medium\n---\nbody\n");
        assert_eq!(with_priority("body\n", None), "body\n");
        assert_eq!(with_priority("---\npriority:\n  - a\n  - b\nx: y\n---\npriority: in the body\n", None), "---\nx: y\n---\npriority: in the body\n");
        assert_eq!(Priority::ALL.map(Priority::name), ["highest", "high", "medium", "low", "lowest"]);
        // the body is the same, so a save does not move `modified:`
        let saved = stamp(n(), &with_priority(text, Some(Priority::High)), Some(text), NOW).unwrap_or_default();
        assert!(!saved.contains("modified:"), "{saved}");
    }

    const NOW: i64 = 1_795_000_000;
    /// the name of the note of the tests whose name says nothing
    fn n() -> &'static Path {
        Path::new("Note.md")
    }

    fn at(secs: i64) -> String {
        format_timestamp(secs)
    }

    // spec: VAULT-047
    #[test]
    fn the_five_levels_parse_in_any_case_and_are_ordered_by_importance() {
        for (word, p) in [("highest", Priority::Highest), ("High", Priority::High), (" MEDIUM ", Priority::Medium), ("low", Priority::Low), ("Lowest", Priority::Lowest)] {
            assert_eq!(Priority::parse(word), Some(p));
            assert_eq!(Priority::parse(p.name()), Some(p), "the name reads back");
        }
        assert!(Priority::Lowest < Priority::Low && Priority::Low < Priority::Medium && Priority::Medium < Priority::High && Priority::High < Priority::Highest);
        assert_eq!(Priority::parse("urgent"), None);
        assert_eq!(Priority::parse(""), None);
    }

    // spec: VAULT-047
    #[test]
    fn a_priority_is_read_from_the_front_matter_and_an_unknown_value_is_none() {
        assert_eq!(priority("---\npriority: high\n---\nbody"), Some(Priority::High));
        assert_eq!(priority("---\nPriority: \"Lowest\"\n---\n"), Some(Priority::Lowest));
        assert_eq!(priority("---\npriority: urgent\n---\n"), None);
        assert_eq!(priority("---\ntitle: x\n---\n"), None);
        assert_eq!(priority("priority: high\nno front matter"), None);
    }

    // spec: VAULT-045
    #[test]
    fn timestamps_round_trip_and_read_the_zones_of_iso_8601() {
        assert_eq!(parse_timestamp(&at(NOW)), Some(NOW));
        assert_eq!(parse_timestamp("2026-11-23T14:05:09Z"), Some(days_from_civil(2026, 11, 23) * 86_400 + 14 * 3600 + 5 * 60 + 9));
        let utc = days_from_civil(2026, 11, 23) * 86_400 + 13 * 3600;
        assert_eq!(parse_timestamp("2026-11-23T14:00:00+01:00"), Some(utc));
        assert_eq!(parse_timestamp("2026-11-23 14:00+0100"), Some(utc));
        assert_eq!(parse_timestamp("2026-11-23T14:00:00.250+01"), Some(utc));
        assert_eq!(parse_timestamp("2026-11-23T08:00:00-05:00"), Some(utc));
        assert_eq!(parse_timestamp("2026-11-23T14:00"), Some(local_to_utc(days_from_civil(2026, 11, 23), 14 * 3600)));
        assert_eq!(parse_timestamp("2026-11-23"), Some(local_to_utc(days_from_civil(2026, 11, 23), 0)));
        for bad in ["", "soon", "2026-13-01", "2026-02-30", "2026-11-23T25:00", "2026-11-23T14:00+9", "2026-11-23T14"] {
            assert_eq!(parse_timestamp(bad), None, "{bad}");
        }
        let shown = at(NOW);
        assert!(shown.len() == 25 && shown.as_bytes()[10] == b'T' && (shown.as_bytes()[19] == b'+' || shown.as_bytes()[19] == b'-'), "{shown}");
    }

    // spec: VAULT-045, VAULT-046
    #[test]
    fn readers_fall_back_to_the_name_prefix_and_the_file_time() {
        let with = format!("---\ncreated: {}\nmodified: {}\n---\n", at(NOW), at(NOW + 60));
        let rel = Path::new("261117_Plan.md");
        assert_eq!(created(rel, &with, Some(5)), Some(NOW));
        assert_eq!(modified(&with, Some(5)), Some(NOW + 60));
        let prefix = Some(local_to_utc(days_from_civil(2026, 11, 17), 0));
        assert_eq!(created(rel, "body", Some(5)), prefix, "the prefix before the file time");
        assert_eq!(created(Path::new("dir/Plan.md"), "body", Some(5)), Some(5), "no prefix: the file time");
        assert_eq!(created(Path::new("261399_Plan.md"), "body", Some(5)), Some(5), "an impossible date is no prefix");
        assert_eq!(created(Path::new("Plan.md"), "body", None), None);
        assert_eq!(created(rel, "---\ncreated: soon\n---\n", Some(5)), prefix, "an unreadable value falls back");
        assert_eq!(modified("body", Some(5)), Some(5));
        assert_eq!(modified("body", None), None);
    }

    // spec: LINK-031
    #[test]
    fn link_031_the_day_of_creation_is_the_date_as_written_never_the_file_time_or_a_zone_shift() {
        let day = |y, m, d| Some(days_from_civil(y, m, d));
        let plain = Path::new("Plan.md");
        let c = |v: &str| created_day(plain, &format!("---\ncreated: {v}\n---\nbody\n"));
        assert_eq!(c("2026-11-23"), day(2026, 11, 23));
        assert_eq!(c("2026-11-23T23:50:00-08:00"), day(2026, 11, 23), "the day as written, not as the zone of this computer has it");
        assert_eq!(c("2026-11-23 00:10:00+14:00"), day(2026, 11, 23));
        assert_eq!(c("2024-02-29"), day(2024, 2, 29), "a leap day");
        assert_eq!(c("2023-02-29"), None, "no such day");
        assert_eq!(c("0001-01-01"), None, "a placeholder is no date");
        assert_eq!(c("soon"), None);
        assert_eq!(created_day(plain, "body"), None, "no date: the file time is no date");
        assert_eq!(created_day(Path::new("261117_Plan.md"), "body"), day(2026, 11, 17), "the name prefix");
        assert_eq!(created_day(Path::new("261117_Plan.md"), "---\ncreated: 2025-01-02\n---\n"), day(2025, 1, 2), "created: first");
        assert_eq!(created_day(Path::new("261117_Plan.md"), "---\ncreated: soon\n---\n"), day(2026, 11, 17), "an unreadable value falls back");
    }

    // spec: LINK-056
    #[test]
    fn link_056_the_day_of_the_last_change_is_modified_as_written_then_updated_of_an_import_then_the_file_time() {
        let day = |y, m, d| Some(days_from_civil(y, m, d));
        let m = |v: &str| modified_day(&format!("---\nmodified: {v}\n---\nbody\n"), None);
        assert_eq!(m("2026-11-23T23:50:00-08:00"), day(2026, 11, 23), "the day as written");
        assert_eq!(m("2024-02-29"), day(2024, 2, 29));
        assert_eq!(m("2023-02-29"), None, "no such day");
        assert_eq!(m("0001-01-01"), None, "a placeholder is no date");
        let ticket = "---\ntype: zammad-ticket\nupdated: 2025-02-03T11:00:00Z\n---\n";
        assert_eq!(modified_day(ticket, None), day(2025, 2, 3), "an import: updated:");
        assert_eq!(modified_day("---\nupdated: 2025-02-03T11:00:00Z\n---\n", None), None, "a note without a type has no older key");
        let both = "---\ntype: zammad-ticket\nupdated: 2025-02-03\nmodified: 2025-03-04\n---\n";
        assert_eq!(modified_day(both, None), day(2025, 3, 4), "modified: first");
        let noon = local_to_utc(days_from_civil(2024, 6, 15), 12 * 3600);
        assert_eq!(modified_day("body", Some(noon)), day(2024, 6, 15), "the file time is the last resort");
        assert_eq!(modified_day("---\nmodified: soon\n---\n", Some(noon)), day(2024, 6, 15), "an unreadable value falls to the file time");
        assert_eq!(modified_day("body", None), None);
    }

    // spec: VAULT-045, VAULT-046
    #[test]
    fn the_first_save_of_a_note_writes_created_and_modified_at_the_top() {
        let out = stamp(n(), "# Plan\nbody\n", None, NOW).unwrap();
        let t = at(NOW);
        assert_eq!(out, format!("---\ncreated: {t}\nmodified: {t}\n---\n# Plan\nbody\n"));
        assert_eq!(body_of(&out), "# Plan\nbody\n", "the body is not touched");
        assert_eq!(stamp(n(), "", None, NOW), None, "a blank note stays blank");
        assert_eq!(stamp(n(), "  \n", None, NOW), None);
    }

    // spec: VAULT-045
    #[test]
    fn a_later_save_keeps_created_even_when_the_buffer_has_none_or_another() {
        let first = stamp(n(), "one\n", None, NOW).unwrap();
        let created_first = value(&first, "created").unwrap();
        // the buffer is still the text without the properties, the disk has them
        let second = stamp(n(), "one\ntwo\n", Some(&first), NOW + 500).unwrap();
        assert_eq!(value(&second, "created").unwrap(), created_first);
        // the buffer has another created: the disk's wins
        let edited = "---\ncreated: 2001-01-01T00:00:00Z\n---\none\ntwo\nthree\n";
        let third = stamp(n(), edited, Some(&second), NOW + 900).unwrap();
        assert_eq!(value(&third, "created").unwrap(), created_first, "never changed afterwards");
    }

    // spec: VAULT-046
    #[test]
    fn a_body_change_sets_modified_and_a_front_matter_change_does_not() {
        let first = stamp(n(), "one\n", None, NOW).unwrap();
        let t0 = value(&first, "modified").unwrap();
        // body change
        let body = stamp(n(), "one\ntwo\n", Some(&first), NOW + 3600).unwrap();
        assert_eq!(value(&body, "modified").unwrap(), at(NOW + 3600));
        assert_ne!(t0, at(NOW + 3600));
        // front matter only, the buffer already holds the properties: nothing to change
        let fm = format!("---\ncreated: {}\nmodified: {t0}\npriority: high\ndrop: done\n---\none\n", at(NOW));
        assert_eq!(stamp(n(), &fm, Some(&first), NOW + 7200), None);
        // front matter only, buffer without the properties: modified comes back from the disk
        let out = stamp(n(), "---\npriority: low\n---\none\n", Some(&first), NOW + 7200).unwrap();
        assert_eq!(value(&out, "modified").unwrap(), t0);
        assert_eq!(value(&out, "priority").unwrap(), "low");
        // no change at all: the disk text is what is written
        assert_eq!(stamp(n(), "one\n", Some(&first), NOW + 9000).as_deref(), Some(first.as_str()));
    }

    // spec: VAULT-045, VAULT-046
    #[test]
    fn existing_front_matter_keeps_its_lines_and_line_ends() {
        let t = at(NOW);
        let out = stamp(n(), "---\ntype: email\ntags: [a]\n---\n\nHello\n", None, NOW).unwrap();
        assert_eq!(out, format!("---\ntype: email\ntags: [a]\ncreated: {t}\nmodified: {t}\n---\n\nHello\n"));
        let out = stamp(n(), "---\r\ntitle: x\r\n---\r\nHello\r\n", None, NOW).unwrap();
        assert_eq!(out, format!("---\r\ntitle: x\r\ncreated: {t}\r\nmodified: {t}\r\n---\r\nHello\r\n"));
        let out = stamp(n(), "no fm\r\nline\r\n", None, NOW).unwrap();
        assert!(out.starts_with("---\r\ncreated: "), "{out:?}");
        // an old modified is replaced in its place
        let old = "---\nmodified: 2020-01-01T00:00:00Z\ntitle: x\ncreated: 2020-01-01T00:00:00Z\n---\nold\n";
        let out = stamp(n(), &old.replace("old", "new"), Some(old), NOW).unwrap();
        assert_eq!(out, format!("---\nmodified: {t}\ntitle: x\ncreated: 2020-01-01T00:00:00Z\n---\nnew\n"));
        // text under a `---` that nothing closes is no front matter (VAULT-045: once the file holds it so)
        let out = stamp(n(), "---\nnot closed\ntext\n", Some("---\nnot closed\ntext\n"), NOW).unwrap();
        assert!(out.ends_with("---\n---\nnot closed\ntext\n"), "{out:?}");
    }

    // spec: VAULT-067
    #[test]
    fn vault_067_one_rule_for_the_created_date_of_an_import_and_an_ordinary_note() {
        let t = |y, m, d, h: i64| local_to_utc(days_from_civil(y, m, d), h * 3600);
        let mail = "---\ntype: email\ndate: 2019-03-08 12:00\ncreated: 2026-12-01T10:00:00Z\n---\nbody\n";
        assert_eq!(known_created(Path::new("Mail.md"), mail), Some(t(2019, 3, 8, 12)), "an import: its date before created:");
        assert_eq!(created(Path::new("Mail.md"), mail, Some(5)), Some(t(2019, 3, 8, 12)));
        assert_eq!(created_day(Path::new("Mail.md"), mail), Some(days_from_civil(2019, 3, 8)), "the rings read the same key");
        let event = "---\ntype: event\nstart: 2021-06-02 09:30\n---\n";
        assert_eq!(known_created(Path::new("E.md"), event), Some(t(2021, 6, 2, 9) + 1800));
        let own = "---\ncreated: 2024-05-06\ndate: 2020-01-01\n---\n";
        assert_eq!(known_created(Path::new("Mine.md"), own), Some(t(2024, 5, 6, 0)), "a note without a type: created:, whatever date: says");
        let raw = "---\ntype: email\ndate: sometime last week\n---\n";
        assert_eq!(known_created(Path::new("260102_Odd.md"), raw), Some(t(2026, 1, 2, 0)), "a date that is no date falls to the name prefix");
        assert_eq!(known_created(Path::new("Odd.md"), raw), None);
        assert_eq!(created(Path::new("Odd.md"), raw, Some(7)), Some(7), "the file time only in created()");
    }

    // spec: VAULT-068
    #[test]
    fn vault_068_the_modified_date_knows_updated_of_an_import() {
        let ticket = "---\ntype: zammad-ticket\ncreated: 2025-01-02T10:00:00Z\nupdated: 2025-02-03T11:00:00.000Z\n---\n";
        let want = Some(days_from_civil(2025, 2, 3) * 86_400 + 11 * 3600);
        assert_eq!(known_modified(ticket), want);
        assert_eq!(modified(ticket, Some(5)), want);
        let both = "---\ntype: zammad-ticket\nupdated: 2025-02-03T11:00:00Z\nmodified: 2025-03-04T00:00:00Z\n---\n";
        assert_eq!(known_modified(both), Some(days_from_civil(2025, 3, 4) * 86_400), "modified: first");
        assert_eq!(known_modified("---\nupdated: 2025-02-03T11:00:00Z\n---\n"), None, "a note without a type has no older key");
        assert_eq!(modified("---\nupdated: 2025-02-03T11:00:00Z\n---\n", Some(5)), Some(5));
        assert_eq!(modified("body", None), None);
    }

    // spec: VAULT-067, VAULT-069
    #[test]
    fn vault_067_the_first_save_of_an_old_note_without_created_takes_its_best_known_date_not_now() {
        let at_day = |y, m, d| format_timestamp(local_to_utc(days_from_civil(y, m, d), 0));
        // a mail of 2019 edited for the first time today
        let mail = "---\ntype: email\ndate: 2019-03-08\n---\nHello\n";
        let out = stamp(Path::new("Mail.md"), &format!("{mail}An edit.\n"), Some(mail), NOW).unwrap();
        assert_eq!(value(&out, "created").unwrap(), at_day(2019, 3, 8), "{out}");
        assert_eq!(value(&out, "modified").unwrap(), at(NOW), "the edit is a change now");
        // the name prefix
        let out = stamp(Path::new("190308_Plan.md"), "body\nmore\n", Some("body\n"), NOW).unwrap();
        assert_eq!(value(&out, "created").unwrap(), at_day(2019, 3, 8));
        // the month folder of an add-on note
        let person = "---\ntype: person\nsource: zammad\n---\nAda\n";
        let rel = Path::new("Zammad").join("2019").join("03").join("Ada.md");
        let out = stamp(&rel, &format!("{person}Phone.\n"), Some(person), NOW).unwrap();
        assert_eq!(value(&out, "created").unwrap(), at_day(2019, 3, 1), "{out}");
        assert_eq!(known_created(&Path::new("Mine").join("2019").join("03").join("A.md"), "body"), None, "a note without a source: is no add-on note");
        assert_eq!(created_day(&rel, person), Some(days_from_civil(2019, 3, 1)), "the rings read the month too");
        assert_eq!(created_day(&Path::new("Zammad").join("2019").join("13").join("A.md"), person), None, "month 13 is no month folder");
        // nothing known: now
        let out = stamp(n(), "body\nmore\n", Some("body\n"), NOW).unwrap();
        assert_eq!(value(&out, "created").unwrap(), at(NOW));
        // a created: that is there stays
        let kept = "---\ntype: email\ndate: 2019-03-08\ncreated: 2020-01-01T00:00:00Z\n---\nHello\n";
        let out = stamp(Path::new("Mail.md"), &format!("{kept}x\n"), Some(kept), NOW).unwrap();
        assert_eq!(value(&out, "created").unwrap(), "2020-01-01T00:00:00Z");
    }

    // spec: VAULT-070, VAULT-069
    #[test]
    fn vault_070_a_new_note_takes_the_dates_of_its_source_else_the_time_it_is_made() {
        let at_day = |y, m, d| format_timestamp(local_to_utc(days_from_civil(y, m, d), 0));
        let ticket = "---\ntype: zammad-ticket\ncreated: 2025-01-02T10:00:00Z\nupdated: 2025-02-03T11:00:00Z\n---\nbody\n";
        let out = stamp(Path::new("T.md"), ticket, None, NOW).unwrap();
        assert_eq!(value(&out, "created").unwrap(), "2025-01-02T10:00:00Z");
        assert_eq!(value(&out, "modified").unwrap(), format_timestamp(days_from_civil(2025, 2, 3) * 86_400 + 11 * 3600));
        let mail = "---\ntype: email\ndate: 2019-03-08\n---\nHello\n";
        let out = stamp(Path::new("Mail.md"), mail, None, NOW).unwrap();
        assert_eq!(value(&out, "created").unwrap(), at_day(2019, 3, 8));
        assert_eq!(value(&out, "modified").unwrap(), at_day(2019, 3, 8), "no updated: in the source: its best known date");
        let out = stamp(Path::new("190308_Plan.md"), "body\n", None, NOW).unwrap();
        assert_eq!(value(&out, "modified").unwrap(), at_day(2019, 3, 8), "the name prefix");
        let out = stamp(n(), "body\n", None, NOW).unwrap();
        assert_eq!((value(&out, "created").unwrap(), value(&out, "modified").unwrap()), (at(NOW), at(NOW)));
        // an edit of an existing note is not the first make: its modified: is now
        let later = stamp(Path::new("T.md"), &format!("{out}more\n"), Some(&out), NOW + 60).unwrap();
        assert_eq!(value(&later, "modified").unwrap(), at(NOW + 60));
    }
}
