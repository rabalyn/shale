//! The types of properties and the writer of one property (EDIT-178, EDIT-179, EDIT-183).

use super::types::{fits, infer, is_date, is_datetime, is_number, Declared, PropType};
use super::write::{scalar, write, Value};
use crate::markdown;
use proptest::prelude::*;

fn v(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

// spec: EDIT-178
#[test]
fn edit_178_the_type_follows_the_value_when_nothing_is_declared() {
    for (values, plain, want) in [
        (&["true"][..], true, PropType::Checkbox),
        (&["false"], true, PropType::Checkbox),
        (&["12"], true, PropType::Number),
        (&["-3.5"], true, PropType::Number),
        (&["2026-11-12"], true, PropType::Date),
        (&["2026-11-12T14:30"], true, PropType::DateTime),
        (&["2026-11-12 14:30:05+01:00"], true, PropType::DateTime),
        (&["hello"], true, PropType::Text),
        (&["007"], true, PropType::Text),
        (&["2026-13-01"], true, PropType::Text),
        (&["2026-02-30"], true, PropType::Text),
        (&["True"], true, PropType::Text),
        (&["a", "b"], false, PropType::List),
        (&["12"], false, PropType::List),
        (&[], true, PropType::Text),
    ] {
        assert_eq!(infer("k", &v(values), plain), want, "{values:?} {plain}");
    }
    for key in ["tags", "Aliases", "cssclasses"] {
        assert_eq!(infer(key, &v(&["x"]), true), PropType::List, "{key} is always a list");
    }
    assert!(is_date("2024-02-29") && !is_date("2023-02-29") && !is_date("2026-1-1") && !is_date("26-01-01"));
    assert!(is_datetime("2026-11-12T00:00") && is_datetime("2026-11-12T23:59:59.5Z") && !is_datetime("2026-11-12T24:00") && !is_datetime("2026-11-12") && !is_datetime("2026-11-12T10:00+1"));
    assert!(is_number("0") && is_number("0.5") && !is_number("00") && !is_number("1.") && !is_number("-") && !is_number("+1") && !is_number("1e5"));
}

// spec: EDIT-178
#[test]
fn edit_178_a_value_that_does_not_fit_its_declared_type_is_text() {
    let d = Declared::from_obsidian(r#"{"types": {"due": "date", "Done": "checkbox", "n": "number", "when": "datetime", "who": "multitext", "t": "text"}}"#);
    assert_eq!(d.type_of("due", &v(&["2026-11-12"]), true), PropType::Date);
    assert_eq!(d.type_of("due", &v(&["soon"]), true), PropType::Text, "does not fit: text");
    assert_eq!(d.type_of("DONE", &v(&["true"]), true), PropType::Checkbox, "names are compared in lower case");
    assert_eq!(d.type_of("n", &v(&["x"]), true), PropType::Text);
    assert_eq!(d.type_of("n", &[], true), PropType::Number, "no value fits every type");
    assert_eq!(d.type_of("who", &v(&["a"]), true), PropType::List, "one item is a list when the name says so");
    assert_eq!(d.type_of("t", &v(&["12"]), true), PropType::Text, "declared text stays text, 12 or not");
    assert_eq!(d.type_of("other", &v(&["12"]), true), PropType::Number, "undeclared: inferred");
    assert!(fits(PropType::List, &v(&["a", "b"]), false) && !fits(PropType::Number, &v(&["1", "2"]), false));
}

// spec: EDIT-183
#[test]
fn edit_183_types_json_is_read() {
    let d = Declared::from_obsidian(r#"{"types": {"due": "date", "a": "aliases", "x": "bogus", "": "text", "n": 5}, "other": 1}"#);
    assert_eq!((d.get("due"), d.get("a"), d.get("x"), d.get("n")), (Some(PropType::Date), Some(PropType::List), None, None));
    for bad in ["", "not json", "[]", r#"{"types": 5}"#, "{"] {
        assert_eq!(Declared::from_obsidian(bad), Declared::default(), "{bad}");
    }
    assert_eq!(Declared::from_obsidian(&format!("{{\"types\": {{\"a\": \"date\"}}, \"pad\": \"{}\"}}", "x".repeat(super::types::MAX_TYPES_BYTES))), Declared::default(), "a huge file declares nothing");
}

const NOTE: &str = "---\ntitle: Plan\nDue: 2026-11-12 # soon\ntags: [a, b]\nlist:\n  - one\n  - two\n# a comment\ndone: false\n---\nBody\n";

fn text(s: &str) -> Value {
    Value::Text(s.to_string())
}

fn raw(s: &str) -> Value {
    Value::Raw(s.to_string())
}

// spec: EDIT-179
#[test]
fn edit_179_a_write_changes_only_the_lines_of_its_key() {
    // a scalar keeps the spelling of its key and its comment; nothing else moves
    assert_eq!(write(NOTE, "due", &raw("2026-12-01")), NOTE.replace("2026-11-12 # soon", "2026-12-01 # soon"));
    assert_eq!(write(NOTE, "done", &raw("true")), NOTE.replace("done: false", "done: true"));
    assert_eq!(write(NOTE, "title", &text("Plan: v2")), NOTE.replace("title: Plan", "title: \"Plan: v2\""));
    // the lines under the key belong to it: a block list is replaced with its key
    assert_eq!(write(NOTE, "list", &text("x")), NOTE.replace("list:\n  - one\n  - two\n", "list: x\n"));
    assert_eq!(write(NOTE, "tags", &raw("[a, b, c]")), NOTE.replace("[a, b]", "[a, b, c]"));
    // a value that did not change writes nothing; a key that is not there is added before the closing line
    assert_eq!(write(NOTE, "done", &raw("false")), NOTE);
    assert_eq!(write(NOTE, "Title", &text("Plan")), NOTE);
    assert_eq!(write(NOTE, "n", &raw("3")), NOTE.replace("done: false\n", "done: false\nn: 3\n"));
    // a note with no front matter gets one
    assert_eq!(write("Body\n", "done", &raw("true")), "---\ndone: true\n---\nBody\n");
    assert_eq!(write("", "k", &text("v")), "---\nk: v\n---\n");
}

// spec: EDIT-179
#[test]
fn edit_179_line_ends_are_the_notes_and_the_body_is_never_read() {
    let crlf = NOTE.replace('\n', "\r\n");
    assert_eq!(write(&crlf, "done", &raw("true")), crlf.replace("done: false", "done: true"));
    assert_eq!(write(&crlf, "n", &raw("3")), crlf.replace("done: false\r\n", "done: false\r\nn: 3\r\n"));
    assert_eq!(write("Body\r\n", "k", &text("v")), "---\r\nk: v\r\n---\r\nBody\r\n");
    // a key in the body is no property
    let body = "---\na: 1\n---\ndone: false\n";
    assert_eq!(write(body, "done", &raw("true")), "---\na: 1\ndone: true\n---\ndone: false\n");
    // an unclosed front matter is none
    assert_eq!(write("---\na: 1\n", "a", &raw("2")), "---\na: 2\n---\n---\na: 1\n");
}

// spec: EDIT-179
#[test]
fn edit_179_text_is_quoted_only_where_yaml_needs_it_and_reads_back() {
    for plain in ["hello world", "a-b", "x@y.z", "100%", "2026/11/12", "ü", "say \"hi\"", "back\\slash"] {
        assert_eq!(scalar(plain), plain, "{plain}");
        let note = format!("---\nk: {plain}\n---\n");
        assert_eq!(markdown::front_matter_values(&note), vec![("k".to_string(), vec![plain.to_string()])], "{plain}");
    }
    for quoted in ["", " x", "x ", "a: b", "a #b", "[x]", "- x", "#x", "true", "No", "null", "12", "2026-11-12", "2026-11-12T10:00", "line\nbreak", "\"hi\" said", "x:", "\u{1}"] {
        let s = scalar(quoted);
        assert!(s.starts_with('"') && s.ends_with('"'), "{quoted:?} -> {s}");
        let note = format!("---\nk: {s}\n---\n");
        assert_eq!(markdown::front_matter_values(&note), vec![("k".to_string(), vec![quoted.to_string()])], "{quoted:?}");
    }
}

const KEYS: [&str; 5] = ["alpha", "Beta", "gamma", "tags", "delta"];

fn front() -> impl Strategy<Value = String> {
    let pool: Vec<String> = ["alpha: one", "Beta: \"two: 2\"", "gamma:\n  - x\n  - y", "tags: [a, \"b, c\"]", "delta: 2026-11-12", "# a comment", "", "other: [1, 2]"].iter().map(|s| s.to_string()).collect();
    proptest::sample::subsequence(pool, 0..=8).prop_map(|ls| {
        let mut s = String::from("---\n");
        for l in ls {
            s.push_str(&l);
            s.push('\n');
        }
        s.push_str("---\nBody: text\n");
        s
    })
}

/// The lines of a front matter without the lines of the block of `key`.
fn without_block(text: &str, key: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut skipping = false;
    for (i, l) in text.lines().enumerate() {
        let is_key = i > 0 && !l.starts_with([' ', '\t']) && l.split_once(':').is_some_and(|(k, _)| k.trim().eq_ignore_ascii_case(key));
        if is_key {
            skipping = true;
            continue;
        }
        if skipping && (l.starts_with([' ', '\t', '-']) && l != "---") {
            continue;
        }
        skipping = false;
        out.push(l.to_string());
    }
    out
}

proptest! {
    // spec: EDIT-179
    #[test]
    fn edit_179_property_test_changing_one_key_leaves_every_other_line_as_it_was(front in front(), key in 0usize..5, value in ".{0,20}") {
        let key = KEYS[key];
        let after = write(&front, key, &Value::Text(value.clone()));
        // every line that is not the key's own is the same, in the same order (a new key is added before the closing line)
        prop_assert_eq!(without_block(&front, key), without_block(&after, key), "{:?} -> {:?}", front, after);
        // and the key reads back as what was written
        let read = markdown::front_matter_values(&after).into_iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v);
        prop_assert_eq!(read, Some(vec![value.clone()]), "{:?}", after);
        // writing it again changes nothing
        prop_assert_eq!(write(&after, key, &Value::Text(value)), after);
    }
}
