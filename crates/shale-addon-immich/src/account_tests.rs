use super::*;
use crate::fake_server::{account, record, URL};
use serde_json::json;

// spec: IMM-002
#[test]
fn imm_002_an_address_may_have_a_path_and_loses_what_does_not_belong_to_it() {
    for (typed, api) in [
        ("https://photos.example", "https://photos.example/api/server/version"),
        (" HTTPS://Photos.Example:443/immich/?a=1#x ", "https://photos.example/immich/api/server/version"),
        ("https://photos.example:8443//a/b/", "https://photos.example:8443/a/b/api/server/version"),
        ("http://localhost:2283", "http://localhost:2283/api/server/version"),
        ("http://[::1]:2283", "http://[::1]:2283/api/server/version"),
    ] {
        assert_eq!(Base::parse(typed).unwrap().api("server/version"), api, "{typed}");
    }
}

// spec: IMM-002
#[test]
fn imm_002_an_address_that_is_not_safe_is_refused() {
    let long = format!("https://photos.example/{}", "a".repeat(2000));
    for bad in [
        "",
        "photos.example",
        "http://photos.example",
        "ftp://photos.example",
        "https://user:pw@photos.example",
        "https://photos.example/a/../b",
        "https://photos.example/%2e%2e",
        "https://photos.example\\@evil.example",
        "https://photos.example:99999",
        "https:///path",
        long.as_str(),
    ] {
        assert!(Base::parse(bad).is_err(), "{bad:.80}");
    }
}

// spec: IMM-006
#[test]
fn imm_006_only_an_address_of_this_server_and_path_is_below_it() {
    let base = Base::parse("https://photos.example/immich").unwrap();
    assert_eq!(base.below("https://PHOTOS.example:443/immich/photos/1?at=x#y"), Some("/photos/1"));
    for other in [
        "https://evil.example/immich/photos/1",
        "http://photos.example/immich/photos/1",
        "https://photos.example/immiches/photos/1",
        "https://photos.example/photos/1",
        "https://photos.example/immich/../photos/1",
        "https://photos.example@evil.example/immich/photos/1",
    ] {
        assert_eq!(base.below(other), None, "{other}");
    }
    assert_eq!(base.page("abc"), "https://photos.example/immich/photos/abc");
}

// spec: IMM-002
#[test]
fn imm_002_search_by_content_is_on_unless_the_account_says_otherwise() {
    assert!(account(URL, json!({})).search_content);
    assert!(!account(URL, json!({"search_content": false})).search_content);
    assert!(AccountConfig::from_record("x", &record("no address", json!({}))).is_err());
}

// spec: IMM-009
#[test]
fn imm_009_the_remembered_names_are_bounded() {
    let account = account(URL, json!({}));
    for n in 0..MAX_NAMES + 1 {
        account.remember(&n.to_string(), "a.jpg");
    }
    assert!(account.names().len() <= MAX_NAMES);
    assert_eq!(account.name_of(&MAX_NAMES.to_string()).as_deref(), Some("a.jpg"));
}
