//! The conformance kit (EXT-252, feature `testing`): one call in an add-on's own tests checks that its helper speaks the add-on side of the protocol the way
//! every other add-on does. A third-party author runs the same kit before submitting.
//!
//! The kit starts the helper through the [`Subject`] it is given (in process on the pipes of the protocol crate, or a spawned binary: the SDK does no
//! process or file I/O itself, so the caller starts it and hands over the two ends as a [`Helper`]) and checks:
//!
//! * `hello`: the exchange and the feature negotiation (EXT-004): the answer is a valid `hello` of this add-on, speaks protocol 1, lists no feature twice and
//!   agrees with the host's; unknown fields and unknown features in the host's `hello` are tolerated; a host with no protocol major in common is refused with
//!   `NO_COMMON_VERSION`, and the helper goes on afterwards;
//! * `ping`: `ssp/ping` is answered, with and without unknown fields in its params;
//! * `unknown method`: a request for a method the add-on does not have is answered with `METHOD_NOT_FOUND`, and a notification of an unknown method with nothing;
//! * `cancel`: a `tasks/cancel` for a task that is not running is answered, also with unknown fields, and does no harm;
//! * `malformed lines`: a line that is no JSON, no JSON-RPC, not UTF-8, blank or longer than the limit of EXT-003 is skipped and the next request is answered;
//! * `retry`: the add-on's retry policy waits the time `Retry-After` names (capped), else a growing back-off (capped), and counts its attempts (no time is measured:
//!   the waits are recorded by a fake host, DEV-130);
//! * `manifest`: the manifest agrees with the `hello` and passes the checks of [`crate::manifest::check`].
//!
//! A helper that never answers makes the kit wait for ever: a test of a hung helper is a test that does not end, as everywhere else (DEV-130 forbids a clock).

use crate::hello::known_features;
use crate::manifest;
use crate::retry::{Retry, RetryPolicy};
use crate::serve::{serve, Addon};
use crate::testing::FakeHost;
use serde_json::{json, Value};
use shale_source_protocol::framing::{read_message, write_message, Id, Message, RpcError, MAX_LINE, METHOD_NOT_FOUND, NO_COMMON_VERSION};
use shale_source_protocol::transport::{pipe, Endpoint, PipeReader, PipeWriter};
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{methods, negotiate, Hello, Manifest, ProtocolVersion};
use std::io::{BufReader, Read, Write};
use std::time::Duration;

/// The two ends of a running helper, as the host sees them: what the helper writes, what it reads, and what to do once the kit has closed both (wait for the
/// thread or the process to end).
pub struct Helper {
    reader: Box<dyn Read + Send>,
    writer: Box<dyn Write + Send>,
    on_close: Option<Box<dyn FnOnce() + Send>>,
}

impl Helper {
    /// A helper started by the caller: its stdout, its stdin.
    pub fn new(reader: impl Read + Send + 'static, writer: impl Write + Send + 'static) -> Helper {
        Helper { reader: Box::new(reader), writer: Box::new(writer), on_close: None }
    }

    /// What to run after the kit closed the helper's stdin and stopped reading (wait for the process, join the thread).
    pub fn on_close(mut self, then: impl FnOnce() + Send + 'static) -> Helper {
        self.on_close = Some(Box::new(then));
        self
    }

    /// A helper on a thread of this process: `run` gets the pipe ends the helper reads and writes, and returns when the host closes the connection.
    pub fn in_process(run: impl FnOnce(PipeReader, PipeWriter) + Send + 'static) -> Helper {
        let (to_helper, helper_reads) = pipe();
        let (helper_writes, from_helper) = pipe();
        let thread = std::thread::spawn(move || run(helper_reads, helper_writes));
        Helper::new(from_helper, to_helper).on_close(move || {
            let _ = thread.join();
        })
    }

    /// An add-on served by [`crate::serve::serve`] on a thread of this process.
    pub fn serving<A: Addon + Send + 'static>(mut addon: A) -> Helper {
        Helper::in_process(move |reader, writer| {
            let _ = serve(&mut Endpoint::new(reader, writer), &mut addon);
        })
    }
}

/// What the kit checks.
pub struct Subject {
    /// The add-on's id: the `hello` and the manifest must say it.
    pub id: String,
    /// Starts a fresh helper; the kit calls it once per check.
    pub start: Box<dyn Fn() -> Helper>,
    /// The add-on's manifest, as the host reads it (the add-on parses its `manifest.toml`, or builds it with [`crate::manifest::ManifestBuilder`]).
    pub manifest: Manifest,
    /// The policy the add-on retries a "come back later" answer with.
    pub retry: RetryPolicy,
}

/// A conversation with a started helper, as the host would have it. The two ends close, then the helper is waited for.
struct Talk {
    reader: BufReader<Box<dyn Read + Send>>,
    writer: Box<dyn Write + Send>,
    next_id: i64,
    _closer: Closer,
}

struct Closer(Option<Box<dyn FnOnce() + Send>>);

impl Drop for Closer {
    fn drop(&mut self) {
        if let Some(then) = self.0.take() {
            then();
        }
    }
}

impl Talk {
    fn start(subject: &Subject) -> Talk {
        let helper = (subject.start)();
        Talk { reader: BufReader::new(helper.reader), writer: helper.writer, next_id: 1, _closer: Closer(helper.on_close) }
    }

    fn send(&mut self, message: &Message) -> Result<(), String> {
        write_message(&mut self.writer, message).map_err(|e| e.to_string())
    }

    fn raw(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.writer.write_all(bytes).and_then(|()| self.writer.flush()).map_err(|e| e.to_string())
    }

    fn recv(&mut self) -> Result<Message, String> {
        match read_message(&mut self.reader) {
            Ok(Some(m)) => Ok(m),
            Ok(None) => Err("the helper closed the connection".to_string()),
            // a line of the helper that is not a message is a failure of the helper
            Err(e) => Err(format!("the helper wrote a line that is no message: {e}")),
        }
    }

    /// A request and its answer: `Ok(Err(error))` is an error answer of the helper, the outer `Err` a broken conversation. Messages of the helper that are not
    /// this answer (notifications) are skipped.
    fn call(&mut self, method: &str, params: Value) -> Result<Result<Value, RpcError>, String> {
        let id = self.next_id;
        self.next_id += 1;
        self.send(&Message::request(id, method, params))?;
        loop {
            match self.recv()? {
                Message::Response(r) if r.id == Id::Number(id) => return Ok(r.outcome),
                Message::Response(r) => return Err(format!("{method}: an answer for the request {:?}, which was not asked", r.id)),
                _ => {}
            }
        }
    }

    /// A request that must be answered with a result.
    fn call_ok(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.call(method, params)?.map_err(|e| format!("{method} was refused: {e}"))
    }

    /// A request that must be answered with an error of `code`.
    fn call_refused(&mut self, method: &str, params: Value, code: i64) -> Result<(), String> {
        match self.call(method, params)? {
            Err(e) if e.code == code => Ok(()),
            Err(e) => Err(format!("{method} was refused with {e}, not with the code {code}")),
            Ok(v) => Err(format!("{method} was answered ({v}), not refused with the code {code}")),
        }
    }

    /// The helper still answers: used after something odd was sent.
    fn still_answers(&mut self, after: &str) -> Result<(), String> {
        self.call_ok(methods::PING, Value::Null).map(|_| ()).map_err(|e| format!("after {after}: {e}"))
    }
}

/// The host's `hello` of the kit: every protocol version and feature this crate knows, an experimental feature and a field no version defines.
fn host_hello() -> Value {
    let mut features = known_features();
    features.push("x-conformance-experiment");
    let mut v = serde_json::to_value(Hello::new(vec![ProtocolVersion::CURRENT, ProtocolVersion::new(1, 1), ProtocolVersion::V1_2], &features)).unwrap_or(Value::Null);
    v["field_of_a_later_version"] = json!({"anything": [1, 2, 3]});
    v
}

/// The helper's `hello`, checked.
fn check_hello(subject: &Subject, talk: &mut Talk) -> Result<Hello, String> {
    let answer = talk.call_ok(methods::HELLO, host_hello())?;
    let theirs: Hello = serde_json::from_value(answer).map_err(|e| format!("the answer to ssp/hello is no hello: {e}"))?;
    theirs.validate().map_err(|e| format!("the hello is invalid: {e}"))?;
    match &theirs.extension {
        Some(e) if e.id == subject.id && !e.version.is_empty() => {}
        Some(e) => return Err(format!("the hello says it is {:?} version {:?}, not {:?}", e.id, e.version, subject.id)),
        None => return Err("the hello does not say which add-on it is".to_string()),
    }
    if !theirs.protocol.iter().any(|v| v.major == ProtocolVersion::CURRENT.major) {
        return Err("the hello lists no version of protocol 1".to_string());
    }
    let mut seen = Vec::new();
    for f in &theirs.features {
        if seen.contains(&f) {
            return Err(format!("the hello lists the feature {f:?} twice"));
        }
        seen.push(f);
    }
    let ours: Hello = serde_json::from_value(host_hello()).map_err(|e| e.to_string())?;
    negotiate(&ours, &theirs).map_err(|e| format!("the host cannot negotiate with the hello: {e}"))?;
    // no major in common: refused, and the helper goes on
    talk.call_refused(methods::HELLO, serde_json::to_value(Hello::new(vec![ProtocolVersion::new(9, 0)], &[])).unwrap_or(Value::Null), NO_COMMON_VERSION)?;
    talk.still_answers("a hello with no protocol major in common")?;
    Ok(theirs)
}

fn check_ping(_: &Subject, talk: &mut Talk) -> Result<(), String> {
    talk.call_ok(methods::PING, Value::Null)?;
    talk.call_ok(methods::PING, json!({"unknown_field": 1, "nested": {"also": [true]}}))?;
    Ok(())
}

fn check_unknown_method(_: &Subject, talk: &mut Talk) -> Result<(), String> {
    talk.call_refused("conformance/no-such-method", json!({"a": 1}), METHOD_NOT_FOUND)?;
    talk.still_answers("a request for an unknown method")?;
    // a notification is never answered, whatever its method: the next message is the answer to the ping
    talk.send(&Message::notification("conformance/no-such-notification", json!({"a": 1})))?;
    let id = talk.next_id;
    talk.next_id += 1;
    talk.send(&Message::request(id, methods::PING, Value::Null))?;
    match talk.recv()? {
        Message::Response(r) if r.id == Id::Number(id) && r.outcome.is_ok() => Ok(()),
        other => Err(format!("a notification of an unknown method was answered, or the ping was not: {other:?}")),
    }
}

fn check_cancel(_: &Subject, talk: &mut Talk) -> Result<(), String> {
    talk.call_ok(methods::TASKS_CANCEL, json!({"key": "conformance:not-running"}))?;
    talk.call_ok(methods::TASKS_CANCEL, json!({"key": "conformance:not-running", "unknown_field": true}))?;
    talk.still_answers("a cancel of a task that is not running")
}

fn check_malformed(_: &Subject, talk: &mut Talk) -> Result<(), String> {
    for (what, bytes) in [
        ("a line that is no JSON", b"this is not json\n".to_vec()),
        ("JSON that is no message", b"[1, 2, 3]\n".to_vec()),
        ("a wrong version", b"{\"jsonrpc\":\"1.0\",\"method\":\"ssp/ping\",\"id\":7}\n".to_vec()),
        ("a line that is not UTF-8", b"\xff\xfe\xfd\n".to_vec()),
        ("a blank line", b"\n\r\n".to_vec()),
    ] {
        talk.raw(&bytes)?;
        talk.still_answers(what)?;
    }
    let mut long = vec![b'x'; MAX_LINE + 10];
    long.push(b'\n');
    talk.raw(&long)?;
    talk.still_answers("a line over the limit of 1 MiB")
}

fn check_retry(subject: &Subject, _: &mut Talk) -> Result<(), String> {
    let p = subject.retry;
    let first = p.delay(0, None);
    if first.is_zero() {
        return Err("the first retry waits no time".to_string());
    }
    let mut last = Duration::ZERO;
    for attempt in 0..12 {
        let d = p.delay(attempt, None);
        if d < last || d > p.backoff_cap {
            return Err(format!("the back-off of retry {attempt} is {d:?} after {last:?}, with the cap {:?}", p.backoff_cap));
        }
        last = d;
    }
    let named = Duration::from_secs(2).min(p.retry_after_cap);
    if p.delay(0, Some("2")) != named || p.delay(3, Some(" 2 ")) != named {
        return Err("a Retry-After of 2 seconds is not obeyed".to_string());
    }
    if p.delay(0, Some("99999999")) != p.retry_after_cap {
        return Err("a very long Retry-After is not capped".to_string());
    }
    if p.delay(1, Some("tomorrow")) != p.delay(1, None) {
        return Err("a Retry-After that is no number of seconds is not taken as none".to_string());
    }
    let mut host = FakeHost::new();
    let mut retry = Retry::new(p);
    while retry.wait(&mut host, None) {}
    if retry.attempts() != p.retries || host.waits.len() != p.retries as usize {
        return Err(format!("{} retries were allowed, {} were counted and {} waits were made", p.retries, retry.attempts(), host.waits.len()));
    }
    host.cancelled = true;
    if Retry::new(p).wait(&mut host, None) || host.waits.len() != p.retries as usize {
        return Err("a cancelled task still waits for a retry".to_string());
    }
    Ok(())
}

/// Runs the kit: every check on a fresh helper. Returns what failed, one line each, `check: why`; nothing when the helper conforms.
pub fn run(subject: &Subject) -> Vec<String> {
    let mut failures = Vec::new();
    let mut record = |name: &str, outcome: Result<(), String>| {
        if let Err(why) = outcome {
            failures.push(format!("{name}: {why}"));
        }
    };
    let mut hello = None;
    {
        let mut talk = Talk::start(subject);
        match check_hello(subject, &mut talk) {
            Ok(h) => hello = Some(h),
            Err(why) => record("hello", Err(why)),
        }
    }
    for (name, check) in [("ping", check_ping as fn(&Subject, &mut Talk) -> Result<(), String>), ("unknown method", check_unknown_method), ("cancel", check_cancel), ("malformed lines", check_malformed), ("retry", check_retry)] {
        let mut talk = Talk::start(subject);
        record(name, check(subject, &mut talk));
    }
    match hello {
        Some(h) => {
            let problems = manifest::check(&subject.manifest, &h);
            record("manifest", if problems.is_empty() { Ok(()) } else { Err(problems.join("; ")) });
        }
        None => record("manifest", Err("not checked: the helper's hello failed".to_string())),
    }
    failures
}

/// [`run`], and a panic that lists every failure: the one call of an add-on's conformance test.
pub fn assert_conforms(subject: &Subject) {
    let failures = run(subject);
    assert!(failures.is_empty(), "the add-on {:?} does not conform to the protocol (EXT-252):\n{}", subject.id, failures.join("\n"));
}
