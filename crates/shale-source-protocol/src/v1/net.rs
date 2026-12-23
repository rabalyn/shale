//! The params of `net/connect` and `http/request` (EXT-018, EXT-042): an extension names an account and a server, and
//! the host opens the connection or sends the request with the account's credentials. Nothing here carries a password
//! or a token, in either direction, and a request that sets a header with a login (`Authorization`, `Cookie`,
//! `Proxy-Authorization`, `x-api-key`) is refused by the host.

use super::model::BlobHandle;
use crate::validate::{check_id, check_len, check_text, fail, Validate, ValidationError, MAX_SMALL_LIST, MAX_TEXT};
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

/// `net/close`, both ways: the stream ends. When the host ended it because of a limit (idle too long, the byte budget of
/// the run), `reason` says which in words; it is absent when the stream ended in the ordinary way.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetClose {
    pub stream: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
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
    /// Feature `http-blob` (EXT-101): the host puts the answer's body in its spool and answers with a `blob` instead of
    /// the bytes; the host refuses a body over the cap. No file travels in a message.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub to_blob: bool,
    /// Feature `sinks` (EXT-134): the body is the file of this name below the run's input folder, a copy that `sink/open` made in this run
    /// (the `spool_path` it answered with). The host streams it, so a file of any size up to the sink's cap goes without a line carrying
    /// it. Not together with `body`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_input: Option<String>,
    /// Feature `sinks` (EXT-134): the body is the file of this name below the run's **output** folder, which the helper wrote itself (a page of a size no
    /// message can carry). The host streams it after checking that it is a plain file within the sink's cap. Not together with `body` or `from_input`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_output: Option<String>,
    /// Feature `http-tail` (EXT-418): the host keeps in memory only the last `tail_bytes` bytes of the answer's body (1 to [`MAX_TAIL_BYTES`]) and answers
    /// them with `tail_of`, the length of the whole body. Only with `GET`; not together with `body`, `to_blob`, `from_input` or `from_output`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tail_bytes: Option<u32>,
}

/// The longest request body, in bytes.
pub const MAX_HTTP_BODY: usize = 512 * 1024;
/// The most bytes `tail_bytes` can ask for (EXT-418).
pub const MAX_TAIL_BYTES: u32 = 65536;
/// The most bytes of one answer the host reads when a request has `tail_bytes` (EXT-418); more ends the request with the words of a too big answer.
pub const MAX_TAIL_READ: u64 = 32 * 1024 * 1024;

impl Validate for HttpRequest {
    /// Shape and size only; the grant, the credentials and the headers that carry a login are the host's checks.
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("http.account", &self.account)?;
        if self.method.is_empty() || !self.method.bytes().all(|b| b.is_ascii_alphabetic()) || self.method.len() > 16 {
            return Err(fail("http.method", "is not a method name"));
        }
        if self.url.is_empty() {
            return Err(fail("http.url", "is empty"));
        }
        if self.url.chars().any(char::is_control) {
            return Err(fail("http.url", "has a control character"));
        }
        check_text("http.url", &self.url, MAX_TEXT)?;
        check_len("http.headers", self.headers.len(), MAX_SMALL_LIST)?;
        for h in &self.headers {
            check_id("http.headers.name", &h.name)?;
            check_text("http.headers.value", &h.value, MAX_TEXT)?;
            if h.value.contains(['\r', '\n']) {
                return Err(fail("http.headers.value", "has a line break"));
            }
        }
        if let Some(b) = &self.body {
            check_text("http.body", b, MAX_HTTP_BODY)?;
        }
        if self.from_output.is_some() && (self.body.is_some() || self.from_input.is_some()) {
            return Err(fail("http.from_output", "is given with a body or from_input"));
        }
        for (field, name) in [("http.from_input", &self.from_input), ("http.from_output", &self.from_output)] {
            let Some(name) = name else { continue };
            if self.body.is_some() {
                return Err(fail(field, "is given with a body"));
            }
            if name.is_empty() || name.len() > 128 || name.starts_with('.') || !name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_')) {
                return Err(fail(field, "is not a plain file name"));
            }
        }
        self.validate_tail()
    }
}

impl HttpRequest {
    /// EXT-418: `tail_bytes` is 1 to [`MAX_TAIL_BYTES`], with `GET` only, and not with a body, a blob or a file.
    fn validate_tail(&self) -> Result<(), ValidationError> {
        let Some(tail) = self.tail_bytes else { return Ok(()) };
        if tail == 0 || tail > MAX_TAIL_BYTES {
            return Err(fail("http.tail_bytes", "is outside 1 to 65536"));
        }
        if !self.method.eq_ignore_ascii_case("GET") {
            return Err(fail("http.tail_bytes", "is given with a method other than GET"));
        }
        if self.body.is_some() || self.to_blob || self.from_input.is_some() || self.from_output.is_some() {
            return Err(fail("http.tail_bytes", "is given with a body, to_blob, from_input or from_output"));
        }
        Ok(())
    }
}

/// The result of `http/request`. `body_base64` is the answer's body as base64 (it can be binary).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HttpResponse {
    pub status: u16,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub headers: Vec<Header>,
    #[serde(default)]
    pub body_base64: String,
    /// The body in the host's spool when the request had `to_blob` (feature `http-blob`, EXT-101); `body_base64` is
    /// then empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blob: Option<BlobHandle>,
    /// Feature `http-read` (EXT-110): the body was more than one protocol line, so the host keeps it and the add-on reads
    /// it with `http/read`; `body_base64` is then empty and `blob` absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub large: Option<LargeBody>,
    /// Feature `http-tail` (EXT-418): the request had `tail_bytes`, `body_base64` holds only the last bytes of the body and this is the length of the
    /// whole body in bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tail_of: Option<u64>,
}

/// The most raw bytes of one `http/read` chunk (EXT-110); as base64 it is about 683 KiB, below the line limit.
pub const MAX_READ_CHUNK: usize = 512 * 1024;
/// The biggest body of an `http/request` the host keeps for `http/read`, in bytes (EXT-110).
pub const MAX_LARGE_BODY: u64 = 64 * 1024 * 1024;

/// A big answer the host keeps for its add-on (feature `http-read`, EXT-110): an opaque handle of the host and the size and
/// SHA-256 of the whole body, which the add-on checks after it read to the end.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LargeBody {
    pub handle: u64,
    pub size: u64,
    /// 64 lowercase hex digits.
    pub sha256: String,
}

impl Validate for LargeBody {
    fn validate(&self) -> Result<(), ValidationError> {
        if self.size == 0 || self.size > MAX_LARGE_BODY {
            return Err(fail("http.large.size", "is zero or over the cap"));
        }
        if self.sha256.len() != 64 || !self.sha256.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
            return Err(fail("http.large.sha256", "is not 64 lowercase hex digits"));
        }
        Ok(())
    }
}

/// The params of `http/read` (EXT-110): the handle of the add-on's own answer and where to start.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HttpRead {
    pub handle: u64,
    pub offset: u64,
}

/// The result of `http/read`: at most [`MAX_READ_CHUNK`] raw bytes as base64, and whether they reach the end of the body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HttpChunk {
    pub data_base64: String,
    pub eof: bool,
}

impl Validate for HttpChunk {
    fn validate(&self) -> Result<(), ValidationError> {
        if self.data_base64.len() > MAX_READ_CHUNK.div_ceil(3) * 4 {
            return Err(fail("http.chunk.data_base64", "is longer than a chunk"));
        }
        if !self.data_base64.len().is_multiple_of(4) || !self.data_base64.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=')) {
            return Err(fail("http.chunk.data_base64", "is not base64"));
        }
        Ok(())
    }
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
        assert_eq!(serde_json::to_value(NetClose { stream: 3, reason: None }).unwrap(), json!({"stream": 3}));
        let limited = NetClose { stream: 3, reason: Some("idle".into()) };
        assert_eq!(serde_json::to_value(&limited).unwrap(), json!({"stream": 3, "reason": "idle"}));
        assert_eq!(serde_json::from_value::<NetClose>(json!({"stream": 3, "reason": "idle"})).unwrap(), limited);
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
        let r = HttpRequest {
            account: "a".into(),
            method: "PUT".into(),
            url: "https://dav.example.com/c".into(),
            headers: vec![Header { name: "Depth".into(), value: "1".into() }],
            body: Some("<x/>".into()),
            follow: false,
            to_blob: false,
            from_input: None,
            from_output: None,
            tail_bytes: None,
        };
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
        let r = HttpResponse { status: 207, headers: vec![Header { name: "ETag".into(), value: "\"a\"".into() }], body_base64: "PHg+".into(), blob: None, large: None, tail_of: None };
        assert_eq!(serde_json::from_value::<HttpResponse>(serde_json::to_value(&r).unwrap()).unwrap(), r);
        let empty: HttpResponse = serde_json::from_value(json!({"status": 204})).unwrap();
        assert_eq!(empty, HttpResponse { status: 204, headers: vec![], body_base64: String::new(), blob: None, large: None, tail_of: None });
    }

    fn request() -> HttpRequest {
        HttpRequest {
            account: "a".into(),
            method: "GET".into(),
            url: "https://z.example/api/v1/attachments/9".into(),
            headers: vec![Header { name: "Accept".into(), value: "*/*".into() }],
            body: None,
            follow: true,
            to_blob: true,
            from_input: None,
            from_output: None,
            tail_bytes: None,
        }
    }

    // spec: EXT-101
    #[test]
    fn ext_101_a_request_to_a_blob_is_answered_with_a_handle_and_no_bytes() {
        let r = request();
        let v = serde_json::to_value(&r).unwrap();
        assert_eq!(v["to_blob"], json!(true));
        assert_eq!(serde_json::from_value::<HttpRequest>(v).unwrap(), r);
        let plain = HttpRequest { to_blob: false, ..request() };
        assert!(serde_json::to_value(&plain).unwrap().get("to_blob").is_none(), "a 1.0 request is unchanged on the wire");
        assert!(!serde_json::from_value::<HttpRequest>(json!({"account": "a", "method": "GET", "url": "https://h/"})).unwrap().to_blob);
        let blob = BlobHandle { path: "spool/a1/file.bin".into(), size: 12, sha256: "ab".repeat(32) };
        let a = HttpResponse { status: 200, headers: vec![], body_base64: String::new(), blob: Some(blob.clone()), large: None, tail_of: None };
        let v = serde_json::to_value(&a).unwrap();
        assert_eq!(v["blob"]["size"], json!(12));
        assert_eq!(serde_json::from_value::<HttpResponse>(v).unwrap(), a);
        a.blob.unwrap().validate().unwrap();
        assert!(serde_json::to_value(HttpResponse { blob: None, ..a_default() }).unwrap().get("blob").is_none());
    }

    fn a_default() -> HttpResponse {
        HttpResponse { status: 200, headers: vec![], body_base64: String::new(), blob: None, large: None, tail_of: None }
    }

    // spec: EXT-101
    #[test]
    fn ext_101_an_http_request_is_checked_for_shape_and_size() {
        request().validate().unwrap();
        let bad = |f: &dyn Fn(&mut HttpRequest)| {
            let mut r = request();
            f(&mut r);
            r.validate().unwrap_err().field
        };
        assert_eq!(bad(&|r| r.account.clear()), "http.account");
        assert_eq!(bad(&|r| r.method = "GE T".into()), "http.method");
        assert_eq!(bad(&|r| r.method.clear()), "http.method");
        assert_eq!(bad(&|r| r.url.clear()), "http.url");
        assert_eq!(bad(&|r| r.url = "https://h/\n".into()), "http.url");
        assert_eq!(bad(&|r| r.url = format!("https://h/{}", "a".repeat(MAX_TEXT))), "http.url");
        assert_eq!(bad(&|r| r.headers = vec![Header { name: "A".into(), value: String::new() }; MAX_SMALL_LIST + 1]), "http.headers");
        assert_eq!(bad(&|r| r.headers[0].value = "a\r\nX: y".into()), "http.headers.value");
        assert_eq!(bad(&|r| r.headers[0].name.clear()), "http.headers.name");
        assert_eq!(bad(&|r| r.body = Some("x".repeat(MAX_HTTP_BODY + 1))), "http.body");
    }

    // spec: EXT-110
    #[test]
    fn ext_110_a_large_answer_has_a_handle_size_and_hash_and_no_body_and_a_small_one_is_unchanged() {
        let big = HttpResponse { status: 200, headers: vec![], body_base64: String::new(), blob: None, large: Some(LargeBody { handle: 3, size: 600_000, sha256: "cd".repeat(32) }), tail_of: None };
        let v = serde_json::to_value(&big).unwrap();
        assert_eq!(v["large"], json!({"handle": 3, "size": 600_000, "sha256": "cd".repeat(32)}));
        assert!(v.get("blob").is_none());
        assert_eq!(serde_json::from_value::<HttpResponse>(v).unwrap(), big);
        big.large.as_ref().unwrap().validate().unwrap();
        assert!(serde_json::to_value(a_default()).unwrap().get("large").is_none(), "a 1.0 answer is unchanged on the wire");
        let bad = |f: &dyn Fn(&mut LargeBody)| {
            let mut l = big.large.clone().unwrap();
            f(&mut l);
            l.validate().unwrap_err().field
        };
        assert_eq!(bad(&|l| l.size = 0), "http.large.size");
        assert_eq!(bad(&|l| l.size = MAX_LARGE_BODY + 1), "http.large.size");
        assert_eq!(bad(&|l| l.sha256 = "AB".repeat(32)), "http.large.sha256");
        assert_eq!(bad(&|l| l.sha256 = "ab".into()), "http.large.sha256");
    }

    // spec: EXT-110
    #[test]
    fn ext_110_http_read_round_trips_and_a_chunk_is_at_most_512_kib_and_fits_a_line() {
        let r = HttpRead { handle: 3, offset: 524_288 };
        let v = serde_json::to_value(&r).unwrap();
        assert_eq!(v, json!({"handle": 3, "offset": 524_288}));
        assert_eq!(serde_json::from_value::<HttpRead>(v).unwrap(), r);
        assert!(serde_json::from_value::<HttpRead>(json!({"handle": 3})).is_err(), "the offset is required");
        assert!(serde_json::from_value::<HttpRead>(json!({"handle": "../vault/a.md", "offset": 0})).is_err(), "a handle is a number, never a path");
        let full = HttpChunk { data_base64: "A".repeat(MAX_READ_CHUNK.div_ceil(3) * 4), eof: false };
        full.validate().unwrap();
        assert_eq!(serde_json::from_value::<HttpChunk>(serde_json::to_value(&full).unwrap()).unwrap(), full);
        assert!(serde_json::to_string(&full).unwrap().len() < crate::framing::MAX_LINE, "a full chunk stays below the line limit");
        let over = HttpChunk { data_base64: "A".repeat(MAX_READ_CHUNK.div_ceil(3) * 4 + 4), eof: true };
        assert_eq!(over.validate().unwrap_err().field, "http.chunk.data_base64");
        assert!(HttpChunk { data_base64: "a!bc".into(), eof: true }.validate().is_err());
        assert!(HttpChunk { data_base64: "abc".into(), eof: true }.validate().is_err());
        assert!(HttpChunk { data_base64: String::new(), eof: true }.validate().is_ok());
    }

    // spec: EXT-418
    #[test]
    fn ext_418_a_read_of_the_end_is_a_get_of_1_to_65536_bytes_with_no_body_blob_or_file() {
        let read = || HttpRequest { method: "GET".into(), body: None, to_blob: false, tail_bytes: Some(MAX_TAIL_BYTES), ..request() };
        read().validate().unwrap();
        HttpRequest { tail_bytes: Some(1), method: "get".into(), ..read() }.validate().unwrap();
        let bad = |f: &dyn Fn(&mut HttpRequest)| {
            let mut r = read();
            f(&mut r);
            r.validate().unwrap_err().field
        };
        assert_eq!(bad(&|r| r.tail_bytes = Some(0)), "http.tail_bytes");
        assert_eq!(bad(&|r| r.tail_bytes = Some(MAX_TAIL_BYTES + 1)), "http.tail_bytes");
        for method in ["POST", "PUT", "PATCH", "DELETE", "HEAD"] {
            assert_eq!(bad(&|r| r.method = method.into()), "http.tail_bytes", "{method}");
        }
        assert_eq!(bad(&|r| r.body = Some("x".into())), "http.tail_bytes");
        assert_eq!(bad(&|r| r.to_blob = true), "http.tail_bytes");
        assert!(bad(&|r| r.from_input = Some("a.txt".into())).starts_with("http."));
        assert!(bad(&|r| r.from_output = Some("a.txt".into())).starts_with("http."));
    }

    // spec: EXT-418
    #[test]
    fn ext_418_the_answer_gives_the_length_of_the_whole_body_and_the_new_fields_are_absent_otherwise() {
        let tail = HttpResponse { body_base64: "aGk=".into(), tail_of: Some(70_000), ..a_default() };
        let v = serde_json::to_value(&tail).unwrap();
        assert_eq!(v["tail_of"], json!(70_000));
        assert_eq!(serde_json::from_value::<HttpResponse>(v).unwrap(), tail);
        assert!(serde_json::to_value(a_default()).unwrap().get("tail_of").is_none());
        assert!(serde_json::to_value(request()).unwrap().get("tail_bytes").is_none(), "an earlier request is unchanged on the wire");
    }
}
