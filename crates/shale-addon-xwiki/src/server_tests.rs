//! The tests of the helper's side of the protocol (EXT-106, EXT-109, EXT-133, EXT-139): `serve` over the in-process pipe, which carries the same lines as the
//! helper's stdio (EXT-008), against the fake host that answers what the add-on asks of it, as the host does.

use super::*;
use crate::fake_host::{FakeHost, RUN, SERVER};
use serde_json::json;
use shale_addon_sdk::conformance::{assert_conforms, Helper, Subject};
use shale_addon_sdk::host::Host;
use shale_source_protocol::doc::{Block as B, Doc, Inline as I};
use shale_source_protocol::framing::Message;
use shale_source_protocol::framing::{Id, RpcError, INTERNAL_ERROR, INVALID_PARAMS, METHOD_NOT_FOUND};
use shale_source_protocol::transport::{in_process, PipeEndpoint};
use shale_source_protocol::{methods, Manifest, ProtocolVersion};
use shale_source_protocol::{SinkChecked, SinkDescribed, SinkOutcome, SinkResult};
use test_dir::TestDir;

/// The host's side of a connection to a helper that runs on its own thread.
struct Wire {
    end: PipeEndpoint,
    host: FakeHost,
    dir: TestDir,
    next: i64,
    /// a `tasks/cancel` is sent when the helper asks for its first page of the plan
    cancel_at_first_page: bool,
}

impl Wire {
    fn new(tag: &str) -> Wire {
        let dir = TestDir::new(tag);
        std::fs::create_dir_all(dir.join("in")).unwrap();
        std::fs::create_dir_all(dir.join("out")).unwrap();
        let (end, mut helper_end) = in_process();
        std::thread::spawn(move || {
            serve(&mut helper_end).unwrap();
        });
        let host = FakeHost::new(dir.join("in"));
        Wire { end, host, dir, next: 0, cancel_at_first_page: false }
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, RpcError> {
        self.next += 1;
        let id = self.next;
        self.end.send(&Message::request(id, method, params)).unwrap();
        loop {
            match self.end.recv() {
                Ok(Some(Message::Response(r))) if r.id == Id::Number(id) => return r.outcome,
                Ok(Some(Message::Request(r))) => {
                    if self.cancel_at_first_page && r.method == shale_source_protocol::SINK_ENTRIES {
                        self.cancel_at_first_page = false;
                        self.next += 1;
                        let cancel_id = self.next;
                        let key = shale_source_protocol::push_task_key(crate::ID, "push");
                        self.end.send(&Message::request(cancel_id, methods::TASKS_CANCEL, json!({ "key": key }))).unwrap();
                        // the helper answers the cancel while it waits for the page, and the page after it
                        let mut got_cancel_answer = false;
                        while !got_cancel_answer {
                            if let Ok(Some(Message::Response(c))) = self.end.recv() {
                                got_cancel_answer = c.id == Id::Number(cancel_id);
                            }
                        }
                    }
                    let reply = match self.host.call(&r.method, r.params) {
                        Ok(v) => Message::ok(r.id, v),
                        Err(e) => Message::err(r.id, e),
                    };
                    self.end.send(&reply).unwrap();
                }
                Ok(Some(Message::Notification(n))) => self.host.notify(&n.method, n.params),
                Ok(Some(Message::Response(_))) => {}
                Ok(None) | Err(_) => return Err(RpcError::new(INTERNAL_ERROR, "the helper closed the connection")),
            }
        }
    }

    fn push_params(&self) -> Value {
        json!({
            "run": RUN, "sink": "push", "dry_run": false, "mode": "push",
            "settings": {"url": SERVER, "space": "Docs", "login": "basic", "user": "shale", "password": {"stored": true}},
            "input": self.dir.join("in").to_string_lossy(), "output": self.dir.join("out").to_string_lossy(), "state": "", "total": self.host.entries.len()
        })
    }

    fn note(&mut self, key: &str, text: &str) {
        let doc = Doc { blocks: vec![B::Paragraph { content: vec![I::Text { text: text.into() }] }], ..Doc::default() };
        self.host.note(key, &doc);
    }
}

// spec: EXT-252, EXT-254
#[test]
fn ext_254_xwiki_conforms() {
    let mut manifest: Manifest = toml::from_str(crate::MANIFEST).expect("manifest.toml is a manifest");
    // the source manifest names no target: the packaging does
    manifest.targets = vec!["x86_64-unknown-linux-gnu".into()];
    assert_conforms(&Subject { id: crate::ID.into(), start: Box::new(|| Helper::serving(Xwiki)), manifest, retry: crate::client::RETRY });
}

// spec: EXT-004, EXT-139, EXT-141
#[test]
fn ext_139_the_hello_names_the_add_on_lists_the_sinks_feature_and_a_host_that_speaks_it_is_served() {
    let mut w = Wire::new("xwiki-server-hello");
    let ours = hello();
    let theirs: Hello = serde_json::from_value(w.call(methods::HELLO, serde_json::to_value(&ours).unwrap()).unwrap()).unwrap();
    assert_eq!(theirs.extension.as_ref().map(|e| e.id.as_str()), Some("xwiki"));
    assert!(theirs.features.iter().any(|f| f == feature::SINKS), "{:?}", theirs.features);
    // spec: EXT-200 (the helper keeps a held-back file, XWIKI-191, and says so)
    assert!(theirs.features.iter().any(|f| f == feature::SINK_HELD_BACK), "{:?}", theirs.features);
    assert_eq!(theirs.extension.unwrap().manifest_hash.len(), 64);
    assert_eq!(w.call(methods::PING, json!({})).unwrap(), json!({}));
    // a method the add-on does not have
    assert_eq!(w.call("sync", json!({})).unwrap_err().code, METHOD_NOT_FOUND);
}

// spec: EXT-133, EXT-137, EXT-141
#[test]
fn ext_133_a_push_over_the_pipe_makes_the_pages_reports_progress_and_answers_the_result_and_the_output_files() {
    let mut w = Wire::new("xwiki-server-push");
    w.note("A.md", "a");
    w.note("B.md", "b");
    let params = w.push_params();
    let r: SinkResult = serde_json::from_value(w.call(SINK_PUSH, params).unwrap()).unwrap();
    assert_eq!((r.outcome.clone(), r.counts.iter().find(|c| c.label == "created").map(|c| c.n)), (SinkOutcome::Done, Some(2)), "{r:?}");
    assert_eq!(w.host.xwiki.pages.len(), 2);
    assert_eq!(w.host.progress.len(), 2);
    assert!(w.host.progress.iter().all(|p| p.key == "xwiki/push-push"), "the key the host's busy task has");
    assert!(w.dir.join("out").join("state.json").is_file() && w.dir.join("out").join("status.json").is_file());
}

// spec: EXT-015, EXT-133
#[test]
fn ext_015_a_cancel_that_arrives_while_the_helper_waits_for_the_host_is_answered_at_once_and_stops_the_run() {
    let mut w = Wire::new("xwiki-server-cancel");
    w.note("A.md", "a");
    w.note("B.md", "b");
    w.cancel_at_first_page = true;
    let params = w.push_params();
    let r: SinkResult = serde_json::from_value(w.call(SINK_PUSH, params).unwrap()).unwrap();
    assert_eq!(r.outcome, SinkOutcome::Partly, "{r:?}");
    assert!(r.summary.contains("Cancelled"), "{}", r.summary);
    assert!(w.host.xwiki.pages.is_empty(), "stopped before the first page");
}

// spec: EXT-140, XWIKI-012
#[test]
fn ext_140_the_check_over_the_pipe_answers_one_line() {
    let mut w = Wire::new("xwiki-server-check");
    let r: SinkChecked = serde_json::from_value(w.call(SINK_CHECK, json!({"sink": "push", "settings": {"url": SERVER, "space": "Docs", "user": "shale"}})).unwrap()).unwrap();
    assert!(r.ok && r.text.starts_with("XWiki 18.4.8 answers at"), "{r:?}");
    let r: SinkChecked = serde_json::from_value(w.call(SINK_CHECK, json!({"sink": "push", "settings": {}})).unwrap()).unwrap();
    assert!(!r.ok && r.text.contains("no address"), "{r:?}");
}

/// What `sink/describe` answers for these settings and sample, over the pipe.
fn described(w: &mut Wire, settings: Value, sample: Value) -> Vec<String> {
    let r: SinkDescribed = serde_json::from_value(w.call(SINK_DESCRIBE, json!({"sink": "push", "vault_name": "Notes", "settings": settings, "sample": sample})).unwrap()).unwrap();
    r.cleaned()
}

// spec: EXT-150, XWIKI-057
#[test]
fn xwiki_057_the_example_line_is_made_from_the_sample_note_the_target_and_the_home_folder() {
    let mut w = Wire::new("xwiki-describe-sample");
    let settings = json!({"url": SERVER, "home": "Work/Wiki", "space": "Main / Team X"});
    let sample = json!({"key": "Work/Wiki/Infra/Note.md", "title": "Note"});
    assert_eq!(described(&mut w, settings, sample), ["Example: Main / Team X / Infra / Note"]);
    assert!(w.host.xwiki.pages.is_empty(), "nothing is asked of the XWiki");
}

// spec: EXT-150, XWIKI-057
#[test]
fn xwiki_057_without_a_sample_a_made_up_note_below_the_home_folder_stands_in() {
    let mut w = Wire::new("xwiki-describe-none");
    let top = described(&mut w, json!({"url": SERVER, "space": "Main / Team X"}), Value::Null);
    assert_eq!(top, ["Example: Main / Team X / Infra / My note"]);
    let home = described(&mut w, json!({"url": SERVER, "home": "Work/Wiki", "space": "Main"}), Value::Null);
    assert_eq!(home, ["Example: Main / Infra / My note"], "the made-up note is below the home folder, so its folders do not show");
    // no address, no line
    assert!(described(&mut w, json!({"space": "Main"}), Value::Null).is_empty());
}

// spec: EXT-150, XWIKI-057
#[test]
fn xwiki_057_a_nested_target_and_a_pasted_page_address_show_in_the_example() {
    let mut w = Wire::new("xwiki-describe-nested");
    let sample = json!({"key": "Work/Wiki/Infra/Note.md", "title": "Note"});
    let typed = described(&mut w, json!({"url": SERVER, "home": "Work/Wiki", "space": "Main / Departments / Infrastructure / Team X"}), sample.clone());
    assert_eq!(typed, ["Example: Main / Departments / Infrastructure / Team X / Infra / Note"]);
    let pasted = described(&mut w, json!({"url": "https://wiki.example.org/xwiki/bin/view/Main/Departments/Infrastructure/Team%20X/", "home": "Work/Wiki"}), sample);
    assert_eq!(pasted, ["Example: Main / Departments / Infrastructure / Team X / Infra / Note"]);
}

// spec: EXT-139
#[test]
fn ext_139_params_that_are_not_a_push_are_refused_and_a_host_without_the_sinks_feature_is_told_to_update() {
    let mut w = Wire::new("xwiki-server-bad");
    assert_eq!(w.call(SINK_PUSH, json!({"sink": "push"})).unwrap_err().code, INVALID_PARAMS);
    let mut p = w.push_params();
    p["total"] = json!(1_000_000);
    assert_eq!(w.call(SINK_PUSH, p).unwrap_err().code, INVALID_PARAMS, "a plan over the limit");
    // a host that says hello without the feature gets no run
    let mut w = Wire::new("xwiki-server-nofeature");
    let theirs = Hello::new(vec![ProtocolVersion::CURRENT], &[]);
    w.call(methods::HELLO, serde_json::to_value(&theirs).unwrap()).unwrap();
    let e = w.call(SINK_PUSH, w.push_params()).unwrap_err();
    assert!(e.message.contains("update the add-on and Shale together"), "{e:?}");
}
