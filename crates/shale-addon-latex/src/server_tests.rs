//! The helper over the in-process pipe (EXT-008, EXT-221, EXT-222, EXT-225, EXT-277): the handshake, `engine/check`, a compile with programs that replay
//! logs, what a request that makes no sense gets, cancel and busy. The compile itself is `compile_tests.rs`.

use super::server::{hello, serve, serve_with, Compiler, Starter};
use crate::fake_tests::{good, lua, Fake};
use serde_json::{json, Value};
use shale_addon_sdk::conformance::{assert_conforms, Helper, Subject};
use shale_addon_sdk::retry::RetryPolicy;
use shale_addon_sdk::threaded::{Call, Handled, Outbox, Service};
use shale_source_protocol::framing::{read_message, Id, Message, RpcError, INTERNAL_ERROR, INVALID_PARAMS, METHOD_NOT_FOUND, NO_COMMON_VERSION};
use shale_source_protocol::transport::{pipe, Endpoint, PipeEndpoint};
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{compile_task_key, feature, methods, EngineAccepts, EngineChecked, EngineOutcome, EngineResult, Hello, Manifest, Programs, ProtocolVersion, Ran, RanEnding, ENGINE_CHECK, ENGINE_COMPILE, OUT_FILE};
use shale_source_protocol::{templates_task_key, TemplatesResult, TEMPLATES_BUILD};
use std::io::BufReader;
use std::sync::Arc;
use test_dir::TestDir;

/// A helper on a thread whose programs are `fake`, and the host's end of its pipes.
fn helper(fake: Fake) -> (PipeEndpoint, std::thread::JoinHandle<Result<(), String>>) {
    let (host_writes, helper_reads) = pipe();
    let (helper_writes, host_reads) = pipe();
    let starter: Starter = Arc::new(move |_| Box::new(fake.clone()) as Box<dyn Programs>);
    let thread = std::thread::spawn(move || serve_with(helper_reads, helper_writes, starter));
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

/// The folders of a compile of `main.tex` in the folder `name` of `d`, and the params that ask for it.
fn compile_params(d: &TestDir, name: &str) -> Value {
    let base = d.join(name);
    std::fs::create_dir_all(base.join("in")).unwrap();
    std::fs::create_dir_all(base.join("out")).unwrap();
    std::fs::write(base.join("in").join("main.tex"), "\\documentclass{article}\n").unwrap();
    let bin = d.join("bin");
    json!({"run": format!("run-{name}"), "engine": "latex", "entry": "main.tex", "in_dir": base.join("in").to_str().unwrap(), "out_dir": base.join("out").to_str().unwrap(),
        "scratch_dir": base.join("scratch").to_str().unwrap(), "wall_seconds": 600, "max_pages": 10, "max_bytes": 10_000_000, "latex": {"tex_bin": bin.to_str().unwrap()}})
}

// spec: EXT-004, EXT-221
#[test]
fn ext_221_the_helper_says_hello_with_the_engines_feature_and_answers_a_ping() {
    let (mut host, thread) = helper(Fake::always(good()));
    let answer = call(&mut host, 1, methods::HELLO, serde_json::to_value(Hello::new(vec![ProtocolVersion::CURRENT], &[feature::ENGINES])).unwrap());
    let theirs: Hello = serde_json::from_value(answer.unwrap()).unwrap();
    assert_eq!(theirs.features, [feature::ENGINES]);
    assert_eq!(theirs.extension.unwrap().id, "latex");
    hello().validate().unwrap();
    assert!(call(&mut host, 2, methods::PING, json!({})).is_ok());
    assert_eq!(call(&mut host, 3, "sync", json!({})).unwrap_err().code, METHOD_NOT_FOUND);
    assert_eq!(call(&mut host, 4, "engine/result", json!({})).unwrap_err().code, METHOD_NOT_FOUND);
    assert_eq!(call(&mut host, 5, methods::HELLO, serde_json::to_value(Hello::new(vec![ProtocolVersion::new(7, 0)], &[])).unwrap()).unwrap_err().code, NO_COMMON_VERSION);
    drop(host);
    thread.join().unwrap().unwrap();
}

// spec: EXT-277
#[test]
fn ext_277_engine_check_answers_the_version_of_lualatex_and_is_not_ready_without_one() {
    let version: crate::fake_tests::Step = Box::new(|_| Ok(Ran { ending: RanEnding::Exited(Some(0)), tail: "\nThis is LuaTeX, Version 1.18.0 (TeX Live 2024)\nmore\n".into() }));
    let (mut host, thread) = helper(Fake::always(version));
    let d = TestDir::new("latex-server-check");
    let tex_bin = d.to_str().unwrap();
    let checked: EngineChecked = serde_json::from_value(call(&mut host, 1, ENGINE_CHECK, json!({"tex_bin": tex_bin})).unwrap()).unwrap();
    checked.validate().unwrap();
    assert_eq!(checked.version, "This is LuaTeX, Version 1.18.0 (TeX Live 2024)");
    assert_eq!(call(&mut host, 2, ENGINE_CHECK, json!({})).unwrap_err().code, INVALID_PARAMS, "no folder of the programs");
    assert_eq!(call(&mut host, 3, ENGINE_CHECK, json!({"tex_bin": "relative/bin"})).unwrap_err().code, INVALID_PARAMS);
    drop(host);
    thread.join().unwrap().unwrap();
    // a LuaLaTeX that cannot be started, and one that exits with an error: not ready, with the reason
    let none: crate::fake_tests::Step = Box::new(|_| Err(std::io::Error::other("no such file")));
    let broken: crate::fake_tests::Step = Box::new(|_| Ok(Ran { ending: RanEnding::Exited(Some(1)), tail: "boom".into() }));
    for (n, step) in [none, broken].into_iter().enumerate() {
        let (mut host, thread) = helper(Fake::always(step));
        let e = call(&mut host, 1, ENGINE_CHECK, json!({"tex_bin": tex_bin})).unwrap_err();
        assert_eq!(e.code, INTERNAL_ERROR, "case {n}");
        assert!(e.message.contains("not ready"), "{e:?}");
        drop(host);
        thread.join().unwrap().unwrap();
    }
}

// spec: EXT-222, EXT-277
#[test]
fn ext_222_engine_compile_answers_done_with_the_files_and_failed_with_diagnostics() {
    let d = TestDir::new("latex-server-compile");
    let (mut host, thread) = helper(Fake::always(good()));
    let done: EngineResult = serde_json::from_value(call(&mut host, 1, ENGINE_COMPILE, compile_params(&d, "one")).unwrap()).unwrap();
    done.validate_for(&EngineAccepts::Latex).unwrap();
    assert_eq!(done.outcome, EngineOutcome::Done, "{:?}", done.diagnostics);
    assert_eq!((done.pages, done.runs), (Some(2), Some(1)));
    assert!(d.join("one").join("out").join(OUT_FILE).is_file() && d.join("one").join("out").join("main.log").is_file());
    drop(host);
    thread.join().unwrap().unwrap();
    let (mut host, thread) = helper(Fake::always(lua("! Undefined control sequence.\n", &[], 1)));
    let failed: EngineResult = serde_json::from_value(call(&mut host, 1, ENGINE_COMPILE, compile_params(&d, "two")).unwrap()).unwrap();
    failed.validate_for(&EngineAccepts::Latex).unwrap();
    assert_eq!(failed.outcome, EngineOutcome::Failed);
    assert!(!d.join("two").join("out").join(OUT_FILE).exists());
    drop(host);
    thread.join().unwrap().unwrap();
}

// spec: EXT-222, EXT-277
#[test]
fn ext_222_a_compile_request_that_makes_no_sense_is_an_error_not_a_run() {
    let d = TestDir::new("latex-server-bad");
    let fake = Fake::always(good());
    let (mut host, thread) = helper(fake.clone());
    let good_params = compile_params(&d, "x");
    let mut outside = good_params.clone();
    outside["entry"] = json!("../secret.tex");
    let mut other = good_params.clone();
    other["engine"] = json!("typst");
    let mut extra = good_params.clone();
    extra["shell"] = json!("rm -rf /");
    let mut no_latex = good_params.clone();
    no_latex.as_object_mut().unwrap().remove("latex");
    let mut relative = good_params.clone();
    relative["latex"]["tex_bin"] = json!("bin");
    let mut no_pages = good_params;
    no_pages["max_pages"] = json!(0);
    for (n, params) in [outside, other, extra, no_latex, relative, no_pages, json!({})].into_iter().enumerate() {
        assert_eq!(call(&mut host, n as i64 + 1, ENGINE_COMPILE, params).unwrap_err().code, INVALID_PARAMS, "request {n}");
    }
    assert!(fake.programs().is_empty() && !d.join("x").join("out").join(OUT_FILE).exists());
    drop(host);
    thread.join().unwrap().unwrap();
}

// spec: EXT-225, EXT-277
#[test]
fn ext_225_a_cancel_answers_the_compile_once_and_the_next_compile_still_works() {
    let d = TestDir::new("latex-server-cancel");
    let (mut host, thread) = helper(Fake::always(good()));
    host.send(&Message::request(1, ENGINE_COMPILE, compile_params(&d, "one"))).unwrap();
    host.send(&Message::request(2, methods::TASKS_CANCEL, json!({"key": compile_task_key("latex", "latex")}))).unwrap();
    host.send(&Message::request(3, ENGINE_COMPILE, compile_params(&d, "three"))).unwrap();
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
    assert!(d.join("three").join("out").join(OUT_FILE).exists());
    drop(host);
    thread.join().unwrap().unwrap();
}

// spec: EXT-252, EXT-254, EXT-277
#[test]
fn ext_254_latex_conforms() {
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

// spec: EXT-225, EXT-277
#[test]
fn ext_225_a_cancel_that_follows_the_request_answers_it_cancelled_once_though_its_thread_has_not_started() {
    let d = TestDir::new("latex-server-early-cancel");
    let (writes, reads) = pipe();
    let out = Arc::new(Outbox::new(Box::new(writes)));
    let fake = Fake::always(good());
    let starter: Starter = {
        let fake = fake.clone();
        Arc::new(move |_| Box::new(fake.clone()) as Box<dyn Programs>)
    };
    let compiler = Compiler::new(Arc::clone(&out), starter);
    let call = |id: i64, params: Value| Call { id: Id::Number(id), method: ENGINE_COMPILE.into(), params, out: Arc::clone(&out) };
    // the reader accepts the request and takes the cancel after it; the request's thread runs `handle` last (the order the SDK guarantees, made certain)
    let first = call(7, compile_params(&d, "one"));
    compiler.accept(&first);
    compiler.cancel("somebody/else");
    compiler.cancel(&compile_task_key("latex", "latex"));
    let early = compiler.handle(first);
    assert!(matches!(early, Handled::Replied), "the compile does not answer, the cancel did");
    assert!(fake.programs().is_empty(), "the compile did not run");
    // a compile accepted while another one is going on is refused as busy
    let (second, third) = (call(8, compile_params(&d, "two")), call(9, compile_params(&d, "three")));
    compiler.accept(&second);
    compiler.accept(&third);
    let Handled::Answer(Err(busy)) = compiler.handle(third) else { panic!("the third compile is busy") };
    assert!(busy.message.contains("busy"), "{busy:?}");
    let Handled::Answer(Ok(next)) = compiler.handle(second) else { panic!("the second compile answers") };
    assert_eq!(serde_json::from_value::<EngineResult>(next).unwrap().outcome, EngineOutcome::Done);
    drop(compiler);
    drop(out);
    let mut reader = BufReader::new(reads);
    let mut sent = Vec::new();
    while let Some(m) = read_message(&mut reader).unwrap() {
        sent.push(m);
    }
    // (the second compile, which ran, said its steps as progress; the cancelled one is answered once and says nothing)
    sent.retain(|m| !matches!(m, Message::Notification(n) if n.method == methods::PROGRESS));
    assert_eq!(sent.len(), 1, "exactly one message: {sent:?}");
    let Message::Response(r) = &sent[0] else { panic!("an answer") };
    assert_eq!(r.id, Id::Number(7));
    let cancelled: EngineResult = serde_json::from_value(r.outcome.clone().unwrap()).unwrap();
    assert_eq!(cancelled.outcome, EngineOutcome::Cancelled);
}

/// The folders of a build of the templates in `name` of `d`: a folder of two class files as the input, and the params that ask for it.
fn templates_params(d: &TestDir, name: &str) -> Value {
    let base = d.join(name);
    std::fs::create_dir_all(base.join("in").join("folder")).unwrap();
    std::fs::create_dir_all(base.join("out")).unwrap();
    std::fs::write(base.join("in").join("folder").join("fancy.cls"), "\\ProvidesClass{fancy}").unwrap();
    std::fs::write(base.join("in").join("folder").join("fancy-extra.sty"), "x").unwrap();
    json!({"run": format!("run-{name}"), "engine": "latex", "in_dir": base.join("in").to_str().unwrap(), "out_dir": base.join("out").to_str().unwrap(),
        "scratch_dir": base.join("scratch").to_str().unwrap(), "input": {"kind": "folder"}, "source": {"kind": "local", "path": "/x/fancy"}, "name": "fancy",
        "imported_at": "2026-12-13", "single_root": true, "wall_seconds": 600, "latex": {"tex_bin": d.join("bin").to_str().unwrap()}})
}

// spec: EXT-273, EXT-277
#[test]
fn ext_273_templates_build_answers_done_with_the_set_in_the_output_folder_and_reports_progress() {
    let d = TestDir::new("latex-server-templates");
    let (mut host, thread) = helper(Fake::scripted(vec![]));
    host.send(&Message::request(1, TEMPLATES_BUILD, templates_params(&d, "one"))).unwrap();
    let mut progress = Vec::new();
    let answer = loop {
        match host.recv().unwrap().expect("the helper answers") {
            Message::Response(r) if r.id == Id::Number(1) => break r.outcome,
            Message::Notification(n) if n.method == methods::PROGRESS => progress.push(n.params),
            _ => {}
        }
    };
    let done: TemplatesResult = serde_json::from_value(answer.unwrap()).unwrap();
    done.validate().unwrap();
    assert_eq!(done.outcome, EngineOutcome::Done, "{:?}", done.diagnostics);
    let set = done.set.unwrap();
    assert_eq!((set.id.as_str(), set.name.as_str(), set.files), ("fancy", "fancy", 4));
    assert!(d.join("one").join("out").join("set").join("tex").join("fancy.cls").is_file());
    assert!(!progress.is_empty(), "the build said what it did");
    assert!(progress.iter().all(|p| p["key"] == json!(templates_task_key("latex", "latex")) && p["cancellable"] == json!(true)), "{progress:?}");
    // a failed build answers failed, with no set
    std::fs::remove_dir_all(d.join("one")).unwrap();
    let mut empty = templates_params(&d, "two");
    std::fs::remove_file(d.join("two").join("in").join("folder").join("fancy.cls")).unwrap();
    std::fs::remove_file(d.join("two").join("in").join("folder").join("fancy-extra.sty")).unwrap();
    empty["name"] = json!("empty");
    let failed: TemplatesResult = serde_json::from_value(call(&mut host, 2, TEMPLATES_BUILD, empty).unwrap()).unwrap();
    assert_eq!((failed.outcome, failed.set), (EngineOutcome::Failed, None));
    drop(host);
    thread.join().unwrap().unwrap();
}

// spec: EXT-273
#[test]
fn ext_273_templates_build_lays_the_set_out_from_the_recipe_the_request_carries() {
    let d = TestDir::new("latex-server-templates-recipe");
    let (mut host, thread) = helper(Fake::scripted(vec![]));
    let mut params = templates_params(&d, "one");
    params["entry"] = json!("fancy");
    params["recipe"] = json!({"id": "fancy", "name": "Fancy University", "version": "abc1234", "settings": "accent = \"2\"\n", "readme": "# Fancy\n",
        "kinds": [["thesis", "name = \"Thesis\"\n"]], "logo_file": "fancy_logo"});
    let done: TemplatesResult = serde_json::from_value(call(&mut host, 1, TEMPLATES_BUILD, params).unwrap()).unwrap();
    assert_eq!(done.outcome, EngineOutcome::Done, "{:?}", done.diagnostics);
    let set = done.set.unwrap();
    assert_eq!((set.id.as_str(), set.name.as_str(), set.kinds.as_slice(), set.logo_needed), ("fancy", "Fancy University", ["thesis".to_string()].as_slice(), true));
    let out = d.join("one").join("out").join("set");
    assert_eq!(std::fs::read_to_string(out.join("README.md")).unwrap(), "# Fancy\n");
    assert!(std::fs::read_to_string(out.join("set.toml")).unwrap().contains("catalogue = \"fancy\""));
    drop(host);
    thread.join().unwrap().unwrap();
}

// spec: EXT-273, EXT-277
#[test]
fn ext_273_a_templates_request_that_makes_no_sense_is_an_error_not_a_build() {
    let d = TestDir::new("latex-server-templates-bad");
    let (mut host, thread) = helper(Fake::scripted(vec![]));
    let good_params = templates_params(&d, "x");
    let mut other = good_params.clone();
    other["engine"] = json!("typst");
    let mut extra = good_params.clone();
    extra["shell"] = json!("rm -rf /");
    let mut climbing = good_params.clone();
    climbing["input"] = json!({"kind": "archive", "file": "../x.zip"});
    let mut relative = good_params.clone();
    relative["latex"]["tex_bin"] = json!("bin");
    let mut no_day = good_params.clone();
    no_day["imported_at"] = json!("today");
    // an entry named without its recipe
    let mut no_recipe = good_params;
    no_recipe["entry"] = json!("fancy");
    for (n, params) in [other, extra, climbing, relative, no_day, no_recipe, json!({})].into_iter().enumerate() {
        assert_eq!(call(&mut host, n as i64 + 1, TEMPLATES_BUILD, params).unwrap_err().code, INVALID_PARAMS, "request {n}");
    }
    assert!(!d.join("x").join("out").join("set").exists());
    drop(host);
    thread.join().unwrap().unwrap();
}

// spec: EXT-225, EXT-273
#[test]
fn ext_273_a_cancel_answers_a_build_cancelled_once_and_one_job_at_a_time_is_busy() {
    let d = TestDir::new("latex-server-templates-cancel");
    let (writes, reads) = pipe();
    let out = Arc::new(Outbox::new(Box::new(writes)));
    let starter: Starter = Arc::new(move |_| Box::new(Fake::scripted(vec![])) as Box<dyn Programs>);
    let compiler = Compiler::new(Arc::clone(&out), starter);
    let call = |id: i64, method: &str, params: Value| Call { id: Id::Number(id), method: method.into(), params, out: Arc::clone(&out) };
    let first = call(7, TEMPLATES_BUILD, templates_params(&d, "one"));
    compiler.accept(&first);
    // the key of a compile does not end a build, the key of the build does
    compiler.cancel(&compile_task_key("latex", "latex"));
    compiler.cancel(&templates_task_key("latex", "latex"));
    assert!(matches!(compiler.handle(first), Handled::Replied), "the build does not answer, the cancel did");
    assert!(!d.join("one").join("out").join("set").exists(), "the build did not run");
    // a compile accepted while a build goes on is busy
    let (build, compile) = (call(8, TEMPLATES_BUILD, templates_params(&d, "two")), call(9, ENGINE_COMPILE, compile_params(&d, "three")));
    compiler.accept(&build);
    compiler.accept(&compile);
    let Handled::Answer(Err(busy)) = compiler.handle(compile) else { panic!("the compile is busy") };
    assert!(busy.message.contains("busy"), "{busy:?}");
    let Handled::Answer(Ok(next)) = compiler.handle(build) else { panic!("the build answers") };
    assert_eq!(serde_json::from_value::<TemplatesResult>(next).unwrap().outcome, EngineOutcome::Done);
    drop(compiler);
    drop(out);
    let mut reader = BufReader::new(reads);
    let mut responses = Vec::new();
    while let Some(m) = read_message(&mut reader).unwrap() {
        if let Message::Response(r) = m {
            responses.push(r);
        }
    }
    assert_eq!(responses.len(), 1, "exactly one answer: {responses:?}");
    assert_eq!(responses[0].id, Id::Number(7));
    let cancelled: TemplatesResult = serde_json::from_value(responses[0].outcome.clone().unwrap()).unwrap();
    assert_eq!(cancelled.outcome, EngineOutcome::Cancelled);
}
