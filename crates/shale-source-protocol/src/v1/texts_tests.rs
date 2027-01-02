use crate::v1::*;
use crate::validate::ValidationError;
use serde_json::{json, Value};
use std::collections::BTreeMap;

fn key(name: &str, values: Vec<(&str, TextValue)>) -> Text {
    Text::Key { key: name.into(), values: values.into_iter().map(|(n, v)| (n.to_string(), v)).collect() }
}

fn round_trip(text: &Text, wire: Value) {
    assert_eq!(serde_json::to_value(text).unwrap(), wire);
    assert_eq!(&serde_json::from_value::<Text>(wire).unwrap(), text);
}

fn refused(text: &Text, field: &str) {
    let e: ValidationError = check_text_of("t", text, 20).unwrap_err();
    assert!(e.field.contains(field), "{e}");
}

fn value(v: TextValue) -> Text {
    key("k", vec![("v", v)])
}

#[test]
fn ext_577_the_four_kinds_of_text_round_trip() {
    round_trip(&Text::from("Lists"), json!("Lists"));
    round_trip(&key("list-empty", vec![]), json!({"key": "list-empty"}));
    round_trip(&key("added", vec![("who", TextValue::Content("Anna".into()))]), json!({"key": "added", "values": {"who": {"content": "Anna"}}}));
    round_trip(&Text::Common { common: "save".into(), en: "Save".into() }, json!({"common": "save", "en": "Save"}));
    round_trip(&Text::Content("Milk".into()), json!({"content": "Milk"}));
    for bad in [json!(1), json!(null), json!({}), json!({"key": "a", "content": "b"}), json!({"common": "save"}), json!({"key": 1})] {
        assert!(serde_json::from_value::<Text>(bad.clone()).is_err(), "{bad}");
    }
    let e = serde_json::from_value::<Text>(json!({"key": "a", "values": {"v": {"count": "hidden-word"}}})).unwrap_err();
    assert!(!e.to_string().contains("hidden-word"), "{e}");
}

#[test]
fn ext_580_every_sort_round_trips_and_an_unknown_one_keeps_its_name_only() {
    let all = [
        (TextValue::Count(7), json!({"count": 7})),
        (TextValue::Number("-0.5".into()), json!({"number": "-0.5"})),
        (TextValue::Amount { number: "0.5".into(), unit: Some(Unit::L) }, json!({"amount": {"number": "0.5", "unit": "l"}})),
        (TextValue::Amount { number: "2".into(), unit: None }, json!({"amount": {"number": "2"}})),
        (TextValue::Money { number: "42.80".into(), currency: "EUR".into() }, json!({"money": {"number": "42.80", "currency": "EUR"}})),
        (TextValue::Day("2026-12-29".into()), json!({"day": "2026-12-29"})),
        (TextValue::Time("2026-12-29T10:00:00Z".into()), json!({"time": "2026-12-29T10:00:00Z"})),
        (TextValue::Minutes(90), json!({"minutes": 90})),
        (TextValue::Bytes(1024), json!({"bytes": 1024})),
        (TextValue::Content("Milk".into()), json!({"content": "Milk"})),
        (TextValue::Choice("one".into()), json!({"choice": "one"})),
    ];
    for (v, wire) in all {
        check_text_of("t", &value(v.clone()), 20).unwrap();
        assert_eq!(serde_json::to_value(&v).unwrap(), wire);
        assert_eq!(serde_json::from_value::<TextValue>(wire).unwrap(), v);
    }
    let unknown: TextValue = serde_json::from_value(json!({"weekday": "hidden-word"})).unwrap();
    assert_eq!(unknown, TextValue::Unknown("weekday".into()));
    assert_eq!(serde_json::from_value::<Unit>(json!("bottle")).unwrap(), Unit::Other("bottle".into()));
    for bad in [json!(7), json!("7"), json!({}), json!({"count": 1, "bytes": 1}), json!({"count": -1})] {
        assert!(serde_json::from_value::<TextValue>(bad.clone()).is_err(), "{bad}");
    }
}

#[test]
fn ext_579_the_limits_of_a_text_hold_just_at_and_just_over() {
    let name = |n: usize| "a".repeat(n);
    check_text_of("t", &key(&name(MAX_TEXT_NAME), vec![(&name(MAX_TEXT_NAME), TextValue::Count(1))]), 20).unwrap();
    refused(&key(&name(MAX_TEXT_NAME + 1), vec![]), "t.key");
    refused(&key("k", vec![(&name(MAX_TEXT_NAME + 1), TextValue::Count(1))]), "t.values");
    for bad in ["", "1a", "-a", "A", "a_b", "a b"] {
        refused(&key(bad, vec![]), "t.key");
    }
    let many = |n: usize| Text::Key { key: "k".into(), values: (0..n).map(|i| (format!("v{i}"), TextValue::Count(1))).collect::<BTreeMap<_, _>>() };
    check_text_of("t", &many(MAX_TEXT_VALUES), 20).unwrap();
    refused(&many(MAX_TEXT_VALUES + 1), "t.values");
    check_text_of("t", &value(TextValue::Content("é".repeat(MAX_CONTENT_VALUE))), 20).unwrap();
    refused(&value(TextValue::Content("é".repeat(MAX_CONTENT_VALUE + 1))), "t.values");
    for text in [Text::Plain("é".repeat(20)), Text::Content("é".repeat(20)), Text::Common { common: "save".into(), en: "é".repeat(20) }] {
        check_text_of("t", &text, 20).unwrap();
    }
    refused(&Text::Plain("é".repeat(21)), "t");
    refused(&Text::Content("é".repeat(21)), "t");
    refused(&Text::Common { common: "save".into(), en: "é".repeat(21) }, "t.en");
    for bad in
        [TextValue::Number("1,5".into()), TextValue::Number("1.".into()), TextValue::Money { number: "1".into(), currency: "eur".into() }, TextValue::Day("29.12.2026".into()), TextValue::Time(String::new()), TextValue::Time("today".into())]
    {
        refused(&value(bad), "t.values");
    }
}

#[test]
fn ext_582_the_common_words_are_a_fixed_set() {
    assert_eq!(COMMON_WORDS.len(), 31);
    let mut ids: Vec<&str> = COMMON_WORDS.iter().map(|w| w.id).collect();
    for w in COMMON_WORDS {
        assert_eq!(w.id, w.en.to_ascii_lowercase().replace(' ', "-"));
        assert!(!w.de.is_empty());
    }
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), 31);
    assert_eq!(common_word("save").map(|w| w.de), Some("Speichern"));
    assert!(common_word("fly").is_none());
    assert_eq!(feature::TEXTS, "texts");
}

#[test]
fn ext_581_the_keys_of_a_manifest_are_found_and_replaced_only_in_places_of_texts() {
    let manifest = json!({
        "name": {"key": "title"},
        "actions": [{"id": "a", "label": {"key": "check"}}],
        "settings_schema": {"properties": {"name": {"type": "string", "title": {"key": "title"}}}},
        "account_schema": {"fields": [{"row_action": {"label": {"key": "preview"}, "params": {"key": "search"}}}]}
    });
    assert_eq!(manifest_keys(&manifest), ["check", "preview", "title"]);
    let done = with_manifest_texts(manifest.clone(), &|k| Some(format!("<{k}>"))).unwrap();
    assert_eq!(done["name"], json!("<title>"));
    assert_eq!(done["actions"][0]["label"], json!("<check>"));
    assert_eq!(done["account_schema"]["fields"][0]["row_action"]["params"], json!({"key": "search"}));
    assert!(manifest_keys(&done).is_empty());
    let missing = with_manifest_texts(manifest, &|k| (k == "title").then(|| "T".to_string())).unwrap_err();
    assert_eq!(missing, ["check", "preview"]);
}

#[test]
fn ext_581_the_languages_of_a_manifest_include_english() {
    let manifest = |languages: Value| serde_json::from_value::<Manifest>(json!({"id": "demo", "version": "1", "protocol": {"min": "1.0", "max": "1.0"}, "languages": languages})).unwrap();
    use crate::validate::Validate;
    manifest(json!([])).validate().unwrap();
    manifest(json!(["en", "de", "pt-BR"])).validate().unwrap();
    for bad in [json!(["de"]), json!(["en", "en"]), json!(["en", "../x"]), json!(["en", "d"])] {
        assert_eq!(manifest(bad.clone()).validate().unwrap_err().field, "manifest.languages", "{bad}");
    }
}
