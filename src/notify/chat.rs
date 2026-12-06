//! The source "chat" (CHAT-176 to CHAT-178, NOTIF-011, #805): a new message in a room of a chat account.
//! `chat::state` asks `chat::notify::should_notify` for each message that arrives in an open room (the
//! room's setting, the account's own messages, a mention) and keeps those that pass; this posts them.
//! Room and sender only: never the text of a message.

use super::{Incoming, Place, Source, Target};
use crate::app::ShaleApp;
use crate::chat::state::Arrival;

/// The item for a new message (CHAT-176): the room as the place, the sender's name, the ids that open
/// the room scrolled to the message (CHAT-419). The key is the account and the event, never text.
pub fn incoming(a: &Arrival) -> Incoming {
    Incoming {
        source: Source::CHAT,
        place: Place { account: Some(a.account_name.clone()), name: a.room_name.clone() },
        who: Some(a.sender.clone()),
        title: None,
        count: 1,
        target: Target::Chat { account: a.account.clone(), room: a.room.clone(), event: Some(a.event.clone()), thread: a.thread.clone() },
        keys: vec![format!("chat:{}:{}", a.account, a.event)],
    }
}

impl ShaleApp {
    /// Posts the messages that should notify and arrived since the last frame (CHAT-176).
    pub(crate) fn chat_notify_tick(&mut self) {
        for a in self.chat.take_arrivals() {
            self.notify_post(incoming(&a));
        }
    }
}
