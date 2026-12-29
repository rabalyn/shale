//! The undo window (CHAT-509, #847): a guard against sending by accident.
//!
//! After the send key or Send, a message is **not** given to the SDK: Shale holds it here for
//! `chat_send_undo_seconds` (default 5, 0 turns the hold off, at most 30). Undo gives the text back to the box and
//! nothing has left the device; Send now ends the hold early; when the time is up the message is handed over (the
//! window does that, in order, `ChatState::tick_hold`). The hold is Shale's, not the box's: it keeps running when the
//! person changes room, tab or view. It is the **only** undo: once the message is in the SDK's send queue only the
//! cancel of CHAT-510 exists.
//!
//! The clock is a number of seconds that the caller gives (the window's own, `egui`'s `time`), so that a test needs no
//! waiting.

use crate::chat::{ChatRef, Outgoing};
use std::collections::VecDeque;

/// The longest hold the setting allows (CHAT-512).
pub const MAX_SECONDS: u32 = 30;

/// A message that waits for its time.
#[derive(Clone, Debug, PartialEq)]
pub struct Held {
    pub chat: ChatRef,
    /// what goes to the SDK
    pub message: Outgoing,
    /// what was typed (not what it was converted to): Undo puts this back in the box
    pub text: String,
    /// the message this one edits (CHAT-533): it goes as an edit, and Undo puts the box back in edit mode
    pub edit: Option<super::edit::EditOf>,
    /// the message this one answers (CHAT-535): it goes as a reply, and Undo puts the strip back
    pub reply: Option<super::reply::ReplyOf>,
    /// the box was the one of this thread's panel (CHAT-536): the message goes through the thread's timeline
    pub thread: Option<String>,
    /// the room was encrypted when the message was typed: it is not sent when the room is not any more (CHAT-514)
    pub encrypted: bool,
    /// the moment it is handed over, in seconds of the caller's clock
    pub due: f64,
}

/// The held messages, oldest first. A message never leaves before one that was typed earlier.
#[derive(Debug, Default)]
pub struct Hold {
    queue: VecDeque<Held>,
}

impl Held {
    /// The box the message came from.
    pub fn boxref(&self) -> super::BoxRef {
        super::BoxRef { chat: self.chat.clone(), thread: self.thread.clone() }
    }
}

impl Hold {
    /// Hold a message (the hold's length is the caller's: the setting).
    pub fn push(&mut self, held: Held) {
        self.queue.push_back(held);
    }

    /// The messages whose time is up at `now`, in the order they were typed. A message that is due waits for the ones
    /// before it, so a shorter setting never lets a later message pass an earlier one.
    pub fn due(&mut self, now: f64) -> Vec<Held> {
        let mut out = vec![];
        while self.queue.front().is_some_and(|h| h.due <= now) {
            out.extend(self.queue.pop_front());
        }
        out
    }

    /// Take a message back (Undo): `index` is its place in [`Hold::iter`].
    pub fn undo(&mut self, index: usize) -> Option<Held> {
        self.queue.remove(index)
    }

    /// End the hold early (Send now) of a message and of the ones typed before it: they go in order, at the next tick.
    pub fn send_now(&mut self, index: usize) {
        for held in self.queue.iter_mut().take(index + 1) {
            held.due = f64::NEG_INFINITY;
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = &Held> {
        self.queue.iter()
    }

    pub fn len(&self) -> usize {
        self.queue.len()
    }

    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }

    /// Take the messages of an account out of the hold, oldest first; the others stay in their order (CHAT-509, CHAT-575). What happens to them is the caller's:
    /// an account that dropped out of the settings keeps them as waiting messages, the person's own sign-out puts them back in their boxes.
    pub fn take_account(&mut self, account: &str) -> Vec<Held> {
        let (taken, kept): (VecDeque<Held>, VecDeque<Held>) = std::mem::take(&mut self.queue).into_iter().partition(|h| h.chat.account == account);
        self.queue = kept;
        taken.into()
    }

    /// Drop every held message (the person chose Discard when quitting): how many there were.
    pub fn discard_all(&mut self) -> usize {
        let n = self.queue.len();
        self.queue.clear();
        n
    }

    /// Every held message is due now (Send now in the question that quitting asks): they go in order at the next tick.
    pub fn send_all_now(&mut self) {
        for held in &mut self.queue {
            held.due = f64::NEG_INFINITY;
        }
    }
}

/// Where quitting stands while messages are held (CHAT-509): closing the window asks first.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Quit {
    #[default]
    No,
    /// the question is on the screen
    Asking,
    /// "Send now" (or Discard) was chosen: the window closes when the client has said that every message it was given is in
    /// its stored send queue (`ChatUpdate::Queued`), or at this moment of the clock at the latest
    Leaving(f64),
}

/// The longest the window waits after "Send now" while quitting for the client to confirm the stored send queue (the
/// fallback; the confirmation takes a moment).
pub const LEAVE_AFTER: f64 = 10.0;

/// The seconds a held message still waits, rounded up ("Sending in 4 s…").
pub fn seconds_left(held: &Held, now: f64) -> u32 {
    (held.due - now).max(0.0).ceil() as u32
}

/// What quitting asks while messages are held (CHAT-509): "N messages are waiting to be sent".
pub fn quit_question(n: usize) -> String {
    if n == 1 {
        "1 message is waiting to be sent.".into()
    } else {
        format!("{n} messages are waiting to be sent.")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held(account: &str, room: &str, text: &str, due: f64) -> Held {
        Held { chat: ChatRef { account: account.into(), room: room.into() }, message: Outgoing { body: text.into(), html: None }, text: text.into(), edit: None, reply: None, thread: None, encrypted: true, due }
    }

    // spec: CHAT-509
    #[test]
    fn chat_509_a_held_message_is_not_handed_over_before_its_time_and_undo_gives_the_text_back() {
        let mut hold = Hold::default();
        hold.push(held("a", "!r", "hello", 105.0));
        assert_eq!(seconds_left(hold.iter().next().unwrap(), 100.0), 5);
        assert_eq!(seconds_left(hold.iter().next().unwrap(), 101.2), 4, "rounded up: 'Sending in 4 s…'");
        assert!(hold.due(104.9).is_empty(), "not before its time");
        assert_eq!(hold.len(), 1);
        // Undo: the text is back, nothing was handed over, and nothing is left
        let back = hold.undo(0).expect("the held message");
        assert_eq!(back.text, "hello");
        assert!(hold.is_empty() && hold.due(1000.0).is_empty(), "an undone message never leaves");
        assert_eq!(hold.undo(0), None);
        // at its time it is handed over, once
        hold.push(held("a", "!r", "again", 105.0));
        assert_eq!(hold.due(105.0).len(), 1);
        assert!(hold.due(106.0).is_empty());
        assert_eq!(seconds_left(&held("a", "!r", "x", 1.0), 50.0), 0);
    }

    // spec: CHAT-509
    #[test]
    fn chat_509_messages_leave_in_the_order_they_were_typed_and_send_now_ends_the_hold_early() {
        let mut hold = Hold::default();
        // the setting was shortened between the two: the later message is due first, and still waits
        hold.push(held("a", "!r", "first", 110.0));
        hold.push(held("a", "!s", "second", 102.0));
        assert!(hold.due(105.0).is_empty(), "a later message does not pass an earlier one");
        let out: Vec<String> = hold.due(110.0).into_iter().map(|h| h.text).collect();
        assert_eq!(out, ["first", "second"]);
        // Send now on the second sends the first with it, in order
        hold.push(held("a", "!r", "one", 200.0));
        hold.push(held("a", "!r", "two", 200.0));
        hold.push(held("a", "!r", "three", 200.0));
        hold.send_now(1);
        let out: Vec<String> = hold.due(100.0).into_iter().map(|h| h.text).collect();
        assert_eq!(out, ["one", "two"]);
        assert_eq!(hold.len(), 1, "the third still waits");
        hold.send_all_now();
        assert_eq!(hold.due(0.0).len(), 1);
    }

    // spec: CHAT-509
    #[test]
    fn chat_509_quitting_with_held_messages_asks_and_an_account_takes_its_messages_out_in_order() {
        let mut hold = Hold::default();
        hold.push(held("a", "!r", "x", 1.0));
        hold.push(held("b", "!r", "y", 1.0));
        hold.push(held("a", "!s", "z", 1.0));
        assert_eq!(quit_question(1), "1 message is waiting to be sent.");
        assert_eq!(quit_question(hold.len()), "3 messages are waiting to be sent.");
        // the messages of an account are taken out, oldest first (CHAT-575 decides what becomes of them); the others stay
        assert_eq!(hold.take_account("a").iter().map(|h| h.text.as_str()).collect::<Vec<_>>(), ["x", "z"]);
        assert_eq!(hold.iter().map(|h| h.text.as_str()).collect::<Vec<_>>(), ["y"]);
        assert!(hold.take_account("a").is_empty());
        // Discard when quitting drops the rest
        assert_eq!(hold.discard_all(), 1);
        assert!(hold.is_empty());
        assert_eq!(MAX_SECONDS, 30);
    }
}
