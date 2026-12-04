//! The params of `net/connect` and `http/request` (EXT-018, EXT-042): an extension names an account and a server, and
//! the host opens the connection or sends the request with the account's credentials. Nothing here carries a password
//! or a token, in either direction, and a request that sets a header with a login (`Authorization`, `Cookie`,
//! `Proxy-Authorization`) is refused by the host.

use serde::{Deserialize, Serialize};

open_enum! {
    /// What a stream opened by `net/connect` is for; the host signs in as the kind says.
    StreamKind {
        /// TCP with TLS, signed in with `LOGIN` or `AUTHENTICATE XOAUTH2`.
        Imap = "imap",
        /// TCP with TLS (or `STARTTLS`), signed in with `AUTH`.
        Smtp = "smtp",
        /// TCP with TLS and no sign-in.
        Tls = "tls",
    }
}

/// The params of `net/connect`: the account, what the stream is for, and the server, which the account's grant must
/// name (its own server or a host of the manifest).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetConnect {
    pub account: String,
    pub kind: StreamKind,
    pub host: String,
    pub port: u16,
}

/// The result of `net/connect`: the handle of the open stream. Its bytes then travel in `net/data` notifications over the
/// protocol channel itself, both ways (EXT-061): no port, no socket, nothing the helper's sandbox has to allow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetConnected {
    pub stream: u64,
}

/// The most raw bytes of one `net/data` notification (a line of the protocol stays far below its 1 MiB limit).
pub const MAX_STREAM_CHUNK: usize = 48 * 1024;
/// The most bytes one side sends on a stream before the other has acknowledged some (`net/ack`): flow control, so that
/// one stream cannot fill the channel. A side that sends more is cut off.
pub const STREAM_WINDOW: usize = 256 * 1024;

/// `net/data`, both ways: bytes of the stream as base64, at most [`MAX_STREAM_CHUNK`] raw.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetData {
    pub stream: u64,
    pub data_base64: String,
}

/// `net/ack`, both ways: the receiver has taken `bytes` of the stream's data and the sender may send that many more.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetAck {
    pub stream: u64,
    pub bytes: u64,
}

/// `net/close`, both ways: the stream ends.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetClose {
    pub stream: u64,
}

/// One header of an HTTP request or answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Header {
    pub name: String,
    pub value: String,
}

fn follow_by_default() -> bool {
    true
}

/// The params of `http/request`: the request without credentials. The body is text; a binary body is a blob handle later.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HttpRequest {
    pub account: String,
    pub method: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub headers: Vec<Header>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    /// Follow a redirect (the host checks each address against the grant); default true.
    #[serde(default = "follow_by_default")]
    pub follow: bool,
}

/// The result of `http/request`. `body_base64` is the answer's body as base64 (it can be binary).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HttpResponse {
    pub status: u16,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub headers: Vec<Header>,
    #[serde(default)]
    pub body_base64: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn ext_018_net_connect_names_account_kind_host_and_port_and_round_trips() {
        let c = NetConnect { account: "work".into(), kind: StreamKind::Imap, host: "imap.example.com".into(), port: 993 };
        let v = serde_json::to_value(&c).unwrap();
        assert_eq!(v, json!({"account": "work", "kind": "imap", "host": "imap.example.com", "port": 993}));
        assert_eq!(serde_json::from_value::<NetConnect>(v).unwrap(), c);
        let r = NetConnected { stream: 7 };
        let v = serde_json::to_value(&r).unwrap();
        assert_eq!(v, json!({"stream": 7}));
        assert_eq!(serde_json::from_value::<NetConnected>(v).unwrap(), r);
    }

    #[test]
    fn ext_061_the_stream_messages_round_trip_and_the_chunk_fits_a_line() {
        let d = NetData { stream: 3, data_base64: "aGk=".into() };
        assert_eq!(serde_json::to_value(&d).unwrap(), json!({"stream": 3, "data_base64": "aGk="}));
        assert_eq!(serde_json::from_value::<NetData>(serde_json::to_value(&d).unwrap()).unwrap(), d);
        assert_eq!(serde_json::to_value(NetAck { stream: 3, bytes: 2 }).unwrap(), json!({"stream": 3, "bytes": 2}));
        assert_eq!(serde_json::to_value(NetClose { stream: 3 }).unwrap(), json!({"stream": 3}));
        // base64 grows by a third; a full chunk stays far below the 1 MiB line
        assert!(MAX_STREAM_CHUNK.div_ceil(3) * 4 < crate::framing::MAX_LINE / 8);
        const { assert!(STREAM_WINDOW >= 2 * MAX_STREAM_CHUNK) };
    }

    #[test]
    fn ext_018_an_unknown_stream_kind_is_other_and_not_an_error() {
        let c: NetConnect = serde_json::from_value(json!({"account": "a", "kind": "pop3", "host": "h", "port": 995})).unwrap();
        assert_eq!(c.kind, StreamKind::Other("pop3".into()));
        assert_eq!(StreamKind::Tls.as_str(), "tls");
    }

    #[test]
    fn ext_018_http_request_has_headers_and_a_body_but_no_field_for_a_password_or_token() {
        let r = HttpRequest { account: "a".into(), method: "PUT".into(), url: "https://dav.example.com/c".into(), headers: vec![Header { name: "Depth".into(), value: "1".into() }], body: Some("<x/>".into()), follow: false };
        let v = serde_json::to_value(&r).unwrap();
        let mut keys: Vec<_> = v.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        assert_eq!(keys, ["account", "body", "follow", "headers", "method", "url"]);
        assert_eq!(serde_json::from_value::<HttpRequest>(v).unwrap(), r);
        // a field the extension sends anyway is dropped, never kept
        let r2: HttpRequest = serde_json::from_value(json!({"account": "a", "method": "GET", "url": "https://h/", "password": "hunter2", "token": "t"})).unwrap();
        assert!(r2.follow && r2.headers.is_empty() && r2.body.is_none());
        let text = serde_json::to_string(&r2).unwrap();
        assert!(!text.contains("hunter2") && !text.contains("\"token\""));
    }

    #[test]
    fn ext_018_http_response_round_trips_with_the_body_as_base64() {
        let r = HttpResponse { status: 207, headers: vec![Header { name: "ETag".into(), value: "\"a\"".into() }], body_base64: "PHg+".into() };
        assert_eq!(serde_json::from_value::<HttpResponse>(serde_json::to_value(&r).unwrap()).unwrap(), r);
        let empty: HttpResponse = serde_json::from_value(json!({"status": 204})).unwrap();
        assert_eq!(empty, HttpResponse { status: 204, headers: vec![], body_base64: String::new() });
    }
}
