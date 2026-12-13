//! The helper over the in-process pipe (EXT-008, EXT-143, EXT-146): the handshake, a run in pages, and what a request that makes no sense
//! gets. The conversion itself is `import_tests.rs`.

use super::server::{hello, serve};
use crate::import_tests::{wiki_files, write_tree};
use serde_json::{json, Value};
use shale_addon_sdk::conformance::{assert_conforms, Helper, Subject};
use shale_addon_sdk::retry::RetryPolicy;
use shale_source_protocol::framing::{Id, Message, METHOD_NOT_FOUND, NO_COMMON_VERSION};
use shale_source_protocol::transport::{pipe, Endpoint, PipeEndpoint};
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{feature, methods, Hello, ImporterPage, Manifest, Proposal, ProtocolVersion, PAGE_SIZE};
use test_dir::TestDir;

/// A helper on a thread, and the host's end of its pipes.
fn helper() -> (PipeEndpoint, std::thread::JoinHandle<Result<(), String>>) {
    let (host_writes, helper_reads) = pipe();
    let (helper_writes, host_reads) = pipe();
    let thread = std::thread::spawn(move || serve(helper_reads, helper_writes));
    (Endpoint::new(host_reads, host_writes), thread)
}

/// The answer to a request, skipping the notifications that come first.
fn call(host: &mut PipeEndpoint, id: i64, method: &str, params: Value) -> (Result<Value, shale_source_protocol::framing::RpcError>, Vec<Message>) {
    host.send(&Message::request(id, method, params)).unwrap();
    let mut seen = Vec::new();
    loop {
        match host.recv().unwrap().expect("the helper answers") {
            Message::Response(r) if r.id == Id::Number(id) => return (r.outcome, seen),
            other => seen.push(other),
        }
    }
}

fn run_params(d: &TestDir) -> Value {
    json!({"importer": "import", "input": d.join("wiki").to_str().unwrap(), "output": d.join("out").to_str().unwrap(), "folder_name": "Office", "source_name": "wiki", "task": "dokuwiki/import-run"})
}

// spec: EXT-004, EXT-143
#[test]
fn ext_143_the_helper_says_hello_with_the_importers_feature_and_answers_a_ping() {
    let (mut host, thread) = helper();
    let (answer, _) = call(&mut host, 1, methods::HELLO, serde_json::to_value(shale_source_protocol::Hello::new(vec![ProtocolVersion::CURRENT], &[feature::IMPORTERS])).unwrap());
    let theirs: shale_source_protocol::Hello = serde_json::from_value(answer.unwrap()).unwrap();
    assert_eq!(theirs.features, [feature::IMPORTERS]);
    assert_eq!(theirs.extension.unwrap().id, "dokuwiki");
    hello().validate().unwrap();
    let (answer, _) = call(&mut host, 2, methods::PING, json!({}));
    assert!(answer.is_ok());
    let (answer, _) = call(&mut host, 3, "sync", json!({}));
    assert_eq!(answer.unwrap_err().code, METHOD_NOT_FOUND);
    let (answer, _) = call(&mut host, 4, methods::HELLO, serde_json::to_value(Hello::new(vec![ProtocolVersion::new(7, 0)], &[])).unwrap());
    assert_eq!(answer.unwrap_err().code, NO_COMMON_VERSION);
    drop(host);
    thread.join().unwrap().unwrap();
}

// spec: EXT-146
#[test]
fn ext_146_a_run_answers_in_pages_of_at_most_500_proposals_and_progress_comes_first() {
    let d = TestDir::new("doku-server-pages");
    let mut files = wiki_files("");
    for i in 0..620 {
        files.push((format!("data/pages/bulk/p{i:04}.txt"), format!("====== P{i} ======\ntext {i}\n").into_bytes()));
    }
    write_tree(&d.join("wiki"), &files);
    let (mut host, thread) = helper();
    let (first, seen) = call(&mut host, 1, methods::IMPORTER_RUN, run_params(&d));
    assert!(seen.iter().any(|m| matches!(m, Message::Notification(n) if n.method == methods::PROGRESS)), "{seen:?}");
    let first: ImporterPage = serde_json::from_value(first.unwrap()).unwrap();
    first.validate().unwrap();
    assert_eq!(first.entries.len(), PAGE_SIZE);
    assert_eq!(first.summary.as_ref().unwrap().headline, "624 pages (2 of them folder notes) and 2 media files");
    let mut all = first.entries.clone();
    let mut next = first.next;
    let mut pages = 1;
    while let Some(cursor) = next {
        let (page, _) = call(&mut host, 10 + pages, methods::IMPORTER_ENTRIES, json!({"cursor": cursor}));
        let page: ImporterPage = serde_json::from_value(page.unwrap()).unwrap();
        assert!(page.summary.is_none() && page.entries.len() <= PAGE_SIZE);
        all.extend(page.entries);
        next = page.next;
        pages += 1;
    }
    // 624 notes, the report and 2 files, in pages of at most 500
    assert_eq!(all.len(), 624 + 1 + 2);
    assert_eq!(pages, 2);
    assert!(matches!(all.last(), Some(Proposal::File { .. })));
    // a second run while none is going on is fine; a cursor that was not given is refused
    let (bad, _) = call(&mut host, 50, methods::IMPORTER_ENTRIES, json!({"cursor": "99999"}));
    assert!(bad.is_err());
    let (bad, _) = call(&mut host, 51, methods::IMPORTER_ENTRIES, json!({"cursor": "x"}));
    assert!(bad.is_err());
    drop(host);
    thread.join().unwrap().unwrap();
}

// spec: EXT-146
#[test]
fn ext_146_a_run_that_cannot_read_its_input_answers_with_the_reason() {
    let d = TestDir::new("doku-server-refused");
    let (mut host, thread) = helper();
    let (answer, _) = call(&mut host, 1, methods::IMPORTER_RUN, run_params(&d));
    assert!(answer.unwrap_err().message.contains("cannot be read"));
    let (answer, _) = call(&mut host, 2, methods::IMPORTER_RUN, json!({"nonsense": true}));
    assert!(answer.is_err());
    // a cancel for another task changes nothing
    let (answer, _) = call(&mut host, 3, methods::TASKS_CANCEL, json!({"key": "other"}));
    assert!(answer.is_ok());
    drop(host);
    thread.join().unwrap().unwrap();
}

// spec: EXT-252, EXT-254
#[test]
fn ext_254_dokuwiki_conforms() {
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
