//! JSON-RPC 2.0 messages and their framing: one JSON object per line (EXT-003).

use serde_json::{json, Map, Value};
use std::fmt;
use std::io::{BufRead, Write};

/// The longest line, in bytes without its newline: 1 MiB. Copied from `MAX_LINE` of Shale's `src/instance.rs` (the
/// instance socket), because this crate may not depend on Shale; the two numbers are meant to stay equal.
pub const MAX_LINE: usize = 1024 * 1024;

pub const PARSE_ERROR: i64 = -32700;
pub const INVALID_REQUEST: i64 = -32600;
pub const METHOD_NOT_FOUND: i64 = -32601;
pub const INVALID_PARAMS: i64 = -32602;
pub const INTERNAL_ERROR: i64 = -32603;
/// `ssp/hello` found no protocol major both sides speak (EXT-004).
pub const NO_COMMON_VERSION: i64 = -32001;
/// The host did not send a request of its own because its line would be longer than [`MAX_LINE`] (EXT-201); `data` is `{"bytes": N}`, the size the line would have had. It is the
/// error of a reply inside the host and **never goes over the wire**: the host's error answer to a helper is `INTERNAL_ERROR`, and the host turns this code into `INTERNAL_ERROR`
/// where it takes a helper's answer, so that an add-on cannot make a push look as if nothing was sent.
pub const MESSAGE_TOO_LONG: i64 = -32002;
/// The host's request was handed to the link's writer and the add-on stopped (or the answer's sender is gone) before an answer came, so **it is not known whether the add-on took it**
/// (#1541, EXT-325). A request that never went to the add-on (no link, too long, still queued, refused by the host) and an error answer of the add-on itself are certain and carry
/// other codes. Like [`MESSAGE_TOO_LONG`] it is the error of a reply inside the host and **never goes over the wire**: the host turns it into `INTERNAL_ERROR` where it takes a
/// helper's answer, so that an add-on cannot make a failure look like a doubt, or the other way round.
pub const ANSWER_MISSING: i64 = -32003;

/// `device/state` cannot give or replace a document: its file is damaged or written by a newer version. It is kept; nothing is
/// read as empty and nothing is overwritten (EXT-488).
pub const STATE_DAMAGED: i64 = -32004;

/// The id of a request: a number or a string, as in JSON-RPC.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Id {
    Number(i64),
    Text(String),
}

impl Id {
    fn to_value(&self) -> Value {
        match self {
            Id::Number(n) => json!(n),
            Id::Text(s) => json!(s),
        }
    }
    fn from_value(v: &Value) -> Option<Id> {
        match v {
            Value::Number(n) => n.as_i64().map(Id::Number),
            Value::String(s) => Some(Id::Text(s.clone())),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
    pub data: Option<Value>,
}

impl RpcError {
    pub fn new(code: i64, message: impl Into<String>) -> RpcError {
        RpcError { code, message: message.into(), data: None }
    }
}

impl fmt::Display for RpcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({})", self.message, self.code)
    }
}

impl std::error::Error for RpcError {}

#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub id: Id,
    pub method: String,
    /// `Null` when the message has no `params`.
    pub params: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Notification {
    pub method: String,
    pub params: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Response {
    pub id: Id,
    pub outcome: Result<Value, RpcError>,
}

/// One line of the wire.
#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    Request(Request),
    Notification(Notification),
    Response(Response),
}

impl Message {
    pub fn request(id: i64, method: &str, params: impl serde::Serialize) -> Message {
        Message::Request(Request { id: Id::Number(id), method: method.to_string(), params: to_params(params) })
    }

    pub fn notification(method: &str, params: impl serde::Serialize) -> Message {
        Message::Notification(Notification { method: method.to_string(), params: to_params(params) })
    }

    pub fn ok(id: Id, result: impl serde::Serialize) -> Message {
        Message::Response(Response { id, outcome: Ok(to_params(result)) })
    }

    pub fn err(id: Id, error: RpcError) -> Message {
        Message::Response(Response { id, outcome: Err(error) })
    }

    pub fn to_value(&self) -> Value {
        let mut o = Map::new();
        o.insert("jsonrpc".into(), json!("2.0"));
        match self {
            Message::Request(r) => {
                o.insert("id".into(), r.id.to_value());
                o.insert("method".into(), json!(r.method));
                if !r.params.is_null() {
                    o.insert("params".into(), r.params.clone());
                }
            }
            Message::Notification(n) => {
                o.insert("method".into(), json!(n.method));
                if !n.params.is_null() {
                    o.insert("params".into(), n.params.clone());
                }
            }
            Message::Response(r) => {
                o.insert("id".into(), r.id.to_value());
                match &r.outcome {
                    Ok(v) => o.insert("result".into(), v.clone()),
                    Err(e) => {
                        let mut eo = Map::new();
                        eo.insert("code".into(), json!(e.code));
                        eo.insert("message".into(), json!(e.message));
                        if let Some(d) = &e.data {
                            eo.insert("data".into(), d.clone());
                        }
                        o.insert("error".into(), Value::Object(eo))
                    }
                };
            }
        }
        Value::Object(o)
    }

    pub fn from_value(v: &Value) -> Result<Message, FrameError> {
        let bad = |why: &str| FrameError::NotJsonRpc(why.to_string());
        let o = v.as_object().ok_or_else(|| bad("not an object"))?;
        if o.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
            return Err(bad("jsonrpc is not \"2.0\""));
        }
        let id = match o.get("id") {
            None => None,
            Some(i) => Some(Id::from_value(i).ok_or_else(|| bad("id is not a number or a string"))?),
        };
        let params = o.get("params").cloned().unwrap_or(Value::Null);
        if let Some(method) = o.get("method") {
            let method = method.as_str().ok_or_else(|| bad("method is not a string"))?.to_string();
            return Ok(match id {
                Some(id) => Message::Request(Request { id, method, params }),
                None => Message::Notification(Notification { method, params }),
            });
        }
        let id = id.ok_or_else(|| bad("neither a method nor an id"))?;
        if let Some(e) = o.get("error") {
            let code = e.get("code").and_then(Value::as_i64).ok_or_else(|| bad("error without a code"))?;
            let message = e.get("message").and_then(Value::as_str).unwrap_or_default().to_string();
            return Ok(Message::Response(Response { id, outcome: Err(RpcError { code, message, data: e.get("data").cloned() }) }));
        }
        match o.get("result") {
            Some(r) => Ok(Message::Response(Response { id, outcome: Ok(r.clone()) })),
            None => Err(bad("a response without result or error")),
        }
    }
}

fn to_params(v: impl serde::Serialize) -> Value {
    serde_json::to_value(v).unwrap_or(Value::Null)
}

/// Why a line could not be read or written. Never a panic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FrameError {
    /// The line is longer than [`MAX_LINE`]; it was skipped up to its newline, so the stream can go on.
    TooLong,
    NotUtf8,
    InvalidJson(String),
    NotJsonRpc(String),
    Io(String),
}

impl fmt::Display for FrameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FrameError::TooLong => write!(f, "a line is longer than {MAX_LINE} bytes"),
            FrameError::NotUtf8 => write!(f, "a line is not UTF-8"),
            FrameError::InvalidJson(e) => write!(f, "a line is not JSON: {e}"),
            FrameError::NotJsonRpc(e) => write!(f, "a line is not a JSON-RPC 2.0 message: {e}"),
            FrameError::Io(e) => write!(f, "I/O error: {e}"),
        }
    }
}

impl std::error::Error for FrameError {}

/// Reads one line of at most `limit` bytes (without the newline). A longer line is never held in memory: its bytes
/// are dropped as they arrive up to the newline, and the result is [`FrameError::TooLong`]. `Ok(None)` is the end of
/// the stream. A final line without a newline counts as a line.
pub fn read_line(reader: &mut impl BufRead, limit: usize) -> Result<Option<Vec<u8>>, FrameError> {
    let mut line = Vec::new();
    let mut too_long = false;
    loop {
        let buf = match reader.fill_buf() {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(FrameError::Io(e.to_string())),
        };
        if buf.is_empty() {
            return if too_long {
                Err(FrameError::TooLong)
            } else if line.is_empty() {
                Ok(None)
            } else {
                Ok(Some(line))
            };
        }
        let newline = buf.iter().position(|b| *b == b'\n');
        let take = newline.unwrap_or(buf.len());
        if !too_long {
            if line.len() + take > limit {
                too_long = true;
                line = Vec::new();
            } else {
                line.extend_from_slice(&buf[..take]);
            }
        }
        reader.consume(take + usize::from(newline.is_some()));
        if newline.is_some() {
            return if too_long { Err(FrameError::TooLong) } else { Ok(Some(line)) };
        }
    }
}

/// Reads the next message; blank lines are skipped. `Ok(None)` is the end of the stream.
pub fn read_message(reader: &mut impl BufRead) -> Result<Option<Message>, FrameError> {
    loop {
        let Some(mut line) = read_line(reader, MAX_LINE)? else { return Ok(None) };
        if line.last() == Some(&b'\r') {
            line.pop();
        }
        if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        let text = std::str::from_utf8(&line).map_err(|_| FrameError::NotUtf8)?;
        let value: Value = serde_json::from_str(text).map_err(|e| FrameError::InvalidJson(e.to_string()))?;
        return Message::from_value(&value).map(Some);
    }
}

/// Why a message has no line to write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LineError {
    /// The line of the message would be `bytes` long, more than [`MAX_LINE`]; nothing was written.
    TooLong { bytes: usize },
    /// The message could not be made JSON (it cannot happen for a [`Value`], but no panic).
    Invalid(String),
}

impl fmt::Display for LineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LineError::TooLong { bytes } => write!(f, "{bytes} bytes, more than the {MAX_LINE} bytes of one line"),
            LineError::Invalid(e) => write!(f, "not JSON: {e}"),
        }
    }
}

impl std::error::Error for LineError {}

impl From<LineError> for FrameError {
    fn from(e: LineError) -> FrameError {
        match e {
            LineError::TooLong { .. } => FrameError::TooLong,
            LineError::Invalid(e) => FrameError::InvalidJson(e),
        }
    }
}

/// The line of a message as bytes, with its newline, or [`LineError::TooLong`] when the message (without the newline) is longer than [`MAX_LINE`]. A writer that
/// checks the length before it hands the message on writes this, so a message is made JSON once, and a too long one fails alone (EXT-201).
pub fn message_line(message: &Message) -> Result<Vec<u8>, LineError> {
    let mut bytes = serde_json::to_vec(&message.to_value()).map_err(|e| LineError::Invalid(e.to_string()))?;
    if bytes.len() > MAX_LINE {
        return Err(LineError::TooLong { bytes: bytes.len() });
    }
    bytes.push(b'\n');
    Ok(bytes)
}

/// Writes one message as one line and flushes. A message that would be a too long line is refused.
pub fn write_message(writer: &mut impl Write, message: &Message) -> Result<(), FrameError> {
    let bytes = message_line(message)?;
    writer.write_all(&bytes).and_then(|()| writer.flush()).map_err(|e| FrameError::Io(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn read_all(input: &[u8]) -> Vec<Result<Option<Message>, FrameError>> {
        let mut r = Cursor::new(input.to_vec());
        let mut out = Vec::new();
        loop {
            let m = read_message(&mut r);
            let end = matches!(m, Ok(None));
            out.push(m);
            if end {
                return out;
            }
        }
    }

    #[test]
    fn ext_003_every_message_kind_round_trips_as_one_line() {
        let msgs = [
            Message::request(1, "sync", json!({"a": 1})),
            Message::Request(Request { id: Id::Text("x".into()), method: "fetch".into(), params: Value::Null }),
            Message::notification("progress", json!([1, 2])),
            Message::ok(Id::Number(1), json!({"done": true})),
            Message::err(Id::Text("x".into()), RpcError { code: -1, message: "no".into(), data: Some(json!(3)) }),
        ];
        for m in msgs {
            let mut buf = Vec::new();
            write_message(&mut buf, &m).unwrap();
            assert_eq!(buf.iter().filter(|b| **b == b'\n').count(), 1);
            assert_eq!(read_message(&mut Cursor::new(buf)).unwrap(), Some(m));
        }
    }

    #[test]
    fn ext_003_a_line_over_the_limit_is_refused_and_the_next_line_still_reads() {
        let mut input = vec![b'x'; MAX_LINE + 10];
        input.push(b'\n');
        input.extend_from_slice(b"{\"jsonrpc\":\"2.0\",\"method\":\"m\"}\n");
        let r = read_all(&input);
        assert_eq!(r[0], Err(FrameError::TooLong));
        assert!(matches!(r[1], Ok(Some(Message::Notification(_)))));
    }

    #[test]
    fn ext_003_a_line_of_exactly_the_limit_is_read_and_one_byte_more_is_not() {
        let head = "{\"jsonrpc\":\"2.0\",\"method\":\"";
        let tail = "\"}";
        let pad = "p".repeat(MAX_LINE - head.len() - tail.len());
        let ok = format!("{head}{pad}{tail}\n");
        assert!(matches!(read_message(&mut Cursor::new(ok.into_bytes())), Ok(Some(_))));
        let over = format!("{head}{pad}p{tail}\n");
        assert_eq!(read_message(&mut Cursor::new(over.into_bytes())), Err(FrameError::TooLong));
    }

    #[test]
    fn ext_003_an_over_long_line_is_not_buffered() {
        // a reader of tiny buffers: the line would take memory if it were collected
        let mut r = std::io::BufReader::with_capacity(16, Cursor::new(vec![b'y'; MAX_LINE * 3]));
        assert_eq!(read_line(&mut r, 64), Err(FrameError::TooLong));
    }

    // spec: EXT-201
    #[test]
    fn ext_201_the_line_of_a_message_is_made_once_a_message_at_the_limit_has_one_and_one_byte_more_has_none() {
        let base = serde_json::to_vec(&Message::notification("n", "").to_value()).unwrap().len();
        let at_limit = Message::notification("n", "z".repeat(MAX_LINE - base));
        // the break: compare with `>=` in `message_line` and a message of exactly `MAX_LINE` bytes is refused
        let line = message_line(&at_limit).unwrap();
        assert_eq!((line.len(), line.last()), (MAX_LINE + 1, Some(&b'\n')), "the limit is the message without its newline");
        assert_eq!(read_message(&mut Cursor::new(line)), Ok(Some(at_limit)), "what is written there is read back");
        let over = Message::notification("n", "z".repeat(MAX_LINE - base + 1));
        assert_eq!(message_line(&over), Err(LineError::TooLong { bytes: MAX_LINE + 1 }), "the size is named, not the content");
        assert_eq!(write_message(&mut Vec::new(), &over), Err(FrameError::TooLong), "write_message still says what it said");
    }

    #[test]
    fn ext_003_an_over_long_message_is_not_written() {
        let m = Message::notification("n", "z".repeat(MAX_LINE));
        assert_eq!(write_message(&mut Vec::new(), &m), Err(FrameError::TooLong));
    }

    #[test]
    fn ext_003_invalid_input_is_an_error_value() {
        assert_eq!(read_all(b"\xff\xfe\n")[0], Err(FrameError::NotUtf8));
        assert!(matches!(read_all(b"{not json\n")[0], Err(FrameError::InvalidJson(_))));
        assert!(matches!(read_all(b"[1]\n")[0], Err(FrameError::NotJsonRpc(_))));
        assert!(matches!(read_all(b"{\"jsonrpc\":\"1.0\",\"method\":\"m\"}\n")[0], Err(FrameError::NotJsonRpc(_))));
        assert!(matches!(read_all(b"{\"jsonrpc\":\"2.0\",\"id\":1}\n")[0], Err(FrameError::NotJsonRpc(_))));
        assert!(matches!(read_all(b"{\"jsonrpc\":\"2.0\",\"id\":true,\"method\":\"m\"}\n")[0], Err(FrameError::NotJsonRpc(_))));
        assert!(matches!(read_all(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"error\":{}}\n")[0], Err(FrameError::NotJsonRpc(_))));
    }

    #[test]
    fn ext_003_blank_lines_and_crlf_are_tolerated_and_a_last_line_needs_no_newline() {
        let r = read_all(b"\n\r\n{\"jsonrpc\":\"2.0\",\"method\":\"a\"}\r\n{\"jsonrpc\":\"2.0\",\"method\":\"b\"}");
        assert!(matches!(r[0], Ok(Some(Message::Notification(_)))));
        assert!(matches!(r[1], Ok(Some(Message::Notification(_)))));
        assert_eq!(r[2], Ok(None));
    }
}
