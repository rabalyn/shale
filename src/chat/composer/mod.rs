//! The input box under a room's timeline (CHAT-502, #847), part 2a-1 of sending: the box, its draft, the key that
//! sends and the preview, **built against the made-up source only**. Nothing here writes to a server: a message
//! leaves as one [`ChatCommand::Send`], which the window issues when the person presses the key or Send, and which
//! the real source refuses ("sending is not enabled in this build") until the guards of part 2a-2 (the undo window,
//! the encryption line, the trust checks) exist. [`availability`] is the first of two gates: the box is off for any
//! account that is not the made-up one; [`Composer::send`] is the second.
//!
//! - `mod.rs` (this file): the sub-state [`Composer`] (one draft per room, in memory only), when the box is off, and
//!   the send key with its input-method rule.
//! - `bar`: the formatting bar (CHAT-522): Markdown into the text, and the keys of its buttons.
//! - `emoji`: the emoji picker, the `:shortcode:` completion and the emoji table (CHAT-519 to CHAT-521).
//! - `markdown`: the text as `body` and `formatted_body` (CHAT-503 to CHAT-505).
//! - `preview`: what the preview shows (CHAT-507).
//! - `ui`: the box as it is drawn.

pub mod bar;
pub mod emoji;
pub mod markdown;
pub mod preview;
pub mod ui;

use super::state::AccountRt;
use super::{ChatAccountEntry, ChatCommand, ChatRef, Outgoing, RoomKind, RoomSummary};
use eframe::egui::{Event, ImeEvent, Key};
use std::collections::HashMap;

/// Why the real source does not send yet (CHAT-502, CHAT-501): said in the box and by the source.
pub const NOT_ENABLED: &str = "Sending is not enabled in this build.";

/// The key that sends (CHAT-508): the setting `chat_send_key`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SendKey {
    /// Enter is a new line, Ctrl+Enter (Cmd+Enter on macOS) sends
    #[default]
    CtrlEnter,
    /// Enter sends, Shift+Enter is a new line
    Enter,
}

impl SendKey {
    /// The value of the setting: `ctrl_enter` or `enter`; anything else is the default.
    pub fn parse(value: &str) -> SendKey {
        match value {
            "enter" => SendKey::Enter,
            _ => SendKey::CtrlEnter,
        }
    }

    /// The hint line of the box: which key sends and which adds a line (`mac`: Cmd instead of Ctrl).
    pub fn hint(self, mac: bool) -> String {
        let ctrl = if mac { "Cmd" } else { "Ctrl" };
        match self {
            SendKey::CtrlEnter => format!("{ctrl}+Enter sends, Enter adds a line"),
            SendKey::Enter => "Enter sends, Shift+Enter adds a line".into(),
        }
    }
}

/// What the settings say of the box, set by the window every frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    pub send_key: SendKey,
    /// the preview is on in a box that has not been toggled (CHAT-507)
    pub preview: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { send_key: SendKey::default(), preview: true }
    }
}

/// What is typed in one room's box.
#[derive(Debug, Default)]
pub struct Draft {
    pub text: String,
    /// the preview of this box, once it was toggled (else the setting decides)
    pub preview: Option<bool>,
    /// an input method has a candidate list open (CHAT-508)
    composing: bool,
    /// where the cursor or the selection of the field was (bytes) when it last had the keyboard: the bar and the emoji
    /// picker act there, also after a click on them took the keyboard away (CHAT-519, CHAT-522)
    sel: std::ops::Range<usize>,
}

/// The input boxes of the chat: one draft per room, **in memory only** (CHAT-502: the draft may be personal and is
/// never written to disk).
#[derive(Debug, Default)]
pub struct Composer {
    pub settings: Settings,
    drafts: HashMap<ChatRef, Draft>,
    /// the box has the keyboard: the window reads the keys of its buttons (CHAT-522); set by the box every frame
    pub focused: bool,
    /// the buttons of the bar that a key pressed since the box was last drawn
    pending: Vec<bar::Button>,
    /// how the keymap shows the keys of the buttons, for their tooltips (set by the window every frame)
    pub shortcuts: Vec<(bar::Button, String)>,
    /// the emoji picker, with its recently used list, which is in memory only (CHAT-519)
    pub picker: emoji::Picker,
    /// the list of the `:shortcode:` completion (CHAT-520)
    pub completion: crate::tag_assist::ListAssist,
}

/// Whether the box takes a message, and when not, why in words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Availability {
    On,
    Off(String),
}

/// Whether the box of a room is on (CHAT-502). Part 2a-1 knows these reasons for it to be off: the account is not the
/// made-up one (sending is not enabled for a real account, CHAT-501), the account has no connection at all, and the
/// room is a space. Whether the room is encrypted (CHAT-514), the person's power level and an archived room come with
/// part 2a-2, which can ask the SDK; a connection that is only down is not a reason (text waits, CHAT-510).
pub fn availability(entry: &ChatAccountEntry, account: &AccountRt, room: &RoomSummary) -> Availability {
    if !entry.demo {
        return Availability::Off(NOT_ENABLED.into());
    }
    if let Some(why) = &account.problem {
        return Availability::Off(format!("This account is not connected ({why}), so nothing can be sent."));
    }
    if room.kind == RoomKind::Space {
        return Availability::Off("A space has no messages. Choose one of its rooms to write.".into());
    }
    Availability::On
}

impl Composer {
    /// The draft of a room, made when it is first asked for.
    pub fn draft(&mut self, chat: &ChatRef) -> &mut Draft {
        self.drafts.entry(chat.clone()).or_default()
    }

    /// What is typed in a room's box (the tests look at it; the window draws it from the draft).
    #[cfg(test)]
    pub fn text(&self, chat: &ChatRef) -> &str {
        self.drafts.get(chat).map_or("", |d| d.text.as_str())
    }

    /// Whether the preview of a room's box is shown: toggled by the person, else the setting.
    pub fn preview_on(&self, chat: &ChatRef) -> bool {
        self.drafts.get(chat).and_then(|d| d.preview).unwrap_or(self.settings.preview)
    }

    /// The command that sends a room's draft, and the draft is emptied. `None`, and the draft stays as it is, when
    /// the message is empty or white space (CHAT-502).
    pub fn send(&mut self, chat: &ChatRef) -> Option<ChatCommand> {
        let draft = self.drafts.get_mut(chat)?;
        let converted = markdown::convert(&draft.text)?;
        draft.text.clear();
        Some(ChatCommand::Send { room: chat.room.clone(), message: Outgoing { body: converted.body, html: converted.html } })
    }

    /// A key of the box was pressed: the button it stands for is pressed when the box is drawn next (CHAT-522).
    pub fn press(&mut self, action: crate::keys::Action) {
        self.pending.extend(bar::Button::of_action(action));
    }

    /// Forget the drafts of an account that is gone.
    pub fn forget_account(&mut self, account: &str) {
        self.drafts.retain(|c, _| c.account != account);
    }
}

/// Whether Enter, with these keys held, sends (CHAT-508). An Enter that an input method uses to choose a candidate
/// (`composing`) never does, and neither does a key that repeats because it is held.
pub fn sends(key: SendKey, modifiers: eframe::egui::Modifiers, repeat: bool, composing: bool) -> bool {
    if composing || repeat {
        return false;
    }
    match key {
        SendKey::CtrlEnter => modifiers.command && !modifiers.shift,
        SendKey::Enter => !modifiers.command && !modifiers.shift && !modifiers.alt,
    }
}

/// Take the key that sends out of a frame's events, so the text field never sees it: true when there was one.
/// `composing` is whether an input method has a candidate list open and is kept from frame to frame: the Enter that
/// chooses a candidate, and the Enter that arrives with the commit of one, never send.
pub fn take_send_key(events: &mut Vec<Event>, key: SendKey, composing: &mut bool) -> bool {
    let (mut sent, mut committed) = (false, false);
    events.retain(|e| {
        let was_committed = std::mem::take(&mut committed);
        match e {
            Event::Ime(ImeEvent::Preedit { text, .. }) => *composing = !text.is_empty(),
            Event::Ime(ImeEvent::Commit(_)) => {
                *composing = false;
                committed = true;
            }
            Event::Ime(_) => {}
            Event::Key { key: Key::Enter, pressed: true, repeat, modifiers, .. } if !sent && !was_committed && sends(key, *modifiers, *repeat, *composing) => {
                sent = true;
                return false;
            }
            _ => {}
        }
        true
    });
    sent
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::state::testing::state_with;
    use eframe::egui::Modifiers;

    fn preedit(text: &str) -> Event {
        Event::Ime(ImeEvent::Preedit { text: text.into(), active_range_chars: None })
    }

    fn enter(modifiers: Modifiers) -> Event {
        Event::Key { key: Key::Enter, physical_key: Some(Key::Enter), pressed: true, repeat: false, modifiers }
    }

    // spec: CHAT-508
    #[test]
    fn chat_508_enter_sends_or_adds_a_line_by_the_setting_and_never_while_an_input_method_composes() {
        let shift = Modifiers { shift: true, ..Modifiers::NONE };
        let take = |key: SendKey, mods: Modifiers| {
            let mut events = vec![Event::Text("x".into()), enter(mods)];
            let mut composing = false;
            let sent = take_send_key(&mut events, key, &mut composing);
            (sent, events.len())
        };
        // ctrl_enter (the default): Enter is a line, Ctrl+Enter (Cmd on macOS) sends and is taken out of the events
        assert_eq!(SendKey::default(), SendKey::CtrlEnter);
        assert_eq!(take(SendKey::CtrlEnter, Modifiers::NONE), (false, 2));
        assert_eq!(take(SendKey::CtrlEnter, shift), (false, 2));
        assert_eq!(take(SendKey::CtrlEnter, Modifiers::COMMAND), (true, 1));
        // (a real event on Linux and Windows has ctrl and command, on macOS cmd and command)
        assert_eq!(take(SendKey::CtrlEnter, Modifiers { ctrl: true, command: true, ..Modifiers::NONE }), (true, 1));
        assert_eq!(take(SendKey::CtrlEnter, Modifiers { mac_cmd: true, command: true, ..Modifiers::NONE }), (true, 1));
        assert_eq!(take(SendKey::CtrlEnter, Modifiers { ctrl: true, command: false, ..Modifiers::NONE }), (false, 2), "Ctrl on macOS is not Cmd");
        // enter: Enter sends, Shift+Enter is a line, Ctrl+Enter is not Enter
        assert_eq!(take(SendKey::Enter, Modifiers::NONE), (true, 1));
        assert_eq!(take(SendKey::Enter, shift), (false, 2));
        assert_eq!(take(SendKey::Enter, Modifiers::COMMAND), (false, 2));
        // a held key does not send again; a key release is not a key
        let mut held = vec![Event::Key { key: Key::Enter, physical_key: Some(Key::Enter), pressed: true, repeat: true, modifiers: Modifiers::NONE }];
        assert!(!take_send_key(&mut held, SendKey::Enter, &mut false) && held.len() == 1);
        let mut up = vec![Event::Key { key: Key::Enter, physical_key: Some(Key::Enter), pressed: false, repeat: false, modifiers: Modifiers::NONE }];
        assert!(!take_send_key(&mut up, SendKey::Enter, &mut false) && up.len() == 1);
        // only one send per frame
        let mut twice = vec![enter(Modifiers::NONE), enter(Modifiers::NONE)];
        assert!(take_send_key(&mut twice, SendKey::Enter, &mut false) && twice.len() == 1);
        // while an input method composes: its candidate list is open, Enter chooses a candidate
        let mut composing = false;
        let mut events = vec![preedit("かな"), enter(Modifiers::NONE)];
        assert!(!take_send_key(&mut events, SendKey::Enter, &mut composing) && composing && events.len() == 2);
        // the state is kept from frame to frame: the next frame's Enter is still the input method's
        let mut next = vec![enter(Modifiers::NONE)];
        assert!(!take_send_key(&mut next, SendKey::Enter, &mut composing));
        // an empty preedit, or the end of the composition, is not composing any more
        let mut done = vec![preedit(""), enter(Modifiers::NONE)];
        assert!(take_send_key(&mut done, SendKey::Enter, &mut composing) && !composing);
        // the Enter that arrives with the commit of a candidate is that choice, not a send
        let mut commit = vec![preedit("か"), Event::Ime(ImeEvent::Commit("可".into())), enter(Modifiers::NONE)];
        let mut composing = false;
        assert!(!take_send_key(&mut commit, SendKey::Enter, &mut composing) && !composing);
        assert!(take_send_key(&mut vec![enter(Modifiers::NONE)], SendKey::Enter, &mut composing), "the next Enter sends again");
        // another input method event does not end the composition
        let mut other = vec![Event::Ime(ImeEvent::DeleteSurrounding { before_chars: 1, after_chars: 0 }), enter(Modifiers::NONE)];
        let mut composing = true;
        assert!(!take_send_key(&mut other, SendKey::Enter, &mut composing) && composing);
        // the setting's words
        assert_eq!((SendKey::parse("enter"), SendKey::parse("ctrl_enter"), SendKey::parse("bogus"), SendKey::parse("")), (SendKey::Enter, SendKey::CtrlEnter, SendKey::CtrlEnter, SendKey::CtrlEnter));
        assert_eq!(SendKey::CtrlEnter.hint(false), "Ctrl+Enter sends, Enter adds a line");
        assert_eq!(SendKey::CtrlEnter.hint(true), "Cmd+Enter sends, Enter adds a line");
        assert_eq!(SendKey::Enter.hint(false), "Enter sends, Shift+Enter adds a line");
    }

    fn room(kind: RoomKind) -> RoomSummary {
        RoomSummary { id: "!a".into(), name: "A".into(), kind, topic: String::new(), children: vec![], unread: 0, mentions: 0, notify: Default::default(), encrypted: true, last_activity: 0, last_message: String::new(), avatar: None }
    }

    // spec: CHAT-502
    #[test]
    fn chat_502_the_box_is_off_with_a_reason_while_nothing_can_be_sent_and_a_draft_stays_per_room() {
        let (mut st, _script) = state_with("ada");
        let real = st.accounts[0].entry.clone();
        assert!(!real.demo);
        // a real account: sending is not enabled in this build
        assert_eq!(availability(&real, &st.accounts[0], &room(RoomKind::Room)), Availability::Off(NOT_ENABLED.into()));
        // the made-up account: on, but not for a space, and not without a connection
        let demo = crate::chat::fake::entry();
        assert_eq!(availability(&demo, &st.accounts[0], &room(RoomKind::Room)), Availability::On);
        assert_eq!(availability(&demo, &st.accounts[0], &room(RoomKind::Direct)), Availability::On);
        assert!(matches!(availability(&demo, &st.accounts[0], &room(RoomKind::Space)), Availability::Off(w) if w.contains("space")));
        st.accounts[0].problem = Some("no route to host".into());
        assert!(matches!(availability(&demo, &st.accounts[0], &room(RoomKind::Room)), Availability::Off(w) if w.contains("no route to host")));
        // a connection that is only down is no reason
        st.accounts[0].problem = None;
        st.accounts[0].info.sync = crate::chat::SyncState::Error("timeout".into());
        assert_eq!(availability(&demo, &st.accounts[0], &room(RoomKind::Room)), Availability::On);

        // a draft is kept per room, in memory, and goes with the message
        let (a, b) = (ChatRef { account: "m".into(), room: "!a".into() }, ChatRef { account: "m".into(), room: "!b".into() });
        let mut c = Composer::default();
        c.draft(&a).text = "to a".into();
        c.draft(&b).text = "to b".into();
        assert_eq!((c.text(&a), c.text(&b), c.text(&ChatRef { account: "m".into(), room: "!c".into() })), ("to a", "to b", ""));
        let sent = c.send(&a);
        assert_eq!(sent, Some(ChatCommand::Send { room: "!a".into(), message: Outgoing { body: "to a".into(), html: None } }));
        assert_eq!((c.text(&a), c.text(&b)), ("", "to b"), "the sent draft is empty, the other stays");
        // a message that is empty or only white space is never sent, and its text stays as typed
        for blank in ["", "   ", "\n\t \n", "%%a note to myself%%"] {
            c.draft(&a).text = blank.into();
            assert_eq!(c.send(&a), None, "{blank:?}");
            assert_eq!(c.text(&a), blank);
        }
        assert_eq!(c.send(&ChatRef { account: "m".into(), room: "!none".into() }), None);
        // markup goes as HTML
        c.draft(&b).text = "**bold**".into();
        assert_eq!(c.send(&b), Some(ChatCommand::Send { room: "!b".into(), message: Outgoing { body: "**bold**".into(), html: Some("<p><strong>bold</strong></p>".into()) } }));
        // what was written is not printed
        let shown = format!("{:?}", Outgoing { body: "secret é".into(), html: Some("<p>secret</p>".into()) });
        assert_eq!(shown, "Outgoing(8 characters, with HTML)");
        // the preview is the setting until the person toggles it, per room
        assert!(c.preview_on(&a) && c.preview_on(&b));
        c.draft(&a).preview = Some(false);
        assert!(!c.preview_on(&a) && c.preview_on(&b));
        c.settings.preview = false;
        assert!(!c.preview_on(&b));
        c.draft(&b).preview = Some(true);
        assert!(c.preview_on(&b));
        // the drafts of an account that is gone are gone
        c.draft(&a).text = "x".into();
        c.forget_account("m");
        assert_eq!((c.text(&a), c.text(&b)), ("", ""));
    }
}
