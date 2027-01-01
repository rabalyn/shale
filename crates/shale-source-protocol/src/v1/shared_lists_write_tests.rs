use crate::v1::*;
use crate::validate::Validate;
use serde_json::{json, Value};

fn change(op: &str, seen: &str, wanted: &str) -> Value {
    let mut c = json!({"op": op, "list": "l1", "seen": {"state": seen}, "wanted": {"state": wanted}});
    if op == "add" {
        c["name"] = json!("Bread");
    } else {
        c["entry"] = json!("e1");
    }
    c
}

fn parsed(value: Value) -> ListChange {
    serde_json::from_value(value).unwrap()
}

fn good(value: Value) -> bool {
    parsed(value).validate().is_ok()
}

fn with(mut value: Value, pointer: &str, key: &str, new: Value) -> Value {
    value.pointer_mut(pointer).unwrap()[key] = new;
    value
}

// spec: EXT-593
#[test]
fn ext_593_the_feature_and_the_two_requests_have_their_wire_names() {
    assert_eq!(feature::SHARED_LISTS_WRITE, "shared-lists-write");
    assert_eq!(LISTS_WRITE_METHODS, ["lists/write", "lists/look"]);
}

// spec: EXT-593
#[test]
fn ext_593_a_write_form_takes_the_four_writing_methods_and_plain_paths_and_goes_only_with_read_only() {
    let manifest = |read_only: bool, forms: Value| {
        serde_json::from_value::<Manifest>(
            json!({"id": "pinboard", "version": "1", "protocol": {"min": "1.0", "max": "1.0"}, "read_only": read_only, "read_posts": ["/api/find/7"], "shared_lists": {"name": "Lists", "icon": "list", "write": forms}}),
        )
        .unwrap()
    };
    let form = |method: &str, path: &str| json!([{"method": method, "path": path}]);
    let result = |m: &Manifest| check_shared_lists_manifest(m);
    for method in ["POST", "PUT", "PATCH", "DELETE"] {
        result(&manifest(true, form(method, "/api/board/{id}/item/{id}"))).unwrap();
    }
    for method in ["GET", "HEAD", "post", "PROPFIND", ""] {
        assert!(result(&manifest(true, form(method, "/api/a"))).unwrap_err().field.contains("method"), "{method}");
    }
    for path in ["api/a", "/", "/api/", "/api//a", "/api/../a", "/api/./a", "/api/a?x=1", "/api/a#b", "/api/%61", "/api/x{id}", "/api/{name}", "/api/{id}x", "/api/a b", "/api/ü"] {
        assert!(result(&manifest(true, form("POST", path))).unwrap_err().field.contains("path"), "{path}");
    }
    assert!(result(&manifest(false, form("POST", "/api/a"))).unwrap_err().field.contains("write"));
    assert!(result(&manifest(true, form("POST", "/api/find/{id}"))).is_err(), "it is a path of read_posts");
    result(&manifest(true, form("PUT", "/api/find/{id}"))).unwrap();
    let many = |n: usize| Value::Array((0..n).map(|i| json!({"method": "PUT", "path": format!("/api/a{i}")})).collect());
    result(&manifest(true, many(20))).unwrap();
    assert!(result(&manifest(true, many(21))).is_err());
    result(&manifest(false, json!([]))).unwrap();
}

// spec: EXT-597
#[test]
fn ext_597_a_server_repeats_without_harm_unless_the_manifest_says_otherwise_and_an_old_manifest_is_unchanged() {
    let decl = |v: Value| serde_json::from_value::<SharedListsDecl>(v).unwrap();
    let old = decl(json!({"name": "Lists", "icon": "list"}));
    assert!(old.repeats && old.write.is_empty());
    assert_eq!(serde_json::to_value(&old).unwrap(), json!({"name": "Lists", "icon": "list"}));
    let no = decl(json!({"name": "Lists", "icon": "list", "repeats": false}));
    assert!(!no.repeats);
    assert_eq!(serde_json::to_value(&no).unwrap()["repeats"], json!(false));
}

// spec: EXT-596
#[test]
fn ext_596_each_change_takes_only_its_own_states() {
    let allowed = [("add", "absent", "open"), ("add", "done", "open"), ("done", "open", "done"), ("reopen", "done", "open"), ("reopen", "absent", "open"), ("amount", "open", "open")];
    for op in ["add", "done", "reopen", "amount", "delete"] {
        for seen in ["open", "done", "absent", "lent"] {
            for wanted in ["open", "done", "absent", "lent"] {
                assert_eq!(good(change(op, seen, wanted)), allowed.contains(&(op, seen, wanted)), "{op} {seen} {wanted}");
            }
        }
    }
}

// spec: EXT-596
#[test]
fn ext_596_a_change_names_the_entry_or_for_add_the_name_and_carries_only_checked_amounts() {
    let add = change("add", "absent", "open");
    assert!(!good(with(add.clone(), "", "entry", json!("e1"))));
    assert!(!good(with(add.clone(), "", "name", json!(null))));
    for bad in [json!(""), json!("  "), json!("a\nb"), json!("a\u{202e}b"), json!("x".repeat(201))] {
        assert!(!good(with(add.clone(), "", "name", bad.clone())), "{bad}");
    }
    assert!(good(with(add.clone(), "", "name", json!("x".repeat(200)))));
    assert!(good(with(add.clone(), "/wanted", "amount", json!("2 l"))));
    assert!(!good(with(add.clone(), "/seen", "amount", json!("2 l"))), "nothing absent has an amount");
    for op in [change("done", "open", "done"), change("reopen", "done", "open"), change("amount", "open", "open")] {
        assert!(!good(with(op.clone(), "", "entry", json!(null))));
        assert!(!good(with(op.clone(), "", "name", json!("Bread"))));
        assert!(!good(with(op.clone(), "", "entry", json!("x".repeat(129)))));
        assert!(!good(with(op.clone(), "", "list", json!("a\u{7}"))));
        assert!(good(with(op.clone(), "/seen", "amount", json!("x".repeat(200)))));
        assert!(!good(with(op.clone(), "/seen", "amount", json!("x".repeat(201)))));
        assert!(!good(with(op.clone(), "/seen", "amount", json!("1\u{7}"))));
        assert!(good(with(op, "/seen", "amount", json!("1 l\nor 2"))), "several lines stay changeable");
    }
    assert!(good(with(change("amount", "open", "open"), "/wanted", "amount", json!(""))));
    assert!(!good(with(change("done", "open", "done"), "/wanted", "amount", json!("1"))));
    let params = ListsChangeParams { account: String::new(), change: parsed(add) };
    assert!(params.validate().unwrap_err().field.contains("account"));
}

// spec: EXT-595
#[test]
fn ext_595_an_answer_is_one_of_the_outcomes_and_only_add_may_ask_to_choose() {
    let read = |v: Value| serde_json::from_value::<ListsWritten>(v).unwrap();
    for v in [
        json!({"outcome": "done"}),
        json!({"outcome": "not_sent"}),
        json!({"outcome": "not_known"}),
        json!({"outcome": "different", "now": {"state": "done", "amount": "2"}}),
        json!({"outcome": "refused", "failed": {"reason": "forbidden", "text": "no"}}),
    ] {
        read(v.clone()).validate().unwrap_or_else(|e| panic!("{v}: {e}"));
    }
    assert!(read(json!({"outcome": "perhaps"})).validate().is_err());
    assert!(read(json!({"outcome": "different", "now": {"state": "lent"}})).validate().is_err());
    let candidates = |n: usize| Value::Array((0..n).map(|i| json!({"id": format!("i{i}"), "name": "Bread"})).collect());
    let choose = read(json!({"outcome": "choose", "candidates": candidates(20)}));
    choose.validate().unwrap();
    choose.answers(&parsed(change("add", "absent", "open"))).unwrap();
    assert!(choose.answers(&parsed(change("done", "open", "done"))).is_err());
    for bad in [candidates(0), candidates(21), json!([{"id": "a", "name": "x"}, {"id": "a", "name": "y"}]), json!([{"id": "", "name": "x"}])] {
        assert!(read(json!({"outcome": "choose", "candidates": bad.clone()})).validate().is_err(), "{bad}");
    }
}

// spec: EXT-597
#[test]
fn ext_597_a_look_answers_with_the_value_of_now_or_why_not() {
    let read = |v: Value| serde_json::from_value::<ListsLooked>(v).unwrap().validate();
    read(json!({"now": {"state": "absent"}})).unwrap();
    read(json!({"failed": {"reason": "offline"}})).unwrap();
    assert!(read(json!({})).is_err());
    assert!(read(json!({"now": {"state": "open"}, "failed": {"reason": "offline"}})).is_err());
    assert!(read(json!({"now": {"state": "absent", "amount": "1"}})).is_err());
}

// spec: EXT-595, EXT-597
#[test]
fn ext_595_an_answer_may_name_the_entry_and_an_id_that_is_none_counts_as_none() {
    let written = |v: Value| {
        let answer = serde_json::from_value::<ListsWritten>(v).unwrap();
        answer.validate().unwrap();
        let ListsWritten::Done { entry } = answer else { panic!("done") };
        entry
    };
    let looked = |v: Value| {
        let answer = serde_json::from_value::<ListsLooked>(v).unwrap();
        answer.validate().unwrap();
        answer.entry
    };
    let longest = "x".repeat(128);
    for (id, taken) in [(json!("e1"), Some("e1")), (json!(longest), Some(longest.as_str())), (json!("x".repeat(129)), None), (json!(""), None), (json!("a\u{7}"), None), (json!(7), None), (json!(null), None)] {
        assert_eq!(written(json!({"outcome": "done", "entry": id})).as_deref(), taken, "{id}");
        assert_eq!(looked(json!({"now": {"state": "open"}, "entry": id})).as_deref(), taken, "{id}");
    }
    assert_eq!(written(json!({"outcome": "done"})), None);
    assert_eq!(looked(json!({"now": {"state": "open"}})), None);
    assert_eq!(serde_json::to_value(ListsWritten::Done { entry: None }).unwrap(), json!({"outcome": "done"}), "without an id the answer is as before");
}

// spec: EXT-596, KOW-009
#[test]
fn ext_596_the_time_of_adding_seen_is_optional_and_a_time() {
    let tick = change("done", "open", "done");
    assert!(good(tick.clone()));
    // the break: a change without the field is refused, or the field is sent when it is not known
    let without = parsed(tick.clone());
    assert_eq!(without.seen_added_at, None);
    assert!(serde_json::to_value(&without).unwrap().get("seen_added_at").is_none());
    let timed = with(tick.clone(), "", "seen_added_at", json!("2026-03-02T00:00:00Z"));
    assert!(good(timed.clone()));
    assert_eq!(serde_json::to_value(parsed(timed)).unwrap()["seen_added_at"], "2026-03-02T00:00:00Z");
    assert!(!good(with(tick, "", "seen_added_at", json!("yesterday"))));
}
