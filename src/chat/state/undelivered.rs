//! What the chat state does with the file of messages that could not leave (CHAT-565, SEC-102, #1477): see [`super::super::undelivered`].

use super::*;
use crate::chat::composer::edit::EditOf;
use crate::chat::composer::reply::ReplyOf;
use crate::chat::undelivered::{Entry, Restored, Undelivered};

/// How long the notice that names the room waits for the room list of its account, in seconds of the window's clock.
const NOTICE_WAIT: f64 = 20.0;

impl ChatState {
    /// Keep messages across the end of the program: the file of this window (the real window's is in the data folder; a test gives its own).
    #[cfg(test)]
    pub fn with_undelivered(mut self, undelivered: Undelivered) -> ChatState {
        self.undelivered = undelivered;
        self
    }

    /// What the file holds now: the messages that came back at the start and stay (their account is not there, or the box is not empty and no message was
    /// sent from it since), the ones handed over and not confirmed, and, when `with_hold`, the held ones (the file is written before they are handed over).
    /// The rule that an empty box lets a restored message go is for the end (`at_end`); during the run a restored message stays until a message is sent from
    /// its box, so a change of another room or a box just cleared loses nothing if the program dies now.
    /// A message that is both (a restored one that was sent again from its box) is listed once, in its newer form.
    fn undelivered_list(&self, with_hold: bool, at_end: bool) -> Vec<Entry> {
        let mut newer: Vec<Entry> = self.undelivered.sent.clone();
        if with_hold {
            newer.extend(self.hold.iter().map(|h| Entry::from_held(h, true)));
        }
        let mut list: Vec<Entry> = self
            .undelivered
            .restored
            .iter()
            .filter(|r| {
                let again = newer.iter().any(|e| e.boxref() == r.entry.boxref() && e.text.contains(&r.entry.text));
                !again && (!at_end || r.placed_at.is_none() || !self.composer.text(r.entry.boxref()).trim().is_empty())
            })
            .map(|r| r.entry.clone())
            .collect();
        list.extend(newer);
        list
    }

    /// Write the file of the end, **before** the held messages are handed over: every held message and every one handed over and not confirmed, each marked
    /// "may have been sent" (a forced end can come at any moment). With no key nothing is written in plain: the messages are tried as before, and stderr says
    /// that they could not be kept (never their text). Writes once, small, and waits for nothing.
    pub fn keep_undelivered(&mut self) {
        if !self.undelivered.is_kept() {
            return;
        }
        self.restore_undelivered();
        let list = self.undelivered_list(true, true);
        if list.is_empty() && !self.undelivered.has_file() {
            return;
        }
        self.undelivered.ending = true;
        if let Err(why) = self.undelivered.write(&list) {
            if !list.is_empty() {
                eprintln!("shale: {} chat message(s) could not be kept for the next start ({why}); they are tried as before", list.len());
            }
        }
    }

    /// The change of what is kept (a confirmation, a refusal, an account that is gone) goes to the file, when the end wrote it or a file is there.
    pub(super) fn flush_undelivered(&mut self) {
        if !self.undelivered.dirty || !self.undelivered.is_kept() || !self.undelivered.has_file() || self.undelivered.blocked() {
            return;
        }
        let list = self.undelivered_list(false, false);
        if let Err(why) = self.undelivered.write(&list) {
            eprintln!("shale: the file of chat messages could not be changed ({why})");
            self.undelivered.dirty = false;
        }
    }

    /// The last step of the end: the file as it stands (what the client did not confirm, what is still in its box from the last start); gone when nothing is left.
    pub fn finish_undelivered(&mut self) {
        if !self.undelivered.is_kept() {
            return;
        }
        self.restore_undelivered();
        if !self.undelivered.has_file() || self.undelivered.blocked() {
            return;
        }
        let list = self.undelivered_list(false, true);
        if let Err(why) = self.undelivered.write(&list) {
            if !list.is_empty() {
                eprintln!("shale: {} chat message(s) could not be kept for the next start ({why})", list.len());
            }
        }
    }

    /// A message was held: the key of the file is asked for now, on a worker thread (CHAT-565).
    pub(super) fn note_held(&mut self) {
        self.undelivered.want_key();
    }

    /// Take in the key and the file of the last run, put the messages back into their boxes and say so (CHAT-565). Never sends one.
    pub(super) fn restore_undelivered(&mut self) {
        self.undelivered.pump();
        match self.undelivered.take_loaded() {
            Some(Ok(list)) => self.undelivered.restored.extend(list.into_iter().map(|entry| Restored { entry, placed_at: None, told: false })),
            Some(Err(why)) => self.messages.push(format!("A message that was waiting to be sent when Shale closed could not be restored: {why}")),
            None => {}
        }
        if self.undelivered.take_waiting_notice() {
            self.messages.push("A message that did not leave when Shale closed is still kept, but the system keyring gave no key to read it. Shale asks again when you send a message.".into());
        }
        let clock = self.clock;
        let mut list = std::mem::take(&mut self.undelivered.restored);
        for r in &mut list {
            // (an account that is not there stays in the file, unplaced and with no notice: its settings may not have been read)
            let Some(account) = self.accounts.iter().find(|a| a.entry.id == r.entry.account) else { continue };
            if r.placed_at.is_none() {
                place_back(&mut self.composer, &r.entry);
                r.placed_at = Some(clock);
            }
            if !r.told {
                if let Some(text) = notice(account, &r.entry, r.placed_at.is_some_and(|at| clock >= at + NOTICE_WAIT)) {
                    self.messages.push(text);
                    r.told = true;
                }
            }
        }
        self.undelivered.restored.extend(list);
        self.flush_undelivered();
    }
}

/// The message goes back to the box it came from: a new message, an edit, a reply, a thread's box. It stays a draft.
fn place_back(composer: &mut crate::chat::composer::Composer, e: &Entry) {
    let b = e.boxref();
    match (&e.edit, &e.reply) {
        (Some(of), _) => composer.put_back_edit(&b, EditOf { event: of.event.clone(), original: of.original.clone() }, &e.text),
        (None, Some(of)) => composer.put_back_reply(&b, ReplyOf { event: of.event.clone(), sender: of.sender.clone(), preview: of.preview.clone() }, &e.text),
        (None, None) => composer.put_back(&b, &e.text),
    }
}

/// The notice of a message that is back in its box: it names the room, says whether it may have been sent, and that files are not kept. `None` while the
/// room's name cannot be known yet (its account's room list has not come) and `waited` is not set.
fn notice(a: &AccountRt, e: &Entry, waited: bool) -> Option<String> {
    let room = a.rooms.get(&e.room);
    let name = match room {
        Some(r) => r.name.clone(),
        None if a.rooms.loaded || a.problem.is_some() || !a.has_source() || waited => format!("a room of {}", a.entry.user_id),
        None => return None,
    };
    let mut text = format!("{}: Your message to {name} did not leave before Shale closed. It is back in the box of that room and was not sent again.", a.entry.user_id);
    if e.may_have_been_sent {
        text.push_str(" It may have been sent after all: look in the room first, and send it only if it is not there.");
    }
    if room.is_some_and(|r| e.encrypted && r.encryption == Encryption::Plain) {
        text.push_str(" The room is not encrypted any more: read the line above the box before you send it.");
    }
    text.push_str(" If you added files to it, add them again: they are not kept.");
    Some(text)
}
