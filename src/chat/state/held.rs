//! Messages of a room that waited too long to be sent without asking (CHAT-583): what the source told, and the person's answer. The add-on holds them; nothing here
//! sends or deletes anything by itself.

use super::ChatState;
use crate::chat::{ChatCommand, ChatRef};

/// The window of the question.
#[derive(Default)]
pub struct HeldWindow {
    pub open: bool,
    /// the room whose **Delete…** asks "really?"
    pub delete: Option<ChatRef>,
}

impl HeldWindow {
    /// The source says how many messages of a room wait: a count above 0 asks (again), 0 ends the question.
    pub(super) fn told(&mut self, rooms: &mut std::collections::BTreeMap<String, u32>, room: &str, count: u32) {
        if count == 0 {
            rooms.remove(room);
        } else {
            rooms.insert(room.to_string(), count);
            self.open = true;
        }
    }
}

impl ChatState {
    /// The rooms that ask, with their counts, in the order of the accounts.
    pub fn held_rooms(&self) -> Vec<(ChatRef, u32)> {
        self.accounts.iter().flat_map(|a| a.held.iter().map(|(room, n)| (ChatRef { account: a.entry.id.clone(), room: room.clone() }, *n))).collect()
    }

    /// The person's answer for a room (CHAT-583): the question is over until the source tells again.
    pub fn answer_held(&mut self, chat: &ChatRef, send: bool) {
        if self.held.delete.as_ref() == Some(chat) {
            self.held.delete = None;
        }
        let Some(a) = self.account_mut(&chat.account) else { return };
        if a.held.remove(&chat.room).is_some() {
            a.send(ChatCommand::Held { room: chat.room.clone(), send });
        }
    }
}
