// spec: EXT-109
//! The tests of the account settings and the check (ZAM-001, ZAM-002, EXT-104).

use super::*;
use crate::clock::parse_iso_utc;
use crate::fake_host::FakeHost;
use serde_json::json;

fn client() -> Client {
    Client::new("work", "http://127.0.0.1:3000").unwrap()
}

// spec: ZAM-001, EXT-104
#[test]
fn zam_001_the_settings_come_from_the_host_with_the_defaults_of_the_adr_and_one_wrong_value_costs_no_other() {
    let d = AccountConfig::default();
    assert_eq!((d.max_age_days, d.ask_above, d.max_file_mb, d.horizon_months), (0, 2000, 25, None));
    assert_eq!((MARGIN_SECS, d.max_file_bytes()), (86_400, 25_000_000));
    let got = AccountConfig::from_json(&json!({
        "url": "https://zammad.example",
        "queries": [{"name": "vpn", "text": "tags:vpn", "paused": false}, {"name": "old", "text": "state.name:closed", "paused": true}, "junk", {"name": 5}],
        "max_file_mb": 10.0,
        "ask_above": 0,
        "max_age_days": "soon",
        "extra_fields": "vip_level, , Cost Centre",
        "horizon_months": 6,
        "token": "never-read",
    }));
    assert_eq!(got.url, "https://zammad.example");
    assert_eq!(got.queries, [Query { name: "vpn".into(), text: "tags:vpn".into(), paused: false }, Query { name: "old".into(), text: "state.name:closed".into(), paused: true }]);
    assert_eq!((got.max_file_mb, got.ask_above, got.max_age_days, got.horizon_months), (10, 0, 0, Some(6)), "a float is a number, a text is not, 0 asks never");
    assert_eq!(got.extra_fields, ["vip_level", "Cost Centre"], "a text of names is split at the commas");
    assert_eq!(AccountConfig::from_json(&json!({"extra_fields": ["a", " b "]})).extra_fields, ["a", "b"]);
    assert_eq!(AccountConfig::from_json(&json!(null)), AccountConfig::default());
    assert_eq!(AccountConfig::from_json(&json!({"horizon_months": 0})).horizon_months, None, "no limit is not a limit of 0 months");
    // what the add-on remembers of an account reads back
    let back: AccountConfig = serde_json::from_value(serde_json::to_value(&got).unwrap()).unwrap();
    assert_eq!(back, got);
}

// spec: ZAM-124
#[test]
fn zam_124_the_age_limit_is_read_in_days_and_the_cutoff_counts_back_from_the_run() {
    let now = parse_iso_utc("2026-11-28T18:00:00Z").unwrap();
    let with = |days: u32, months: Option<u32>| AccountConfig { max_age_days: days, horizon_months: months, ..AccountConfig::default() };
    assert_eq!(AccountConfig::from_json(&json!({"max_age_days": 14})).max_age_days, 14);
    assert_eq!(AccountConfig::from_json(&json!({"max_age_days": 14.0})).max_age_days, 14, "a float is a number");
    assert_eq!(AccountConfig::from_json(&json!({"max_age_days": -3})).max_age_days, 0, "a negative number is no limit");
    assert_eq!(with(0, None).cutoff(now), None, "0 is no limit");
    assert_eq!(with(14, None).cutoff(now), Some(parse_iso_utc("2026-11-14T18:00:00Z").unwrap()), "counted back from the time of the run");
    assert_eq!(with(14, None).cutoff(now + 86_400), Some(parse_iso_utc("2026-11-15T18:00:00Z").unwrap()), "a moving window: a day later it starts a day later");
    assert_eq!(with(0, Some(1)).cutoff(now), Some(parse_iso_utc("2026-10-28T18:00:00Z").unwrap()), "the fetch window alone");
    assert_eq!(with(14, Some(6)).cutoff(now), with(14, None).cutoff(now), "the narrower of the two wins: the limit");
    assert_eq!(with(400, Some(1)).cutoff(now), with(0, Some(1)).cutoff(now), "the narrower of the two wins: the window");
}

// spec: ZAM-032
#[test]
fn zam_032_the_margin_is_one_day_and_an_old_margin_days_value_is_ignored() {
    assert_eq!(MARGIN_SECS, 86_400);
    let old = AccountConfig::from_json(&json!({"url": "https://zammad.example", "margin_days": 14, "max_file_mb": 7}));
    assert_eq!((old.url.as_str(), old.max_file_mb, old.max_age_days), ("https://zammad.example", 7, 0), "the old value is not read, and it does not become an age limit");
}

// spec: ZAM-063
#[test]
fn zam_063_the_user_id_field_is_read_from_the_account_record() {
    assert_eq!(AccountConfig::default().user_id_field, "");
    assert_eq!(AccountConfig::from_json(&json!({"user_id_field": " staff_id "})).user_id_field, "staff_id", "outer spaces go");
    assert_eq!(AccountConfig::from_json(&json!({"user_id_field": 5})).user_id_field, "", "a number is no name of an attribute");
}

// spec: ZAM-002
#[test]
fn zam_002_the_check_says_who_the_token_is_and_that_it_may_read_tickets_and_the_search_has_an_index() {
    let mut host = FakeHost::new();
    let got = check(&client(), &mut host).unwrap();
    assert_eq!((got.name.as_str(), got.login.as_str(), got.roles.as_slice()), ("Julia Agent", "julia", ["Agent".to_string()].as_slice()));
    assert!(got.can_read_tickets);
    assert_eq!(got.search_index, Some(true));
    let lines = got.lines();
    assert_eq!(lines[0], "Signed in as Julia Agent (julia), roles: Agent.");
    assert!(lines[1].contains("may read tickets") && lines.len() == 2, "{lines:?}");
    // the probe is another user, not users/me (findings §8)
    assert!(host.zammad.requests().iter().any(|r| r == "GET /api/v1/users/1?expand=true"), "{:?}", host.zammad.requests());
}

// spec: ZAM-002
#[test]
fn zam_002_a_token_without_ticket_agent_is_found_by_the_other_user_and_a_missing_index_is_a_warning() {
    let mut host = FakeHost::new();
    host.zammad.forbid_users = true;
    let got = check(&client(), &mut host).unwrap();
    assert!(!got.can_read_tickets && got.search_index.is_none(), "users/me works, the other user is 403: {got:?}");
    assert!(got.lines()[1].contains("may not read tickets") && got.lines()[1].contains("ticket.agent"));
    host.zammad.forbid_users = false;
    host.zammad.no_index = true;
    let got = check(&client(), &mut host).unwrap();
    assert_eq!(got.search_index, Some(false));
    assert!(got.lines().last().unwrap().contains("without an index"));
}

// spec: ZAM-002
#[test]
fn zam_002_a_refused_token_an_address_that_is_not_zammad_and_one_that_is_not_reachable_each_say_so() {
    let mut host = FakeHost::new();
    host.token = "wrong".into();
    let refused = check(&client(), &mut host).unwrap_err();
    assert_eq!(refused, Error::Unauthorized);
    assert!(failure_text(&refused).contains("refused the token") && failure_text(&refused).contains("ticket.agent"));
    assert!(failure_text(&Error::Network("certificate verify failed".into())).starts_with("The certificate of the server is not trusted"));
    assert!(failure_text(&Error::Network("connection refused".into())).starts_with("Zammad cannot be reached at this address"));
    assert!(failure_text(&Error::Parse("not JSON".into())).contains("not like a Zammad server"));
    assert!(failure_text(&Error::Setup("only https".into())).contains("only https"));
    let mut gone = FakeHost::new();
    gone.zammad.unreachable = true;
    assert!(matches!(check(&client(), &mut gone), Err(Error::Network(_))), "nobody listens there");
}
