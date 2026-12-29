//! How the chat wires the gate of the send queues (CHAT-583, CHAT-584): the SDK's own client and store, no server.

use super::*;
use crate::hub::Out;
use matrix_sdk::authentication::matrix::MatrixSession;
use matrix_sdk::ruma::events::room::message::RoomMessageEventContent;
use matrix_sdk::ruma::events::AnyMessageLikeEventContent;
use matrix_sdk::ruma::{MilliSecondsSinceUnixEpoch, RoomId, UInt};
use matrix_sdk::store::{QueuedRequestKind, SerializableEventContent};
use matrix_sdk::{AuthSession, SessionMeta, SessionTokens};
use std::sync::mpsc::Receiver;

/// A signed-in client whose server is not there.
async fn client() -> Client {
    let client = Client::builder().homeserver_url("http://127.0.0.1:1").build().await.unwrap();
    let meta = SessionMeta { user_id: matrix_sdk::ruma::UserId::parse("@a:example.org").unwrap(), device_id: "DEVICE".into() };
    let tokens = SessionTokens { access_token: "test".to_string(), refresh_token: None };
    client.restore_session(AuthSession::Matrix(MatrixSession { meta, tokens })).await.unwrap();
    client
}

/// The number of messages and of their set in the next question.
fn held(events: &Receiver<Event>) -> (u32, u64) {
    // the wait only guards against a hang
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    for _ in 0..600 {
        match events.try_recv() {
            Ok(Event::Chat { update, .. }) => {
                if let ChatUpdate::Held { count, set, .. } = *update {
                    return (count, set);
                }
            }
            Ok(_) => {}
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(20)),
        }
        assert!(std::time::Instant::now() < deadline);
    }
    panic!("no question about the held messages");
}

// spec: CHAT-584, EXT-500
#[test]
fn chat_584_the_queues_are_held_and_gated_only_for_a_host_that_can_ask() {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    runtime.block_on(async {
        for asks in [false, true] {
            let client = client().await;
            let room = RoomId::parse("!old:example.org").unwrap();
            let content: AnyMessageLikeEventContent = RoomMessageEventContent::text_plain("written long ago").into();
            let request = QueuedRequestKind::Event { content: SerializableEventContent::new(&content).unwrap() };
            let long_ago = MilliSecondsSinceUnixEpoch(UInt::new(1_000_000).unwrap());
            matrix_sdk::StateStore::save_send_queue_request(client.state_store(), &room, "txn".into(), long_ago, request, 0).await.unwrap();
            let (events, heard) = std::sync::mpsc::channel();
            let out = Out { events, notify: Arc::new(|| {}) };
            let chat = ChatRt::start("account", client.clone(), out, Arc::default(), asks).await.unwrap();
            assert_eq!(client.send_queue().is_enabled(), !asks, "held only for a host that can ask");
            assert_eq!(chat.resend.is_some(), asks);
            if asks {
                chat.signal(Signal::Connected);
                // the test sleeps on the one thread of the runtime: it waits beside it
                let ((count, set), heard) = tokio::task::spawn_blocking(move || (held(&heard), heard)).await.unwrap();
                assert_eq!(count, 1);
                // Delete, down to the SDK's store
                chat.signal(Signal::Answer { room: room.to_string(), send: false, set });
                let ((count, _), _heard) = tokio::task::spawn_blocking(move || (held(&heard), heard)).await.unwrap();
                assert_eq!(count, 0);
                assert!(matrix_sdk::StateStore::load_send_queue_requests(client.state_store(), &room).await.unwrap().is_empty());
            }
            chat.stop().await;
        }
    });
}
