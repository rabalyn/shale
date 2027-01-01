//! What a waiting change of a shared list holds, and what the protocol and the view make of it (EXT-596, EXT-598). The values on the disk are
//! the protocol's [`ListValue`]; the operation is derived from them, so that a change that is turned round is a change too.

use crate::list_model as view;
use crate::waiting_changes::{Change, Reason, Refusal};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{ChangeOp, ListCandidate, ListChange, ListValue, ListsFailure, ListsReason, ValueState};

/// The kind and the field of every change of a list.
pub const KIND: &str = "list";
pub const FIELD: &str = "entry";
/// Starts the id of an entry that so far exists only as a waiting change; no id of a server has a control character.
pub const WAITING: char = '\u{1}';

/// The one thing a change is about, as written into its target.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Target {
    /// Stands for the address of the server: a change is never sent to another one.
    pub server: String,
    pub list: String,
    /// The id of the entry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<String>,
    /// For an entry to be added: the name without case.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

pub fn server_of(url: &str) -> String {
    crate::digest::sha256_hex(url.as_bytes()).chars().take(16).collect()
}

impl Target {
    pub fn of_entry(server: &str, list: &str, entry: &str) -> Target {
        Target { server: server.to_string(), list: list.to_string(), entry: Some(entry.to_string()), name: None }
    }

    pub fn added(server: &str, list: &str, name: &str) -> Target {
        Target { server: server.to_string(), list: list.to_string(), entry: None, name: Some(name.to_lowercase()) }
    }

    pub fn text(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    pub fn of(change: &Change) -> Option<Target> {
        serde_json::from_str(&change.target).ok()
    }

    /// The id the view knows the entry by.
    pub fn shown_id(&self) -> String {
        match &self.entry {
            Some(id) => id.clone(),
            None => format!("{WAITING}{}", self.name.as_deref().unwrap_or("")),
        }
    }
}

pub fn value(state: ValueState, amount: Option<String>) -> ListValue {
    ListValue { state, amount }
}

pub fn json_of(v: &ListValue) -> Value {
    serde_json::to_value(v).unwrap_or(Value::Null)
}

pub fn value_of(v: &Value) -> Option<ListValue> {
    serde_json::from_value(v.clone()).ok()
}

/// Where the time the entry was added stands in a change on the disk: beside the value seen, which is read without it.
const ADDED_AT: &str = "added_at";

/// The value seen as it is kept, with the time the entry was added where that is known.
pub fn kept(seen: &ListValue, added_at: Option<&str>) -> Value {
    let mut kept = json_of(seen);
    if let (Some(at), Some(map)) = (added_at, kept.as_object_mut()) {
        map.insert(ADDED_AT.to_string(), Value::from(at));
    }
    kept
}

/// The request for these values; none when the protocol has no such change.
pub fn protocol(target: &Target, label: &str, seen: &ListValue, wanted: &ListValue) -> Option<ListChange> {
    let op = match (&target.entry, &seen.state, &wanted.state) {
        (None, _, _) => ChangeOp::Add,
        (Some(_), ValueState::Open, ValueState::Done) => ChangeOp::Done,
        (Some(_), ValueState::Done | ValueState::Absent, ValueState::Open) => ChangeOp::Reopen,
        (Some(_), ValueState::Open, ValueState::Open) => ChangeOp::Amount,
        _ => return None,
    };
    let name = target.entry.is_none().then(|| label.to_string());
    let change = ListChange { op, list: target.list.clone(), entry: target.entry.clone(), name, seen: seen.clone(), wanted: wanted.clone(), seen_added_at: None };
    change.validate().is_ok().then_some(change)
}

pub fn protocol_of(change: &Change) -> Option<ListChange> {
    let mut request = protocol(&Target::of(change)?, &change.label, &value_of(&change.seen)?, &value_of(&change.wanted)?)?;
    // only a tick-off removes an entry, so only it has to know which adding of it was seen (KOW-009)
    if request.op == ChangeOp::Done {
        request.seen_added_at = change.seen.get(ADDED_AT).and_then(Value::as_str).map(str::to_string);
    }
    Some(request)
}

/// What the server holds once `change` is done: ticking off keeps the amount.
pub fn after(change: &Change) -> Option<ListValue> {
    let mut wanted = value_of(&change.wanted)?;
    if wanted.state == ValueState::Done {
        wanted.amount = value_of(&change.seen)?.amount;
    }
    Some(wanted)
}

/// The server's value of now as it is compared with the two of `change`: an amount the change does not speak of is left out.
pub fn normalise(change: &Change, mut now: ListValue) -> ListValue {
    let (Some(wanted), Some(target)) = (value_of(&change.wanted), Target::of(change)) else { return now };
    let done = wanted.state == ValueState::Done && now.state == ValueState::Done;
    let added = target.entry.is_none() && wanted.amount.is_none() && now.state == ValueState::Open;
    if done || added {
        now.amount = None;
    }
    now
}

/// How a change with several known things to choose from is kept: as a value of the server that none of its own equals.
pub fn choose_json(candidates: &[ListCandidate]) -> Value {
    json!({ "choose": candidates })
}

pub fn choices(v: &Value) -> Option<Vec<ListCandidate>> {
    serde_json::from_value(v.get("choose")?.clone()).ok()
}

/// A refusal of the server as it is kept: a word for the reason, then the server's words.
pub fn reason(failure: &ListsFailure) -> Reason {
    let (why, code) = match &failure.reason {
        ListsReason::RefusedKey => (Refusal::NotAllowed, "key"),
        ListsReason::Forbidden => (Refusal::NotAllowed, "forbidden"),
        ListsReason::Gone => (Refusal::NotThere, "gone"),
        ListsReason::TooOld => (Refusal::NotAccepted, "old"),
        ListsReason::TooNew => (Refusal::NotAccepted, "new"),
        ListsReason::NameTooLong => (Refusal::NotAccepted, "name_long"),
        ListsReason::AmountTooLong => (Refusal::NotAccepted, "amount_long"),
        ListsReason::NameNotClear => (Refusal::NotAccepted, "name_unclear"),
        ListsReason::TooMany => (Refusal::NotAccepted, "too_many"),
        ListsReason::Offline | ListsReason::Other(_) => (Refusal::Other, "other"),
    };
    let words = super::convert::line(failure.text.as_deref().unwrap_or(""), 200);
    Reason::new(why, &format!("{code}:{words}"))
}

pub fn why_of(reason: &Reason) -> view::Why {
    let (code, words) = reason.text.split_once(':').unwrap_or(("other", &reason.text));
    match code {
        "key" => view::Why::RefusedKey,
        "forbidden" => view::Why::Forbidden,
        "gone" => view::Why::Gone,
        "old" => view::Why::TooOld,
        "new" => view::Why::TooNew,
        "name_long" => view::Why::NameTooLong,
        "amount_long" => view::Why::AmountTooLong,
        "name_unclear" => view::Why::NameNotClear,
        "too_many" => view::Why::TooMany,
        _ => view::Why::Other(words.to_string()),
    }
}

pub fn view_state(state: &ValueState) -> Option<view::State> {
    match state {
        ValueState::Open => Some(view::State::Open),
        ValueState::Done => Some(view::State::Done),
        ValueState::Absent => None,
        ValueState::Other(_) => Some(view::State::Unknown),
    }
}

pub fn view_value(v: &ListValue) -> view::Value {
    let amount = v.amount.as_deref().map(|a| super::convert::line(a, shale_source_protocol::MAX_LIST_RAW));
    view::Value { state: view_state(&v.state), amount }
}
