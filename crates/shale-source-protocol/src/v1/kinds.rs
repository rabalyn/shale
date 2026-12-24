//! What an add-on sends to the host, and in which kind (EXT-455, #1599): a request, which the host answers, or a notification, which it does not. One
//! method is one of the two; the host takes a method sent as the other one for a mistake and drops it, so a sender that gets this wrong is silently not
//! heard. The add-ons' outbox, the pretend host of their tests and the host's checks all read this table.

use super::chat_cmd::{CHAT_ROOMS, CHAT_UPDATE};
use super::chat_session::{ACCOUNT_SESSION, NET_ALLOW};
use super::forge_req::FORGE_CHANGED;
use super::methods::{BLOB_PUT, CHANGES, DEVICE_STATE, HTTP_READ, HTTP_REQUEST, NET_ACK, NET_CLOSE, NET_CONNECT, NET_DATA, NOTIFY, OAUTH_START, PROGRESS, VAULT_LIST, VAULT_PROPOSE, VAULT_RETIRE, VAULT_STATE};
use super::sink::{SINK_ENTRIES, SINK_OPEN};

/// The kind of a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Request,
    Notification,
}

/// One method an add-on may send: the name of its constant (the guard of the add-ons' sources reads it), the method and its kind.
#[derive(Debug, Clone, Copy)]
pub struct Sent {
    pub constant: &'static str,
    pub method: &'static str,
    pub kind: Kind,
}

macro_rules! sent {
    ($($kind:ident: $($constant:ident),+;)+) => {
        /// Every method an add-on sends to the host.
        pub const FROM_ADDON: &[Sent] = &[$($(Sent { constant: stringify!($constant), method: $constant, kind: Kind::$kind },)+)+];
    };
}

sent! {
    Request: OAUTH_START, VAULT_PROPOSE, BLOB_PUT, NET_CONNECT, HTTP_REQUEST, HTTP_READ, VAULT_LIST, VAULT_RETIRE, VAULT_STATE, DEVICE_STATE, SINK_ENTRIES, SINK_OPEN, ACCOUNT_SESSION, NET_ALLOW;
    Notification: CHANGES, CHAT_ROOMS, CHAT_UPDATE, FORGE_CHANGED, PROGRESS, NOTIFY, NET_DATA, NET_ACK, NET_CLOSE;
}

/// The kind an add-on sends `method` in; none for a method no add-on sends.
pub fn kind_from_addon(method: &str) -> Option<Kind> {
    FROM_ADDON.iter().find(|s| s.method == method).map(|s| s.kind)
}

/// Why `method` must not be sent as `kind`: it is one of the other kind. A method the table does not know passes: the host refuses it itself.
pub fn wrong_kind(method: &str, kind: Kind) -> Option<String> {
    let right = kind_from_addon(method).filter(|k| *k != kind)?;
    let (right, wrong) = match right {
        Kind::Request => ("a request", "a notification"),
        Kind::Notification => ("a notification", "a request"),
    };
    Some(format!("{method} is {right} and must not be sent as {wrong}: the host would drop it"))
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: EXT-455
    #[test]
    fn ext_455_every_method_an_add_on_sends_has_exactly_one_kind() {
        for sent in FROM_ADDON {
            assert_eq!(FROM_ADDON.iter().filter(|s| s.method == sent.method).count(), 1, "{}", sent.method);
        }
        assert_eq!(kind_from_addon(ACCOUNT_SESSION), Some(Kind::Request));
        assert!(wrong_kind(ACCOUNT_SESSION, Kind::Notification).unwrap().contains("request"));
        assert!(wrong_kind(PROGRESS, Kind::Request).is_some());
        assert_eq!((wrong_kind(ACCOUNT_SESSION, Kind::Request), wrong_kind("no/such", Kind::Request)), (None, None));
    }
}
