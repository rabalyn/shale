//! The helper over its pipes, against the fake host of the protocol crate (EXT-004, EXT-162, EXT-178).

use super::*;
use shale_source_protocol::framing::{INVALID_PARAMS, METHOD_NOT_FOUND};
use shale_source_protocol::testing::FakeHost;
use shale_source_protocol::transport::pipe;
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{ChatClose, ChatOpen, ChatPagination, ChatSupport, ChatTimeline, ChatTimelineState, CHAT_CLOSE, CHAT_OPEN};
use test_dir::TestDir;

/// A helper in a thread of its own on in-process pipes, and the fake host that talks to it.
fn helper(dir: &TestDir) -> (FakeHost<shale_source_protocol::transport::PipeReader, shale_source_protocol::transport::PipeWriter>, std::thread::JoinHandle<()>) {
    let (to_helper, helper_reads) = pipe();
    let (helper_writes, host_reads) = pipe();
    let dir = dir.path().to_path_buf();
    let thread = std::thread::spawn(move || serve(helper_reads, Box::new(helper_writes), dir, Route::Direct).unwrap());
    (FakeHost::new(Endpoint::new(host_reads, to_helper)), thread)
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
    let (mut host, thread) = helper(&dir);
    let ours = Hello::new(vec![ProtocolVersion::CURRENT, ProtocolVersion::new(1, 1), ProtocolVersion::V1_2], &feature::V1_2);
    let negotiated = host.hello(&ours).unwrap();
    assert_eq!(negotiated.version, ProtocolVersion::V1_2);
    assert_eq!(ChatSupport::of(&negotiated), ChatSupport { timeline: true, send: true, trust: true, media: true, session_secret: true, net_allow: true });
    assert_eq!(host.call(methods::PING, serde_json::Value::Null).unwrap(), serde_json::json!({}));
    assert_eq!(host.call(methods::TASKS_CANCEL, serde_json::json!({})).unwrap(), serde_json::json!({}));
    assert_eq!(host.call("secret/get", serde_json::Value::Null).unwrap_err().code, METHOD_NOT_FOUND);
    // a request whose params are not the protocol's is refused with an error value, and the helper goes on
    assert_eq!(host.call(CHAT_OPEN, "nonsense").unwrap_err().code, INVALID_PARAMS);
    assert_eq!(host.call(methods::PING, serde_json::Value::Null).unwrap(), serde_json::json!({}));
    drop(host);
    thread.join().unwrap();
}

// spec: EXT-165
#[test]
fn ext_165_a_chat_request_is_answered_on_a_thread_of_its_own_and_a_timeline_can_be_opened_and_closed() {
    let dir = TestDir::new("matrix-server-chat");
    let (mut host, thread) = helper(&dir);
    let state: ChatTimelineState = serde_json::from_value(host.call(CHAT_OPEN, ChatOpen { account: "a1".into(), timeline: ChatTimeline::room("!r:x") }).unwrap()).unwrap();
    state.validate().unwrap();
    assert_eq!(state.pagination, ChatPagination::Idle);
    assert_eq!(host.call(CHAT_CLOSE, ChatClose { account: "a1".into(), timeline: ChatTimeline::room("!r:x") }).unwrap(), serde_json::json!({}));
    drop(host);
    thread.join().unwrap();
}

// spec: CHAT-006, EXT-182
#[test]
fn chat_006_the_versions_action_needs_a_server_and_a_server_that_is_no_address_is_an_error_in_words() {
    use shale_source_protocol::{methods, InvokeParams};
    let dir = TestDir::new("matrix-server-versions");
    let (mut host, thread) = helper(&dir);
    let ask = |params: serde_json::Value| InvokeParams { account: "cli".into(), action: "versions".into(), items: vec![], params, record: None };
    assert_eq!(host.call(methods::INVOKE, ask(serde_json::json!({}))).unwrap_err().code, INVALID_PARAMS, "no server is named");
    let refused = host.call(methods::INVOKE, ask(serde_json::json!({"server": "http://plain.example"}))).unwrap_err();
    assert!(!refused.message.is_empty(), "an address that is not https is refused in words (CHAT-201)");
    drop(host);
    thread.join().unwrap();
}
