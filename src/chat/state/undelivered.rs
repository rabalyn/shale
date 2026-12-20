//! What the chat state does with the file of messages that could not leave (CHAT-565, SEC-102, #1477): see [`super::super::undelivered`].

use super::*;
use crate::chat::composer::edit::EditOf;
use crate::chat::composer::reply::ReplyOf;
use crate::chat::composer::BoxRef;
use crate::chat::undelivered::Entry;
#[cfg(test)]
use crate::chat::undelivered::Undelivered;

/// The sentence that says a message may have been sent after all and what to do (the notice of the start, and the words of a request that the add-on did not answer, #1541).
pub(super) const MAY_HAVE_BEEN_SENT: &str = "It may have been sent after all: look in the room first, and send it only if it is not there.";

/// How long the notice that names the room waits for the room list of its account, in seconds of the window's clock.
pub(super) const NOTICE_WAIT: f64 = 20.0;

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
    /// its box, so a change of another room or a box just cleared loses nothing if the program dies now. **Except** a message that may have been sent (#1541): its mark ends
    /// when the person clears the text (`end_marks`).
    /// A message that is both (a restored one that was sent again from its box) is listed once, in its newer form.
    pub(super) fn undelivered_list(&self, with_hold: bool, at_end: bool) -> Vec<Entry> {
        let mut newer: Vec<Entry> = self.undelivered.sent.clone();
        if with_hold {
            newer.extend(self.hold.iter().map(|h| Entry::from_held(h, true).named(self.who(&h.chat))));
        }
        let mut list: Vec<Entry> = self
            .undelivered
            .restored
            .iter()
            .filter(|r| {
                // (only a message that is placed in its box went out with the box; one that is offered, or waits for its account, was never in it: it stays, #1541)
                let again = r.placed_at.is_some() && newer.iter().any(|e| r.entry.went_with(e) && e.text.contains(&r.entry.text));
                !again && (!at_end || r.placed_at.is_none() || !self.composer.text(r.entry.boxref()).trim().is_empty())
            })
            .map(|r| r.entry.clone())
            .collect();
        list.extend(newer);
        list
    }

    /// Write the file of the end, **before** the held messages are handed over: every held message and every one handed over and not confirmed, each marked
    /// "may have been sent" (a forced end can come at any moment). A write that fails is told on stderr (never the text); the messages are handed over all the same. Writes once, small, and waits for nothing.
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

    /// The change of what is kept (a confirmation, a refusal, an account that dropped out, a deleted message) goes to the file, when the end wrote it, a file is there or a
    /// message waits that has none yet (CHAT-575). A write that failed is told once and tried again when something changes and at the end, never every frame.
    pub(super) fn flush_undelivered(&mut self) {
        if let Err(why) = self.try_flush() {
            self.write_failed(&why);
        }
    }

    /// Write the file when it has to be: whether it was written.
    pub(super) fn try_flush(&mut self) -> Result<bool, String> {
        if !self.undelivered.dirty || !self.undelivered.is_kept() || !self.undelivered.needs_file() {
            return Ok(false);
        }
        let list = self.undelivered_list(false, false);
        self.undelivered.write(&list)?;
        self.waiting.write_told = false;
        Ok(true)
    }

    /// A write of the file failed: the messages stay in memory, and the person is told **once** that they are kept only until Shale is closed (CHAT-575). The change is
    /// not written, so it is not treated as written: the next change and the end try again.
    pub(super) fn write_failed(&mut self, why: &str) {
        eprintln!("shale: the file of chat messages could not be changed ({why})");
        self.undelivered.dirty = false;
        let n = self.undelivered.withheld();
        if n > 0 && !std::mem::replace(&mut self.waiting.write_told, true) {
            self.messages.push(format!("{n} {} that could not be sent {} kept only until Shale is closed: the file could not be written ({why}).", if n == 1 { "message" } else { "messages" }, if n == 1 { "is" } else { "are" }));
        }
    }

    /// The last step of the end: the file as it stands (what the client did not confirm, what is still in its box from the last start); gone when nothing is left.
    pub fn finish_undelivered(&mut self) {
        if !self.undelivered.is_kept() {
            return;
        }
        self.restore_undelivered();
        if !self.undelivered.needs_file() {
            return;
        }
        let list = self.undelivered_list(false, true);
        if let Err(why) = self.undelivered.write(&list) {
            if !list.is_empty() {
                eprintln!("shale: {} chat message(s) could not be kept for the next start ({why})", list.len());
            }
        }
    }

    /// What the start read goes into the list of restored messages (before anything is changed or written).
    pub(super) fn take_loaded_in(&mut self) {
        let (loaded, problem) = self.undelivered.take_loaded();
        if let Some(list) = loaded {
            for entry in list {
                self.undelivered.keep_restored(entry, None, false);
            }
        }
        self.messages.extend(problem);
    }

    /// The person removed an account, or signed out of it, or forgot it locally, and the client did it (or it had none): this is the one place that deletes
    /// what could not be sent (CHAT-565, CHAT-575). In memory its held messages, its boxes and its files go, in a window without a file too; from the file its entries.
    /// `last`: no account is listed any more, so the chat data is cleared (the file goes with the copies that were set aside) **when no entry of another account is left**: an
    /// account that only dropped out of the settings keeps its messages, and then only this account's entries go. A file that stays (one of a newer Shale, one that cannot be
    /// read or written, a damaged copy) is said in the window with its path.
    pub fn account_removed(&mut self, account: &str, last: bool) {
        self.hold.take_account(account);
        self.composer.forget_account(account);
        self.files.forget_account(account);
        self.waiting.forget(account);
        self.unconfirmed.forget_account(account);
        if !self.undelivered.is_kept() {
            self.undelivered.forget_account(account);
            return;
        }
        // (what was read at the start and not taken in yet is part of the file: it is taken in first, or the write would drop the others)
        self.take_loaded_in();
        let Some(place) = self.undelivered.place().map(|p| p.display().to_string()) else { return };
        self.undelivered.forget_account(account);
        if last && self.undelivered_list(true, false).is_empty() {
            let problems = self.undelivered.clear_all();
            self.messages.extend(problems);
            return;
        }
        if self.undelivered.needs_file() {
            let list = self.undelivered_list(false, false);
            if let Err(why) = self.undelivered.write(&list) {
                self.messages.push(format!("The messages of the removed account that could not be sent are still in the file {place} ({why}). Remove the file yourself if you do not want them."));
            }
        }
        let copies = self.undelivered.aside_copies();
        if !copies.is_empty() {
            let names: Vec<String> = copies.iter().map(|c| c.display().to_string()).collect();
            self.messages.push(format!("Damaged copies of the file with chat messages that could not be sent are kept: {}. They can hold messages of this account; remove them yourself if you do not want them.", names.join(", ")));
        }
    }

    /// Take in the file of the last run, put the messages back into their boxes and say so (CHAT-565, CHAT-575). Never sends one. A message goes to the box of the account it
    /// belongs to: the same id (and the same user, when the file records one), or, when that id is not listed, the one listed account of the same Matrix user (the person
    /// signed in again, CHAT-575). A message that has no such account waits, unplaced.
    pub(super) fn restore_undelivered(&mut self) {
        self.take_loaded_in();
        self.register_restored_waits();
        self.end_marks();
        let clock = self.clock;
        let mut list = std::mem::take(&mut self.undelivered.restored);
        let mut changed = false;
        for r in &mut list {
            // (an entry that waits for the add-on's answer about its ID is neither placed nor told: it may be stored, and then it is gone, EXT-328)
            if r.entry.send_id.as_deref().is_some_and(|id| self.unconfirmed.waits(id)) {
                continue;
            }
            let Some(i) = self.home_of(&r.entry) else { continue };
            let a = &self.accounts[i];
            if r.entry.account != a.entry.id {
                self.composer.rename_account(&r.entry.account, &a.entry.id);
                self.waiting.forget_gone(&r.entry.account);
                r.entry.account = a.entry.id.clone();
                changed = true;
            }
            // (a message that may have been sent goes in only when its box is free, and never again by itself once it was offered, #1541)
            if r.placed_at.is_none() && !r.offered {
                if r.entry.may_have_been_sent && !self.composer.is_free(&r.entry.boxref()) {
                    r.offered = true;
                } else {
                    place_back(&mut self.composer, &r.entry);
                    r.placed_at = Some(clock);
                }
            }
            changed |= name_entry(&mut r.entry, a);
            if !r.told {
                if let Some(text) = notice(a, &r.entry, r.offered, r.placed_at.is_some_and(|at| clock >= at + NOTICE_WAIT)) {
                    self.messages.push(text);
                    r.told = true;
                    changed |= std::mem::take(&mut r.entry.withheld);
                }
            }
        }
        self.undelivered.restored.extend(list);
        self.undelivered.dirty |= changed;
        self.announce_waiting();
        self.flush_undelivered();
    }
}

impl ChatState {
    /// The held messages as entries (the rule `Entry::went_with` is on entries).
    fn held_entries(&self) -> Vec<Entry> {
        self.hold.iter().map(|h| Entry::from_held(h, true)).collect()
    }

    /// The mark of a message that may have been sent (#1541): it ends when the person has sent or cleared the text. An entry that came back and may have been sent goes when its box
    /// holds no text (an edit's parked text counts as held) and nothing of the box is in the hold (the undo window does not end it), from the file too. An entry that is only
    /// offered is not touched. Text typed afterwards has no mark.
    pub(super) fn end_marks(&mut self) {
        let held = self.held_entries();
        let composer = &self.composer;
        let before = self.undelivered.restored.len();
        self.undelivered.restored.retain(|r| !(r.placed_at.is_some() && r.entry.may_have_been_sent && !composer.holds_text(&r.entry.boxref()) && !held.iter().any(|h| r.entry.went_with(h))));
        self.undelivered.dirty |= self.undelivered.restored.len() < before;
    }

    /// Whether the box shows that its text may have been sent already (#1541): an entry that may have been sent is placed in it and the box still shows text (not while an
    /// edit has parked it: the strip would speak of the text of the edit).
    pub fn doubt_mark(&self, b: &BoxRef) -> bool {
        // (while an edit is under way the box shows the edit's text: only an entry that is that very edit is marked)
        // (and not an entry that a message of the box that is held takes along: new text typed in the undo window is not the text that may have been sent; Undo brings both back)
        let editing = self.composer.editing(b.clone()).map(|e| e.event.as_str());
        let held = self.held_entries();
        self.composer.shows_text(b)
            && self
                .undelivered
                .restored
                .iter()
                .any(|r| r.placed_at.is_some() && r.entry.may_have_been_sent && r.entry.boxref() == *b && (editing.is_none() || editing == r.entry.edit.as_ref().map(|e| e.event.as_str())) && !held.iter().any(|h| r.entry.went_with(h)))
    }

    /// The messages offered above this box (#1541): the id and the text of each, in the order they came back.
    pub fn offered_in(&self, b: &BoxRef) -> Vec<(u64, String)> {
        self.undelivered.restored.iter().filter(|r| r.offered && r.placed_at.is_none() && r.entry.boxref() == *b).map(|r| (r.id, r.entry.text.clone())).collect()
    }

    /// Whether "Put in the box" may be used for an offered message now: it must not change what the message is (`Composer::can_take`). One rule for the button and the act.
    pub fn can_put_offered(&self, id: u64) -> bool {
        self.undelivered.restored.iter().find(|r| r.id == id && r.offered && r.placed_at.is_none()).is_some_and(|r| self.composer.can_take(&r.entry.boxref(), &r.entry))
    }

    /// The person chose "Put in the box" for an offered message (#1541): it goes in front of what is typed (their own act), and is marked like any message that may have been sent.
    pub fn put_offered_in_box(&mut self, id: u64) {
        let clock = self.clock;
        if !self.can_put_offered(id) {
            return;
        }
        let Some(r) = self.undelivered.restored.iter_mut().find(|r| r.id == id && r.offered && r.placed_at.is_none()) else { return };
        place_back(&mut self.composer, &r.entry);
        r.placed_at = Some(clock);
        r.offered = false;
        self.undelivered.dirty = true;
        self.flush_undelivered();
    }
}

/// An entry that does not know its user or its room's name learns them from its account (CHAT-575). True when it changed.
fn name_entry(e: &mut Entry, a: &AccountRt) -> bool {
    let mut changed = false;
    if e.user.is_none() && !a.entry.user_id.is_empty() {
        e.user = Some(a.entry.user_id.clone());
        changed = true;
    }
    if e.room_name.is_none() {
        e.room_name = a.rooms.get(&e.room).map(|r| r.name.clone());
        changed |= e.room_name.is_some();
    }
    changed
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
fn notice(a: &AccountRt, e: &Entry, offered: bool, waited: bool) -> Option<String> {
    let room = a.rooms.get(&e.room);
    let name = match room {
        Some(r) => r.name.clone(),
        None if a.rooms.loaded || a.problem.is_some() || !a.has_source() || waited => format!("a room of {}", a.entry.user_id),
        None => return None,
    };
    let why = if e.withheld { "was not sent because the account was not in the settings." } else { "did not leave before Shale closed." };
    let back = if offered { "Its text was not put in the box, because something else was in it: it is offered above the box and was not sent again." } else { "It is back in the box of that room and was not sent again." };
    let mut text = format!("{}: Your message to {name} {why} {back}", a.entry.user_id);
    if e.may_have_been_sent {
        text.push(' ');
        text.push_str(MAY_HAVE_BEEN_SENT);
    }
    if room.is_some_and(|r| e.encrypted && r.encryption == Encryption::Plain) {
        text.push_str(" The room is not encrypted any more: read the line above the box before you send it.");
    }
    text.push_str(" If you added files to it, add them again: they are not kept.");
    Some(text)
}
