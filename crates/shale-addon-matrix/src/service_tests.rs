//! The service on the fake host's side of the pipe (EXT-164 to EXT-169, EXT-172): events of the Matrix thread are fed to it directly, so no server is needed.

use super::*;
use crate::model::{Content, EventItem, Message as ModelMessage, MsgKind, Sender as ModelSender, Shield};
use shale_addon_sdk::threaded;
use shale_source_protocol::framing::Message;
use shale_source_protocol::transport::{pipe, Endpoint, PipeReader, PipeWriter};
use test_dir::TestDir;

/// The host's end of the pipes: what the helper writes, and the answers the host gives to its requests.
type Host = Endpoint<PipeReader, PipeWriter>;

/// The service with the SDK's reader on the host's pipe, which routes the host's answers to whoever waits for them (the loop of `serve_with`, without a name for a request).
fn started() -> (TestDir, Arc<Outbox>, Arc<Service>, Host) {
    let dir = TestDir::new("matrix-service");
    let (writer, reader) = pipe();
    let (to_helper, helper_reads) = pipe();
    let out = Arc::new(Outbox::new(Box::new(writer)));
    // (the two lists are files of the folder: no host of these tests answers `device/state`)
    let config: fn(std::path::PathBuf, crate::Services) -> crate::Config = |root, services| {
        let records = crate::testkit::records(&root);
        crate::Config::new(root, crate::Services { records, ..services })
    };
    let resolver = Arc::new(crate::net::SystemResolver { local: false });
    let service = Service::start_configured(out.clone(), dir.path().to_path_buf(), Some(dir.path().join("exchange")), Route::Direct, resolver, config).unwrap();
    let (reading, matrix) = (out.clone(), Arc::new(crate::server::Matrix(service.clone())));
    // ends when the test drops its end of the pipe
    std::thread::spawn(move || threaded::serve(helper_reads, &reading, &matrix, &threaded::Options::default()));
    (dir, out, service, Endpoint::new(reader, to_helper))
}

fn event(id: &str, ts: i64) -> EventItem {
    EventItem {
        event_id: id.into(),
        room_id: "!r:x".into(),
        sender: ModelSender { user_id: "@ada:x".into(), name: "Ada".into(), avatar: None },
        ts,
        own: false,
        content: Content::Message(ModelMessage { kind: MsgKind::Text, body: format!("text of {id}"), formatted: None, edited: false, attachment: None }),
        reactions: vec![],
        in_reply_to: None,
        thread_root: None,
        thread: None,
        shield: Shield::Sound,
        send: None,
        change: None,
    }
}

fn changes_of(host: &mut Host) -> Changes {
    match host.recv().unwrap().expect("a message") {
        Message::Notification(n) if n.method == methods::CHANGES => serde_json::from_value(n.params).unwrap(),
        other => panic!("{other:?}"),
    }
}

// spec: EXT-491
#[test]
fn ext_491_the_shutdown_of_the_service_ends_the_matrix_thread_while_a_request_still_holds_the_service() {
    let (_dir, _out, service, _host) = started();
    assert!(!service.handle.lock().unwrap().stopped());
    service.shutdown();
    assert!(service.handle.lock().unwrap().stopped(), "the thread has ended, so the stores are closed");
    // and a second time does nothing
    service.shutdown();
}

// spec: EXT-164
#[test]
fn ext_164_the_diffs_of_a_timeline_are_one_checked_batch_and_a_local_echo_that_gets_its_event_id_is_one_delete_and_one_insert() {
    let (_dir, _out, service, mut host) = started();
    let id = TimelineId::room("!r:x");
    service.on_event(Event::Chat { account: "acct1".into(), update: Box::new(ChatUpdate::Timeline { id: id.clone(), diffs: vec![TimelineDiff::Reset(vec![event("$a", 1), event("txn1", 2)])] }) });
    let first = changes_of(&mut host);
    check_timeline_changes(&first).unwrap();
    assert!(first.reset && first.account == "acct1" && first.collection == ChatTimeline::room("!r:x").collection_id());
    assert_eq!(first.upserts.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["$a", "txn1"]);
    // the echo is answered by the server: its id changes
    service.on_event(Event::Chat { account: "acct1".into(), update: Box::new(ChatUpdate::Timeline { id, diffs: vec![TimelineDiff::Set { index: 1, item: event("$b", 2) }] }) });
    let second = changes_of(&mut host);
    check_timeline_changes(&second).unwrap();
    assert!(!second.reset);
    assert_eq!(second.deletes, vec!["txn1".to_string()]);
    assert_eq!(second.upserts.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["$b"]);
    assert!(second.list_diffs.iter().any(|d| d.id == "$b" && d.kind == ListDiffKind::Insert && d.index == 1), "{:?}", second.list_diffs);
    service.shutdown();
}

// spec: EXT-164
#[test]
fn ext_164_a_diff_that_names_a_place_the_list_does_not_hold_is_told_to_the_host_and_asks_for_the_timeline_again() {
    let (_dir, _out, service, mut host) = started();
    service.on_event(Event::Chat { account: "acct1".into(), update: Box::new(ChatUpdate::Timeline { id: TimelineId::room("!r:x"), diffs: vec![TimelineDiff::Remove { index: 5 }] }) });
    match host.recv().unwrap().expect("a message") {
        Message::Notification(n) => {
            assert_eq!(n.method, CHAT_UPDATE);
            let note: ChatNotification = serde_json::from_value(n.params).unwrap();
            assert!(matches!(note.notice, ChatNotice::Error { message } if message.contains("out of step")));
        }
        other => panic!("{other:?}"),
    }
    service.shutdown();
}

// spec: EXT-163
#[test]
fn ext_163_the_room_list_and_the_notices_go_out_as_their_own_notifications_with_the_hosts_account_id() {
    let (_dir, _out, service, mut host) = started();
    let room = crate::model::RoomSummary {
        id: "!r:x".into(),
        name: "Room".into(),
        kind: crate::model::RoomKind::Room,
        topic: String::new(),
        children: vec![],
        unread: 2,
        mentions: 0,
        notify: crate::model::NotifyMode::All,
        favourite: false,
        encryption: crate::model::Encryption::Encrypted,
        members: 3,
        last_activity: 5,
        last_message: "hi".into(),
        avatar: None,
    };
    service.on_event(Event::Chat { account: "acct1".into(), update: Box::new(ChatUpdate::Rooms(vec![crate::model::RoomDiff::Reset(vec![room])])) });
    service.on_event(Event::Chat { account: "acct1".into(), update: Box::new(ChatUpdate::Queued { room: "!r:x".into() }) });
    let Some(Message::Notification(rooms)) = host.recv().unwrap() else { panic!("rooms") };
    assert_eq!(rooms.method, CHAT_ROOMS);
    let rooms: ChatRooms = serde_json::from_value(rooms.params).unwrap();
    rooms.validate().unwrap();
    assert!(rooms.reset && rooms.account == "acct1" && rooms.rooms[0].collection.counts.unread == 2);
    let Some(Message::Notification(update)) = host.recv().unwrap() else { panic!("update") };
    assert_eq!(update.method, CHAT_UPDATE);
    let note: ChatNotification = serde_json::from_value(update.params).unwrap();
    note.validate().unwrap();
    assert_eq!(note, ChatNotification { account: "acct1".into(), notice: ChatNotice::Queued { room: "!r:x".into() }, connection: None, send_id: None });
    service.shutdown();
}

// spec: EXT-308, EXT-165, #1532
#[test]
fn ext_165_the_number_of_a_command_comes_back_on_its_outcome_and_other_notices_have_none() {
    // to fail: put `connection: None` in the `Outcome` arm of `Service::on_update` (or `send_id: None`), or give the `other` arm a number or an ID
    let (_dir, _out, service, mut host) = started();
    let outcomes = [
        ChatUpdate::Queued { room: "!r:x".into() },
        ChatUpdate::NotSent { room: "!r:x".into(), message: crate::model::Outgoing { body: "hi".into(), html: None }, why: "no".into() },
        ChatUpdate::FileQueued { room: "!r:x".into(), name: "a.png".into() },
        ChatUpdate::FileNotSent { room: "!r:x".into(), name: "a.png".into(), why: "no".into() },
    ];
    for (n, update) in outcomes.into_iter().enumerate() {
        service.on_event(Event::Chat {
            account: "acct1".into(),
            update: Box::new(ChatUpdate::Outcome { tag: Tag { connection: Some(40 + n as u64), send_id: (n == 1).then(|| "0123456789abcdef0123456789abcdef".to_string()) }, update: Box::new(update) }),
        });
    }
    service.on_event(Event::Chat { account: "acct1".into(), update: Box::new(ChatUpdate::Queued { room: "!r:x".into() }) });
    service.on_event(Event::Chat { account: "acct1".into(), update: Box::new(ChatUpdate::Error("x".into())) });
    let mut seen = Vec::new();
    for _ in 0..6 {
        let Some(Message::Notification(update)) = host.recv().unwrap() else { panic!("update") };
        assert_eq!(update.method, CHAT_UPDATE);
        let note: ChatNotification = serde_json::from_value(update.params).unwrap();
        note.validate().unwrap();
        seen.push(note);
    }
    assert_eq!(seen.iter().map(|n| n.connection).collect::<Vec<_>>(), [Some(40), Some(41), Some(42), Some(43), None, None]);
    assert_eq!(seen.iter().map(|n| n.send_id.as_deref()).collect::<Vec<_>>(), [None, Some("0123456789abcdef0123456789abcdef"), None, None, None, None], "the ID comes back on its own outcome only");
    assert!(matches!(seen[1].notice, ChatNotice::NotSent { .. }) && matches!(seen[3].notice, ChatNotice::FileNotSent { .. }));
    service.shutdown();
}

// spec: EXT-167
#[test]
fn ext_167_media_bytes_go_to_whoever_waits_for_the_key_and_only_to_them_and_travel_as_a_blob_never_in_a_message() {
    let (dir, _out, service, _host) = started();
    let (tx, rx) = channel();
    let (other_tx, other_rx) = channel();
    {
        let mut w = lock(&service.waiters);
        w.media.entry(("acct1".into(), "mxc://x/a".into())).or_default().push(tx);
        w.media.entry(("acct1".into(), "mxc://x/b".into())).or_default().push(other_tx);
    }
    service.on_event(Event::Chat { account: "acct1".into(), update: Box::new(ChatUpdate::Media { key: MediaKey("mxc://x/a".into()), result: Ok(vec![1, 2, 3]) }) });
    assert_eq!(rx.try_recv().unwrap(), Ok(vec![1, 2, 3]));
    assert!(other_rx.try_recv().is_err(), "another key's waiter hears nothing");
    // the blob: size and hash, in the spool of the data folder
    let blob = service.write_blob(&[9u8; 1000]).unwrap();
    assert_eq!((blob.size, blob.sha256.len()), (1000, 64));
    blob.validate().unwrap();
    let exchange = dir.path().join("exchange");
    assert!(exchange.join(OUT).join(&blob.path).is_file(), "the helper's files go to `out`");
    // what the host hands over is read from `in`
    std::fs::create_dir_all(exchange.join(IN)).unwrap();
    std::fs::copy(exchange.join(OUT).join(&blob.path), exchange.join(IN).join(&blob.path)).unwrap();
    assert_eq!(service.read_blob(&blob).unwrap(), vec![9u8; 1000]);
    let wrong_size = BlobHandle { size: 999, ..blob.clone() };
    assert!(service.read_blob(&wrong_size).unwrap_err().contains("not the one that was named"));
    let wrong_hash = BlobHandle { sha256: "0".repeat(64), ..blob.clone() };
    assert!(service.read_blob(&wrong_hash).is_err());
    assert!(service.read_blob(&BlobHandle { path: "../x".into(), ..blob }).is_err(), "no way out of the spool");
    service.shutdown();
}

// spec: EXT-169
#[test]
fn ext_169_the_events_of_an_archive_page_go_to_the_waiter_of_the_room() {
    let (_dir, _out, service, _host) = started();
    let (tx, rx) = channel();
    lock(&service.waiters).events.entry(("acct1".into(), "!r:x".into())).or_default().push(tx);
    service.on_event(Event::Chat { account: "acct1".into(), update: Box::new(ChatUpdate::ArchiveEvents { room: "!r:x".into(), events: vec![event("$a", 1)], failed: vec!["$gone".into()] }) });
    let (events, failed) = rx.try_recv().unwrap();
    assert_eq!((events.len(), failed), (1, vec!["$gone".to_string()]));
    service.shutdown();
}

// spec: EXT-165, EXT-171
#[test]
fn ext_165_a_request_with_bad_params_a_command_this_version_does_not_know_or_an_account_that_is_not_here_is_refused_in_words() {
    let (_dir, _out, service, _host) = started();
    assert!(service.handle("no/such", &json!({})).is_none());
    let refused = |method: &str, params: Value| service.handle(method, &params).expect("a method of the service").unwrap_err();
    assert_eq!(refused(CHAT_COMMAND, json!({"account": "a1", "command": {"command": "teleport"}})).code, INVALID_PARAMS);
    assert_eq!(refused(CHAT_COMMAND, json!({"nonsense": true})).code, INVALID_PARAMS);
    assert_eq!(refused(CHAT_OPEN, json!({"account": "", "timeline": {"room": "!r"}})).code, INVALID_PARAMS);
    assert!(refused(ACCOUNT_OPEN, json!({"account": "a1", "user_id": "@a:x", "homeserver": "https://x"})).message.contains("sign in again"), "an account this folder does not hold");
    assert_eq!(refused(methods::INVOKE, json!({"account": "a1", "action": "dance"})).code, INVALID_PARAMS);
    assert!(refused(methods::INVOKE, json!({"account": "a1", "action": "sign_in"})).message.contains("no server"), "a sign-in needs the account's server");
    assert!(refused(methods::INVOKE, json!({"account": "a1", "action": "sign_in", "params": {"answer": {"confirmed": true}}})).message.contains("no sign-in"), "an answer to nothing");
    // the sending settings and the closing of a timeline are taken
    let policy = service.handle(CHAT_COMMAND, &json!({"account": "a1", "command": {"command": "policy", "exclude_insecure": true, "receipts": "private"}})).unwrap().unwrap();
    assert_eq!(policy, json!({}));
    let state = service.handle(CHAT_OPEN, &json!({"account": "a1", "timeline": {"room": "!r:x"}})).unwrap().unwrap();
    assert_eq!(state["collection"], ChatTimeline::room("!r:x").collection_id());
    assert_eq!(service.handle(CHAT_CLOSE, &json!({"account": "a1", "timeline": {"room": "!r:x"}})).unwrap().unwrap(), json!({}));
    assert!(lock(&service.open).is_empty());
    service.shutdown();
}

// spec: EXT-175
#[test]
fn ext_175_usage_lists_the_size_of_each_accounts_store() {
    let (dir, _out, service, _host) = started();
    let layout = Layout::new(dir.path().to_path_buf(), crate::testkit::records(dir.path()));
    layout.save(&accounts::Record { id: "a1".into(), user_id: "@a:x".into(), device_id: "D".into(), homeserver: "https://x".into(), method: accounts::Method::Sso, client_id: None, hosts: vec![] }).unwrap();
    std::fs::create_dir_all(layout.store_dir("a1").join("sub")).unwrap();
    std::fs::write(layout.store_dir("a1").join("a.sqlite3"), vec![0u8; 700]).unwrap();
    std::fs::write(layout.store_dir("a1").join("sub").join("b"), vec![0u8; 300]).unwrap();
    let usage: Vec<Usage> = serde_json::from_value(service.handle(methods::USAGE, &Value::Null).unwrap().unwrap()).unwrap();
    assert_eq!((usage.len(), usage[0].id.as_str(), usage[0].bytes), (1, "a1", 1000));
    service.shutdown();
}

// spec: EXT-172
#[test]
fn ext_172_a_host_is_asked_of_the_host_program_with_net_allow_and_its_refusal_comes_back_in_words() {
    let (_dir, out, service, mut host) = started();
    let grants = HostGrants { out: out.clone(), ids: service.ids.clone(), redirects: Arc::default() };
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    for refuse in [false, true] {
        let asked = std::thread::scope(|scope| {
            let helper = scope.spawn(|| rt.block_on(grants.allow("acct1", "auth.example.org", 8443)));
            let Some(Message::Request(r)) = host.recv().unwrap() else { panic!("a request") };
            assert_eq!(r.method, NET_ALLOW);
            let ask: NetAllow = serde_json::from_value(r.params).unwrap();
            assert_eq!((ask.account.as_str(), ask.host.as_str(), ask.port), ("acct1", "auth.example.org", 8443));
            host.send(&if refuse { Message::err(r.id, RpcError::new(NET_ALLOW_REFUSED, "it is on the local network")) } else { Message::ok(r.id, json!({})) }).unwrap();
            helper.join().unwrap()
        });
        match (refuse, asked) {
            (false, Ok(())) => {}
            (true, Err(why)) => assert_eq!(why, "it is on the local network"),
            other => panic!("{other:?}"),
        }
    }
    service.shutdown();
}

// spec: EXT-171, EXT-168
#[test]
fn ext_171_a_session_that_is_made_or_renewed_goes_back_to_the_host_as_an_account_session_request_whose_answer_says_whether_it_was_kept_and_nothing_prints_it() {
    let (_dir, out, service, mut host) = started();
    service.local("acct1");
    let session = Session { tokens: matrix_sdk::SessionTokens { access_token: "ACCESS-1".into(), refresh_token: Some("REFRESH-1".into()) }, store_key: "KEY-1".into() };
    let rt = tokio::runtime::Builder::new_current_thread().build().unwrap();
    for (answer, expected) in [(Ok(json!({})), Ok(())), (Err(RpcError::new(INTERNAL_ERROR, "the keyring is locked")), Err("the keyring is locked".to_string()))] {
        let saved = crate::sessions::Sessions::save(service.sessions.as_ref(), "acct1", Some("DEV"), &session);
        // the request is on the wire before anyone waits for the answer; the marker after it makes a missing request a failure and not a wait without end
        out.notify(methods::PROGRESS, json!({"marker": true}));
        let Some(Message::Request(r)) = host.recv().unwrap() else { panic!("a request") };
        assert_eq!(r.method, ACCOUNT_SESSION);
        let given: AccountSession = serde_json::from_value(r.params).unwrap();
        given.validate().unwrap();
        assert_eq!((given.account.as_str(), given.device_id.as_deref(), given.session.access_token.expose(), given.session.store_key.expose()), ("acct1", Some("DEV"), "ACCESS-1", "KEY-1"));
        assert!(!format!("{given:?}").contains("ACCESS-1"));
        host.send(&match answer {
            Ok(v) => Message::ok(r.id, v),
            Err(e) => Message::err(r.id, e),
        })
        .unwrap();
        assert!(matches!(host.recv().unwrap(), Some(Message::Notification(_))), "the marker");
        assert_eq!(rt.block_on(saved), expected);
    }
    service.shutdown();
}

// spec: EXT-172, SEC-066
#[test]
fn ext_172_a_redirect_to_an_unlisted_host_is_a_net_allow_of_its_own_reason_that_does_not_wait_and_its_answer_is_there_for_the_next_try() {
    let (_dir, out, service, mut host) = started();
    let grants = HostGrants { out: out.clone(), ids: service.ids.clone(), redirects: Arc::default() };
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    // yes, yes as the new address, and no: each is asked once, answered by the host, and told to the next try
    for (answer, expected) in [
        (Ok(json!({})), Redirect::Allowed),
        (Ok(json!({"as_address": true})), Redirect::AllowedAsAddress),
        (Err(RpcError::new(NET_ALLOW_REFUSED, "the person said no to cdn.example.net")), Redirect::Refused("the person said no to cdn.example.net".into())),
    ] {
        std::thread::scope(|scope| {
            let host_side = scope.spawn(|| {
                let Some(Message::Request(r)) = host.recv().unwrap() else { panic!("a request") };
                assert_eq!(r.method, NET_ALLOW);
                let ask: NetAllow = serde_json::from_value(r.params).unwrap();
                assert_eq!((ask.account.as_str(), ask.host.as_str(), ask.port, ask.reason.clone(), ask.from.as_deref(), ask.with_body), ("acct1", "cdn.example.net", 443, NetAllowReason::Redirect, Some("hs.example:443"), true));
                host.send(&match answer {
                    Ok(v) => Message::ok(r.id, v),
                    Err(e) => Message::err(r.id, e),
                })
                .unwrap();
            });
            rt.block_on(async {
                // the first call asks and fails at once; a second one while the question is open does not ask again
                assert_eq!(grants.redirect("acct1", ("hs.example", 443), "cdn.example.net", 443, true), Redirect::Asked);
                assert_eq!(grants.redirect("acct1", ("hs.example", 443), "cdn.example.net", 443, true), Redirect::Asked);
                // the answer is recorded when the host's reader has routed it: a counted number of turns of the runtime, no timer
                let mut turns = 0;
                let told = loop {
                    tokio::task::yield_now().await;
                    turns += 1;
                    let now = grants.redirect("acct1", ("hs.example", 443), "cdn.example.net", 443, true);
                    if now != Redirect::Asked {
                        break now;
                    }
                    assert!(turns < 100_000, "the answer never came");
                };
                assert_eq!(told, expected);
            });
            host_side.join().unwrap();
        });
        // the answer is told once: after it, the next try asks anew (and the host's request is the next one the loop reads)
        assert!(lock(&grants.redirects).is_empty());
    }
    service.shutdown();
}

fn rooms_message(host: &mut Host) -> ChatRooms {
    match host.recv().unwrap().expect("a message") {
        Message::Notification(n) if n.method == CHAT_ROOMS => {
            let rooms: ChatRooms = serde_json::from_value(n.params).unwrap();
            rooms.validate().unwrap();
            rooms
        }
        other => panic!("{other:?}"),
    }
}

/// All the messages of one room list: the first one says how many follow.
fn whole_list(host: &mut Host) -> Vec<ChatRooms> {
    let first = rooms_message(host);
    let of = first.part.map_or(1, |p| p.of);
    let mut all = vec![first];
    while all.len() < of as usize {
        all.push(rooms_message(host));
    }
    all
}

// spec: EXT-309
#[test]
fn ext_309_a_room_list_that_is_too_big_goes_out_in_parts_and_the_room_that_had_to_be_cut_is_told_once_not_at_every_list() {
    // take out the `told.insert(..)` test for `shortened` in `send_room_list`: the second list is followed by the words again
    let (_dir, _out, service, mut host) = started();
    let base = RoomSummary {
        id: String::new(),
        name: "R".into(),
        kind: crate::model::RoomKind::Room,
        topic: String::new(),
        children: vec![],
        unread: 0,
        mentions: 0,
        notify: crate::model::NotifyMode::All,
        favourite: false,
        encryption: crate::model::Encryption::Plain,
        members: 1,
        last_activity: 0,
        last_message: String::new(),
        avatar: None,
    };
    let space = RoomSummary { id: "!s:x".into(), name: "Big".into(), kind: crate::model::RoomKind::Space, children: (0..10_000).map(|i| format!("!{i:0>254}")).collect(), ..base.clone() };
    let mut list = vec![space];
    list.extend((0..12_000).map(|i| RoomSummary { id: format!("!r{i}:x"), ..base.clone() }));
    service.on_event(Event::Chat { account: "acct1".into(), update: Box::new(ChatUpdate::Rooms(vec![RoomDiff::Reset(list.clone())])) });
    let parts = whole_list(&mut host);
    assert!(parts.len() >= 2 && parts[0].reset && parts[1..].iter().all(|p| !p.reset));
    let ids: Vec<&str> = parts.iter().flat_map(|p| &p.rooms).map(|r| r.collection.id.as_str()).collect();
    assert_eq!(ids.len(), list.len(), "no room is left out");
    assert_eq!(ids[..3], ["!s:x", "!r0:x", "!r1:x"], "in the order of the list");
    match host.recv().unwrap().expect("the words") {
        Message::Notification(n) if n.method == CHAT_UPDATE => {
            let note: ChatNotification = serde_json::from_value(n.params).unwrap();
            assert!(matches!(&note.notice, ChatNotice::Error { message } if message.contains("Big")), "{note:?}");
        }
        other => panic!("{other:?}"),
    }
    service.on_event(Event::Chat { account: "acct1".into(), update: Box::new(ChatUpdate::Rooms(vec![RoomDiff::Reset(list)])) });
    whole_list(&mut host);
    service.on_event(Event::Chat { account: "acct1".into(), update: Box::new(ChatUpdate::Queued { room: "!r:x".into() }) });
    match host.recv().unwrap().expect("the next message") {
        Message::Notification(n) => {
            let note: ChatNotification = serde_json::from_value(n.params).unwrap();
            assert_eq!(note.notice, ChatNotice::Queued { room: "!r:x".into() }, "no second telling");
        }
        other => panic!("{other:?}"),
    }
    service.shutdown();
}

// spec: EXT-414
#[test]
fn ext_414_two_overlapping_stored_requests_each_get_their_own_answer_and_a_late_one_is_ignored() {
    // to fail: key the waiter by the account alone, or deliver one answer to every waiter
    let (_dir, _out, service, _host) = started();
    let (first, second) = (channel(), channel());
    {
        let mut waiters = lock(&service.waiters);
        waiters.stored.insert(("acct1".to_string(), 5), first.0);
        waiters.stored.insert(("acct1".to_string(), 6), second.0);
    }
    let answer = |request, answer| service.on_event(Event::Chat { account: "acct1".into(), update: Box::new(ChatUpdate::Stored { request, answer }) });
    answer(6, Ok(vec![]));
    answer(5, Ok(vec!["0123456789abcdef0123456789abcdef".to_string()]));
    answer(5, Err("late".into()));
    assert_eq!((first.1.recv().unwrap(), second.1.recv().unwrap()), (Ok(vec!["0123456789abcdef0123456789abcdef".to_string()]), Ok(vec![])));
    assert!(lock(&service.waiters).stored.is_empty(), "an answered waiter is taken out");
    service.shutdown();
}

// spec: EXT-171 (#1604)
#[test]
fn ext_171_a_failure_of_no_account_is_told_to_every_account_the_host_named() {
    let (_dir, _out, service, mut host) = started();
    service.local("acct1");
    service.on_event(crate::Event::Failed { command: shale_source_protocol::AccountCommand::Restore, account: None, message: "the list is damaged".into() });
    let Some(Message::Notification(n)) = host.recv().unwrap() else { panic!("a notice") };
    let told: shale_source_protocol::ChatNotification = serde_json::from_value(n.params).unwrap();
    assert_eq!((n.method.as_str(), told.account.as_str()), (shale_source_protocol::CHAT_UPDATE, "acct1"));
    assert!(format!("{:?}", told.notice).contains("the list is damaged"));
    service.shutdown();
}

// spec: EXT-500, CHAT-584
#[test]
fn ext_500_only_a_host_that_lists_chat_held_has_the_queues_held_for_it() {
    let host = |features: &[&str]| Some(Negotiated { version: ProtocolVersion::CURRENT, features: features.iter().map(ToString::to_string).collect() });
    let asks = |negotiated| opening(negotiated, "a1".to_string()).iter().any(|c| matches!(c, Command::AskAboutWaiting));
    assert!(asks(host(&[feature::CHAT_HELD])));
    assert!(!asks(host(&["chat"])), "an older host");
    assert!(!asks(None), "no hello");
    let both = opening(host(&[feature::CHAT_HELD]), "a1".to_string());
    assert!(matches!(both.as_slice(), [Command::AskAboutWaiting, Command::ChatStart { .. }]), "asked before the chat starts");
}

// spec: CHAT-585
#[test]
fn chat_585_a_removal_answers_the_host_only_when_the_work_is_done_and_with_why_it_failed() {
    let (_dir, _out, service, _host) = started();
    let invoke = |action: &str| service.handle(methods::INVOKE, &json!({"account": "a1", "action": action})).expect("a method of the service");
    for action in ["sign_out", "forget"] {
        let error = invoke(action).expect_err("the host keeps what it has of an account that was not removed");
        assert!(error.message.contains("no Matrix account"), "{}", error.message);
    }
    assert_eq!(invoke("forgotten").unwrap(), json!({}), "what is gone already is done");
    service.shutdown();
}
