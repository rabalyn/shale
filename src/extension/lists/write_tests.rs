//! One change and one look against a link that records the requests and answers as each test says (EXT-593 to EXT-597); a request of the helper that the
//! broker let out is stood in for by using up the pass. The add-on is made up.

use super::*;
use crate::extension::net::NetService;
use serde_json::json;
use shale_source_protocol::framing::{RpcError, INTERNAL_ERROR};
use shale_source_protocol::{ChangeOp, Manifest, ValueState};
use std::sync::mpsc::Sender;
use std::sync::Mutex;

type Reply = Sender<Result<Value, RpcError>>;

#[derive(Default)]
struct Recorder {
    sent: Mutex<Vec<(String, Value)>>,
    open: Mutex<Vec<Reply>>,
}

impl Link for Recorder {
    fn request(&self, method: &str, params: Value) -> Pending {
        let (reply, pending) = Pending::channel();
        self.sent.lock().unwrap().push((method.to_string(), params));
        self.open.lock().unwrap().push(reply);
        pending
    }
    fn generation(&self) -> u64 {
        1
    }
    fn allow_account(&self, _: &str) {}
}

impl Recorder {
    fn reply(&self) -> Reply {
        self.open.lock().unwrap().pop().unwrap()
    }
}

fn net(forms: Value) -> NetService {
    let manifest: Manifest = serde_json::from_value(json!({"id": "pinboard", "version": "1", "protocol": {"min": "1.0", "max": "1.0"}, "read_only": true, "shared_lists": {"name": "Lists", "icon": "list", "write": forms}})).unwrap();
    let net = NetService::new();
    net.limit_to_reads(Some(&manifest));
    net
}

fn writing_net() -> NetService {
    net(json!([{"method": "PUT", "path": "/api/a/{id}"}]))
}

fn value(state: ValueState) -> ListValue {
    ListValue { state, amount: None }
}

fn done() -> ListChange {
    ListChange { op: ChangeOp::Done, list: "l1".into(), entry: Some("e1".into()), name: None, seen: value(ValueState::Open), wanted: value(ValueState::Done), seen_added_at: None }
}

fn add() -> ListChange {
    ListChange { op: ChangeOp::Add, list: "l1".into(), entry: None, name: Some("Bread".into()), seen: value(ValueState::Absent), wanted: value(ValueState::Open), seen_added_at: None }
}

/// The helper's one writing request leaves.
fn send_a_write(net: &NetService) {
    assert!(net.writes().pass("a1").unwrap().claim());
}

/// How the add-on can end: what it answers, if it answers.
#[derive(Debug)]
enum End {
    Says(Value),
    Error,
    Stops,
    Late,
}

fn run(change: &ListChange, end: &End, used: bool) -> Outcome {
    let (link, net) = (Recorder::default(), writing_net());
    let mut writing = write(&link, &net, true, "a1", change);
    assert_eq!(writing.poll(), None);
    if used {
        send_a_write(&net);
    }
    let reply = link.reply();
    match end {
        End::Says(v) => reply.send(Ok(v.clone())).unwrap(),
        End::Error => reply.send(Err(RpcError::new(INTERNAL_ERROR, "no"))).unwrap(),
        End::Stops => drop(reply),
        End::Late => {
            let outcome = writing.give_up();
            assert!(net.writes().pass("a1").is_none(), "a late answer leaves no permit");
            return outcome;
        }
    }
    let outcome = writing.poll().unwrap();
    assert!(net.writes().pass("a1").is_none(), "{end:?} leaves no permit");
    assert_eq!(writing.poll().as_ref(), Some(&outcome), "the outcome stays");
    outcome
}

// spec: EXT-595
#[test]
fn ext_595_every_way_to_end_is_typed_by_what_the_broker_let_out() {
    let now = value(ValueState::Done);
    let failed = json!({"reason": "forbidden"});
    let candidates = json!([{"id": "i1", "name": "Bread"}]);
    let lost = [
        End::Error,
        End::Stops,
        End::Late,
        End::Says(json!(null)),
        End::Says(json!({"outcome": "perhaps"})),
        End::Says(json!({"outcome": "different"})),
        End::Says(json!({"outcome": "not_sent"})),
        End::Says(json!({"outcome": "not_known"})),
    ];
    for used in [false, true] {
        let expected = if used { Outcome::NotKnown } else { Outcome::NotSent };
        for end in &lost {
            assert_eq!(run(&done(), end, used), expected, "{end:?} {used}");
        }
        assert_eq!(run(&done(), &End::Says(json!({"outcome": "choose", "candidates": candidates.clone()})), used), expected, "choose for done");
        assert_eq!(run(&done(), &End::Says(json!({"outcome": "done"})), used), Outcome::Done(None));
        assert_eq!(run(&done(), &End::Says(json!({"outcome": "done", "entry": "e9"})), used), Outcome::Done(Some("e9".to_string())));
        assert_eq!(run(&done(), &End::Says(json!({"outcome": "different", "now": {"state": "done"}})), used), Outcome::Different(now.clone()));
        assert!(matches!(run(&done(), &End::Says(json!({"outcome": "refused", "failed": failed.clone()})), used), Outcome::Refused(_)));
    }
    let choose = End::Says(json!({"outcome": "choose", "candidates": candidates}));
    assert!(matches!(run(&add(), &choose, false), Outcome::Choose(c) if c.len() == 1));
    assert_eq!(run(&add(), &choose, true), Outcome::NotKnown);
}

// spec: EXT-593, EXT-594
#[test]
fn ext_593_nothing_is_asked_without_the_feature_a_form_a_valid_change_or_a_free_permit() {
    let link = Recorder::default();
    let without = net(json!([]));
    let mut bad = done();
    bad.entry = None;
    let writing = writing_net();
    for (net, negotiated, change) in [(&writing, false, &done()), (&without, true, &done()), (&writing, true, &bad)] {
        assert_eq!(write(&link, net, negotiated, "a1", change).poll(), Some(Outcome::NotSent));
        assert!(net.writes().pass("a1").is_none());
    }
    assert_eq!(look(&link, false, "a1", &done()).poll(), Some(Looked::Unanswered));
    assert!(link.sent.lock().unwrap().is_empty());
    let mut first = write(&link, &writing, true, "a1", &done());
    assert_eq!(write(&link, &writing, true, "a1", &add()).poll(), Some(Outcome::NotSent), "one change of an account at a time");
    let mut other = write(&link, &writing, true, "a2", &done());
    assert_eq!(link.sent.lock().unwrap().len(), 2);
    assert_eq!((first.poll(), other.poll()), (None, None));
    assert_eq!(link.sent.lock().unwrap()[0].0, "lists/write");
    assert_eq!(link.sent.lock().unwrap()[0].1["change"]["op"], "done");
    drop(first);
    assert!(writing.writes().pass("a1").is_none(), "a dropped change ends its permit");
}

// spec: EXT-597
#[test]
fn ext_597_a_look_has_no_permit_and_gives_the_value_of_now() {
    let (link, net) = (Recorder::default(), writing_net());
    let answers = [(Some(json!({"now": {"state": "open", "amount": "2"}})), Looked::Now(ListValue { state: ValueState::Open, amount: Some("2".into()) }, None)), (Some(json!({})), Looked::Unanswered), (None, Looked::Unanswered)];
    for (answer, expected) in answers {
        let mut looking = look(&link, true, "a1", &done());
        assert_eq!(looking.poll(), None);
        assert!(net.writes().pass("a1").is_none());
        assert_eq!(link.sent.lock().unwrap().last().unwrap().0, "lists/look");
        let reply = link.reply();
        match answer {
            Some(v) => reply.send(Ok(v)).unwrap(),
            None => drop(reply),
        }
        assert_eq!(looking.poll(), Some(expected.clone()));
        assert_eq!(looking.poll(), Some(expected));
    }
}

// spec: EXT-593
#[test]
fn ext_593_the_writing_feature_is_offered_only_to_a_manifest_with_forms() {
    let with =
        |forms: Value| serde_json::from_value::<Manifest>(json!({"id": "pinboard", "version": "1", "protocol": {"min": "1.0", "max": "1.0"}, "read_only": true, "shared_lists": {"name": "Lists", "icon": "list", "write": forms}})).unwrap();
    let features = |m: &Manifest| crate::extension::lists::features(Some(m));
    assert_eq!(features(&with(json!([]))), ["shared-lists"]);
    assert_eq!(features(&with(json!([{"method": "PUT", "path": "/a"}]))), ["shared-lists", "shared-lists-write"]);
}
