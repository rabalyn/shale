//! Spaces and the formatter (LANG-011, LANG-018 to LANG-020, LANG-022 to LANG-028). The offset of a time zone is always
//! passed in, so no test depends on the zone of the machine.
#![cfg(test)]

use super::*;

/// A space `name` of files given as (tag, text).
fn with_space(i18n: &mut I18n, name: &str, files: &[(&str, &str)]) -> Vec<Failed> {
    let files: Vec<(String, Vec<u8>)> = files.iter().map(|(tag, text)| (tag.to_string(), text.as_bytes().to_vec())).collect();
    i18n.set_space(name, &files).unwrap()
}

fn in_language(tag: &str) -> I18n {
    let mut i18n = I18n::embedded();
    i18n.select(tag);
    i18n
}

/// The text `v = { $x }` of a space with `value` as `x`.
fn written(tag: &str, value: Value) -> String {
    let mut i18n = in_language(tag);
    with_space(&mut i18n, "s", &[("en", "v = { $x }")]);
    i18n.tr_space("s", "v", &[("x".to_string(), value)])
}

#[test]
fn lang_011_month_and_weekday_names_and_the_patterns_come_from_the_language_file() {
    let (en, de) = (in_language("en"), in_language("de"));
    assert_eq!(en.day("2026-12-29"), "Tuesday, 29 December 2026");
    assert_eq!(de.day("2026-12-29"), "Dienstag, 29. Dezember 2026");
    assert_eq!(en.moment_at("2026-12-29T13:05:00Z", |_| 3600), "Tue, 29 Dec 2026, 14:05");
    assert_eq!(de.moment_at("2026-12-29T13:05:00Z", |_| 3600), "Di., 29. Dez. 2026, 14:05");
    assert_eq!((en.decimal("1234567.25"), de.decimal("1234567.25")), ("1,234,567.25".to_string(), "1.234.567,25".to_string()));
    // every month and weekday has a name of its own
    for tag in ["en", "de"] {
        let i18n = in_language(tag);
        let days: std::collections::BTreeSet<String> = (1..=12).map(|m| i18n.day(&format!("2026-{m:02}-01"))).chain((1..=7).map(|d| i18n.day(&format!("2027-02-0{d}")))).collect();
        assert_eq!(days.len(), 19, "{tag}: {days:?}");
    }
}

#[test]
fn lang_023_each_sort_is_written_by_the_core() {
    let text = |value: &str| Value::Content(value.to_string());
    for (value, en, de) in [
        (Value::Count(12345), "12345", "12345"),
        (Value::Number("-0.50".into()), "-0.50", "-0,50"),
        (Value::Day("2027-01-01".into()), "Friday, 1 January 2027", "Freitag, 1. Januar 2027"),
        (Value::Day("2027-13-01".into()), "2027-13-01", "2027-13-01"),
        (Value::Minutes(25), "25 min", "25 min"),
        (Value::Minutes(90), "1 h 30 min", "1 h 30 min"),
        (Value::Minutes(120), "2 h", "2 h"),
        (Value::Bytes(12), "12 B", "12 B"),
        (Value::Bytes(1536), "1.5 KB", "1,5 KB"),
        (Value::Unknown, "Unknown", "Unbekannt"),
        (text("Milk"), "Milk", "Milk"),
    ] {
        // a count is the number itself in `$x`; the written form is `$x-shown`
        assert_eq!(written("en", value.clone()), en, "{value:?}");
        assert_eq!(written("de", value.clone()), de, "{value:?}");
    }
}

#[test]
fn lang_023_a_moment_is_shown_in_the_zone_given_and_a_day_is_never_moved() {
    let en = in_language("en");
    assert_eq!(en.moment_at("2026-12-31T23:30:00Z", |_| 3600), "Fri, 1 Jan 2027, 00:30");
    assert_eq!(en.moment_at("2026-12-29T14:05:09.123+01:00", |_| 0), "Tue, 29 Dec 2026, 13:05");
    assert_eq!(en.moment_at("2026-12-29T08:05:00-05:00", |_| -3600), "Tue, 29 Dec 2026, 12:05");
    for not_a_moment in ["", "2026-12-29", "2026-12-29T25:00:00Z", "2026-12-29T10:00:00", "2026-12-29T10:00:00+0100"] {
        assert_eq!(en.moment_at(not_a_moment, |_| 0), not_a_moment);
    }
}

#[test]
fn lang_023_a_choice_picks_a_branch() {
    let mut i18n = in_language("en");
    with_space(&mut i18n, "s", &[("en", "v = { $kind ->\n    [list] A list\n   *[other] Something\n}")]);
    assert_eq!(i18n.tr_space("s", "v", &[("kind".to_string(), Value::Choice("list".into()))]), "A list");
    assert_eq!(i18n.tr_space("s", "v", &[("kind".to_string(), Value::Choice("cake".into()))]), "Something");
}

#[test]
fn lang_024_an_amount_has_the_separators_of_the_language_and_is_never_rounded() {
    let (en, de) = (in_language("en"), in_language("de"));
    for (number, unit, english, german) in [
        ("1234.5678", Unit::G, "1,234.5678 g", "1.234,5678 g"),
        ("0.250", Unit::Kg, "0.250 kg", "0,250 kg"),
        ("2", Unit::Piece, "2x", "2x"),
        ("3", Unit::None, "3", "3"),
        ("5", Unit::Mg, "5 mg", "5 mg"),
        ("250", Unit::Ml, "250 ml", "250 ml"),
        ("1.5", Unit::L, "1.5 l", "1,5 l"),
    ] {
        assert_eq!(en.amount(number, unit), english);
        assert_eq!(de.amount(number, unit), german);
    }
    for no_number in ["a few", "1,5", "1.", ".5", "1e3", "", "-"] {
        assert_eq!(en.decimal(no_number), no_number, "kept as it is");
    }
    assert_eq!(written("de", Value::Amount { number: "1.5".into(), unit: Unit::L }), "1,5 l");
}

#[test]
fn lang_025_money_takes_sign_position_and_separators_from_the_language() {
    let (en, de) = (in_language("en"), in_language("de"));
    for (number, currency, english, german) in [
        ("3.5", "EUR", "€3.50", "3,50 €"),
        ("2.675", "EUR", "€2.68", "2,68 €"),
        ("99.999", "USD", "$100.00", "100,00 $"),
        ("-2.005", "GBP", "-£2.01", "-2,01 £"),
        ("-0.004", "EUR", "€0.00", "0,00 €"),
        ("1234.5", "JPY", "¥1,235", "1.235 ¥"),
        ("3.5", "CHF", "CHF 3.50", "3,50 CHF"),
        ("1.2345", "KWD", "KWD 1.235", "1,235 KWD"),
    ] {
        assert_eq!(en.money(number, currency), english);
        assert_eq!(de.money(number, currency), german);
    }
    assert_eq!(en.money("free", "EUR"), "free");
}

#[test]
fn lang_026_content_is_a_value_and_is_cleaned_and_cut() {
    let hostile = "{ -brand } { $x }\nsecond\u{202e} line\u{200b}";
    assert_eq!(written("en", Value::Content(hostile.into())), "{ -brand } { $x } second line");
    let long = "ä".repeat(500);
    let cut = written("en", Value::Content(long));
    assert_eq!(cut.chars().count(), spaces::MAX_CONTENT_CHARS);
    assert!(cut.ends_with('…'));
    let exact = "a".repeat(spaces::MAX_CONTENT_CHARS);
    assert_eq!(written("en", Value::Content(exact.clone())), exact);
}

#[test]
fn lang_027_each_count_of_a_message_picks_its_own_plural_form() {
    let en = "v = from { $recipes ->\n    [one] { $recipes-shown } recipe\n   *[other] { $recipes-shown } recipes\n} and { $lists ->\n    [one] { $lists-shown } list\n   *[other] { $lists-shown } lists\n}";
    let mut i18n = in_language("en");
    with_space(&mut i18n, "s", &[("en", en)]);
    let values = |r, l| [("recipes".to_string(), Value::Count(r)), ("lists".to_string(), Value::Count(l))];
    assert_eq!(i18n.tr_space("s", "v", &values(7, 1)), "from 7 recipes and 1 list");
    assert_eq!(i18n.tr_space("s", "v", &values(1, 1234)), "from 1 recipe and 1,234 lists");
}

#[test]
fn lang_018_a_space_sees_only_its_own_files() {
    let mut i18n = in_language("en");
    with_space(&mut i18n, "one", &[("en", "palette-title = Mine\nsecret = Kept\nsteal = { palette-hint }\nother = { secret-of-two }")]);
    with_space(&mut i18n, "two", &[("en", "palette-title = Theirs\nsecret-of-two = Hidden")]);
    assert_eq!(i18n.tr_space("one", "palette-title", &[]), "Mine");
    assert_eq!(i18n.tr_space("two", "palette-title", &[]), "Theirs");
    assert_eq!(i18n.tr("palette-title"), "Command palette", "Shale's own text is not hidden");
    for key in ["steal", "other", "palette-hint", "secret-of-two"] {
        assert_eq!(i18n.tr_space("one", key, &[]), "Text missing", "{key}");
    }
    i18n.drop_space("one");
    assert_eq!(i18n.tr_space("one", "palette-title", &[]), "Text missing");
    assert_eq!(i18n.tr_space("two", "palette-title", &[]), "Theirs");
}

#[test]
fn lang_019_a_broken_file_is_named_and_without_english_there_is_no_space() {
    let mut i18n = in_language("de");
    let files = [("en".to_string(), b"v = Yes".to_vec()), ("de".to_string(), vec![0xff, 0xfe])];
    let failed = i18n.set_space("s", &files).unwrap();
    assert_eq!(failed.iter().map(|f| f.file.as_str()).collect::<Vec<_>>(), ["de.ftl"]);
    assert_eq!(i18n.tr_space("s", "v", &[]), "Yes", "without its German file it speaks English");
    let big = vec![b'a'; load::MAX_I18N_FILE_BYTES as usize + 1];
    let refused = i18n.set_space("s", &[("en".to_string(), big)]).unwrap_err();
    assert_eq!(refused.file, "en.ftl");
    assert_eq!(i18n.tr_space("s", "v", &[]), "Text fehlt", "the space of before is gone");
    let none = i18n.set_space("s", &[("de".to_string(), b"v = Ja".to_vec())]).unwrap_err();
    assert_eq!((none.file.as_str(), none.reason.as_str()), ("en.ftl", "there is no English file"));
}

#[test]
fn lang_020_a_text_falls_back_to_the_base_language_then_english_then_the_cores_words() {
    let mut i18n = in_language("de-AT");
    with_space(&mut i18n, "s", &[("en", "a = A\nb = B\nc = C\nd = { $x }"), ("de", "a = A de\nb = B de\nd = kaputt { $y }"), ("de-at", "a = A at")]);
    for (key, text) in [("a", "A at"), ("b", "B de"), ("c", "C"), ("e", "Text fehlt")] {
        assert_eq!(i18n.tr_space("s", key, &[]), text);
    }
    assert_eq!(i18n.tr_space("s", "d", &[("x".to_string(), Value::Number("1".into()))]), "1", "a message that cannot be filled falls back too");
    assert_eq!(i18n.tr_space("nobody", "a", &[]), "Text fehlt");
}

#[test]
fn lang_022_a_language_shale_does_not_have_is_not_spoken() {
    let mut i18n = in_language("fr");
    with_space(&mut i18n, "s", &[("en", "v = Yes"), ("fr", "v = Oui")]);
    assert_eq!(i18n.tr_space("s", "v", &[]), "Yes");
    i18n.add_file("fr", b"language-name = Fran\xc3\xa7ais").unwrap();
    i18n.select("en");
    i18n.select("fr");
    assert_eq!(i18n.tr_space("s", "v", &[]), "Oui");
}

#[test]
fn lang_028_a_change_of_the_language_reaches_the_spaces_at_once() {
    assert_eq!(set_space("s", &[("en".to_string(), b"v = Yes".to_vec()), ("de".to_string(), b"v = Ja".to_vec())]), Ok(vec![]));
    assert_eq!(tr_space("s", "v", &[]), "Yes");
    select("de");
    assert_eq!(tr_space("s", "v", &[]), "Ja");
    assert_eq!((decimal("1.5"), amount("2", Unit::Piece)), ("1,5".into(), "2x".into()));
    assert!(moment("2027-01-01T12:00:00Z").contains("2027"), "the zone of the machine moves only the time of day");
    select("en");
    assert_eq!(tr_space("s", "v", &[]), "Yes");
    drop_space("s");
    assert_eq!(tr_space("s", "v", &[]), "Text missing");
}

// spec: LANG-023
#[test]
fn lang_023_a_day_or_moment_that_is_none_stays_the_text_it_was() {
    let (day, moment) = ("2026-99-99", "2026-99-99T99:99:99Z");
    for tag in ["en", "de"] {
        let i18n = in_language(tag);
        assert_eq!((i18n.day(day).as_str(), i18n.moment_at(moment, |_| 0).as_str()), (day, moment));
        assert_eq!(written(tag, Value::Day(day.into())), day);
        assert_eq!(written(tag, Value::Time(moment.into())), moment);
    }
}
