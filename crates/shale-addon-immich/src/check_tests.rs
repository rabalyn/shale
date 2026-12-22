use super::*;
use crate::fake_server::{account, filled, FakeImmich, Fault, URL};

fn lines(f: &FakeImmich, values: Value) -> Vec<String> {
    let answer = run(f, &account(URL, values)).unwrap();
    answer["lines"].as_array().unwrap().iter().map(|l| l.as_str().unwrap().to_string()).collect()
}

// spec: IMM-010
#[test]
fn imm_010_the_check_names_the_version_the_permissions_and_content_search() {
    let f = filled(URL);
    assert_eq!(lines(&f, json!({})), ["Immich 2.5.1.", "The key has asset.read, asset.view, asset.download.", "Search by what is in the picture works."]);
    assert_eq!((f.count("server/version"), f.count("api-keys/me"), f.count("search/smart")), (1, 1, 1));
}

// spec: IMM-010
#[test]
fn imm_010_missing_permissions_are_said_in_plain_words() {
    let mut f = filled(URL);
    f.permissions = vec!["asset.view"];
    assert_eq!(
        lines(&f, json!({"search_content": false})),
        [
            "Immich 2.5.1.",
            "The key has asset.view.",
            "Missing asset.read: pictures cannot be searched and cards cannot be shown.",
            "Missing asset.download: originals cannot be downloaded.",
            "Without album.read the card names no albums.",
            "Search by what is in the picture is off for this account.",
        ]
    );
    assert_eq!(f.count("search/smart"), 0);
}

// spec: IMM-010
#[test]
fn imm_010_a_key_that_may_do_more_than_read_is_advised_against() {
    let advice = "The key may do more than read. A key with only asset.read, asset.view and asset.download is enough.";
    let mut f = filled(URL);
    for permissions in [vec!["all"], vec!["asset.read", "asset.view", "asset.download", "album.read", "asset.delete"]] {
        f.permissions = permissions;
        assert!(lines(&f, json!({})).contains(&advice.to_string()));
    }
}

// spec: IMM-003
#[test]
fn imm_003_the_check_says_that_smart_search_is_off() {
    let mut f = filled(URL);
    f.smart = false;
    assert!(lines(&f, json!({})).contains(&"Immich has smart search switched off, so only file names and descriptions are searched.".to_string()));
}

// spec: IMM-010
#[test]
fn imm_010_a_refused_key_or_a_wrong_address_ends_the_check() {
    let mut f = filled(URL);
    f.bad_key = true;
    assert_eq!(run(&f, &account(URL, json!({}))).unwrap_err(), "Immich refused the key.");
    f.faults.insert("server/version".into(), Fault::Status(404));
    assert_eq!(run(&f, &account(URL, json!({}))).unwrap_err(), "This address answers, but not as an Immich.");
    f.faults.insert("server/version".into(), Fault::Host("no route to 10.0.0.1"));
    assert_eq!(run(&f, &account(URL, json!({}))).unwrap_err(), "Immich cannot be reached.");
}
