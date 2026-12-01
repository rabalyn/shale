//! Typing notices (CHAT-518, #847): off by default.
//!
//! When the setting is on, typing in a box tells the room: `typing_notice(true)` at the first key, **at most one per
//! 4 s** while keys follow, and `typing_notice(false)` when the box has been idle for 5 s, when the message is sent or
//! held-and-undone (the box is empty then), when the box loses the focus, the room is closed or the account goes
//! offline. A box with only white space, or whose text is only a slash, does not start one. With the setting off
//! **nothing** is issued, `false` included. The notices of others are not shown in phase 2.
//!
//! Like the hold, it runs on a clock that the caller gives, and it only says what to send: the window issues
//! [`ChatCommand::Typing`](crate::chat::ChatCommand).

use crate::chat::ChatRef;

/// How often a notice may be repeated while keys follow.
pub const REPEAT: f64 = 4.0;
/// How long the box may be idle before the notice ends.
pub const IDLE: f64 = 5.0;

/// What the window sees of the box this frame.
pub struct Input<'a> {
    /// the setting `chat_typing_notices`
    pub on: bool,
    /// the box that has the focus (None: no box is focused, or none is shown)
    pub focused: Option<&'a ChatRef>,
    /// the text of that box
    pub text: &'a str,
    /// a key changed the text in this frame
    pub typed: bool,
    /// the account of the focused box is connected
    pub online: bool,
}

/// A notice to send: the room and whether the person types.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub chat: ChatRef,
    pub typing: bool,
}

#[derive(Debug, Default)]
pub struct Typing {
    /// the box that a `true` went out for, when the last `true` went out, and when the last key was
    active: Option<(ChatRef, f64, f64)>,
}

/// Whether a text is something the person is writing: not only white space, and not only a slash.
fn is_writing(text: &str) -> bool {
    let t = text.trim();
    !t.is_empty() && t != "/"
}

impl Typing {
    /// What to send now (in order).
    pub fn tick(&mut self, input: &Input, now: f64) -> Vec<Notice> {
        if !input.on {
            // off sends nothing, not even the end of a notice that was started before the switch was turned off
            self.active = None;
            return vec![];
        }
        let mut out = vec![];
        let stop = |active: &mut Option<(ChatRef, f64, f64)>, out: &mut Vec<Notice>| {
            if let Some((chat, ..)) = active.take() {
                out.push(Notice { chat, typing: false });
            }
        };
        let here = input.focused.filter(|_| input.online);
        // another box, no box, a box that lost the focus, or an account that is offline: the notice ends
        if self.active.as_ref().is_some_and(|(c, ..)| Some(c) != here) {
            stop(&mut self.active, &mut out);
        }
        let Some(chat) = here else { return out };
        if !is_writing(input.text) {
            // sent, undone or emptied: the notice ends
            stop(&mut self.active, &mut out);
            return out;
        }
        match &mut self.active {
            Some((_, sent, key)) => {
                if input.typed {
                    *key = now;
                    if now - *sent >= REPEAT {
                        *sent = now;
                        out.push(Notice { chat: chat.clone(), typing: true });
                    }
                } else if now - *key >= IDLE {
                    stop(&mut self.active, &mut out);
                }
            }
            None => {
                if input.typed {
                    self.active = Some((chat.clone(), now, now));
                    out.push(Notice { chat: chat.clone(), typing: true });
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chat(room: &str) -> ChatRef {
        ChatRef { account: "a".into(), room: room.into() }
    }

    fn input<'a>(focused: Option<&'a ChatRef>, text: &'a str, typed: bool) -> Input<'a> {
        Input { on: true, focused, text, typed, online: true }
    }

    fn n(room: &str, typing: bool) -> Notice {
        Notice { chat: chat(room), typing }
    }

    // spec: CHAT-518
    #[test]
    fn chat_518_a_typing_notice_goes_out_at_most_every_four_seconds_and_ends_on_idle_send_and_blur() {
        let (r, s) = (chat("!r"), chat("!s"));
        let mut t = Typing::default();
        // a box that has only white space or only a slash starts none
        assert!(t.tick(&input(Some(&r), "  \n", true), 0.0).is_empty());
        assert!(t.tick(&input(Some(&r), "/", true), 0.1).is_empty());
        // the first key
        assert_eq!(t.tick(&input(Some(&r), "h", true), 1.0), [n("!r", true)]);
        // keys that follow within 4 s send nothing; the 4 s are counted from the last notice, not the last key
        for (i, now) in [1.5, 2.0, 3.0, 4.9].into_iter().enumerate() {
            assert!(t.tick(&input(Some(&r), "hello", true), now).is_empty(), "key {i} at {now}");
        }
        assert_eq!(t.tick(&input(Some(&r), "hello!", true), 5.0), [n("!r", true)], "4 s after the last notice");
        // idle for 5 s after the last key: the notice ends, once
        assert!(t.tick(&input(Some(&r), "hello!", false), 9.9).is_empty());
        assert_eq!(t.tick(&input(Some(&r), "hello!", false), 10.0), [n("!r", false)]);
        assert!(t.tick(&input(Some(&r), "hello!", false), 30.0).is_empty(), "ended: nothing more");
        // the message is sent (the box is empty): the notice ends at once
        assert_eq!(t.tick(&input(Some(&r), "x", true), 40.0), [n("!r", true)]);
        assert_eq!(t.tick(&input(Some(&r), "", false), 40.5), [n("!r", false)]);
        // the box loses the focus, or the room is closed
        assert_eq!(t.tick(&input(Some(&r), "x", true), 50.0), [n("!r", true)]);
        assert_eq!(t.tick(&input(None, "x", false), 50.5), [n("!r", false)]);
        // another room's box: the first ends, the second starts
        assert_eq!(t.tick(&input(Some(&r), "x", true), 60.0), [n("!r", true)]);
        assert_eq!(t.tick(&input(Some(&s), "y", true), 60.5), [n("!r", false), n("!s", true)]);
        // the account goes offline
        let off = Input { online: false, ..input(Some(&s), "y", true) };
        assert_eq!(t.tick(&off, 61.0), [n("!s", false)]);
        assert!(t.tick(&off, 62.0).is_empty(), "no notice is started while offline");
    }

    // spec: CHAT-518
    #[test]
    fn chat_518_with_the_setting_off_no_notice_is_issued() {
        let r = chat("!r");
        let mut t = Typing::default();
        let off = |text, typed| Input { on: false, ..input(Some(&r), text, typed) };
        for now in [0.0, 1.0, 10.0] {
            assert!(t.tick(&off("hello", true), now).is_empty(), "not even a notice at the first key");
        }
        assert!(t.tick(&off("", false), 20.0).is_empty(), "and not a `false` when the box is emptied");
        // turned off while a notice was active: nothing more goes out, `false` included
        assert_eq!(t.tick(&input(Some(&r), "x", true), 30.0), [n("!r", true)]);
        assert!(t.tick(&off("x", true), 31.0).is_empty());
        assert!(t.tick(&input(Some(&r), "x", false), 40.0).is_empty(), "the old notice is forgotten, not ended");
        assert_eq!(REPEAT, 4.0);
        assert_eq!(IDLE, 5.0);
    }
}
