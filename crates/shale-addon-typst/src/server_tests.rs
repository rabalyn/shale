//! The helper over the in-process pipe (EXT-008, EXT-221, EXT-222): the handshake, `engine/check`, a compile and what a request that makes
//! no sense gets. The compile itself is `compile_tests.rs`.

use super::server::{hello, serve, Compiler};
use serde_json::{json, Value};
use shale_addon_sdk::conformance::{assert_conforms, Helper, Subject};
use shale_addon_sdk::retry::RetryPolicy;
use shale_addon_sdk::threaded::{Call, Handled, Outbox, Service};
use shale_source_protocol::framing::{read_message, Id, Message, RpcError, INVALID_PARAMS, METHOD_NOT_FOUND, NO_COMMON_VERSION};
use shale_source_protocol::transport::{pipe, Endpoint, PipeEndpoint};
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{compile_task_key, feature, methods, EngineChecked, EngineOutcome, EngineResult, Hello, Manifest, ProtocolVersion, ENGINE_CHECK, ENGINE_COMPILE, OUT_FILE};
use std::io::BufReader;
use std::sync::Arc;
use test_dir::TestDir;

/// A helper on a thread, and the host's end of its pipes.
fn helper() -> (PipeEndpoint, std::thread::JoinHandle<Result<(), String>>) {
    let (host_writes, helper_reads) = pipe();
    let (helper_writes, host_reads) = pipe();
    let thread = std::thread::spawn(move || serve(helper_reads, helper_writes));
    (Endpoint::new(host_reads, host_writes), thread)
}

/// The answer to a request.
fn call(host: &mut PipeEndpoint, id: i64, method: &str, params: Value) -> Result<Value, RpcError> {
    host.send(&Message::request(id, method, params)).unwrap();
    loop {
        match host.recv().unwrap().expect("the helper answers") {
            Message::Response(r) if r.id == Id::Number(id) => return r.outcome,
            _ => {}
        }
    }
}

/// The folders of a compile of `main.typ` with `text`, and the params that ask for it (`out` names the output folder).
fn compile_params(d: &TestDir, out: &str, text: &str) -> Value {
    std::fs::create_dir_all(d.join("in")).unwrap();
    std::fs::create_dir_all(d.join(out)).unwrap();
    std::fs::write(d.join("in").join("main.typ"), text).unwrap();
    json!({"run": format!("run-{out}"), "engine": "typst", "entry": "main.typ", "in_dir": d.join("in").to_str().unwrap(), "out_dir": d.join(out).to_str().unwrap(), "wall_seconds": 60, "max_pages": 10, "max_bytes": 10_000_000})
}

// spec: EXT-004, EXT-221
#[test]
fn ext_221_the_helper_says_hello_with_the_engines_feature_and_answers_a_ping() {
    let (mut host, thread) = helper();
    let answer = call(&mut host, 1, methods::HELLO, serde_json::to_value(Hello::new(vec![ProtocolVersion::CURRENT], &[feature::ENGINES])).unwrap());
    let theirs: Hello = serde_json::from_value(answer.unwrap()).unwrap();
    assert_eq!(theirs.features, [feature::ENGINES]);
    assert_eq!(theirs.extension.unwrap().id, "typst");
    hello().validate().unwrap();
    assert!(call(&mut host, 2, methods::PING, json!({})).is_ok());
    assert_eq!(call(&mut host, 3, "sync", json!({})).unwrap_err().code, METHOD_NOT_FOUND);
    assert_eq!(call(&mut host, 4, "engine/result", json!({})).unwrap_err().code, METHOD_NOT_FOUND, "engine/result is the name of an answer, not a request");
    assert_eq!(call(&mut host, 5, methods::HELLO, serde_json::to_value(Hello::new(vec![ProtocolVersion::new(7, 0)], &[])).unwrap()).unwrap_err().code, NO_COMMON_VERSION);
    drop(host);
    thread.join().unwrap().unwrap();
}

// spec: EXT-221
#[test]
fn ext_221_engine_check_answers_the_compiler_version_and_the_bundled_fonts() {
    let (mut host, thread) = helper();
    let checked: EngineChecked = serde_json::from_value(call(&mut host, 1, ENGINE_CHECK, json!({})).unwrap()).unwrap();
    checked.validate().unwrap();
    assert_eq!(checked.version, crate::COMPILER_VERSION);
    assert!(checked.fonts.iter().any(|f| f == "Libertinus Serif"), "{:?}", checked.fonts);
    drop(host);
    thread.join().unwrap().unwrap();
}

// spec: EXT-222
#[test]
fn ext_222_engine_compile_answers_done_with_the_file_and_failed_with_diagnostics() {
    let d = TestDir::new("typst-server-compile");
    let (mut host, thread) = helper();
    let done: EngineResult = serde_json::from_value(call(&mut host, 1, ENGINE_COMPILE, compile_params(&d, "out1", "= Hello\n")).unwrap()).unwrap();
    done.validate().unwrap();
    assert_eq!(done.outcome, EngineOutcome::Done, "{:?}", done.diagnostics);
    assert_eq!((done.pages, done.files.as_slice()), (Some(1), [OUT_FILE.to_string()].as_slice()));
    assert!(std::fs::read(d.join("out1").join(OUT_FILE)).unwrap().starts_with(b"%PDF-"));
    let failed: EngineResult = serde_json::from_value(call(&mut host, 2, ENGINE_COMPILE, compile_params(&d, "out2", "#nothing_here()\n")).unwrap()).unwrap();
    failed.validate().unwrap();
    assert_eq!(failed.outcome, EngineOutcome::Failed);
    assert_eq!(failed.diagnostics[0].line, Some(1));
    assert!(!d.join("out2").join(OUT_FILE).exists());
    drop(host);
    thread.join().unwrap().unwrap();
}

// spec: EXT-222
#[test]
fn ext_222_a_compile_request_that_makes_no_sense_is_an_error_not_a_run() {
    let d = TestDir::new("typst-server-bad");
    let (mut host, thread) = helper();
    let good = compile_params(&d, "out", "x\n");
    let mut outside = good.clone();
    outside["entry"] = json!("../secret.typ");
    let mut other = good.clone();
    other["engine"] = json!("latex");
    let mut extra = good.clone();
    extra["shell"] = json!("rm -rf /");
    let mut no_pages = good;
    no_pages["max_pages"] = json!(0);
    for (n, params) in [outside, other, extra, no_pages, json!({})].into_iter().enumerate() {
        assert_eq!(call(&mut host, n as i64 + 1, ENGINE_COMPILE, params).unwrap_err().code, INVALID_PARAMS, "request {n}");
    }
    assert!(!d.join("out").join(OUT_FILE).exists());
    drop(host);
    thread.join().unwrap().unwrap();
}

// spec: EXT-225
#[test]
fn ext_225_a_cancel_answers_the_compile_once_and_the_next_compile_still_works() {
    let d = TestDir::new("typst-server-cancel");
    let (mut host, thread) = helper();
    host.send(&Message::request(1, ENGINE_COMPILE, compile_params(&d, "out1", "= One\n"))).unwrap();
    host.send(&Message::request(2, methods::TASKS_CANCEL, json!({"key": compile_task_key("typst", "typst")}))).unwrap();
    host.send(&Message::request(3, ENGINE_COMPILE, compile_params(&d, "out3", "= Three\n"))).unwrap();
    host.send(&Message::request(4, methods::TASKS_CANCEL, json!({"key": "somebody/else"}))).unwrap();
    let mut answers: Vec<(i64, Result<Value, RpcError>)> = Vec::new();
    while answers.len() < 4 {
        if let Message::Response(r) = host.recv().unwrap().expect("the helper answers") {
            let Id::Number(n) = r.id else { panic!("a number id") };
            answers.push((n, r.outcome));
        }
    }
    let answer = |n: i64| answers.iter().filter(|(id, _)| *id == n).map(|(_, o)| o.clone()).collect::<Vec<_>>();
    assert_eq!(answer(1).len(), 1, "the first compile is answered once");
    let first: EngineResult = serde_json::from_value(answer(1)[0].clone().unwrap()).unwrap();
    assert!(matches!(first.outcome, EngineOutcome::Cancelled | EngineOutcome::Done), "{:?}", first.outcome);
    assert_eq!(answer(2), [Ok(json!({}))]);
    assert_eq!(answer(4), [Ok(json!({}))], "a key that is not ours changes nothing");
    let third: EngineResult = serde_json::from_value(answer(3)[0].clone().unwrap()).unwrap();
    assert_eq!(third.outcome, EngineOutcome::Done, "{:?}", third.diagnostics);
    assert!(d.join("out3").join(OUT_FILE).exists());
    drop(host);
    thread.join().unwrap().unwrap();
}

// spec: EXT-252, EXT-254
#[test]
fn ext_254_typst_conforms() {
    let mut manifest: Manifest = toml::from_str(crate::MANIFEST).expect("manifest.toml is a manifest");
    // the shipped file names no target: the build adds it for each platform
    manifest.targets.push("x86_64-unknown-linux-gnu".into());
    let subject = Subject {
        id: crate::ID.into(),
        start: Box::new(|| {
            Helper::in_process(|reader, writer| {
                let _ = serve(reader, writer);
            })
        }),
        manifest,
        retry: RetryPolicy::DEFAULT,
    };
    assert_conforms(&subject);
}

// spec: EXT-225
#[test]
fn ext_225_a_cancel_that_follows_the_request_answers_it_cancelled_once_though_its_thread_has_not_started() {
    let d = TestDir::new("typst-server-early-cancel");
    let (writes, reads) = pipe();
    let out = Arc::new(Outbox::new(Box::new(writes)));
    let compiler = Compiler::new(Arc::clone(&out));
    let call = |id: i64, params: Value| Call { id: Id::Number(id), method: ENGINE_COMPILE.into(), params, out: Arc::clone(&out) };
    // the reader accepts the request and takes the cancel after it; the request's thread runs `handle` last (the order the SDK guarantees, made certain)
    let first = call(7, compile_params(&d, "out1", "= One\n"));
    compiler.accept(&first);
    compiler.cancel("somebody/else");
    compiler.cancel(&compile_task_key("typst", "typst"));
    let early = compiler.handle(first);
    assert!(matches!(early, Handled::Replied), "the compile does not answer, the cancel did");
    assert!(!d.join("out1").join(OUT_FILE).exists(), "the compile did not run");
    // a compile accepted while another one is going on is refused as busy
    let (second, third) = (call(8, compile_params(&d, "out2", "= Two\n")), call(9, compile_params(&d, "out3", "= Three\n")));
    compiler.accept(&second);
    compiler.accept(&third);
    let Handled::Answer(Err(busy)) = compiler.handle(third) else { panic!("the third compile is busy") };
    assert!(busy.message.contains("busy"), "{busy:?}");
    let Handled::Answer(Ok(next)) = compiler.handle(second) else { panic!("the second compile answers") };
    assert_eq!(serde_json::from_value::<EngineResult>(next).unwrap().outcome, EngineOutcome::Done);
    drop(compiler);
    drop(call);
    drop(out);
    let mut reader = BufReader::new(reads);
    let mut sent = Vec::new();
    while let Some(m) = read_message(&mut reader).unwrap() {
        sent.push(m);
    }
    assert_eq!(sent.len(), 1, "exactly one message: {sent:?}");
    let Message::Response(r) = &sent[0] else { panic!("an answer") };
    assert_eq!(r.id, Id::Number(7));
    let cancelled: EngineResult = serde_json::from_value(r.outcome.clone().unwrap()).unwrap();
    assert_eq!(cancelled.outcome, EngineOutcome::Cancelled);
}
