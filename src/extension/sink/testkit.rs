//! A tiny sink for the tests of the driver (EXT-133 to EXT-140): an add-on `testsink` run in process over the pipe transport, scripted by a
//! [`Script`], which records what the host handed it in a [`Seen`]. It speaks the protocol as a real helper does: it reads the plan in
//! pages, asks for the copies it wants, reports progress, stops on `tasks/cancel`, and leaves `state.json` and `status.json` in its
//! output folder.
#![cfg(test)]

use crate::extension::launch::InProcessLauncher;
use crate::sinks::plan::{Content, Plan, PlanEntry};
use serde_json::{json, Map, Value};
use shale_source_protocol::framing::{Id, Message, Request, RpcError, INVALID_PARAMS, METHOD_NOT_FOUND};
use shale_source_protocol::transport::PipeEndpoint;
use shale_source_protocol::{
    feature, methods, EntryKind, ExtensionInfo, Hello, HttpRequest, HttpResponse, LineLevel, ProtocolVersion, SinkChecked, SinkCount, SinkDecl, SinkDescribe, SinkDescribed, SinkEntriesPage, SinkEntry, SinkLimits, SinkLine, SinkOpened,
    SinkOutcome, SinkPush, SinkResult, TaskProgress, SINK_CHECK, SINK_DESCRIBE, SINK_ENTRIES, SINK_OPEN, SINK_PUSH,
};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};

pub(crate) const ADDON: &str = "testsink";

/// The declaration of the test sink (EXT-132): a vault note property, both kinds of file, the basic and the cookie login.
pub(crate) fn decl() -> SinkDecl {
    serde_json::from_value(json!({
        "id": "push", "name": "Test sink", "push_label": "Push to the test sink",
        "reads": ["notes", "files"], "credentials": ["basic", "cookie"], "writes_back": ["state", "status"], "cli_alias": "testsink", "response_headers": ["XWiki-User", "XWiki-Form-Token"],
        "settings_schema": {"type": "object", "properties": {
            "url": {"type": "string", "net_origin": true},
            "user": {"type": "string"},
            "login": {"type": "string"},
            "password": {"type": "string", "secret": true},
            "cookie": {"type": "string", "secret": true}
        }}
    }))
    .unwrap()
}

/// The values of the sink's settings in the vault that the tests use: the address of the server of the test, a user name.
pub(crate) fn values(url: &str) -> Map<String, Value> {
    json!({"enabled": true, "url": url, "user": "shale", "login": "basic"}).as_object().unwrap().clone()
}

/// What the script of the sink does.
#[derive(Clone)]
pub(crate) struct Script {
    pub features: Vec<&'static str>,
    /// The keys it opens (none: every note of the plan).
    pub open: Option<Vec<String>>,
    /// After this many opened entries it waits for `tasks/cancel`.
    pub wait_for_cancel_after: Option<usize>,
    /// ... and then never answers.
    pub ignore_cancel: bool,
    pub outcome: SinkOutcome,
    /// What it writes to its output folder.
    pub state: Option<String>,
    pub status: Option<String>,
    /// Folders inside one another that it makes in its output folder.
    pub output_depth: usize,
    /// A request it makes through the host (`GET url` for the account of the sink).
    pub http_get: Option<String>,
    /// More requests it makes after `http_get`, one after the other.
    pub steps: Vec<Step>,
    /// It asks the plan for a run that is not its own.
    pub wrong_run: bool,
    /// The line it answers `sink/check` with.
    pub check_line: String,
    /// It answers `sink/describe` (a helper that does not gets "no method").
    pub describes: bool,
    /// The lines it answers `sink/describe` with, as they are.
    pub describe_lines: Vec<String>,
    /// Instead: one line `<field>: <the typed value of that setting>`.
    pub describe_echo: Option<&'static str>,
    /// While it describes it asks the host for this address (`http/request` of the sink's account).
    pub describe_http: Option<String>,
    /// The first `sink/describe` is answered only when this gate is opened: an answer that comes late.
    pub hold_first_describe: Option<Arc<Gate>>,
    /// It answers `sink/push` with an error of this code at once.
    pub push_error: Option<i64>,
    /// It does the whole push, writes its output and then answers with an error of this code instead of its result (an older add-on whose result is too long for one line, EXT-203).
    pub error_after_work: Option<i64>,
    /// It does the whole push, writes its output and then ends without an answer (EXT-203).
    pub end_after_work: bool,
    /// Lines it adds to its result.
    pub extra_lines: Vec<SinkLine>,
}

/// A gate that is shut until a test opens it: waiting is a condition, not a time (DEV-130).
#[derive(Default)]
pub(crate) struct Gate {
    open: Mutex<bool>,
    changed: Condvar,
}

impl Gate {
    pub(crate) fn open(&self) {
        *self.open.lock().unwrap() = true;
        self.changed.notify_all();
    }

    fn pass(&self) {
        let mut open = self.open.lock().unwrap();
        while !*open {
            open = self.changed.wait(open).unwrap();
        }
    }
}

impl Default for Script {
    fn default() -> Script {
        Script {
            features: vec![feature::SINKS],
            open: None,
            wait_for_cancel_after: None,
            ignore_cancel: false,
            outcome: SinkOutcome::Done,
            state: None,
            status: None,
            output_depth: 0,
            http_get: None,
            steps: Vec::new(),
            wrong_run: false,
            check_line: "Test sink 1.0 answers".to_string(),
            describes: false,
            describe_lines: Vec::new(),
            describe_echo: None,
            describe_http: None,
            hold_first_describe: None,
            push_error: None,
            error_after_work: None,
            end_after_work: false,
            extra_lines: Vec::new(),
        }
    }
}

/// One more request of the test sink: its method and address; the form token of the answer before it as the `XWiki-Form-Token` header; and the body,
/// a copy of the plan's entry `open` that it opens first (`from_input` is that copy's name) or the `from_input` it makes up.
#[derive(Clone, Default)]
pub(crate) struct Step {
    pub method: &'static str,
    pub url: String,
    pub token_from_previous: bool,
    pub open: Option<String>,
    pub from_input: Option<String>,
}

/// What a request through the host came to: the status, the body and the headers, or why not.
pub(crate) type Answer = Result<(u16, String, Vec<(String, String)>), String>;

/// What the sink saw and did.
#[derive(Default)]
pub(crate) struct Seen {
    pub params: Mutex<Option<SinkPush>>,
    /// The copies it read: the key and the content.
    pub contents: Mutex<Vec<(String, Vec<u8>)>>,
    pub errors: Mutex<Vec<String>>,
    pub http: Mutex<Vec<Answer>>,
    pub pages: AtomicUsize,
    /// How many progress notifications it sent.
    pub progress: AtomicUsize,
    pub got_cancel: AtomicUsize,
    /// The `sink/describe` requests it got, in the order they came.
    pub described: Mutex<Vec<SinkDescribe>>,
}

/// The launcher of the test sink and what it will have seen.
pub(crate) fn launcher(script: Script) -> (Box<dyn crate::extension::launch::Launcher>, Arc<Seen>) {
    let seen = Arc::new(Seen::default());
    let for_thread = Arc::clone(&seen);
    let launcher = InProcessLauncher::new(move |end| serve(end, &script, &for_thread));
    (Box::new(launcher), seen)
}

struct Peer {
    end: PipeEndpoint,
    next: i64,
    cancelled: bool,
}

impl Peer {
    fn send(&mut self, m: &Message) -> bool {
        self.end.send(m).is_ok()
    }

    fn call(&mut self, method: &str, params: impl serde::Serialize) -> Result<Value, RpcError> {
        self.next += 1;
        let id = self.next;
        if !self.send(&Message::request(id, method, params)) {
            return Err(RpcError::new(INVALID_PARAMS, "the host is gone"));
        }
        loop {
            match self.end.recv() {
                Ok(Some(Message::Response(r))) if r.id == Id::Number(id) => return r.outcome,
                Ok(Some(Message::Request(r))) => self.misc(r),
                Ok(Some(_)) | Err(_) => {}
                Ok(None) => return Err(RpcError::new(INVALID_PARAMS, "the host is gone")),
            }
        }
    }

    fn misc(&mut self, r: Request) {
        let reply = match r.method.as_str() {
            methods::PING => Message::ok(r.id, json!({})),
            methods::TASKS_CANCEL => {
                self.cancelled = true;
                Message::ok(r.id, json!({}))
            }
            other => Message::err(r.id, RpcError::new(METHOD_NOT_FOUND, format!("no method {other}"))),
        };
        self.send(&reply);
    }

    /// Reads until the host cancels (or is gone).
    fn wait_for_cancel(&mut self) {
        while !self.cancelled {
            match self.end.recv() {
                Ok(Some(Message::Request(r))) => self.misc(r),
                Ok(None) => return,
                _ => {}
            }
        }
    }

    /// Reads until the host is gone: a helper that does not answer after Cancel.
    fn hang(&mut self) {
        while let Ok(m) = self.end.recv() {
            match m {
                None => return,
                Some(Message::Request(r)) if r.method == methods::PING => {
                    self.misc(r);
                }
                _ => {}
            }
        }
    }
}

fn serve(end: PipeEndpoint, script: &Script, seen: &Arc<Seen>) {
    let mut peer = Peer { end, next: 0, cancelled: false };
    while let Ok(Some(m)) = peer.end.recv() {
        let Message::Request(r) = m else { continue };
        match r.method.as_str() {
            methods::HELLO => {
                let mut hello = Hello::new(vec![ProtocolVersion::CURRENT], &script.features);
                hello.extension = Some(ExtensionInfo { id: ADDON.into(), version: "1".into(), manifest_hash: String::new() });
                peer.send(&Message::ok(r.id, hello));
            }
            SINK_CHECK => {
                peer.send(&Message::ok(r.id, SinkChecked { ok: true, text: script.check_line.clone() }));
            }
            SINK_DESCRIBE if script.describes => match serde_json::from_value::<SinkDescribe>(r.params.clone()) {
                Ok(d) => describe(&mut peer, script, seen, d, r.id),
                Err(e) => {
                    peer.send(&Message::err(r.id, RpcError::new(INVALID_PARAMS, e.to_string())));
                }
            },
            SINK_PUSH if script.push_error.is_some() => {
                peer.send(&Message::err(r.id, RpcError::new(script.push_error.unwrap_or_default(), "an error of the add-on")));
            }
            SINK_PUSH => {
                let result = match serde_json::from_value::<SinkPush>(r.params.clone()) {
                    Ok(p) => push(&mut peer, script, seen, p),
                    Err(e) => {
                        peer.send(&Message::err(r.id.clone(), RpcError::new(INVALID_PARAMS, e.to_string())));
                        continue;
                    }
                };
                match result {
                    Some(_) if script.end_after_work => return,
                    Some(result) => {
                        let reply = match script.error_after_work {
                            Some(code) => Message::err(r.id, RpcError::new(code, "the answer was not sent")),
                            None => Message::ok(r.id, result),
                        };
                        peer.send(&reply);
                    }
                    // (the helper that never answers)
                    None => {
                        peer.hang();
                        return;
                    }
                };
            }
            _ => {
                peer.misc(r);
            }
        }
    }
}

fn describe(peer: &mut Peer, script: &Script, seen: &Arc<Seen>, d: SinkDescribe, id: Id) {
    let n = {
        let mut asked = seen.described.lock().unwrap();
        asked.push(d.clone());
        asked.len()
    };
    if let (1, Some(gate)) = (n, &script.hold_first_describe) {
        gate.pass();
    }
    if let Some(url) = &script.describe_http {
        let request = HttpRequest { account: d.sink.clone(), method: "GET".into(), url: url.clone(), headers: Vec::new(), body: None, follow: true, to_blob: false, from_input: None, from_output: None, tail_bytes: None };
        let answer = peer.call(methods::HTTP_REQUEST, request).map_err(|e| e.message).and_then(|v| serde_json::from_value::<HttpResponse>(v).map_err(|e| e.to_string())).map(|r| (r.status, String::new(), Vec::new()));
        seen.http.lock().unwrap().push(answer);
    }
    let lines = match script.describe_echo {
        Some(field) => vec![format!("{field}: {}", d.settings[field].as_str().unwrap_or(""))],
        None => script.describe_lines.clone(),
    };
    peer.send(&Message::ok(id, SinkDescribed { lines }));
}

fn push(peer: &mut Peer, script: &Script, seen: &Arc<Seen>, p: SinkPush) -> Option<SinkResult> {
    *seen.params.lock().unwrap() = Some(p.clone());
    let run = if script.wrong_run { "another-run".to_string() } else { p.run.clone() };
    let mut entries: Vec<SinkEntry> = Vec::new();
    let mut offset = 0u64;
    loop {
        match peer.call(SINK_ENTRIES, json!({"run": run, "offset": offset})) {
            Ok(v) => {
                let page: SinkEntriesPage = serde_json::from_value(v).unwrap();
                seen.pages.fetch_add(1, Ordering::SeqCst);
                offset += page.entries.len() as u64;
                let done = page.entries.is_empty() || offset >= page.total;
                entries.extend(page.entries);
                if done {
                    break;
                }
            }
            Err(e) => {
                seen.errors.lock().unwrap().push(e.message);
                return Some(SinkResult { outcome: SinkOutcome::Failed, counts: vec![], summary: "no plan".into(), lines: vec![], stale: vec![] });
            }
        }
    }
    let wanted: Vec<&SinkEntry> = entries.iter().filter(|e| e.kind == EntryKind::Note && script.open.as_ref().is_none_or(|k| k.contains(&e.key))).collect();
    let mut sent = 0u64;
    for (i, e) in wanted.iter().enumerate() {
        match peer.call(SINK_OPEN, json!({"run": p.run, "key": e.key})) {
            Ok(v) => {
                let opened: SinkOpened = serde_json::from_value(v).unwrap();
                let bytes = std::fs::read(Path::new(&p.input).join(&opened.spool_path)).unwrap_or_default();
                seen.contents.lock().unwrap().push((e.key.clone(), bytes));
                sent += 1;
            }
            Err(err) => seen.errors.lock().unwrap().push(err.message),
        }
        peer.send(&Message::notification(methods::PROGRESS, TaskProgress { key: format!("{ADDON}/{}-push", p.sink), label: "Sending".into(), step: Some(format!("{} of {}", i + 1, wanted.len())), cancellable: true }));
        seen.progress.fetch_add(1, Ordering::SeqCst);
        if script.wait_for_cancel_after == Some(i + 1) {
            write_output(&p.output, script);
            peer.wait_for_cancel();
            seen.got_cancel.fetch_add(1, Ordering::SeqCst);
            if script.ignore_cancel {
                return None;
            }
            return Some(SinkResult { outcome: SinkOutcome::Partly, counts: vec![SinkCount { label: "sent".into(), n: sent }], summary: format!("Stopped after {sent}"), lines: vec![], stale: vec![] });
        }
    }
    let first = script.http_get.iter().map(|url| Step { method: "GET", url: url.clone(), ..Step::default() });
    for step in first.chain(script.steps.iter().cloned()) {
        let mut headers = Vec::new();
        if step.token_from_previous {
            let token = seen.http.lock().unwrap().last().and_then(|a| a.as_ref().ok().and_then(|(_, _, h)| h.iter().find(|(n, _)| n == "XWiki-Form-Token").map(|(_, v)| v.clone())));
            headers.extend(token.map(|value| shale_source_protocol::Header { name: "XWiki-Form-Token".into(), value }));
        }
        let mut from_input = step.from_input.clone();
        if let Some(key) = &step.open {
            match peer.call(SINK_OPEN, json!({"run": p.run, "key": key})) {
                Ok(v) => from_input = serde_json::from_value::<SinkOpened>(v).ok().map(|o| o.spool_path),
                Err(e) => seen.errors.lock().unwrap().push(e.message),
            }
        }
        let request = HttpRequest { account: p.sink.clone(), method: step.method.into(), url: step.url.clone(), headers, body: None, follow: true, to_blob: false, from_input, from_output: None, tail_bytes: None };
        let answer = peer.call(methods::HTTP_REQUEST, request).map_err(|e| e.message).and_then(|v| serde_json::from_value::<HttpResponse>(v).map_err(|e| e.to_string())).map(|r| {
            let body = String::from_utf8_lossy(&crate::encoding::base64_decode(r.body_base64.as_bytes())).into_owned();
            (r.status, body, r.headers.into_iter().map(|h| (h.name, h.value)).collect())
        });
        seen.http.lock().unwrap().push(answer);
    }
    write_output(&p.output, script);
    let mut lines = if script.outcome == SinkOutcome::Failed { vec![SinkLine { level: LineLevel::Error, entry: None, text: "the server said no".into(), url: None }] } else { vec![] };
    lines.extend(script.extra_lines.iter().cloned());
    Some(SinkResult { outcome: script.outcome.clone(), counts: vec![SinkCount { label: "sent".into(), n: sent }], summary: format!("Sent {sent} note(s)"), lines, stale: vec![] })
}

fn write_output(output: &str, script: &Script) {
    let nested = (0..script.output_depth).fold(Path::new(output).to_path_buf(), |dir, _| dir.join("d"));
    let _ = std::fs::create_dir_all(nested);
    for (name, text) in [("state.json", &script.state), ("status.json", &script.status)] {
        if let Some(text) = text {
            let _ = std::fs::write(Path::new(output).join(name), text);
        }
    }
}

#[cfg(unix)]
/// A plan of one note and one big file `key` of `bytes` (the upload of a 50 MB attachment is counted, not timed).
pub(crate) fn plan_with_file(dir: &Path, note: (&str, &str), key: &str, bytes: &[u8]) -> Plan {
    let path = dir.join("big-file");
    std::fs::write(&path, bytes).unwrap();
    let entry = SinkEntry { key: key.into(), kind: EntryKind::File, size: bytes.len() as u64, sha256: crate::digest::sha256_hex(bytes), title: key.into(), block: None, source_sha256: None, format: None };
    let notes = plan_of(dir, &[note]);
    let mut items: Vec<PlanEntry> = notes.page(0).entries.into_iter().map(|entry| PlanEntry { content: Content::File(dir.join(entry.key.replace('/', "_"))), entry }).collect();
    items.push(PlanEntry { entry, content: Content::File(path) });
    Plan::build(items, &SinkLimits::default()).unwrap()
}

/// A plan of the notes `(key, text)` written to files of `dir`, with the true sizes and hashes.
pub(crate) fn plan_of(dir: &Path, notes: &[(&str, &str)]) -> Plan {
    let items = notes
        .iter()
        .map(|(key, text)| {
            let path = dir.join(key.replace('/', "_"));
            std::fs::write(&path, text).unwrap();
            let entry = SinkEntry { key: (*key).into(), kind: EntryKind::Note, size: text.len() as u64, sha256: crate::digest::sha256_hex(text.as_bytes()), title: (*key).into(), block: None, source_sha256: None, format: None };
            PlanEntry { entry, content: Content::File(path) }
        })
        .collect();
    Plan::build(items, &SinkLimits::default()).unwrap()
}
