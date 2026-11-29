//! Read receipts as a setting (CHAT-517, #847): off by default.
//!
//! `off` keeps what CHAT-100 did: the timelines track no receipts and the SDK sends none. `private` sends
//! `m.read.private` and `public` `m.read` **only** for the room that is open in the focused window, scrolled to its
//! last message, after it has been shown like that for 2 s: never for a room in the background, an archived room, or
//! by the archive's own reading. With `off` Shale's own unread counts still reset when the room has been read here
//! (that is local state, CHAT-171); the other clients' counts stay as they were.
//!
//! This file decides **when**; the call itself is `matrix/chat_send.rs`, reached by [`ChatCommand::MarkRead`].

use super::{ChatRef, ReceiptMode};

/// How long a room is shown at its end before the receipt goes.
pub const SHOWN_FOR: f64 = 2.0;

/// What the window shows of a room this frame.
pub struct Shown<'a> {
    /// the room of the chat tab that is in front, in the window that has the focus (None: none, or no focus)
    pub room: Option<&'a ChatRef>,
    /// the timeline is scrolled to its last message
    pub at_end: bool,
    /// the id of the last event the server has (a local echo has none): what the receipt is for
    pub last_event: Option<&'a str>,
}

#[derive(Debug, Default)]
pub struct Receipts {
    /// the room and its last event as they were first shown at the end, and when
    since: Option<(ChatRef, String, f64)>,
    /// the last event a receipt went out for, by room: one receipt per message
    sent: std::collections::HashMap<ChatRef, String>,
}

impl Receipts {
    /// The receipt to send now, if one is due: the room and whether it is the public kind.
    pub fn tick(&mut self, mode: ReceiptMode, shown: &Shown, now: f64) -> Option<(ChatRef, bool)> {
        let public = match mode {
            ReceiptMode::Off => {
                self.since = None;
                return None;
            }
            ReceiptMode::Private => false,
            ReceiptMode::Public => true,
        };
        let (Some(room), Some(last), true) = (shown.room, shown.last_event, shown.at_end) else {
            self.since = None;
            return None;
        };
        if self.sent.get(room).is_some_and(|s| s == last) {
            return None;
        }
        match &self.since {
            Some((r, e, _)) if r == room && e == last => {}
            _ => self.since = Some((room.clone(), last.to_string(), now)),
        }
        let (_, _, since) = self.since.as_ref()?;
        if now - since < SHOWN_FOR {
            return None;
        }
        self.since = None;
        self.sent.insert(room.clone(), last.to_string());
        Some((room.clone(), public))
    }

    /// Forget what was sent for an account that is gone.
    pub fn forget_account(&mut self, account: &str) {
        self.sent.retain(|c, _| c.account != account);
        if self.since.as_ref().is_some_and(|(c, ..)| c.account == account) {
            self.since = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room(r: &str) -> ChatRef {
        ChatRef { account: "a".into(), room: r.into() }
    }

    // spec: CHAT-517
    #[test]
    fn chat_517_a_receipt_goes_out_only_for_the_open_room_at_its_end_after_two_seconds_once_per_message() {
        let r = room("!r");
        let shown = |at_end, last| Shown { room: Some(&r), at_end, last_event: last };
        let mut rc = Receipts::default();
        // off: never, whatever is shown
        assert_eq!(rc.tick(ReceiptMode::Off, &shown(true, Some("$1")), 0.0), None);
        assert_eq!(rc.tick(ReceiptMode::Off, &shown(true, Some("$1")), 10.0), None);
        // private: not before 2 s of being shown at the end
        assert_eq!(rc.tick(ReceiptMode::Private, &shown(true, Some("$1")), 20.0), None);
        assert_eq!(rc.tick(ReceiptMode::Private, &shown(true, Some("$1")), 21.9), None);
        assert_eq!(rc.tick(ReceiptMode::Private, &shown(true, Some("$1")), 22.0), Some((r.clone(), false)));
        // once per message
        assert_eq!(rc.tick(ReceiptMode::Private, &shown(true, Some("$1")), 30.0), None);
        // a new message restarts the 2 s; public is the other kind
        assert_eq!(rc.tick(ReceiptMode::Public, &shown(true, Some("$2")), 31.0), None);
        assert_eq!(rc.tick(ReceiptMode::Public, &shown(true, Some("$2")), 33.0), Some((r.clone(), true)));
        // scrolled up, or no last event yet (a local echo only), or another room in front, or the window without focus: none
        assert_eq!(rc.tick(ReceiptMode::Private, &shown(false, Some("$3")), 40.0), None);
        assert_eq!(rc.tick(ReceiptMode::Private, &shown(false, Some("$3")), 50.0), None, "scrolled up for good");
        assert_eq!(rc.tick(ReceiptMode::Private, &shown(true, None), 60.0), None);
        let none = Shown { room: None, at_end: true, last_event: Some("$3") };
        assert_eq!(rc.tick(ReceiptMode::Private, &none, 70.0), None);
        assert_eq!(rc.tick(ReceiptMode::Private, &none, 80.0), None);
        // the 2 s start again when the room comes back to the front
        assert_eq!(rc.tick(ReceiptMode::Private, &shown(true, Some("$3")), 90.0), None);
        assert_eq!(rc.tick(ReceiptMode::Private, &shown(true, Some("$3")), 92.0), Some((r.clone(), false)));
        // an account that is gone is forgotten
        rc.forget_account("a");
        assert_eq!(rc.tick(ReceiptMode::Private, &shown(true, Some("$3")), 100.0), None);
        assert_eq!(rc.tick(ReceiptMode::Private, &shown(true, Some("$3")), 102.0), Some((r, false)));
        assert_eq!(SHOWN_FOR, 2.0);
    }
}
