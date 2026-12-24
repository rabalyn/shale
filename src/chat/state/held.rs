//! Messages of a room that waited too long to be sent without asking (CHAT-583): what the source told, and the person's answer. The add-on holds them; nothing here
//! sends or deletes anything by itself.

use super::ChatState;
use crate::chat::{ChatCommand, ChatRef};

/// What the source asks about a room: how many, and the number of that set (the answer names it, so that it means only what was seen).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Question {
    pub count: u32,
    pub set: u64,
}

/// The window of the question.
#[derive(Default)]
pub struct HeldWindow {
    pub open: bool,
    /// the room whose **Delete…** asks "really?", with the set that was shown when it was clicked
    pub delete: Option<(ChatRef, u64)>,
}

impl HeldWindow {
    /// The source says how many messages of a room wait: a count above 0 asks (again), 0 ends the question.
    pub(super) fn told(&mut self, rooms: &mut std::collections::BTreeMap<String, Question>, room: &str, question: Question) {
        if question.count == 0 {
            rooms.remove(room);
        } else {
            rooms.insert(room.to_string(), question);
            self.open = true;
        }
    }
}

impl ChatState {
    /// The rooms that ask, in the order of the accounts.
    pub fn held_rooms(&self) -> Vec<(ChatRef, Question)> {
        self.accounts.iter().flat_map(|a| a.held.iter().map(|(room, q)| (ChatRef { account: a.entry.id.clone(), room: room.clone() }, *q))).collect()
    }

    /// The person's answer for a room about the set they saw (CHAT-583): the question is over until the source tells again.
    pub fn answer_held(&mut self, chat: &ChatRef, send: bool, set: u64) {
        if self.held.delete.as_ref().is_some_and(|(c, _)| c == chat) {
            self.held.delete = None;
        }
        let Some(a) = self.account_mut(&chat.account) else { return };
        if a.held.remove(&chat.room).is_some() {
            a.send(ChatCommand::Held { room: chat.room.clone(), send, set });
        }
    }
}
