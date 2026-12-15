// spec: FRG-015
//! The tests of the check of a forge's answer (FRG-015).

use super::*;
use serde_json::json;

#[test]
fn frg_015_json_nested_too_deep_or_over_512_kib_is_an_error_for_the_request() {
    let ok = "[".repeat(MAX_DEPTH) + &"]".repeat(MAX_DEPTH);
    assert!(json(ok.as_bytes()).is_ok(), "the deepest allowed");
    let deep = "[".repeat(MAX_DEPTH + 1) + &"]".repeat(MAX_DEPTH + 1);
    assert_eq!(json(deep.as_bytes()), Err(ForgeError::Parse("the JSON is nested too deep".into())));
    // brackets inside a string do not count, and an escaped quote does not end the string
    let text = json!({"title": "[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[ \" [[[["});
    assert_eq!(json(text.to_string().as_bytes()).unwrap(), text);
    let big = format!("[\"{}\"]", "x".repeat(MAX_BODY));
    assert_eq!(json(big.as_bytes()), Err(ForgeError::TooLarge));
    assert!(json(b"not json").is_err());
}

#[test]
fn frg_015_a_missing_or_mistyped_field_is_read_as_empty_and_the_words_of_an_error_are_cleaned() {
    let v = json!({"a": "text", "n": 7, "wrong": [1], "big": 99999999999u64});
    assert_eq!((text(&v, "a"), text(&v, "wrong"), text(&v, "missing")), ("text", "", ""));
    assert_eq!((count(&v, "n"), count(&v, "a"), count(&v, "missing"), count(&v, "big")), (7, 0, 0, u32::MAX));
    assert_eq!(words(r#"{"message": "Bad\u202e credentials\u0007"}"#.as_bytes()), "Bad credentials");
    assert_eq!(words(br#"{"error": "plain"}"#), "plain");
    assert_eq!(words(b"<html>").as_str(), "");
    assert_eq!(words(json!({"message": "x".repeat(900)}).to_string().as_bytes()).chars().count(), 300);
}
