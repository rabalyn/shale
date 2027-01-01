use super::*;
use crate::fake_server::{account, FakeKitchenOwl, Fault};
use crate::version::HEALTH;
use shale_source_protocol::validate::Validate;
use shale_source_protocol::ListsReason;

// spec: KOW-017
#[test]
fn kow_017_groups_are_the_households_and_one_request_reads_each() {
    let net = FakeKitchenOwl::new();
    let answer = overview(&net, &account());
    answer.validate().unwrap();
    assert!(answer.failed.is_none());
    let shown: Vec<(&str, Vec<(&str, &str)>)> = answer.groups.iter().map(|g| (g.name.as_str(), g.lists.iter().map(|l| (l.id.as_str(), l.name.as_str())).collect())).collect();
    assert_eq!(shown, [("Home of Anna and Ben", vec![("7.3", "Groceries"), ("7.9", "Hardware store")]), ("Allotment", vec![("8.11", "Seeds")])]);
    assert_eq!(net.asked(), [HEALTH, "household", "household/7/shoppinglist?recent_limit=20", "household/8/shoppinglist?recent_limit=20"]);
}

// spec: KOW-023
#[test]
fn kow_023_a_household_that_was_left_is_gone_and_the_others_are_read() {
    for status in [403, 404] {
        let mut net = FakeKitchenOwl::new();
        net.faults.insert("household/7/shoppinglist".to_string(), Fault::Status(status, "{}"));
        let answer = overview(&net, &account());
        assert_eq!(answer.groups[0].failed.as_ref().map(|f| f.reason.clone()), Some(ListsReason::Gone), "{status}");
        assert!(answer.groups[0].lists.is_empty() && answer.failed.is_none());
        assert_eq!(answer.groups[1].lists.len(), 1);
    }
}

// spec: KOW-014
#[test]
fn kow_014_a_refused_token_fails_the_whole_account() {
    for path in ["household", "household/8/shoppinglist"] {
        let mut net = FakeKitchenOwl::new();
        net.faults.insert(path.to_string(), Fault::Status(401, "{}"));
        let answer = overview(&net, &account());
        assert_eq!(answer.failed.map(|f| f.reason), Some(ListsReason::RefusedKey), "{path}");
        assert!(answer.groups.is_empty());
    }
}

// spec: KOW-016
#[test]
fn kow_016_a_server_too_old_is_said_before_anything_else_is_asked() {
    let mut net = FakeKitchenOwl::new();
    net.version = 100;
    assert_eq!(overview(&net, &account()).failed.map(|f| f.reason), Some(ListsReason::TooOld));
    assert_eq!(net.asked(), [HEALTH]);
}

// spec: KOW-017
#[test]
fn kow_017_no_more_than_two_hundred_lists_are_offered() {
    let mut net = FakeKitchenOwl::new();
    let many: Vec<Value> = (1..=250).map(|n| serde_json::json!({"id": n, "name": "L"})).collect();
    net.lists.get_mut().unwrap().insert(7, Value::Array(many));
    let answer = overview(&net, &account());
    answer.validate().unwrap();
    assert_eq!(answer.groups.iter().map(|g| g.lists.len()).sum::<usize>(), MAX_LISTS);
}
