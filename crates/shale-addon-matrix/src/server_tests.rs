//! The helper over its pipes, against the SDK's fake host (EXT-004, EXT-162, EXT-178, EXT-254).

use super::*;
use serde_json::{json, Value};
use shale_addon_sdk::testing::FakeHost;
use shale_source_protocol::framing::{INVALID_PARAMS, METHOD_NOT_FOUND, NO_COMMON_VERSION};
use shale_source_protocol::transport::{pipe, Endpoint, PipeReader, PipeWriter};
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{methods, ChatClose, ChatOpen, ChatPagination, ChatSupport, ChatTimeline, ChatTimelineState, ProtocolVersion, CHAT_CLOSE, CHAT_OPEN};
use test_dir::TestDir;

/// A helper in a thread of its own on in-process pipes, and the host's end of the wire to it.
fn helper(dir: &TestDir) -> (Endpoint<PipeReader, PipeWriter>, std::thread::JoinHandle<()>) {
    let (to_helper, helper_reads) = pipe();
    let (helper_writes, host_reads) = pipe();
    let dir = dir.path().to_path_buf();
    let thread = std::thread::spawn(move || serve(helper_reads, Box::new(helper_writes), dir, None, Route::Direct).unwrap());
    (Endpoint::new(host_reads, to_helper), thread)
}

// spec: EXT-004, EXT-162
#[test]
fn ext_162_the_hello_lists_protocol_1_2_with_every_chat_feature_and_the_hash_of_the_manifest_it_is_built_with() {
    let h = hello();
    h.validate().unwrap();
    assert!(h.protocol.contains(&ProtocolVersion::V1_2) && h.protocol.contains(&ProtocolVersion::CURRENT));
    for f in feature::V1_2.iter().chain([&feature::ACCOUNT_SCHEMA]) {
        assert!(h.features.iter().any(|x| x == f), "{f}");
    }
    let info = h.extension.expect("who it is");
    assert_eq!((info.id.as_str(), info.manifest_hash.len()), ("matrix", 64));
}

// spec: EXT-162, EXT-178
#[test]
fn ext_178_a_host_of_protocol_1_2_agrees_on_every_chat_feature_answers_ping_and_hears_no_method_that_is_not_there() {
    let dir = TestDir::new("matrix-server");
    let (mut wire, thread) = helper(&dir);
    let mut host = FakeHost::new();
    let ours = Hello::new(vec![ProtocolVersion::CURRENT, ProtocolVersion::new(1, 1), ProtocolVersion::V1_2], &feature::V1_2);
    let negotiated = host.hello_over(&mut wire, &ours).unwrap();
    assert_eq!(negotiated.version, ProtocolVersion::V1_2);
    assert_eq!(ChatSupport::of(&negotiated), ChatSupport { timeline: true, send: true, trust: true, media: true, session_secret: true, net_allow: true, stored: false, held: false });
    assert_eq!(host.request_over(&mut wire, 2, methods::PING, Value::Null).unwrap(), json!({}));
    assert_eq!(host.request_over(&mut wire, 3, methods::TASKS_CANCEL, json!({})).unwrap(), json!({}));
    assert_eq!(host.request_over(&mut wire, 4, "secret/get", Value::Null).unwrap_err().code, METHOD_NOT_FOUND);
    // a request whose params are not the protocol's is refused with an error value, and the helper goes on
    assert_eq!(host.request_over(&mut wire, 5, CHAT_OPEN, json!("nonsense")).unwrap_err().code, INVALID_PARAMS);
    assert_eq!(host.request_over(&mut wire, 6, methods::PING, Value::Null).unwrap(), json!({}));
    drop(wire);
    thread.join().unwrap();
}

// spec: EXT-004, EXT-254
#[test]
fn ext_254_a_host_with_no_protocol_major_in_common_is_refused_and_the_helper_goes_on() {
    let dir = TestDir::new("matrix-server-major");
    let (mut wire, thread) = helper(&dir);
    let mut host = FakeHost::new();
    let none = Hello::new(vec![ProtocolVersion::new(2, 0)], &[]);
    assert_eq!(host.hello_over(&mut wire, &none).unwrap_err().code, NO_COMMON_VERSION);
    assert_eq!(host.request_over(&mut wire, 2, methods::PING, Value::Null).unwrap(), json!({}));
    drop(wire);
    thread.join().unwrap();
}

// spec: EXT-165
#[test]
fn ext_165_a_chat_request_is_answered_on_a_thread_of_its_own_and_a_timeline_can_be_opened_and_closed() {
    let dir = TestDir::new("matrix-server-chat");
    let (mut wire, thread) = helper(&dir);
    let mut host = FakeHost::new();
    let open = serde_json::to_value(ChatOpen { account: "a1".into(), timeline: ChatTimeline::room("!r:x") }).unwrap();
    let state: ChatTimelineState = serde_json::from_value(host.request_over(&mut wire, 1, CHAT_OPEN, open).unwrap()).unwrap();
    state.validate().unwrap();
    assert_eq!(state.pagination, ChatPagination::Idle);
    let close = serde_json::to_value(ChatClose { account: "a1".into(), timeline: ChatTimeline::room("!r:x") }).unwrap();
    assert_eq!(host.request_over(&mut wire, 2, CHAT_CLOSE, close).unwrap(), json!({}));
    drop(wire);
    thread.join().unwrap();
}

// spec: CHAT-006, EXT-182
#[test]
fn chat_006_the_versions_action_needs_a_server_and_a_server_that_is_no_address_is_an_error_in_words() {
    use shale_source_protocol::InvokeParams;
    let dir = TestDir::new("matrix-server-versions");
    let (mut wire, thread) = helper(&dir);
    let mut host = FakeHost::new();
    let ask = |params: Value| serde_json::to_value(InvokeParams { account: "cli".into(), action: "versions".into(), items: vec![], params, record: None }).unwrap();
    assert_eq!(host.request_over(&mut wire, 1, methods::INVOKE, ask(json!({}))).unwrap_err().code, INVALID_PARAMS, "no server is named");
    let refused = host.request_over(&mut wire, 2, methods::INVOKE, ask(json!({"server": "http://plain.example"}))).unwrap_err();
    assert!(!refused.message.is_empty(), "an address that is not https is refused in words (CHAT-201)");
    drop(wire);
    thread.join().unwrap();
}

// spec: EXT-252, EXT-254
#[test]
fn ext_254_matrix_conforms() {
    use shale_addon_sdk::conformance::{assert_conforms, Helper, Subject};
    use shale_addon_sdk::retry::RetryPolicy;
    let mut manifest: shale_source_protocol::Manifest = toml::from_str(crate::MANIFEST).expect("manifest.toml is a manifest");
    // the packaging names the targets; the file does not
    manifest.targets.push("x86_64-unknown-linux-gnu".into());
    let start = || {
        let dir = TestDir::new("matrix-conforms");
        Helper::in_process(move |reader, writer| {
            serve(reader, Box::new(writer), dir.path().to_path_buf(), None, Route::Direct).unwrap();
        })
    };
    assert_conforms(&Subject { id: crate::ID.to_string(), start: Box::new(start), manifest, retry: RetryPolicy::DEFAULT });
}
