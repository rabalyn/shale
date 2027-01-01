//! The input box under a room's timeline (CHAT-502, #847): the box, its draft, the key that sends and the preview
//! (part 2a-1), and the guards of sending on the real source (part 2a-2). Nothing here writes to a server: a message
//! leaves as one [`ChatCommand::Send`], which the window issues when the hold of `hold.rs` (CHAT-509) is over, and
//! which `matrix/chat_send.rs` hands to the SDK's send queue (CHAT-510). [`availability`] says when the box is off.
//!
//! - `mod.rs` (this file): the sub-state [`Composer`] (one draft per room, in memory only), when the box is off, the
//!   lines about encryption and devices (CHAT-514 to CHAT-516), and the send key with its input-method rule.
//! - `attach`: a `[[link]]` to a file of the vault as an attachment candidate, the vault path check, the personal-data
//!   check and the read of the confirmed bytes (CHAT-524 to CHAT-527); `confirm_ui`: the dialog of each file (CHAT-525).
//! - `bar`: the formatting bar (CHAT-522): Markdown into the text, and the keys of its buttons.
//! - `edit`: edit and delete of an own message (CHAT-533, CHAT-534).
//! - `links`: the `[[` completion, the editor's list of notes and files (CHAT-540).
//! - `emoji`: the emoji picker, the `:shortcode:` completion and the emoji table (CHAT-519 to CHAT-521).
//! - `reply`: the strip of a reply and the entries of a message's menu that start one (CHAT-535, CHAT-536).
//! - `markdown`: the text as `body` and `formatted_body` (CHAT-503 to CHAT-505).
//! - `private`: what stays with the writer, and the doubt that sends nothing (CHAT-570).
//! - `preview`: what the preview shows (CHAT-507).
//! - `hold`: the undo window (CHAT-509).
//! - `typing`: typing notices (CHAT-518).
//! - `ui`: the box as it is drawn.

pub mod attach;
pub mod bar;
pub mod confirm_ui;
pub mod doubt;
pub mod edit;
pub mod emoji;
pub mod hold;
pub mod links;
pub mod markdown;
pub mod preview;
pub mod private;
pub mod reply;
pub mod typing;
pub mod ui;

use super::state::{AccountRt, ChatState};
use super::{ChatRef, Encryption, Outgoing, ReceiptMode, RoomKind, RoomSummary, TrustState};
use eframe::egui::{Event, ImeEvent, Key};
use std::collections::HashMap;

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

/// Which box: a room's, or the one in a thread's panel (CHAT-536). A draft, its hold and its strips belong to one box.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct BoxRef {
    pub chat: ChatRef,
    /// the event id of the thread's root
    pub thread: Option<String>,
}

impl BoxRef {
    pub fn thread(chat: &ChatRef, root: &str) -> BoxRef {
        BoxRef { chat: chat.clone(), thread: Some(root.into()) }
    }

    /// The timeline this box sends through (CHAT-536): the room's, or its thread's.
    pub fn timeline(&self) -> super::TimelineId {
        match &self.thread {
            Some(root) => super::TimelineId::thread(&self.chat.room, root),
            None => super::TimelineId::room(&self.chat.room),
        }
    }
}

impl From<&ChatRef> for BoxRef {
    fn from(chat: &ChatRef) -> BoxRef {
        BoxRef { chat: chat.clone(), thread: None }
    }
}

impl From<&BoxRef> for BoxRef {
    fn from(b: &BoxRef) -> BoxRef {
        b.clone()
    }
}

/// What the settings say of the box, set by the window every frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    pub send_key: SendKey,
    /// the preview is on in a box that has not been toggled (CHAT-507)
    pub preview: bool,
    /// how long a message is held for Undo (CHAT-509), 0 to 30 seconds
    pub undo_seconds: u32,
    /// typing notices (CHAT-518)
    pub typing: bool,
    /// read receipts (CHAT-517)
    pub receipts: ReceiptMode,
    /// the box says that devices that are not cross-signed cannot read (CHAT-516)
    pub exclude_insecure: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { send_key: SendKey::default(), preview: true, undo_seconds: 5, typing: false, receipts: ReceiptMode::Off, exclude_insecure: false }
    }
}

/// What is typed in one room's box.
#[derive(Debug, Default)]
pub struct Draft {
    pub text: String,
    /// the preview of this box, once it was toggled (else the setting decides)
    pub preview: Option<bool>,
    /// the `[[links]]` of the text, as they were resolved against the vault **for this text** (CHAT-524): refreshed by the
    /// window every frame the text changed, and only used while `links.text == text`
    pub links: attach::Links,
    /// the list of the `[[` completion of this box (CHAT-540): one per box, since the room's box and a thread's can be on the
    /// screen together and the one that has no keyboard must not close the list of the other
    pub link_list: crate::tag_assist::ListAssist,
    /// the list of the `:shortcode:` completion of this box (CHAT-520), one per box for the same reason
    pub completion: crate::tag_assist::ListAssist,
    /// an input method has a candidate list open (CHAT-508)
    composing: bool,
    /// where the cursor or the selection of the field was (bytes) when it last had the keyboard: the bar and the emoji
    /// picker act there, also after a click on them took the keyboard away (CHAT-519, CHAT-522)
    sel: std::ops::Range<usize>,
    /// `sel` was set outside the field (a paste): the field takes it at the next drawing
    select: bool,
    /// the box edits one of the person's own messages (CHAT-533): what, and the text that waits for the edit to end
    editing: Option<edit::Editing>,
    /// the box answers a message (CHAT-535)
    reply: Option<reply::ReplyOf>,
    /// the box gets the keyboard when it is next drawn (an edit began)
    focus: bool,
}

/// The input boxes of the chat: one draft per room, **in memory only** (CHAT-502: the draft may be personal and is
/// never written to disk).
#[derive(Debug, Default)]
pub struct Composer {
    pub settings: Settings,
    drafts: HashMap<BoxRef, Draft>,
    /// the box has the keyboard: the window reads the keys of its buttons (CHAT-522); set by the box every frame
    pub focused: bool,
    /// and a list of that box has rows: Ctrl+J and Ctrl+K are the list's (KEY-089); set and read like `focused`
    pub list_keys: bool,
    /// the buttons of the bar that a key pressed since the box was last drawn
    pending: Vec<bar::Button>,
    /// how the keymap shows the keys of the buttons, for their tooltips (set by the window every frame)
    pub shortcuts: Vec<(bar::Button, String)>,
    /// the Alt key badges of this frame (KEY-016; set by the window every frame)
    pub badges: crate::key_badges::Badges,
    /// the emoji picker, with its recently used list, which is in memory only (CHAT-519)
    pub picker: emoji::Picker,
    /// the question before a deletion that waits for the person's answer (CHAT-534)
    pub(crate) delete: Option<edit::DeleteAsk>,
    /// the messages whose deletion was asked and has not come back from the sync, by event id, with the clock's time of
    /// the ask: "Deleting…" until the item is deleted (CHAT-534)
    pub(crate) deleting: HashMap<String, f64>,
}

/// Whether the box takes a message, and when not, why in words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Availability {
    On,
    Off(String),
}

/// Whether the box of a room is on (CHAT-502). The reasons for it to be off: the account has no connection at all, the
/// room is a space, and the device cannot yet tell whether the room is encrypted (CHAT-514: a message is not written
/// to a room whose state is not known). A connection that is only down is not a reason (text waits, CHAT-510). The
/// person's power level and an archived room need what the SDK knows of the room's members, and are not built.
pub fn availability(account: &AccountRt, room: &RoomSummary) -> Availability {
    if let Some(why) = &account.problem {
        return Availability::Off(format!("This account is not connected ({why}), so nothing can be sent."));
    }
    if room.kind == RoomKind::Space {
        return Availability::Off("A space has no messages. Choose one of its rooms to write.".into());
    }
    if room.encryption == Encryption::Unknown {
        return Availability::Off("This device cannot yet tell whether the room is encrypted, so nothing can be sent. It asks the server; wait a moment.".into());
    }
    Availability::On
}

/// Whether the box of a room, or of one of its threads (`thread`: the root's event id), is on (CHAT-502, CHAT-536): the room's
/// rules, and a thread whose root was deleted has its box off, with the reason.
pub fn box_availability(account: &AccountRt, room: &RoomSummary, thread: Option<&str>) -> Availability {
    let on = availability(account, room);
    let Some(root) = thread else { return on };
    if on != Availability::On {
        return on;
    }
    let gone = account.timelines.get(&super::TimelineId::thread(&room.id, root)).is_some_and(|t| t.items.iter().any(|i| matches!(i, super::TimelineItem::Event(e) if e.event_id == root && e.content == super::Content::Redacted)));
    if gone {
        return Availability::Off("The first message of this thread was deleted, so nothing can be added to it.".into());
    }
    Availability::On
}

/// The one gate of a box for everything that leaves it (CHAT-502, CHAT-575): the room's encryption and whether the box is on. It is off, with the reason, while the
/// account is being signed out, forgotten or signed in again (`SignInState::busy`): what a send then took out of the box would be deleted by the sign-out without
/// the question having counted it. The drawn box (it then has no field, so nothing can be typed), `send_message`, `send_box` and `confirm_file` all ask here.
/// `None` while the account or the room is not known.
pub fn box_gate(st: &ChatState, b: &BoxRef) -> Option<(Encryption, Availability)> {
    let account = st.account(&b.chat.account)?;
    let room = account.rooms.get(&b.chat.room)?;
    if st.signin.busy(&account.entry.id) {
        return Some((room.encryption, Availability::Off("This account is being signed out or signed in again: nothing is sent. Your text stays in the box.".into())));
    }
    Some((room.encryption, box_availability(account, room, b.thread.as_deref())))
}

/// The permanent line of the box about the room's encryption (CHAT-514): the warning for a room that is not encrypted,
/// the quiet "Encrypted" for one that is. `None` while it is not known (the box is off then).
pub fn encryption_line(encryption: Encryption) -> Option<&'static str> {
    match encryption {
        Encryption::Plain => Some("This room is not encrypted. The server and its administrators can read what you send."),
        Encryption::Encrypted => Some("Encrypted"),
        Encryption::Unknown => None,
    }
}

/// The server of a room's address, for the tooltip of the warning ("!abc:example.org" is on example.org).
pub fn server_of(room: &str) -> &str {
    room.split_once(':').map_or("its server", |(_, server)| server)
}

/// The hint about this device and the recipients' devices (CHAT-515, CHAT-516), shown with the box: what the person
/// should know before sending. A device that is not verified may send; it says so.
pub fn device_hints(trust: TrustState, exclude_insecure: bool) -> Vec<&'static str> {
    let mut hints = vec![];
    if trust != TrustState::Verified {
        hints.push("This device is not verified: other people see a warning on your messages.");
    }
    if exclude_insecure {
        hints.push("Devices that are not cross-signed cannot read your messages.");
    }
    hints
}

/// What was taken out of a box to be sent (CHAT-509, CHAT-524): the message, if there is text left to send, what was typed
/// (which Undo puts back), and the files that its `[[links]]` name, each of which has a dialog of its own (CHAT-525).
#[derive(Debug, PartialEq, Eq)]
pub struct Taken {
    /// what was typed without the links that became files: Undo puts this back, the files have their own dialogs
    pub text: String,
    /// what is given to the SDK; `None` when only files were sent
    pub message: Option<Outgoing>,
    /// the message this one edits (CHAT-533)
    pub edit: Option<edit::EditOf>,
    /// the message this one answers (CHAT-535)
    pub reply: Option<reply::ReplyOf>,
}

impl Draft {
    /// Whether the box of this draft takes files (CHAT-524): the text of an edit is never given files (a message that is edited
    /// is a text), nor is a reply's or a thread's (CHAT-523, CHAT-536).
    fn takes_files(&self, b: &BoxRef) -> bool {
        self.editing.is_none() && self.reply.is_none() && b.thread.is_none()
    }

    /// The text that will be converted (CHAT-524): what is typed without the `[[links]]` that were resolved to one file of the vault **for exactly this text**
    /// (they become files), and whether there was one. The one place that says it: sending, the files and the line about what is private all ask it.
    fn without_files(&self, b: &BoxRef) -> (bool, String) {
        let current = self.links.text == self.text && self.takes_files(b);
        let ranges: Vec<_> = if current { self.links.items.iter().filter(|r| matches!(r.link, attach::Link::Attach(_))).map(|r| r.range.clone()).collect() } else { vec![] };
        if ranges.is_empty() {
            (false, self.text.clone())
        } else {
            (true, markdown::without(&self.text, &ranges))
        }
    }
}

impl Composer {
    /// The draft of a room, made when it is first asked for.
    pub fn draft(&mut self, chat: impl Into<BoxRef>) -> &mut Draft {
        self.drafts.entry(chat.into()).or_default()
    }

    /// What is typed in a room's box (the window draws it from the draft; the end of the program looks at it, CHAT-565).
    pub fn text(&self, chat: impl Into<BoxRef>) -> &str {
        self.drafts.get(&chat.into()).map_or("", |d| d.text.as_str())
    }

    /// The box of `b` was drawn, with the keyboard or without: what the window needs to know before it reads the next keys.
    fn note_keyboard(&mut self, b: &BoxRef, focused: bool) {
        self.focused |= focused;
        self.list_keys |= focused && self.drafts.get(b).is_some_and(|d| d.completion.takes_keys() || d.link_list.takes_keys());
    }

    /// Whether the preview of a room's box is shown: toggled by the person, else the setting.
    pub fn preview_on(&self, chat: impl Into<BoxRef>) -> bool {
        self.drafts.get(&chat.into()).and_then(|d| d.preview).unwrap_or(self.settings.preview)
    }

    /// How many private parts (the person's own versions and comments) the text that would be sent now has, or why Shale cannot tell what is private
    /// (CHAT-570): the box says it under the buttons, and a box in doubt sends nothing.
    pub fn held_back(&self, b: impl Into<BoxRef>) -> Result<usize, private::Doubt> {
        let b = b.into();
        let Some(d) = self.drafts.get(&b) else { return Ok(0) };
        private::find(&d.without_files(&b).1).map(|f| f.count)
    }

    /// Take a room's draft out of its box to be sent, and the draft is emptied. `None`, and the draft stays as it is,
    /// when there is nothing to send: the message is empty or white space (CHAT-502) and no link names a file; **or when Shale cannot tell what is
    /// private in it** (CHAT-570), with files attached too: nothing leaves, the text stays in the box. A
    /// `[[link]]` that was resolved to **one file of the vault** for exactly this text leaves the text and becomes one of
    /// `files` (CHAT-524); any other link is the plain text of its name (CHAT-505).
    pub fn take(&mut self, chat: impl Into<BoxRef>) -> Option<Taken> {
        let chat = &chat.into();
        let draft = self.drafts.get_mut(chat)?;
        let (files, rest) = draft.without_files(chat);
        if private::find(&rest).is_err() {
            return None;
        }
        let message = markdown::convert(&rest).map(|c| Outgoing { body: c.body, html: c.html });
        if message.is_none() && !files {
            return None;
        }
        // an edit that leaves the text as it was sends nothing, and ends (CHAT-533)
        if draft.editing.as_ref().is_some_and(|e| edit::unchanged(&e.of.original, &draft.text)) {
            self.cancel_edit(chat);
            return None;
        }
        let draft = self.drafts.get_mut(chat)?;
        draft.text.clear();
        draft.links = attach::Links::default();
        let reply = draft.reply.take();
        let edit = draft.editing.take().map(|e| {
            draft.text = e.parked;
            draft.reply = e.parked_reply;
            e.of
        });
        Some(Taken { text: rest, message, edit, reply })
    }

    /// The files that the links of a room's text name now (CHAT-524): what [`Composer::take`] would take out as files.
    pub fn candidates(&self, chat: &ChatRef) -> Vec<attach::Candidate> {
        let b = BoxRef::from(chat);
        // (a text in doubt sends nothing, so it offers no file either, CHAT-570)
        self.drafts.get(&b).filter(|d| d.links.text == d.text && d.reply.is_none() && private::find(&d.without_files(&b).1).is_ok()).map_or(vec![], |d| d.links.candidates().cloned().collect())
    }

    /// Put the links of pasted files into the room's box, at its cursor, apart from the words around them (MEDIA-033).
    /// False when the box takes no file now (a reply or an edit began while the files were copied).
    pub fn paste_links(&mut self, chat: ChatRef, links: &str) -> bool {
        let d = self.draft(&chat);
        if d.reply.is_some() || d.editing.is_some() {
            return false;
        }
        let mut end = d.sel.end.min(d.text.len());
        while !d.text.is_char_boundary(end) {
            end -= 1;
        }
        let before = if d.text[..end].chars().next_back().is_some_and(|c| !c.is_whitespace()) { " " } else { "" };
        let after = if d.text[end..].chars().next().is_some_and(|c| !c.is_whitespace()) { " " } else { "" };
        let put = format!("{before}{links}{after}");
        d.text.insert_str(end, &put);
        d.sel = end + put.len()..end + put.len();
        d.select = true;
        true
    }

    /// Resolve the links of the drafts whose text changed since they were last resolved (CHAT-524). `resolve` is the vault's
    /// answer for a text; the window gives it every frame.
    pub fn refresh_links(&mut self, resolve: &dyn Fn(&str) -> attach::Links) {
        for d in self.drafts.values_mut().filter(|d| d.links.text != d.text) {
            d.links = resolve(&d.text);
        }
    }

    /// The links of a room's draft as they were resolved for its text now (CHAT-524): the chips under the box.
    /// A box that takes no file (a thread's, one with a reply strip or editing a message) has none: its links go as the plain
    /// text of their names, so it shows no chips (#1299).
    pub fn links(&self, b: impl Into<BoxRef>) -> &[attach::Resolved] {
        let b = b.into();
        self.drafts.get(&b).filter(|d| d.links.text == d.text && d.takes_files(&b)).map_or(&[], |d| d.links.items.as_slice())
    }

    /// Remove a link from a room's text, from the cross of its chip (CHAT-524). The text goes with its link, nothing else.
    pub fn remove_link(&mut self, b: impl Into<BoxRef>, index: usize) {
        let b = b.into();
        let Some(d) = self.drafts.get_mut(&b).filter(|d| d.links.text == d.text && d.takes_files(&b)) else { return };
        let Some(r) = d.links.items.get(index) else { return };
        d.text = markdown::without(&d.text, std::slice::from_ref(&r.range.clone()));
        d.links = attach::Links::default();
    }

    /// Put text back in a room's box, in front of what is there now (Undo, a message that could not be handed over).
    pub fn put_back(&mut self, chat: impl Into<BoxRef>, text: &str) {
        let draft = self.draft(chat);
        draft.text = if draft.text.trim().is_empty() { text.to_string() } else { format!("{text}\n\n{}", draft.text) };
    }

    /// A key of the box was pressed: the button it stands for is pressed when the box is drawn next (CHAT-522).
    pub fn press(&mut self, action: crate::keys::Action) {
        self.pending.extend(bar::Button::of_action(action));
    }

    /// Forget the drafts of an account that is gone: the person ended it (CHAT-575).
    pub fn forget_account(&mut self, account: &str) {
        self.drafts.retain(|c, _| c.chat.account != account);
    }

    /// The boxes of an account with text in them that is not only white space (CHAT-575).
    pub fn boxes_with_text(&self, account: &str) -> Vec<BoxRef> {
        self.drafts.iter().filter(|(b, d)| b.chat.account == account && !d.text.trim().is_empty()).map(|(b, _)| b.clone()).collect()
    }

    /// The same Matrix user signed in again under a new id: the drafts of the old id, thread boxes too, move to the new one (CHAT-575). What the new id's box
    /// already holds stays, the old text goes in front of it.
    pub fn rename_account(&mut self, old: &str, new: &str) {
        let moving: Vec<BoxRef> = self.drafts.keys().filter(|b| b.chat.account == old).cloned().collect();
        for from in moving {
            let Some(draft) = self.drafts.remove(&from) else { continue };
            let to = BoxRef { chat: ChatRef { account: new.into(), room: from.chat.room }, thread: from.thread };
            if self.drafts.get(&to).is_some_and(|d| !d.text.trim().is_empty()) {
                self.put_back(&to, &draft.text);
            } else {
                self.drafts.insert(to, draft);
            }
        }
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
        RoomSummary {
            id: "!a".into(),
            name: "A".into(),
            kind,
            topic: String::new(),
            children: vec![],
            unread: 0,
            mentions: 0,
            notify: Default::default(),
            favourite: false,
            encryption: Encryption::Encrypted,
            members: 3,
            last_activity: 0,
            last_message: String::new(),
            avatar: None,
        }
    }

    // spec: CHAT-502
    #[test]
    fn chat_502_the_box_is_off_with_a_reason_while_nothing_can_be_sent_and_a_draft_stays_per_room() {
        let (mut st, _script) = state_with("ada");
        // a room is on, a space is not, and neither is a room of an account without a connection
        assert_eq!(availability(&st.accounts[0], &room(RoomKind::Room)), Availability::On);
        assert_eq!(availability(&st.accounts[0], &room(RoomKind::Direct)), Availability::On);
        assert!(matches!(availability(&st.accounts[0], &room(RoomKind::Space)), Availability::Off(w) if w.contains("space")));
        st.accounts[0].problem = Some("no route to host".into());
        assert!(matches!(availability(&st.accounts[0], &room(RoomKind::Room)), Availability::Off(w) if w.contains("no route to host")));
        // a connection that is only down is no reason
        st.accounts[0].problem = None;
        st.accounts[0].info.sync = crate::chat::SyncState::Error("timeout".into());
        assert_eq!(availability(&st.accounts[0], &room(RoomKind::Room)), Availability::On);

        // a draft is kept per room, in memory, and goes with the message
        let (a, b) = (ChatRef { account: "m".into(), room: "!a".into() }, ChatRef { account: "m".into(), room: "!b".into() });
        let mut c = Composer::default();
        c.draft(&a).text = "to a".into();
        c.draft(&b).text = "to b".into();
        assert_eq!((c.text(&a), c.text(&b), c.text(&ChatRef { account: "m".into(), room: "!c".into() })), ("to a", "to b", ""));
        let sent = c.take(&a);
        assert_eq!(sent, Some(Taken { text: "to a".into(), message: Some(Outgoing { body: "to a".into(), html: None }), edit: None, reply: None }));
        assert_eq!((c.text(&a), c.text(&b)), ("", "to b"), "the sent draft is empty, the other stays");
        // a message that is empty or only white space is never sent, and its text stays as typed
        for blank in ["", "   ", "\n\t \n", "%%a note to myself%%"] {
            c.draft(&a).text = blank.into();
            assert_eq!(c.take(&a), None, "{blank:?}");
            assert_eq!(c.text(&a), blank);
        }
        assert_eq!(c.take(&ChatRef { account: "m".into(), room: "!none".into() }), None);
        // markup goes as HTML
        c.draft(&b).text = "**bold**".into();
        assert_eq!(c.take(&b), Some(Taken { text: "**bold**".into(), message: Some(Outgoing { body: "**bold**".into(), html: Some("<p><strong>bold</strong></p>".into()) }), edit: None, reply: None }));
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

    // spec: CHAT-514
    #[test]
    fn chat_514_the_box_is_off_while_the_encryption_state_is_unknown() {
        let (st, _script) = state_with("ada");
        let unknown = RoomSummary { encryption: Encryption::Unknown, ..room(RoomKind::Room) };
        assert!(matches!(availability(&st.accounts[0], &unknown), Availability::Off(w) if w.contains("whether the room is encrypted")));
        for known in [Encryption::Encrypted, Encryption::Plain] {
            assert_eq!(availability(&st.accounts[0], &RoomSummary { encryption: known, ..room(RoomKind::Room) }), Availability::On);
        }
        // the lines: a warning in a room that is not encrypted, "Encrypted" in one that is, none while it is not known
        assert!(encryption_line(Encryption::Plain).unwrap().starts_with("This room is not encrypted. The server and its administrators can read what you send."));
        assert_eq!(encryption_line(Encryption::Encrypted), Some("Encrypted"));
        assert_eq!(encryption_line(Encryption::Unknown), None);
        assert_eq!((server_of("!abc:example.org"), server_of("nonsense")), ("example.org", "its server"));
    }

    // spec: CHAT-515, CHAT-516
    #[test]
    fn chat_515_the_box_says_when_this_device_is_not_verified_and_when_the_switch_hides_the_message_from_unsigned_devices() {
        assert!(device_hints(TrustState::Verified, false).is_empty());
        for t in [TrustState::Unverified, TrustState::NeedsRecoveryKey] {
            assert_eq!(device_hints(t, false), ["This device is not verified: other people see a warning on your messages."]);
        }
        assert_eq!(device_hints(TrustState::Verified, true), ["Devices that are not cross-signed cannot read your messages."]);
        assert_eq!(device_hints(TrustState::Unverified, true).len(), 2);
    }

    // spec: CHAT-509
    #[test]
    fn chat_509_text_goes_back_into_the_box_in_front_of_what_was_typed_since() {
        let a = ChatRef { account: "m".into(), room: "!a".into() };
        let mut c = Composer::default();
        c.put_back(&a, "undone");
        assert_eq!(c.text(&a), "undone", "an empty box gets the text");
        c.put_back(&a, "first");
        assert_eq!(c.text(&a), "first\n\nundone", "a box with text keeps it, after the returned one");
        assert_eq!(Settings::default().undo_seconds, 5);
        assert_eq!(hold::MAX_SECONDS, 30);
    }

    // spec: CHAT-570, CHAT-505, #1480
    #[test]
    fn chat_570_a_comment_stays_out_of_every_kind_of_box_and_a_text_in_doubt_keeps_its_box_as_it_is() {
        let a = ChatRef { account: "m".into(), room: "!a".into() };
        let stray = "50 %% x\n%%SECRET%%";
        // the room's box and a thread's
        for b in [BoxRef::from(&a), BoxRef::thread(&a, "$t:x")] {
            let mut c = Composer::default();
            c.draft(&b).text = stray.into();
            let doubt = c.held_back(&b).unwrap_err();
            assert!(doubt.line.is_some() && !doubt.words().contains("SECRET"), "{doubt:?}");
            assert_eq!(c.take(&b), None, "nothing is taken");
            assert_eq!(c.text(&b), stray, "the text stays in the box");
            // closed (and a comment of the other kind): sent without them, the typed text kept for Undo
            let typed = "ok %%a%% <!-- SECRET --> done";
            c.draft(&b).text = typed.into();
            assert_eq!(c.held_back(&b), Ok(2));
            let taken = c.take(&b).expect("taken");
            let message = taken.message.expect("a message");
            for side in std::iter::once(message.body.as_str()).chain(message.html.as_deref()) {
                assert!(!side.contains("SECRET") && !side.contains("%%") && side.contains("ok") && side.contains("done"), "{side:?}");
            }
            assert_eq!(taken.text, typed, "Undo gives the comments back");
            assert_eq!(c.text(&b), "");
            // nothing in the box is nothing held back
            assert_eq!(c.held_back(&b), Ok(0));
        }
        // a box that answers a message
        let mut c = Composer::default();
        let of = reply::ReplyOf { event: "$e:x".into(), sender: "Ben".into(), preview: "hi".into() };
        c.begin_reply(&a, of.clone());
        c.draft(&a).text = stray.into();
        assert_eq!(c.take(&a), None);
        assert_eq!((c.text(&a), c.replying(&a)), (stray, Some(&of)), "the strip stays too");
        c.draft(&a).text = "<!-- SECRET --> yes".into();
        let taken = c.take(&a).expect("taken");
        assert_eq!((taken.message.unwrap().body.contains("SECRET"), taken.reply), (false, Some(of)));
        // a box that edits a message
        let mut c = Composer::default();
        let of = edit::EditOf { event: "$m:x".into(), original: "mine".into() };
        c.begin_edit(&a, of.clone());
        c.draft(&a).text = format!("mine {stray}");
        assert_eq!(c.take(&a), None);
        assert_eq!((c.text(&a), c.editing(&a)), (format!("mine {stray}").as_str(), Some(&of)), "the edit goes on");
        c.draft(&a).text = "mine %%SECRET%%".into();
        let taken = c.take(&a).expect("a comment added to the text is a change");
        assert_eq!((taken.message.unwrap().body, taken.edit), ("mine".to_string(), Some(of)));
    }
}
