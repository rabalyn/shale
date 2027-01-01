use super::*;
use crate::fake_server::{account, item, FakeKitchenOwl, Fault};
use crate::version::HEALTH;
use serde_json::json;
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{ListsReadParams, ListsReason};

fn wanted(ids: &[&str]) -> Vec<String> {
    ids.iter().map(|s| (*s).to_string()).collect()
}

fn reason(list: &ListRead) -> Option<ListsReason> {
    list.failed.as_ref().map(|f| f.reason.clone())
}

// spec: KOW-017
#[test]
fn kow_017_a_refresh_is_one_request_for_each_household() {
    let (net, account) = (FakeKitchenOwl::new(), account());
    let ids = wanted(&["7.3", "8.11", "7.9"]);
    read(&net, &account, &ids);
    let before = net.asked().len();
    let answer = read(&net, &account, &ids);
    answer.validate().unwrap();
    answer.answers(&ListsReadParams { account: account.id.clone(), lists: ids }).unwrap();
    assert_eq!(&net.asked()[before..], ["household/7/shoppinglist?recent_limit=20", "household/8/shoppinglist?recent_limit=20"]);
    assert_eq!(answer.lists.iter().map(|l| l.id.as_str()).collect::<Vec<_>>(), ["7.3", "8.11", "7.9"]);
    let groceries = answer.lists[0].content.as_ref().unwrap();
    assert_eq!((groceries.entries.len(), groceries.entries[0].added_by.as_deref()), (4, Some("Ben")));
    // the people were asked for once
    assert_eq!(net.asked().iter().filter(|p| *p == "household").count(), 1);
    assert_eq!(net.asked().iter().filter(|p| *p == HEALTH).count(), 1);
}

// spec: KOW-017
#[test]
fn kow_017_a_reading_after_an_overview_asks_for_nothing_the_overview_has_read() {
    let (net, account) = (FakeKitchenOwl::new(), account());
    let ids = wanted(&["7.3", "7.9"]);
    let alone = read(&net, &account, &ids);
    crate::lists::overview(&net, &account);
    let before = net.asked().len();
    assert_eq!(read(&net, &account, &ids), alone);
    assert_eq!(net.asked().len(), before);
    // what the overview read is used once: the next reading asks again, also for the household that was not in view
    net.lists.lock().unwrap().insert(7, json!([{"id": 3, "name": "Groceries", "items": []}]));
    let now = read(&net, &account, &wanted(&["7.3", "8.11"]));
    assert_eq!(now.lists[0].content.as_ref().unwrap().entries.len(), 0);
    assert_eq!(net.asked().len(), before + 2);
}

// spec: KOW-017
#[test]
fn kow_017_a_household_the_overview_could_not_read_is_asked_again() {
    let mut net = FakeKitchenOwl::new();
    net.faults.insert("household/7/shoppinglist".to_string(), Fault::Status(502, ""));
    let account = account();
    crate::lists::overview(&net, &account);
    net.faults.clear();
    let answer = read(&net, &account, &wanted(&["7.3"]));
    assert!(answer.lists[0].content.is_some());
}

// spec: KOW-023
#[test]
fn kow_023_lists_of_a_household_that_was_left_or_that_are_gone_are_gone() {
    let mut net = FakeKitchenOwl::new();
    net.faults.insert("household/7/shoppinglist".to_string(), Fault::Status(403, "{}"));
    let answer = read(&net, &account(), &wanted(&["7.3", "8.11", "8.99", "nonsense"]));
    assert_eq!(answer.lists.iter().map(reason).collect::<Vec<_>>(), [Some(ListsReason::Gone), None, Some(ListsReason::Gone), Some(ListsReason::Gone)]);
    assert!(answer.lists.iter().all(|l| l.content.is_some() != l.failed.is_some()));
    assert!(answer.failed.is_none());
}

// spec: KOW-014
#[test]
fn kow_014_a_refused_token_fails_the_whole_read() {
    let mut net = FakeKitchenOwl::new();
    net.faults.insert("household/8/shoppinglist".to_string(), Fault::Status(422, "{}"));
    let answer = read(&net, &account(), &wanted(&["7.3", "8.11"]));
    assert_eq!(answer.failed.map(|f| f.reason), Some(ListsReason::RefusedKey));
    assert!(answer.lists.is_empty());
}

// spec: KOW-017
#[test]
fn kow_017_lists_that_do_not_fit_are_left_for_later_and_each_is_whole() {
    let mut net = FakeKitchenOwl::new();
    let big = |id: u64| {
        let items: Vec<_> = (0..1500).map(|n| item(n, &"n".repeat(200), &"d".repeat(200), None)).collect();
        json!({"id": id, "name": "Big", "items": items})
    };
    net.lists.get_mut().unwrap().insert(7, json!([big(1), big(2), big(3)]));
    let answer = read(&net, &account(), &wanted(&["7.1", "7.2", "7.3"]));
    assert_eq!((answer.lists.len(), answer.later), (1, wanted(&["7.2", "7.3"])));
    let content = answer.lists[0].content.as_ref().unwrap();
    assert_eq!(content.entries.len() as u64 + content.more, 1500);
    assert!(serde_json::to_string(&answer.lists).unwrap().len() < 1 << 20);
}
