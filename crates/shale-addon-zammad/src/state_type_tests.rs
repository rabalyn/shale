//! The tests of the type of a ticket's state (ZAM-059): the mapping, the answers that are no list, and the read through the client.

use super::*;
use crate::fake_host::FakeHost;
use serde_json::json;

fn ticket(raw: Value) -> Ticket {
    Ticket { id: 1, number: "10001".into(), title: "t".into(), state: "open".into(), updated_at: String::new(), raw }
}

fn client() -> Client {
    Client::new("Work", "http://127.0.0.1:3000").unwrap()
}

// spec: ZAM-059
#[test]
fn zam_059_the_six_state_types_map_to_open_pending_and_closed_and_another_type_writes_no_key() {
    let types: Vec<Option<&str>> = (0..=7).map(type_name).collect();
    assert_eq!(types, [None, Some("open"), Some("open"), Some("pending"), Some("pending"), Some("closed"), Some("closed"), None]);
    assert_eq!(type_name(u64::MAX), None);
    // through a list: the ticket's state id leads to the state's type
    let list = StateTypes::parse(&crate::fake_server::standard_states()).unwrap();
    let of = |state_id: Value| list.of(&ticket(json!({"state_id": state_id})));
    assert_eq!([of(json!(1)), of(json!(2)), of(json!(3)), of(json!(6)), of(json!(4)), of(json!(5))], [Some("open"), Some("open"), Some("pending"), Some("pending"), Some("closed"), Some("closed")]);
    assert_eq!(of(json!(99)), None, "a state the list does not know");
    assert_eq!(of(json!("2")), None, "a state id that is no number");
    assert_eq!(list.of(&ticket(json!({}))), None, "a ticket without a state id");
    let odd = StateTypes::parse(&json!([{"id": 9, "name": "custom", "state_type_id": 7}, {"id": 2, "state_type_id": 2}])).unwrap();
    assert_eq!((odd.of(&ticket(json!({"state_id": 9}))), odd.of(&ticket(json!({"state_id": 2})))), (None, Some("open")), "a type that is not known is no type");
}

// spec: ZAM-059
#[test]
fn zam_059_an_answer_that_is_no_list_of_states_is_no_answer_and_a_long_list_is_cut() {
    for bad in [json!(null), json!({}), json!({"states": []}), json!("x"), json!(7), json!([]), json!([1, "a", null]), json!([{"id": "a", "state_type_id": 1}, {"id": 1}, {"id": 1, "state_type_id": "x"}, {"id": -1, "state_type_id": 1}])] {
        assert_eq!(StateTypes::parse(&bad), None, "{bad}");
    }
    let many: Vec<Value> = (1..=(MAX_STATES as u64 + 500)).map(|id| json!({"id": id, "state_type_id": 2})).collect();
    let list = StateTypes::parse(&Value::Array(many)).unwrap();
    assert_eq!(list.by_state.len(), MAX_STATES);
    assert_eq!(list.of(&ticket(json!({"state_id": MAX_STATES + 1}))), None);
}

// spec: ZAM-059
#[test]
fn zam_059_the_list_is_read_with_one_get_and_a_refusal_or_garbage_is_none() {
    let mut host = FakeHost::new();
    assert!(StateTypes::read(&client(), &mut host).is_some());
    assert_eq!(host.zammad.requests(), ["GET /api/v1/ticket_states"], "one request, no query");
    for status in [403, 404, 500] {
        let mut host = FakeHost::new();
        host.zammad.states_status = Some(status);
        assert_eq!(StateTypes::read(&client(), &mut host), None, "{status}");
    }
    let mut host = FakeHost::new();
    host.zammad.states = json!({"not": "a list"});
    assert_eq!(StateTypes::read(&client(), &mut host), None);
    let mut host = FakeHost::new();
    host.zammad.unreachable = true;
    assert_eq!(StateTypes::read(&client(), &mut host), None);
}
