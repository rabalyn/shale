use super::*;
use crate::fake_server::{account, FakeKitchenOwl, Fault};
use crate::version::HEALTH;

/// The keys of the lines, with their values as they go to the host.
fn lines(net: &FakeKitchenOwl) -> Vec<(String, String)> {
    run(net, &account())
        .iter()
        .map(|line| {
            let wire = serde_json::to_value(line).unwrap();
            (wire["key"].as_str().unwrap_or_default().to_string(), wire["values"].to_string())
        })
        .collect()
}

fn keys(net: &FakeKitchenOwl) -> Vec<String> {
    lines(net).into_iter().map(|(key, _)| key).collect()
}

// spec: KOW-015
#[test]
fn kow_015_check_says_the_version_whose_token_it_is_and_the_households() {
    let said = lines(&FakeKitchenOwl::new());
    assert_eq!(said.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), ["check-version", "check-user", "check-households"]);
    assert!(said[0].1.contains("128"), "{said:?}");
    assert!(said[1].1.contains("Anna"), "{said:?}");
    assert!(said[2].1.contains("Home of Anna and Ben, Allotment"), "{said:?}");
}

// spec: KOW-015
#[test]
fn kow_015_an_answer_that_is_no_kitchenowl_says_so() {
    for fault in [Fault::Body("<html></html>"), Fault::Status(404, "")] {
        let mut net = FakeKitchenOwl::new();
        net.faults.insert(HEALTH.to_string(), fault);
        assert_eq!(keys(&net), ["check-not-kitchenowl"]);
    }
}

// spec: KOW-015
#[test]
fn kow_015_a_refused_token_and_the_servers_words_are_lines() {
    let mut net = FakeKitchenOwl::new();
    net.faults.insert("user".to_string(), Fault::Status(401, "{}"));
    assert_eq!(keys(&net), ["check-version", "check-refused"]);
    net.faults.insert("user".to_string(), Fault::Status(500, r#"{"msg": "Out of order"}"#));
    let said = lines(&net);
    assert_eq!(said.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), ["check-version", "check-server-error", "check-server-said"]);
    assert!(said[2].1.contains("Out of order"), "{said:?}");
}

// spec: KOW-016
#[test]
fn kow_016_check_says_too_old_too_new_and_a_newer_server_that_is_read() {
    let mut net = FakeKitchenOwl::new();
    net.version = 100;
    assert_eq!(keys(&net), ["check-too-old"]);
    (net.version, net.client) = (140, 99);
    assert_eq!(keys(&net), ["check-too-new"]);
    net.client = 71;
    assert_eq!(keys(&net), ["check-version", "check-newer", "check-user", "check-households"]);
}

// spec: KOW-022
#[test]
fn kow_022_every_line_of_a_check_is_a_key_with_a_german_text() {
    let german = include_str!("../i18n/de.ftl");
    let mut net = FakeKitchenOwl::new();
    net.version = 140;
    for key in keys(&net) {
        assert!(german.lines().any(|l| l.split_once('=').is_some_and(|(k, _)| k.trim() == key)), "{key}");
    }
}
