use crate::v1::*;
use crate::validate::Validate;
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{json, Value};

fn refused<T: Validate>(v: &T, field: &str) {
    let e = v.validate().unwrap_err();
    assert!(e.field.contains(field), "{e}");
}

fn round_trip<T: Serialize + DeserializeOwned + PartialEq + std::fmt::Debug>(v: &T) {
    let wire = serde_json::to_value(v).unwrap();
    assert_eq!(&serde_json::from_value::<T>(wire).unwrap(), v);
}

fn head(id: &str) -> ListHead {
    ListHead { id: id.into(), name: "Groceries".into(), url: Some("https://lists.example.org/1".into()) }
}

fn group(id: &str, lists: Vec<ListHead>) -> ListGroup {
    ListGroup { id: id.into(), name: "Home".into(), lists, failed: None }
}

fn heads(from: usize, n: usize) -> Vec<ListHead> {
    (from..from + n).map(|i| head(&format!("l{i}"))).collect()
}

fn entry(id: &str) -> ListEntry {
    ListEntry {
        id: id.into(),
        name: "Milk".into(),
        state: EntryState::Open,
        amount: Some(ListAmount { raw: "0,5 l".into(), number: Some("0.5".into()), unit: Some(Unit::L) }),
        section: Some("s1".into()),
        picture: Some("milk".into()),
        added_by: Some("Anna".into()),
        added_at: Some("2026-12-29T10:00:00Z".into()),
        done_at: None,
    }
}

fn read(id: &str, entries: Vec<ListEntry>) -> ListsRead {
    let content = ListContent { sections: vec![ListSection { id: "s1".into(), name: "Dairy".into() }], entries, more: 3 };
    ListsRead { lists: vec![ListRead { id: id.into(), content: Some(content), failed: None }], ..Default::default() }
}

fn failure() -> ListsFailure {
    ListsFailure { reason: ListsReason::Offline, text: None }
}

fn params(ids: &[&str]) -> ListsReadParams {
    ListsReadParams { account: "home".into(), lists: ids.iter().map(|i| i.to_string()).collect() }
}

#[test]
fn ext_561_the_feature_and_its_methods_are_new_names_beside_the_frozen_list() {
    assert_eq!(feature::SHARED_LISTS, "shared-lists");
    assert!(!is_experimental(feature::SHARED_LISTS));
    assert_eq!(LISTS_METHODS, ["lists/overview", "lists/read"]);
    for m in LISTS_METHODS {
        assert!(!methods::ALL.contains(&m));
    }
}

#[test]
fn ext_562_an_overview_round_trips_and_holds_its_limits_and_ids() {
    let ok = ListsOverview { groups: vec![group("g1", heads(0, 2))], failed: None };
    ok.validate().unwrap();
    round_trip(&ok);
    round_trip(&ListsOverview { groups: vec![], failed: Some(failure()) });
    refused(&ListsOverview { failed: Some(failure()), ..ok.clone() }, "groups");
    let groups = |n: usize| ListsOverview { groups: (0..n).map(|i| group(&format!("g{i}"), vec![])).collect(), failed: None };
    groups(MAX_LIST_GROUPS).validate().unwrap();
    refused(&groups(MAX_LIST_GROUPS + 1), "groups");
    let lists = |n: usize| ListsOverview { groups: vec![group("g1", heads(0, n)), group("g2", heads(n, 1))], failed: None };
    lists(MAX_LISTS - 1).validate().unwrap();
    refused(&lists(MAX_LISTS), "lists");
    let one = |g: ListGroup| ListsOverview { groups: vec![g], failed: None };
    one(group(&"i".repeat(MAX_LIST_ID), vec![])).validate().unwrap();
    refused(&one(group(&"i".repeat(MAX_LIST_ID + 1), vec![])), "groups.id");
    refused(&ListsOverview { groups: vec![group("g1", vec![]), group("g1", vec![])], failed: None }, "groups.id");
    refused(&ListsOverview { groups: vec![group("g1", heads(0, 1)), group("g2", heads(0, 1))], failed: None }, "lists.id");
    one(group("g", vec![ListHead { name: "é".repeat(MAX_LIST_NAME), ..head("l") }])).validate().unwrap();
    refused(&one(group("g", vec![ListHead { name: "é".repeat(MAX_LIST_NAME + 1), ..head("l") }])), "lists.name");
    refused(&one(group("g", vec![ListHead { url: Some("file:///etc/passwd".into()), ..head("l") }])), "lists.url");
    let e = one(group("g", vec![ListHead { name: "hidden-word".repeat(30), ..head("l") }])).validate().unwrap_err();
    assert!(!e.to_string().contains("hidden-word"), "{e}");
}

#[test]
fn ext_563_a_read_answer_holds_its_limits_and_exactly_one_of_content_and_failed() {
    let ok = read("l1", vec![entry("e1")]);
    ok.validate().unwrap();
    round_trip(&ok);
    params(&["l1"]).validate().unwrap();
    let many: Vec<String> = (0..=MAX_LISTS_READ).map(|i| format!("l{i}")).collect();
    ListsReadParams { account: "home".into(), lists: many[..MAX_LISTS_READ].to_vec() }.validate().unwrap();
    refused(&ListsReadParams { account: "home".into(), lists: many.clone() }, "lists");
    refused(&params(&["l1", "l1"]), "lists");
    refused(&ListsRead { later: many.clone(), ..Default::default() }, "later");
    let failed = |id: &str| ListRead { id: id.into(), content: None, failed: Some(failure()) };
    ListsRead { lists: many[..MAX_LISTS_READ].iter().map(|i| failed(i)).collect(), ..Default::default() }.validate().unwrap();
    refused(&ListsRead { lists: many.iter().map(|i| failed(i)).collect(), ..Default::default() }, "lists");
    let mut both = ok.clone();
    both.lists[0].failed = Some(failure());
    refused(&both, "content");
    let mut neither = ok.clone();
    neither.lists[0].content = None;
    refused(&neither, "content");
    refused(&ListsRead { lists: vec![failed("l1"), failed("l1")], ..Default::default() }, "lists.id");
    refused(&ListsRead { lists: vec![failed("l1")], later: vec!["l1".into()], failed: None }, "later");
    refused(&ListsRead { failed: Some(failure()), ..ok.clone() }, "lists");
    let entries = |n: usize| read("l1", (0..n).map(|i| entry(&format!("e{i}"))).collect());
    entries(MAX_LIST_ENTRIES).validate().unwrap();
    refused(&entries(MAX_LIST_ENTRIES + 1), "entries");
}

#[test]
fn ext_563_an_answer_must_answer_what_was_asked() {
    let ok = read("l1", vec![]);
    ok.answers(&params(&["l1"])).unwrap();
    assert!(ok.answers(&params(&["l2"])).is_err(), "not asked for");
    assert!(ok.answers(&params(&["l1", "l2"])).is_err(), "one is left out");
    ListsRead { later: vec!["l2".into()], ..ok.clone() }.answers(&params(&["l1", "l2"])).unwrap();
    assert!(ListsRead { later: vec!["l1".into()], ..ok }.answers(&params(&["l1"])).is_err(), "twice");
    ListsRead { failed: Some(failure()), ..Default::default() }.answers(&params(&["l1"])).unwrap();
}

#[test]
fn ext_564_unknown_names_never_fail_reading_and_entry_ids_are_unique() {
    let wire = json!({"lists": [{"id": "l1", "content": {"entries": [{"id": "e", "name": "Bread", "state": "snoozed", "amount": {"raw": "a", "number": "1", "unit": "loaf"}, "mood": 1}]}}]});
    let answer: ListsRead = serde_json::from_value(wire).unwrap();
    answer.validate().unwrap();
    let got = &answer.lists[0].content.as_ref().unwrap().entries[0];
    assert_eq!(got.state, EntryState::Other("snoozed".into()));
    assert_eq!(got.amount.as_ref().unwrap().unit, Some(Unit::Other("loaf".into())));
    let reason: ListsFailure = serde_json::from_value(json!({"reason": "other", "text": "no"})).unwrap();
    assert_eq!(reason.reason, ListsReason::Other("other".into()));
    refused(&read("l1", vec![entry("e1"), entry("e1")]), "entries.id");
    let mut twice = read("l1", vec![]);
    twice.lists[0].content.iter_mut().for_each(|c| c.sections.push(ListSection { id: "s1".into(), name: "Other".into() }));
    refused(&twice, "sections.id");
}

#[test]
fn ext_565_an_amount_has_its_raw_text_and_a_unit_only_with_a_number() {
    let with = |amount: ListAmount| read("l1", vec![ListEntry { amount: Some(amount), ..entry("e1") }]);
    let plain = ListAmount { raw: "a handful".into(), number: None, unit: None };
    with(plain.clone()).validate().unwrap();
    with(ListAmount { raw: "é".repeat(MAX_LIST_RAW), ..plain.clone() }).validate().unwrap();
    refused(&with(ListAmount { raw: "é".repeat(MAX_LIST_RAW + 1), ..plain.clone() }), "amount.raw");
    refused(&with(ListAmount { unit: Some(Unit::G), ..plain.clone() }), "amount.unit");
    refused(&with(ListAmount { number: Some("0,5".into()), ..plain }), "amount.number");
}

#[test]
fn ext_568_every_text_and_time_of_an_entry_is_bounded() {
    let with = |e: ListEntry| read("l1", vec![e]);
    let long = "é".repeat(MAX_LIST_NAME + 1);
    with(ListEntry { name: "é".repeat(MAX_LIST_NAME), ..entry("e") }).validate().unwrap();
    refused(&with(ListEntry { name: long.clone(), ..entry("e") }), "entries.name");
    refused(&with(ListEntry { picture: Some(long.clone()), ..entry("e") }), "picture");
    refused(&with(ListEntry { added_by: Some(long), ..entry("e") }), "added_by");
    refused(&with(ListEntry { section: Some("s".repeat(MAX_LIST_ID + 1)), ..entry("e") }), "section");
    refused(&with(ListEntry { added_at: Some("yesterday".into()), ..entry("e") }), "added_at");
    refused(&with(ListEntry { done_at: Some("yesterday".into()), ..entry("e") }), "done_at");
    let said = |n: usize| ListsOverview { groups: vec![], failed: Some(ListsFailure { text: Some("é".repeat(n)), ..failure() }) };
    said(MAX_LIST_FAILURE).validate().unwrap();
    refused(&said(MAX_LIST_FAILURE + 1), "failed.text");
}

fn manifest(extra: Value) -> Manifest {
    let mut v = json!({"id": "demo", "version": "1", "protocol": {"min": "1.0", "max": "1.0"}});
    for (k, x) in extra.as_object().unwrap() {
        v[k] = x.clone();
    }
    serde_json::from_value(v).unwrap()
}

#[test]
fn ext_566_the_refresh_of_a_manifest_is_at_least_15_and_30_when_not_set() {
    let with = |refresh: Value| manifest(json!({"shared_lists": {"name": "Lists", "icon": "list", "refresh": refresh}}));
    let seconds = |m: &Manifest| m.shared_lists.as_ref().map(SharedListsDecl::refresh_seconds);
    with(json!(15)).validate().unwrap();
    refused(&with(json!(14)), "refresh");
    assert_eq!(seconds(&with(json!(null))), Some(30));
    assert_eq!(seconds(&with(json!(60))), Some(60));
}

#[test]
fn ext_572_the_icon_pack_names_two_plain_files() {
    let with = |file: &str, licences: &str| manifest(json!({"icon_pack": {"file": file, "licences": licences}}));
    with("icons.json", "LICENCES.txt").validate().unwrap();
    for bad in ["", ".", "..", "a..b", "x/icons.json", "x\\icons.json", "c:icons"] {
        refused(&with(bad, "l.txt"), "icon_pack.file");
        refused(&with("icons.json", bad), "icon_pack.licences");
    }
    assert!(serde_json::from_value::<IconPackDecl>(json!({"file": "icons.json"})).is_err(), "no licences, no pack");
}
