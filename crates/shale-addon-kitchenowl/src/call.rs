//! The three writing requests (KOW-024), and the only place of the crate that names a method that writes. Each is a form of the
//! manifest; the host lets one through for each change (EXT-594). Only known fields are sent, the server refuses others.

use crate::account::AccountConfig;
use crate::net::{body_of, failure, Failure, Net};
use serde_json::{json, Value};
use shale_source_protocol::framing::{RpcError, INVALID_PARAMS};
use shale_source_protocol::{Header, HttpRequest};

/// One writing request.
#[derive(Debug, Clone, Copy)]
pub enum Call<'a> {
    /// Puts an item on the list; one that is on it already is left as it is.
    Add { list: u64, name: &'a str, amount: Option<&'a str> },
    /// The amount of an entry, and nothing else of it.
    Amount { list: u64, item: u64, text: &'a str },
    /// Ticks off, as the official app does: with the time in milliseconds.
    TickOff { list: u64, item: u64, at: u64 },
}

/// How a writing request ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Sent {
    /// The server answered as a KitchenOwl; what it did is only known by reading again.
    Answered,
    Refused(Failure),
    /// The host did not send it.
    NotSent,
    NotKnown,
}

impl Call<'_> {
    fn parts(&self) -> (&'static str, String, Value) {
        match *self {
            Call::Add { list, name, amount } => {
                let mut body = json!({ "name": name });
                if let Some(amount) = amount {
                    body["description"] = json!(amount);
                }
                ("POST", format!("shoppinglist/{list}/add-item-by-name"), body)
            }
            Call::Amount { list, item, text } => ("PUT", format!("shoppinglist/{list}/item/{item}"), json!({ "description": text })),
            Call::TickOff { list, item, at } => ("DELETE", format!("shoppinglist/{list}/item"), json!({ "item_id": item, "removed_at": at })),
        }
    }

    fn request(&self, account: &AccountConfig) -> HttpRequest {
        let (method, tail, body) = self.parts();
        let header = |name: &str| Header { name: name.into(), value: "application/json".into() };
        HttpRequest {
            account: account.id.clone(),
            method: method.into(),
            url: account.base.api(&tail),
            headers: vec![header("Accept"), header("Content-Type")],
            body: Some(body.to_string()),
            follow: false,
            to_blob: false,
            from_input: None,
            from_output: None,
            tail_bytes: None,
        }
    }
}

/// Whether the host says that it did not send the request.
fn kept_back(error: &RpcError) -> bool {
    error.code == INVALID_PARAMS || error.message.contains("the request was not sent") || error.message.contains("this add-on only reads")
}

/// Sends `call` once. Nothing is tried again.
pub fn send(net: &dyn Net, account: &AccountConfig, call: Call<'_>) -> Sent {
    let answer = match net.http(&call.request(account)) {
        Ok(answer) => answer,
        Err(error) if kept_back(&error) => return Sent::NotSent,
        Err(_) => return Sent::NotKnown,
    };
    let body = body_of(&answer);
    match answer.status {
        200 if body.as_ref().is_some_and(Value::is_object) => Sent::Answered,
        400..=499 => Sent::Refused(failure(answer.status, body.as_ref())),
        _ => Sent::NotKnown,
    }
}
