use crate::framing::Message;
use crate::testing::FakeSource;
use crate::transport::{pipe, Endpoint};
use crate::v1::*;
use crate::validate::Validate;
use serde_json::json;

fn hello(versions: &[ProtocolVersion], features: &[&str]) -> Hello {
    Hello::new(versions.to_vec(), features)
}

fn round_trip<T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug>(v: &T) {
    let text = serde_json::to_string(v).unwrap();
    assert_eq!(&serde_json::from_str::<T>(&text).unwrap(), v, "{text}");
}

fn host_hello() -> Hello {
    let mut features: Vec<&str> = feature::V1_1.to_vec();
    features.extend(feature::V1_2);
    hello(&[ProtocolVersion::CURRENT, ProtocolVersion::new(1, 1), ProtocolVersion::V1_2], &features)
}

fn session() -> SessionSecret {
    SessionSecret { access_token: ChatSecret::new("syt_access"), refresh_token: Some(ChatSecret::new("syr_refresh")), store_key: ChatSecret::new("store-passphrase") }
}

// spec: EXT-162
#[test]
fn ext_162_the_features_of_1_2_are_plain_names_and_a_1_2_pair_agrees_on_all_of_them() {
    assert_eq!(feature::V1_2, ["chat-timeline", "chat-send", "chat-trust", "chat-media", "session-secret", "net-allow"]);
    for f in feature::V1_2 {
        assert!(!is_experimental(f), "{f}");
    }
    assert_eq!(ProtocolVersion::V1_2, ProtocolVersion::new(1, 2));
    let ours = host_hello();
    ours.validate().unwrap();
    let n = negotiate(&ours, &ours).unwrap();
    assert_eq!(n.version, ProtocolVersion::V1_2);
    let support = ChatSupport::of(&n);
    assert_eq!(support, ChatSupport { timeline: true, send: true, trust: true, media: true, session_secret: true, net_allow: true, stored: false, held: false });
    assert!(support.any());
}

// spec: EXT-162
#[test]
fn ext_162_a_1_1_peer_keeps_working_and_gets_no_chat_feature() {
    let ours = host_hello();
    // an add-on of 1.1 that lists only the features of 1.1
    let old = hello(&[ProtocolVersion::CURRENT, ProtocolVersion::new(1, 1)], &feature::V1_1);
    let n = negotiate(&ours, &old).unwrap();
    assert_eq!(n.version, ProtocolVersion::new(1, 1), "the lower minor wins");
    assert_eq!(n.features, feature::V1_1.map(String::from), "what 1.1 agreed on stays as it was");
    assert_eq!(ChatSupport::of(&n), ChatSupport::default());
    assert!(!ChatSupport::of(&n).any());
    // a peer that lists a 1.2 name but speaks no 1.2 gets nothing of it
    let confused = hello(&[ProtocolVersion::new(1, 1)], &[feature::CHAT_TIMELINE, feature::CHAT_SEND]);
    let n = negotiate(&ours, &confused).unwrap();
    assert!(n.has(feature::CHAT_TIMELINE));
    assert_eq!(ChatSupport::of(&n), ChatSupport::default(), "a feature of 1.2 needs version 1.2");
    // a 1.2 add-on that lists some of them
    let some = hello(&[ProtocolVersion::V1_2], &[feature::CHAT_TIMELINE, feature::CHAT_MEDIA, "x-more"]);
    let s = ChatSupport::of(&negotiate(&ours, &some).unwrap());
    assert_eq!((s.timeline, s.media, s.send, s.trust, s.session_secret, s.net_allow), (true, true, false, false, false, false));
    // an old reader of the hello ignores the new names it does not know
    let h: Hello = serde_json::from_value(json!({"protocol": ["1.2"], "features": ["chat-timeline", "yet-another"]})).unwrap();
    assert_eq!(h.protocol, vec![ProtocolVersion::V1_2]);
}

// spec: EXT-162
#[test]
fn ext_162_the_chat_methods_are_new_names_and_the_frozen_list_of_1_0_is_unchanged() {
    for m in CHAT_METHODS {
        assert!(m.starts_with("chat/"), "{m}");
        assert!(!methods::ALL.contains(&m));
    }
    assert_eq!(methods::ALL.len(), 26);
}

// spec: EXT-168
#[test]
fn ext_168_the_step_that_takes_the_redirect_names_what_it_gives_and_old_hosts_read_it_as_unknown() {
    for (give, name) in [(RedirectGive::Code, "code"), (RedirectGive::LoginToken, "login_token")] {
        let step = FlowStep::OpenUrlAndGive { url: "https://account.example.org/authorize?redirect_uri={redirect_uri}&state={state}".into(), give };
        round_trip(&step);
        let v = serde_json::to_value(&step).unwrap();
        assert_eq!((v["step"].as_str(), v["give"].as_str()), (Some("open_url_and_give"), Some(name)));
    }
    assert_eq!(serde_json::from_value::<RedirectGive>(json!("pigeon")).unwrap(), RedirectGive::Other("pigeon".into()));
    // the step an older reader does not have is read as the unknown one, which ends the flow with a plain message
    let unknown: FlowStep = serde_json::from_value(json!({"step": "open_url_and_hand_over", "url": "https://x"})).unwrap();
    assert_eq!(unknown, FlowStep::Unknown);
}

// spec: EXT-168
#[test]
fn ext_168_the_redirect_is_handed_to_the_add_on_in_the_answer_once_and_is_never_printed() {
    let code = RedirectAnswer { code: Some(ChatSecret::new("the-oauth-code")), state: Some("abc123".into()), login_token: None, redirect_uri: Some("http://127.0.0.1:5555/".into()) };
    let answer = code.to_answer();
    assert!(answer.confirmed);
    let values = answer.values.clone().unwrap();
    assert_eq!(values, json!({"code": "the-oauth-code", "state": "abc123", "redirect_uri": "http://127.0.0.1:5555/"}));
    assert_eq!(RedirectAnswer::from_answer(&answer, &RedirectGive::Code).unwrap(), code);
    assert!(RedirectAnswer::from_answer(&answer, &RedirectGive::LoginToken).is_err(), "the add-on asked for a login token and got a code");

    let sso = RedirectAnswer { login_token: Some(ChatSecret::new("the-login-token")), ..RedirectAnswer::default() };
    assert_eq!(RedirectAnswer::from_answer(&sso.to_answer(), &RedirectGive::LoginToken).unwrap(), sso);

    // the typed value shows a length only; the host and the add-on read the code through it and never print the raw `FlowAnswer`, whose values are JSON
    let shown = format!("{code:?}");
    assert!(!shown.contains("the-oauth-code") && shown.contains("bytes"), "{shown}");
}

// spec: EXT-168, EXT-094
#[test]
fn ext_168_a_password_is_still_the_stored_marker_and_a_marker_is_no_redirect() {
    let stored = FlowAnswer { values: Some(json!({"password": stored_marker()})), confirmed: false };
    assert!(is_stored_marker(&stored.values.as_ref().unwrap()["password"]));
    let marker_as_code = FlowAnswer { values: Some(json!({"code": stored_marker()})), confirmed: true };
    assert!(RedirectAnswer::from_answer(&marker_as_code, &RedirectGive::Code).is_err());
    for bad in [FlowAnswer::default(), FlowAnswer { values: Some(json!("code")), confirmed: true }, FlowAnswer { values: Some(json!({"code": ""})), confirmed: true }, FlowAnswer { values: Some(json!({"code": "a\nb"})), confirmed: true }] {
        assert!(RedirectAnswer::from_answer(&bad, &RedirectGive::Code).is_err(), "{bad:?}");
    }
    let huge = FlowAnswer { values: Some(json!({"code": "x".repeat(5000)})), confirmed: true };
    assert!(RedirectAnswer::from_answer(&huge, &RedirectGive::Code).is_err());
    let odd = FlowAnswer { values: Some(json!({"code": "c"})), confirmed: true };
    assert!(RedirectAnswer::from_answer(&odd, &RedirectGive::Other("pigeon".into())).is_err());
}

// spec: EXT-162, EXT-168
#[test]
fn ext_162_the_session_secret_travels_in_account_open_and_back_and_is_never_printed() {
    let open = AccountOpen { account: "acct".into(), user_id: "@ada:example.org".into(), homeserver: "https://example.org".into(), device_id: Some("DEV".into()), session: Some(session()) };
    round_trip(&open);
    open.validate().unwrap();
    let v = serde_json::to_value(&open).unwrap();
    assert_eq!(v["session"]["access_token"], json!("syt_access"));
    let shown = format!("{open:?}");
    for secret in ["syt_access", "syr_refresh", "store-passphrase"] {
        assert!(!shown.contains(secret), "{shown}");
    }
    let fresh = AccountOpen { session: None, device_id: None, ..open.clone() };
    fresh.validate().unwrap();
    assert!(serde_json::to_value(&fresh).unwrap().get("session").is_none(), "an account that has not signed in has no session");
    assert!(AccountOpen { account: String::new(), ..open.clone() }.validate().is_err());
    let no_store_key = SessionSecret { store_key: ChatSecret::new(""), ..session() };
    assert!(AccountOpen { session: Some(no_store_key), ..open }.validate().is_err());

    let back = AccountSession { account: "acct".into(), device_id: Some("DEV".into()), session: session() };
    round_trip(&back);
    back.validate().unwrap();
    assert!(!format!("{back:?}").contains("syt_access"));
    let close = AccountClose { account: "acct".into() };
    round_trip(&close);
    close.validate().unwrap();
    assert!(AccountClose { account: String::new() }.validate().is_err());
}

// spec: EXT-162
#[test]
fn ext_162_a_host_that_appears_at_run_time_asks_with_net_allow_and_is_checked_for_shape() {
    let ok = NetAllow::grant("acct", "matrix-client.example.org", 443);
    round_trip(&ok);
    ok.validate().unwrap();
    for bad in [
        NetAllow { host: String::new(), ..ok.clone() },
        NetAllow { host: "example.org/path".into(), ..ok.clone() },
        NetAllow { host: "user@example.org".into(), ..ok.clone() },
        NetAllow { host: "exa mple.org".into(), ..ok.clone() },
        NetAllow { host: "a".repeat(300), ..ok.clone() },
        NetAllow { port: 0, ..ok.clone() },
        NetAllow { account: String::new(), ..ok.clone() },
    ] {
        assert!(bad.validate().is_err(), "{bad:?}");
    }
    assert_eq!(NET_ALLOW_REFUSED, -32010);
}

fn chat_event(id: &str) -> ChatEvent {
    ChatEvent {
        event_id: id.into(),
        room_id: "!r:x".into(),
        sender: ChatSender { user_id: "@ann:x".into(), name: "Ann".into(), avatar: None },
        ts: 7,
        own: false,
        content: ChatContent::Message(ChatMessage { kind: ChatMsgKind::Text, body: format!("text of {id}"), formatted: None, edited: false, attachment: None }),
        reactions: vec![],
        in_reply_to: None,
        thread_root: None,
        thread: None,
        shield: ChatShield::Sound,
        send: None,
        change: None,
    }
}

// spec: EXT-162, EXT-164
#[test]
fn ext_162_a_1_2_chat_add_on_talks_to_the_recording_host_and_its_batches_arrive_checked() {
    let timeline = ChatTimeline::room("!r:x");
    let mut builder = TimelineBuilder::new("acct", &timeline);
    builder.reset(&[chat_event("$a"), chat_event("$b")]);
    let mut first = builder.finish();
    first.new_token = Some("t1".into());

    // the host's side: a hello that lists 1.2 and its features, then the first sync of the timeline's collection
    let (to_source, at_source) = pipe();
    let (to_host, at_host) = pipe();
    let mut host_out = Endpoint::new(std::io::empty(), to_source);
    host_out.send(&Message::request(1, methods::HELLO, host_hello())).unwrap();
    host_out.send(&Message::request(2, methods::SYNC, SyncParams { account: "acct".into(), collection: timeline.collection_id(), ..SyncParams::default() })).unwrap();
    drop(host_out);

    let mut source_end = Endpoint::new(at_source, to_host);
    let mut source = FakeSource::new(host_hello(), vec![first]);
    source.serve(&mut source_end).unwrap();
    drop(source_end);
    assert_eq!(source.seen, ["ssp/hello", "sync"]);
    let negotiated = source.negotiated.unwrap();
    assert_eq!(negotiated.version, ProtocolVersion::V1_2);
    assert!(ChatSupport::of(&negotiated).timeline);

    let mut rx = Endpoint::new(at_host, std::io::sink());
    let (mut batches, mut answers) = (Vec::new(), 0);
    while let Some(message) = rx.recv().unwrap() {
        match message {
            Message::Notification(n) if n.method == methods::CHANGES => batches.push(serde_json::from_value::<Changes>(n.params).unwrap()),
            Message::Response(_) => answers += 1,
            _ => {}
        }
    }
    assert_eq!(answers, 2);
    assert_eq!(batches.len(), 1);
    check_timeline_changes(&batches[0]).unwrap();
    let mut order = Vec::new();
    apply_order(&mut order, &batches[0]);
    assert_eq!(order, ["$a", "$b"]);
    assert_eq!(batches[0].upserts.iter().filter_map(ChatEvent::from_item).map(|e| e.event_id).collect::<Vec<_>>(), ["$a", "$b"]);
}

// spec: EXT-172
#[test]
fn ext_172_net_allow_says_why_it_asks_and_an_older_message_is_a_grant() {
    // the three added fields are optional: a message without them is a grant, and a grant prints none of them
    let old: NetAllow = serde_json::from_str(r#"{"account":"acct","host":"cdn.example.org","port":443}"#).unwrap();
    assert_eq!(old, NetAllow::grant("acct", "cdn.example.org", 443));
    assert_eq!(serde_json::to_value(&old).unwrap(), serde_json::json!({"account": "acct", "host": "cdn.example.org", "port": 443, "reason": "grant"}));
    // a redirect names where it came from and whether the request had a body, and round-trips
    let redirect = NetAllow::redirect("acct", "cdn.example.org", 443, "matrix.example.org:443", true);
    redirect.validate().unwrap();
    let json = serde_json::to_value(&redirect).unwrap();
    assert_eq!(json, serde_json::json!({"account": "acct", "host": "cdn.example.org", "port": 443, "reason": "redirect", "from": "matrix.example.org:443", "with_body": true}));
    assert_eq!(serde_json::from_value::<NetAllow>(json).unwrap(), redirect);
    // a reason this version does not know is read as a name and refused by the check
    let odd: NetAllow = serde_json::from_str(r#"{"account":"acct","host":"cdn.example.org","port":443,"reason":"teleport"}"#).unwrap();
    assert_eq!(odd.reason, NetAllowReason::Other("teleport".into()));
    assert!(odd.validate().is_err());
    assert!(NetAllow { from: Some("x".repeat(400)), ..redirect }.validate().is_err());
    // the answer: an empty object is a plain yes, `as_address` is the one that lets a body go on
    assert_eq!(serde_json::from_str::<NetAllowAnswer>("{}").unwrap(), NetAllowAnswer { as_address: false });
    assert_eq!(serde_json::from_str::<NetAllowAnswer>(r#"{"as_address":true}"#).unwrap(), NetAllowAnswer { as_address: true });
}

// spec: EXT-253
#[test]
fn ext_253_a_chat_secret_is_a_plain_json_string_and_debug_shows_only_a_length() {
    let secret = ChatSecret::new("syt_access");
    assert_eq!(serde_json::to_value(&secret).unwrap(), serde_json::json!("syt_access"), "it serializes as the plain string it always did");
    assert_eq!(serde_json::to_string(&secret).unwrap(), "\"syt_access\"");
    let back: ChatSecret = serde_json::from_str("\"syt_access\"").unwrap();
    assert_eq!(back, secret);
    assert_eq!(back.expose(), "syt_access");
    assert_eq!(format!("{secret:?}"), "ChatSecret(10 bytes)");
    // inside a message it is the same string, as before
    let s = session();
    let v = serde_json::to_value(&s).unwrap();
    assert_eq!(v["access_token"], "syt_access");
    assert_eq!(v["store_key"], "store-passphrase");
}
