//! A fake host and a fake source (EXT-008), so each side of the protocol is tested alone. They talk over any
//! [`Endpoint`], so the same tests run over the in-process pipe and over real stdio pipes.

use crate::framing::{FrameError, Id, Message, Request, RpcError, INTERNAL_ERROR, INVALID_PARAMS, METHOD_NOT_FOUND, NO_COMMON_VERSION};
use crate::transport::Endpoint;
use crate::v1::{methods, negotiate, Changes, Hello, Negotiated, SyncParams, SyncResult};
use serde_json::Value;
use std::io::{Read, Write};

/// The host's side: sends requests, records everything the source sends besides the answers.
pub struct FakeHost<R: Read, W: Write> {
    endpoint: Endpoint<R, W>,
    next_id: i64,
    /// Notifications and requests the source sent, in order.
    pub received: Vec<Message>,
}

impl<R: Read, W: Write> FakeHost<R, W> {
    pub fn new(endpoint: Endpoint<R, W>) -> FakeHost<R, W> {
        FakeHost { endpoint, next_id: 1, received: Vec::new() }
    }

    /// Sends a request and waits for its answer; anything else that arrives meanwhile is recorded.
    pub fn call(&mut self, method: &str, params: impl serde::Serialize) -> Result<Value, RpcError> {
        let id = self.next_id;
        self.next_id += 1;
        self.endpoint.send(&Message::request(id, method, params)).map_err(|e| RpcError::new(INTERNAL_ERROR, e.to_string()))?;
        loop {
            match self.endpoint.recv() {
                Ok(Some(Message::Response(r))) if r.id == Id::Number(id) => return r.outcome,
                Ok(Some(other)) => self.received.push(other),
                Ok(None) => return Err(RpcError::new(INTERNAL_ERROR, "the source closed the connection")),
                Err(e) => return Err(RpcError::new(INTERNAL_ERROR, e.to_string())),
            }
        }
    }

    /// Sends the host's `ssp/hello` and negotiates with the source's answer.
    pub fn hello(&mut self, ours: &Hello) -> Result<Negotiated, RpcError> {
        let theirs: Hello = serde_json::from_value(self.call(methods::HELLO, ours)?).map_err(|e| RpcError::new(INVALID_PARAMS, e.to_string()))?;
        negotiate(ours, &theirs).map_err(|e| RpcError::new(NO_COMMON_VERSION, e.to_string()))
    }

    /// The `changes` batches received so far.
    pub fn changes(&self) -> Vec<Changes> {
        self.received
            .iter()
            .filter_map(|m| match m {
                Message::Notification(n) if n.method == methods::CHANGES => serde_json::from_value(n.params.clone()).ok(),
                _ => None,
            })
            .collect()
    }
}

/// The extension's side: answers `ssp/hello`, `ssp/ping` and `sync` with canned data, and refuses every other method.
pub struct FakeSource {
    pub hello: Hello,
    /// The batches `sync` sends, each with the `new_token` it ends at.
    pub canned: Vec<Changes>,
    /// What the last `ssp/hello` agreed on.
    pub negotiated: Option<Negotiated>,
    /// The method of every request that arrived, in order.
    pub seen: Vec<String>,
}

impl FakeSource {
    pub fn new(hello: Hello, canned: Vec<Changes>) -> FakeSource {
        FakeSource { hello, canned, negotiated: None, seen: Vec::new() }
    }

    /// Answers requests until the host closes the connection. A line that cannot be read is skipped.
    pub fn serve<R: Read, W: Write>(&mut self, endpoint: &mut Endpoint<R, W>) -> Result<(), FrameError> {
        loop {
            match endpoint.recv() {
                Ok(None) => return Ok(()),
                Ok(Some(Message::Request(r))) => self.answer(endpoint, r)?,
                Ok(Some(_)) | Err(FrameError::TooLong | FrameError::NotUtf8 | FrameError::InvalidJson(_) | FrameError::NotJsonRpc(_)) => {}
                Err(e @ FrameError::Io(_)) => return Err(e),
            }
        }
    }

    fn answer<R: Read, W: Write>(&mut self, endpoint: &mut Endpoint<R, W>, r: Request) -> Result<(), FrameError> {
        self.seen.push(r.method.clone());
        let reply = match r.method.as_str() {
            methods::HELLO => match serde_json::from_value::<Hello>(r.params) {
                Ok(theirs) => match negotiate(&self.hello, &theirs) {
                    Ok(n) => {
                        self.negotiated = Some(n);
                        Message::ok(r.id, &self.hello)
                    }
                    Err(e) => Message::err(r.id, RpcError::new(NO_COMMON_VERSION, e.to_string())),
                },
                Err(e) => Message::err(r.id, RpcError::new(INVALID_PARAMS, e.to_string())),
            },
            methods::PING => Message::ok(r.id, serde_json::json!({})),
            methods::SYNC => match serde_json::from_value::<SyncParams>(r.params) {
                Ok(p) => {
                    let after = p.token.as_ref().and_then(|t| self.canned.iter().position(|c| c.new_token.as_ref() == Some(t))).map_or(0, |i| i + 1);
                    for batch in self.canned[after..].iter().filter(|c| c.collection == p.collection) {
                        endpoint.send(&Message::notification(methods::CHANGES, batch))?;
                    }
                    Message::ok(r.id, SyncResult::default())
                }
                Err(e) => Message::err(r.id, RpcError::new(INVALID_PARAMS, e.to_string())),
            },
            other => Message::err(r.id, RpcError::new(METHOD_NOT_FOUND, format!("no method {other}"))),
        };
        endpoint.send(&reply)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transport::{in_process, pipe};
    use crate::v1::{Envelope, Family, Item, ProtocolVersion};
    use crate::validate::Validate;

    fn item(id: &str) -> Item {
        Item { id: id.into(), collection: "inbox".into(), family: Family::Rfc5322, envelope: Envelope { title: format!("Mail {id}"), ..Envelope::default() }, body: None, attachments: vec![], payload: None }
    }

    fn batch(ids: &[&str], token: &str) -> Changes {
        Changes { account: "a".into(), collection: "inbox".into(), upserts: ids.iter().map(|i| item(i)).collect(), new_token: Some(token.into()), ..Changes::default() }
    }

    fn source(versions: &[(u32, u32)], features: &[&str]) -> FakeSource {
        let hello = Hello::new(versions.iter().map(|(a, b)| ProtocolVersion::new(*a, *b)).collect(), features);
        FakeSource::new(hello, vec![batch(&["1", "2"], "t1"), batch(&["3"], "t2")])
    }

    #[test]
    fn ext_008_a_full_hello_sync_changes_exchange_runs_between_the_fakes_in_process() {
        let (host_end, mut source_end) = in_process();
        let thread = std::thread::spawn(move || {
            let mut s = source(&[(1, 0)], &["threads", "x-new"]);
            s.serve(&mut source_end).unwrap();
            s
        });
        let mut host = FakeHost::new(host_end);
        let n = host.hello(&Hello::new(vec![ProtocolVersion::new(1, 0), ProtocolVersion::new(2, 0)], &["threads", "polls"])).unwrap();
        assert_eq!(n.version, ProtocolVersion::new(1, 0));
        assert_eq!(n.features, vec!["threads".to_string()]);

        let result = host.call(methods::SYNC, SyncParams { account: "a".into(), collection: "inbox".into(), token: None, ..SyncParams::default() }).unwrap();
        assert_eq!(serde_json::from_value::<SyncResult>(result).unwrap(), SyncResult::default());
        let got = host.changes();
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].upserts.len(), 2);
        assert_eq!(got[1].new_token.as_deref(), Some("t2"));
        got.iter().for_each(|c| c.validate().unwrap());

        // the next sync with the stored token sends only what came after it
        host.received.clear();
        host.call(methods::SYNC, SyncParams { account: "a".into(), collection: "inbox".into(), token: Some("t1".into()), ..SyncParams::default() }).unwrap();
        assert_eq!(host.changes().iter().map(|c| c.upserts[0].id.as_str()).collect::<Vec<_>>(), ["3"]);
        host.received.clear();
        host.call(methods::SYNC, SyncParams { account: "a".into(), collection: "other".into(), token: None, ..SyncParams::default() }).unwrap();
        assert!(host.changes().is_empty());

        drop(host);
        let s = thread.join().unwrap();
        assert_eq!(s.seen, ["ssp/hello", "sync", "sync", "sync"]);
        assert_eq!(s.negotiated.unwrap().version, ProtocolVersion::CURRENT);
    }

    #[test]
    fn ext_004_no_common_major_fails_on_both_sides() {
        let (host_end, mut source_end) = in_process();
        let thread = std::thread::spawn(move || {
            let mut s = source(&[(2, 0)], &[]);
            s.serve(&mut source_end).unwrap();
            s
        });
        let mut host = FakeHost::new(host_end);
        let e = host.hello(&Hello::new(vec![ProtocolVersion::CURRENT], &[])).unwrap_err();
        assert_eq!(e.code, NO_COMMON_VERSION);
        drop(host);
        assert!(thread.join().unwrap().negotiated.is_none());
    }

    #[test]
    fn ext_008_the_source_refuses_unknown_methods_and_bad_params_with_error_values() {
        let (host_end, mut source_end) = in_process();
        let thread = std::thread::spawn(move || {
            let mut s = source(&[(1, 0)], &[]);
            s.serve(&mut source_end).unwrap();
        });
        let mut host = FakeHost::new(host_end);
        assert_eq!(host.call("secret/get", Value::Null).unwrap_err().code, METHOD_NOT_FOUND);
        assert_eq!(host.call(methods::SYNC, "nonsense").unwrap_err().code, INVALID_PARAMS);
        assert_eq!(host.call(methods::HELLO, 5).unwrap_err().code, INVALID_PARAMS);
        drop(host);
        thread.join().unwrap();
    }

    #[test]
    fn ext_008_the_source_skips_bad_lines_and_the_host_sees_a_closed_source() {
        let (w_to_source, r_at_source) = pipe();
        let (w_to_host, r_at_host) = pipe();
        let mut raw = w_to_source;
        raw.write_all(b"\xff\n{broken\n[1]\n").unwrap();
        raw.write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"progress\"}\n").unwrap();
        raw.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":9,\"method\":\"usage\"}\n").unwrap();
        drop(raw);
        let mut source_end = Endpoint::new(r_at_source, w_to_host);
        let mut s = source(&[(1, 0)], &[]);
        s.serve(&mut source_end).unwrap();
        assert_eq!(s.seen, ["usage"]);
        drop(source_end);
        let mut host = FakeHost::new(Endpoint::new(r_at_host, std::io::sink()));
        // the answer to id 9 is first; a host waiting for another id sees it recorded, then the close
        let e = host.call("x", Value::Null).unwrap_err();
        assert_eq!(e.code, INTERNAL_ERROR);
        assert!(matches!(host.received[0], Message::Response(_)));
    }
}
