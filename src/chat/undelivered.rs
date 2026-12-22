//! Chat messages that could not leave when the session ended (CHAT-565, SEC-102, #1477).
//!
//! A message the person sent (it was held, CHAT-509) and that the client did not confirm in its stored send queue (`ChatUpdate::Queued`)
//! before the program ended would be lost: the box is memory only (CHAT-502). So at the end of the program (`keep`, in `state/undelivered.rs`)
//! the messages that are held or handed over and not confirmed are written to **one plain file in Shale's data folder**
//! (`chat-undelivered.json`, owner decision of 2026-12-16: a plain file). It is readable by the user only (folder 0700, file 0600; on Windows the
//! counterpart of `fsutil`) and **readable on this computer** by anyone who can read the person's files or backups, also for a room that is
//! encrypted. Only sent messages are kept, never text merely typed in a box. The file goes as soon as no entry is left.
//!
//! * **The order at the end:** the file with every held message first, then the hand over, then each confirmation takes its message out,
//!   and the file is deleted when none is left. A message handed over and not confirmed is marked "may have been sent". The file is written at
//!   the same moments as ever: at "Send now" or the end, and on each change after that (a confirmation, a refusal, an account that is gone), or
//!   while a file of an earlier run is there.
//! * **Matching a confirmation.** `Queued` names only the room (the add-on sends each message from a task of its own, so their order in a
//!   room is not certain, and the protocol names no message; adding an id would change it for every add-on). It names the **connection** now (#1532): the number
//!   of the source that gave the command comes back on the notice, and the source tells a notice of an older connection (`ChatUpdate::Earlier`) from its own. A
//!   confirmation counts only for a message that was given to the very connection it comes from, and an entry leaves the file only after such a confirmation: an
//!   `Earlier` one confirms nothing, and when the number is not known (an add-on that does not return it, after a swap) the entry stays and is asked about at the
//!   next start. So a room's entries of the connection leave the file only when **every** one of them is confirmed (as many `Queued` as entries): with one message that is
//!   exact; with several the file may keep a message that was confirmed, and never drops one that was not. A refusal (`NotSent`, `NotSentIn`, `EditNotSent`) returns the
//!   message and so names it: it is matched by room and text, and kept as "not sent". A refusal of an earlier connection is matched by room and text with an entry
//!   that was **frozen** (given to an earlier connection) and with none other ([`Undelivered::refused_earlier`]).
//! * **At the next start** the messages are back in their boxes (a new message, an edit, a reply, a thread's box), with a notice that names
//!   the room, and are **never sent by themselves**. A message that came back **stays in the file with its first text** until a message is sent from
//!   its box (it leaves the file when that is handed over) or its box is empty at the end. The entries of an account that is not there stay, unplaced, and are shown (CHAT-575).
//! * **An account that drops out of the list** (the settings file was edited, damaged, rolled back or synced; CHAT-575, #1495) takes nothing with it. Its held messages
//!   and the ones it had not confirmed become entries that **wait**, unplaced, `withheld`, and are written **at once**, also when no file was there before (a plain
//!   send writes nothing). They are never handed over by the timer. A write that fails leaves them in memory, says so once, and is tried again at the end and when something
//!   changes. What is only typed in a box stays in memory for the run (CHAT-502), and moves with the Matrix user if they sign in again under a new id. The entry records the
//!   user ID (`user`) and the room's name (`room_name`) to be shown and matched: when the account is back under its own id (and the same user), or under a new id with exactly
//!   one listed account of the same user, the message goes to its box with a notice, and is never sent. **Only the person's own Remove, Sign out or Forget** deletes, after a
//!   question that counts what goes (`state/waiting.rs`, `waiting_ui.rs`); "Sign in again" does not.
//! * **A confirmation that never comes** (a source that was replaced) freezes the unconfirmed entries of its account: kept, out of the count.
//! * **Read back** the file is untrusted: a size limit, a version, a strict parse. A damaged file is set aside once
//!   ([`crate::fsutil::set_aside`]) and told; one that cannot be set aside, one that cannot be read and one of a newer Shale are **never written over**
//!   in this run. The writer keeps the newest messages that the reader accepts. Only the Shale that holds the instance lock uses the file.

#[cfg(test)]
mod tests;

use super::composer::hold::Held;
use super::composer::BoxRef;
use super::ChatRef;
use crate::vault_state::Versioned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// The name of the file in Shale's data folder.
pub const FILE_NAME: &str = "chat-undelivered.json";
/// The longest text of a field (an address) that is read back.
const MAX_FIELD_BYTES: usize = 4096;

/// Does this window keep messages in the file? A real window of the Shale that holds the lock of the single instance (a second Shale would restore the
/// same messages and overwrite the file).
pub fn keeps(real: bool, owner: bool) -> bool {
    real && owner
}

/// What became of a message that the client was given and gave back (#1541, EXT-325).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fate {
    /// The add-on refused it: it is certain that it was not sent.
    Refused,
    /// The add-on stopped before it answered: it may have been sent after all, so the entry keeps "may have been sent".
    Unanswered,
}

/// How an edit is kept.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditRef {
    pub event: String,
    pub original: String,
}

/// How a reply is kept.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplyRef {
    pub event: String,
    pub sender: String,
    pub preview: String,
}

/// Whose message it is and where, as far as the window knows it when the entry is made (CHAT-575).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Who {
    pub user: Option<String>,
    pub room_name: Option<String>,
}

/// One message that could not leave.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub account: String,
    pub room: String,
    /// the box was the one of this thread's panel (CHAT-536)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
    /// what was typed: it goes back to the box as it was
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edit: Option<EditRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply: Option<ReplyRef>,
    /// the room was encrypted when the message was typed (CHAT-514)
    #[serde(default)]
    pub encrypted: bool,
    /// handed to the client and not confirmed: it may have been sent after all
    #[serde(default)]
    pub may_have_been_sent: bool,
    /// the Matrix user ID of the account when the message was written: a new sign-in of the same user gets the message back under its new id (CHAT-575)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    /// the name of the room when the message was written, to show it while its account is not there (CHAT-575)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room_name: Option<String>,
    /// withheld because its account was not in the settings: the notice of its return says so (CHAT-575)
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub withheld: bool,
    /// the random ID Shale made for this message when it gave it to its source (EXT-414, #1545): the add-on's store knows it once it stored the message. Optional: a file
    /// without it is read as before, and an older Shale ignores it (the reader has no `deny_unknown_fields`, the version stays 1)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub send_id: Option<String>,
    /// what was handed over (a refusal names its message by it): for matching only, never kept
    #[serde(skip)]
    body: String,
    /// its account's source was replaced while the message was unconfirmed: no confirmation of the new source is about it, so it is kept and not counted
    #[serde(skip)]
    frozen: bool,
}

impl Entry {
    /// The entry of a held message; `may_have_been_sent` when the file is written before the hand over, or after it.
    pub fn from_held(held: &Held, may_have_been_sent: bool) -> Entry {
        Entry {
            account: held.chat.account.clone(),
            room: held.chat.room.clone(),
            thread: held.thread.clone(),
            text: held.text.clone(),
            edit: held.edit.as_ref().map(|e| EditRef { event: e.event.clone(), original: e.original.clone() }),
            reply: held.reply.as_ref().map(|r| ReplyRef { event: r.event.clone(), sender: r.sender.clone(), preview: r.preview.clone() }),
            encrypted: held.encrypted,
            may_have_been_sent,
            user: None,
            room_name: None,
            withheld: false,
            send_id: None,
            body: held.message.body.clone(),
            frozen: false,
        }
    }

    /// The entry with the user ID of its account and the name of its room, as far as they are known (CHAT-575).
    pub fn named(mut self, who: Who) -> Entry {
        self.user = who.user;
        self.room_name = who.room_name;
        self
    }

    /// Does a message that is sent now (`sent`) take this placed entry along, so that its text is not in the box any more (#1541)? The same box, and a sent edit takes only
    /// an entry that is an edit of the same event: the text of another message that an edit has parked comes back to the box when the edit is sent, and is not sent with it.
    /// A message that is no edit takes every placed entry of the box.
    pub fn went_with(&self, sent: &Entry) -> bool {
        self.boxref() == sent.boxref() && sent.edit.as_ref().is_none_or(|s| self.edit.as_ref().is_some_and(|e| e.event == s.event))
    }

    /// The box it came from.
    pub fn boxref(&self) -> BoxRef {
        BoxRef { chat: ChatRef { account: self.account.clone(), room: self.room.clone() }, thread: self.thread.clone() }
    }

    fn in_room(&self, account: &str, room: &str) -> bool {
        self.account == account && self.room == room
    }

    /// Is the entry well formed? (a file is untrusted: one bad entry makes the whole file damaged)
    fn valid(&self) -> bool {
        let short = |s: &str| !s.is_empty() && s.len() <= MAX_FIELD_BYTES;
        let opt = |s: &Option<String>| s.as_deref().is_none_or(|s| s.len() <= MAX_FIELD_BYTES);
        short(&self.account)
            && short(&self.room)
            && opt(&self.thread)
            && opt(&self.user)
            && opt(&self.room_name)
            && opt(&self.send_id)
            && !self.text.trim().is_empty()
            && self.text.len() <= crate::limits::MAX_CHAT_UNDELIVERED_BYTES
            && self.edit.as_ref().is_none_or(|e| e.event.len() <= MAX_FIELD_BYTES)
            && self.reply.as_ref().is_none_or(|r| r.event.len() <= MAX_FIELD_BYTES)
    }
}

#[derive(Serialize)]
struct DocOut<'a> {
    version: u64,
    entries: &'a [Entry],
}

/// What the file holds.
#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Doc {
    version: u64,
    entries: Vec<Entry>,
}

impl Versioned for Doc {
    const CURRENT: u64 = 1;
    const WHAT: &'static str = "kept chat messages";
    fn step(_json: &mut Map<String, Value>, from: u64) {
        match from {
            // 0 → 1: the first format
            0 => {}
            _ => unreachable!("no migration from version {from}"),
        }
    }
}

/// A message that is back in its box since this start.
pub struct Restored {
    /// tells it from the others while the list changes (a window acts on it, never on a place in the list)
    pub id: u64,
    pub entry: Entry,
    /// the window's clock when it went back into its box; none while its account is not there
    pub placed_at: Option<f64>,
    /// the notice that names the room was shown
    pub told: bool,
    /// The message may have been sent, its account is there, and its box held other text when it came back (#1541): it is **offered** above the box and never put in by itself.
    /// Only the person's "Put in the box" places it; a send or a clear of that box does not remove it.
    pub offered: bool,
}

/// What the start found in the file.
struct Loaded {
    entries: Vec<Entry>,
    /// what the person is told about the file
    notice: Option<String>,
    /// the file may be written (false: one of a newer Shale, one that cannot be read, a damaged one that could not be set aside)
    writable: bool,
    /// a file is still there
    on_disk: bool,
}

/// The state of the file of messages that could not leave (see the module).
pub struct Undelivered {
    /// the file; none in a window that keeps nothing (tests, screenshots, a second Shale)
    place: Option<PathBuf>,
    /// false: what is there is never written over or removed in this run (only clearing the chat data removes it)
    writable: bool,
    /// what the start found, until the window took it in
    loaded: Option<Vec<Entry>>,
    notice: Option<String>,
    /// handed over and not confirmed (and, at the end, refused ones, which are kept as not sent)
    pub(super) sent: Vec<Entry>,
    pub(super) restored: Vec<Restored>,
    /// the confirmations that came for a room whose entries are not all confirmed yet, by (account, room)
    confirmed: HashMap<(String, String), usize>,
    /// the file was written for this end: every change of `sent` is written again
    pub(super) ending: bool,
    /// `sent` or `restored` changed since the file was written
    pub(super) dirty: bool,
    /// the last `Restored::id` that was given
    next_id: u64,
    /// a file may be there (it was found at the start, or written)
    file_on_disk: bool,
}

impl Undelivered {
    /// A window that keeps nothing: no file.
    pub fn none() -> Undelivered {
        Undelivered { place: None, writable: true, loaded: None, notice: None, sent: vec![], restored: vec![], confirmed: HashMap::new(), ending: false, dirty: false, next_id: 0, file_on_disk: false }
    }

    /// The real window: the file in Shale's data folder.
    pub fn system() -> Undelivered {
        Undelivered::new(crate::userdirs::data_dir().unwrap_or_else(crate::userdirs::no_home_dir).join("shale").join(FILE_NAME))
    }

    /// A file at `place`; what an earlier run kept is read now (a small, bounded read).
    pub fn new(place: PathBuf) -> Undelivered {
        let loaded = load(&place);
        let mut u = Undelivered::none();
        u.place = Some(place);
        u.writable = loaded.writable;
        u.file_on_disk = loaded.on_disk;
        u.notice = loaded.notice;
        u.loaded = Some(loaded.entries);
        u
    }

    /// Does this window keep messages at all?
    pub fn is_kept(&self) -> bool {
        self.place.is_some()
    }

    /// What the file held (once), and what the person is to be told about the file.
    pub fn take_loaded(&mut self) -> (Option<Vec<Entry>>, Option<String>) {
        (self.loaded.take(), self.notice.take())
    }

    /// A held message was handed over to the client: it may be sent from now on, until the client confirms it. A message that came back at the start and
    /// is in this box has gone out with it (the text of the box is what was sent): it leaves the file now, not only at the end.
    pub fn handed(&mut self, held: &Held, who: Who, send_id: Option<String>) {
        let mut sent = Entry::from_held(held, true).named(who);
        sent.send_id = send_id;
        let before = self.restored.len();
        self.restored.retain(|r| !(r.placed_at.is_some() && r.entry.went_with(&sent)));
        self.dirty |= self.restored.len() < before;
        self.sent.push(sent);
    }

    /// A held message could not be handed over. After the file was written for the end it is kept as not sent; before, it is back in its box.
    pub fn not_handed(&mut self, held: &Held, who: Who) {
        if self.ending {
            self.sent.push(Entry::from_held(held, false).named(who));
            self.dirty = true;
        }
    }

    /// The client says that a message of this room is in its stored send queue. It does not say which: see the module.
    pub fn queued(&mut self, account: &str, room: &str) {
        if !self.sent.iter().any(|e| e.counts(account, room)) {
            return;
        }
        *self.confirmed.entry((account.to_string(), room.to_string())).or_default() += 1;
        self.settle_room(account, room);
    }

    /// The client could not take a message and gave its text back (`Fate::Refused`), or stopped before it answered (`Fate::Unanswered`, #1541). A refusal at the end stays in
    /// the file, as not sent; before the end the text is in its box: when a file is kept it stays there as a message that came back, until it is sent or the box is empty. An
    /// unanswered message **keeps "may have been sent"** and goes to the list of messages that came back, **unplaced and told**, whether a file is there or not (so the file is
    /// written at once, CHAT-575): the window puts its text into the box when the box is free and marks it, else offers it above the box (`ChatState::restore_undelivered`).
    /// Whether an entry was found.
    pub fn refused(&mut self, account: &str, room: &str, body: &str, fate: Fate) -> bool {
        let Some(i) = self.sent.iter().position(|e| e.counts(account, room) && e.body == body) else { return false };
        self.refuse_at(i, account, room, fate);
        true
    }

    /// The failure of a message that was given to an **earlier connection** of the account came late (#1532, `ChatUpdate::Earlier`): the entry of that message, which was frozen
    /// when its source was replaced or its connection ended, is treated as `refused` treats its own, and true is returned. With no such entry (the text is in its box or
    /// waits, CHAT-575) nothing changes, false is returned, and no entry of the new connection is touched, also when it has the same text.
    pub fn refused_earlier(&mut self, account: &str, room: &str, body: &str, fate: Fate) -> bool {
        let Some(i) = self.sent.iter().position(|e| e.in_room(account, room) && e.may_have_been_sent && e.frozen && e.body == body) else { return false };
        self.refuse_at(i, account, room, fate);
        true
    }

    /// The entry `i` was refused or not answered: see `refused`.
    fn refuse_at(&mut self, i: usize, account: &str, room: &str, fate: Fate) {
        match (self.ending, fate) {
            (true, Fate::Refused) => self.sent[i].may_have_been_sent = false,
            (_, Fate::Unanswered) => {
                let entry = self.sent.remove(i);
                self.keep_restored(entry, None, true);
            }
            (false, Fate::Refused) => {
                let mut entry = self.sent.remove(i);
                if self.file_on_disk {
                    entry.may_have_been_sent = false;
                    self.keep_restored(entry, Some(0.0), true);
                }
            }
        }
        self.dirty = true;
        self.settle_room(account, room);
    }

    /// Take the entries of a room out when every one that may have been sent is confirmed.
    fn settle_room(&mut self, account: &str, room: &str) {
        let key = (account.to_string(), room.to_string());
        let open = self.sent.iter().filter(|e| e.counts(account, room)).count();
        let done = self.confirmed.get(&key).copied().unwrap_or(0);
        if open > 0 && done >= open {
            self.sent.retain(|e| !e.counts(account, room));
            self.dirty = true;
        }
        if open == 0 || done >= open {
            self.confirmed.remove(&key);
        }
    }

    /// The source of an account was replaced: a message it did not confirm will never be confirmed by the new one. It stays in the file, out of the count,
    /// so that the confirmations of later messages release those (CHAT-565).
    pub fn source_replaced(&mut self, account: &str) -> Vec<String> {
        self.connection_over(account, 0)
    }

    /// The connection of an account is over (its source was replaced, or its add-on stopped, #1532): what was handed over and not confirmed was given to it, and no confirmation
    /// of the next one is about it. Those entries are frozen, except the newest `held` that may have been sent and are not frozen yet: the source still holds those commands
    /// and gives them to the next connection, whose confirmation releases them (in doubt the entry stays: with too few held it is frozen and kept).
    /// The IDs of the entries that were frozen now (EXT-414): the window asks the add-on about them.
    pub fn connection_over(&mut self, account: &str, held: usize) -> Vec<String> {
        let open: Vec<usize> = self.sent.iter().enumerate().filter(|(_, e)| e.account == account && e.may_have_been_sent && !e.frozen).map(|(i, _)| i).collect();
        let mut ids = Vec::new();
        for i in &open[..open.len().saturating_sub(held)] {
            self.sent[*i].frozen = true;
            ids.extend(self.sent[*i].send_id.clone());
        }
        self.confirmed.retain(|(a, _), _| a != account);
        ids
    }

    /// The IDs of the entries of an account that were handed over and are neither confirmed nor refused.
    pub fn unconfirmed_ids(&self, account: &str) -> Vec<String> {
        self.sent.iter().filter(|e| e.account == account && e.may_have_been_sent).filter_map(|e| e.send_id.clone()).collect()
    }

    /// The entry with this ID, handed over (`sent`) or come back and not placed yet (`restored`), as it is (EXT-414).
    pub fn with_id(&self, id: &str) -> Option<&Entry> {
        self.sent.iter().chain(self.restored.iter().map(|r| &r.entry)).find(|e| e.send_id.as_deref() == Some(id))
    }

    /// An entry that waits for the answer about its ID is out of the count (frozen) whatever it was, so that no bare confirmation counts for it (EXT-414).
    pub fn freeze_id(&mut self, id: &str) {
        if let Some(e) = self.sent.iter_mut().find(|e| e.send_id.as_deref() == Some(id)) {
            e.frozen = true;
        }
    }

    /// The add-on says the message with this ID is stored (or a notice with this ID confirms it): its entry leaves the file's list, exactly this one and no other of the same
    /// text (EXT-414). The entry, when it was there; the caller writes the file and only then tells the add-on to forget the ID.
    pub fn take_id(&mut self, id: &str) -> Option<Entry> {
        let entry = if let Some(i) = self.sent.iter().position(|e| e.send_id.as_deref() == Some(id)) {
            self.sent.remove(i)
        } else {
            let i = self.restored.iter().position(|r| r.entry.send_id.as_deref() == Some(id))?;
            self.restored.remove(i).entry
        };
        self.dirty = true;
        self.settle_room(&entry.account, &entry.room);
        Some(entry)
    }

    /// The message with this ID was refused (`Fate::Refused`) or is in doubt (`Fate::Unanswered`): as `refused` treats an entry it finds by room and text, but found by its ID
    /// and in any state (EXT-414). False when no entry of `sent` has the ID.
    pub fn refused_id(&mut self, id: &str, fate: Fate) -> bool {
        let Some(i) = self.sent.iter().position(|e| e.send_id.as_deref() == Some(id)) else { return false };
        let (account, room) = (self.sent[i].account.clone(), self.sent[i].room.clone());
        self.refuse_at(i, &account, &room, fate);
        true
    }

    /// A message that is back since this start, or that waits for its account (CHAT-565, CHAT-575).
    pub fn keep_restored(&mut self, entry: Entry, placed_at: Option<f64>, told: bool) {
        self.next_id += 1;
        self.restored.push(Restored { id: self.next_id, entry, placed_at, told, offered: false });
    }

    /// The account is not in the list of accounts any more, **without an act of the person** (the settings file was edited, damaged, rolled back or synced, a session that
    /// the server ended): nothing is deleted. Its messages that were handed over and not confirmed, and `held` (its held ones, oldest first), become entries that wait
    /// **unplaced** and are not sent by themselves: older first, what was handed over before what was held. What came back at the start keeps its place (the text
    /// is in its box, which stays in memory) and is told again when the account is back. How many entries were withheld (CHAT-575).
    pub fn account_gone(&mut self, account: &str, held: Vec<Entry>) -> usize {
        self.confirmed.retain(|(a, _), _| a != account);
        let (mine, rest): (Vec<Entry>, Vec<Entry>) = std::mem::take(&mut self.sent).into_iter().partition(|e| e.account == account);
        self.sent = rest;
        let withheld: Vec<Entry> = mine
            .into_iter()
            .chain(held)
            .map(|mut e| {
                e.withheld = true;
                e.frozen = false;
                e
            })
            .collect();
        let n = withheld.len();
        for e in withheld {
            // (a message that came back and was sent again from its box, with more text, is listed once: the newer form, as in `ChatState::undelivered_list`)
            self.restored.retain(|r| !(r.placed_at.is_some() && r.entry.boxref() == e.boxref() && e.text.contains(&r.entry.text)));
            self.keep_restored(e, None, false);
        }
        for r in self.restored.iter_mut().filter(|r| r.entry.account == account) {
            r.told = false;
        }
        self.dirty = true;
        n
    }

    /// How many messages wait because their account was not in the settings and the person was not told that they are back yet (they are written at once, CHAT-575).
    pub fn withheld(&self) -> usize {
        self.restored.iter().filter(|r| r.entry.withheld).count()
    }

    /// Does a file have to be looked after: it is there, the end wrote it, or a message is kept in memory that has no file (the write at a drop-out failed, and the
    /// notice of its return cleared `withheld`, so that flag cannot tell)? Writing an empty list with no file there removes nothing and creates nothing.
    pub fn needs_file(&self) -> bool {
        self.has_file() || !self.restored.is_empty()
    }

    /// The person deleted one waiting message (CHAT-575): exactly this one, by its id. The entry, when it was still there.
    pub fn delete_waiting(&mut self, id: u64) -> Option<Entry> {
        let i = self.restored.iter().position(|r| r.id == id)?;
        self.dirty = true;
        Some(self.restored.remove(i).entry)
    }

    /// The person removed, signed out or forgot the account: its messages go (CHAT-565).
    pub fn forget_account(&mut self, account: &str) {
        self.sent.retain(|e| e.account != account);
        self.restored.retain(|r| r.entry.account != account);
        self.confirmed.retain(|(a, _), _| a != account);
        self.dirty = true;
    }

    /// The copies of the file that were set aside because they were damaged (`<name>.broken-<date>`, exactly the names `fsutil::broken_name` makes, in the folder of
    /// the file; nothing else and no link): they hold readable messages too.
    pub fn aside_copies(&self) -> Vec<PathBuf> {
        let Some(place) = &self.place else { return vec![] };
        let (Some(dir), Some(name)) = (place.parent(), place.file_name().map(|n| n.to_string_lossy().into_owned())) else { return vec![] };
        let prefix = format!("{name}.broken-");
        let Ok(rd) = std::fs::read_dir(dir) else { return vec![] };
        let mut copies: Vec<PathBuf> = rd
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().strip_prefix(&prefix).is_some_and(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit() || c == '-')))
            .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
            .map(|e| e.path())
            .collect();
        copies.sort();
        copies
    }

    /// The chat data is cleared (the person removed the last account): the file goes, also one that is not written over otherwise, and the copies that were set aside.
    /// What could not be removed, in words with its path.
    pub fn clear_all(&mut self) -> Vec<String> {
        let Some(place) = self.place.clone() else { return vec![] };
        self.sent.clear();
        self.restored.clear();
        self.confirmed.clear();
        self.dirty = false;
        self.ending = false;
        let mut problems = vec![];
        match crate::kept_file::remove_file(&place) {
            Ok(()) => {
                self.file_on_disk = false;
                self.writable = true;
            }
            Err(why) => problems.push(format!("The file {} with chat messages that could not be sent could not be removed ({why}). Remove it yourself if you do not want it.", place.display())),
        }
        for copy in self.aside_copies() {
            if let Err(why) = crate::kept_file::remove_file(&copy) {
                problems.push(format!("The damaged copy {} of that file could not be removed ({why}).", copy.display()));
            }
        }
        problems
    }

    /// The path of the file.
    pub fn place(&self) -> Option<&Path> {
        self.place.as_deref()
    }

    /// Does a file have to be looked after at the end (it is there, or the end wrote it)?
    pub fn has_file(&self) -> bool {
        self.ending || self.file_on_disk
    }

    /// Write `list` as the file, whole and atomically; an empty list removes the file. A file that must not be written over (see `writable`) is left as it is.
    /// What does not fit the limits of the reader (the newest are kept) is told on stderr.
    pub fn write(&mut self, list: &[Entry]) -> Result<(), String> {
        let place = self.place.clone().ok_or("this window keeps no messages")?;
        if !self.writable {
            return Err("an earlier file of messages is there that is not written over".into());
        }
        if list.is_empty() {
            crate::kept_file::remove_file(&place)?;
            self.file_on_disk = false;
            self.dirty = false;
            return Ok(());
        }
        let (start, bytes) = fit(list)?;
        if start > 0 {
            eprintln!("shale: {start} chat message(s) did not fit in the file and are not kept (the newest are)");
        }
        crate::kept_file::write_private(&place, &bytes)?;
        self.file_on_disk = true;
        self.dirty = false;
        Ok(())
    }
}

impl Entry {
    /// Does a confirmation of this room count for this entry?
    fn counts(&self, account: &str, room: &str) -> bool {
        self.in_room(account, room) && self.may_have_been_sent && !self.frozen
    }
}

/// The messages that the reader accepts: the newest ones (the end of the list) of at most the allowed number and size. How many of the oldest were left out
/// and the serialized text.
fn fit(list: &[Entry]) -> Result<(usize, Vec<u8>), String> {
    let mut start = list.len().saturating_sub(crate::limits::MAX_CHAT_UNDELIVERED_ENTRIES);
    loop {
        let bytes = crate::vault_state::to_bytes(&DocOut { version: Doc::CURRENT, entries: &list[start..] });
        if bytes.len() <= crate::limits::MAX_CHAT_UNDELIVERED_BYTES {
            return Ok((start, bytes));
        }
        if start >= list.len() {
            return Err("nothing fits in the file".into());
        }
        start += 1;
    }
}

/// Read the file at the start: strictly, within the limit. A damaged file is set aside once and told; a file that is not to be written over says so.
fn load(path: &Path) -> Loaded {
    let nothing = |notice: Option<String>, writable: bool| Loaded { entries: vec![], notice, writable, on_disk: !writable };
    match crate::kept_file::read_bounded(path, crate::limits::MAX_CHAT_UNDELIVERED_BYTES as u64) {
        Ok(None) => nothing(None, true),
        Err(e) if e.kind() == std::io::ErrorKind::InvalidData => aside(path, "it is too big"),
        Err(e) => nothing(Some(format!("A message that was waiting to be sent when Shale closed could not be read ({e}). The file is left as it is.")), false),
        Ok(Some(bytes)) => match crate::vault_state::parse::<Doc>(&bytes) {
            Ok((doc, newer)) if doc.entries.len() <= crate::limits::MAX_CHAT_UNDELIVERED_ENTRIES && doc.entries.iter().all(Entry::valid) => Loaded {
                entries: doc.entries,
                notice: newer.then(|| "The messages that were waiting to be sent were written by a newer Shale. They are used as far as this version understands them, and the file is not changed.".to_string()),
                writable: !newer,
                on_disk: true,
            },
            Ok(_) => aside(path, "it holds a message that is not valid"),
            Err(why) => aside(path, &format!("it could not be read: {why}")),
        },
    }
}

/// Keep a damaged file beside itself and say so; one that cannot be set aside stays, and nothing may write over it in this run.
fn aside(path: &Path, why: &str) -> Loaded {
    match crate::fsutil::set_aside(path) {
        Ok(kept) => Loaded {
            entries: vec![],
            notice: Some(format!("A message that was waiting to be sent when Shale closed could not be restored ({why}). The file was kept as {}.", kept.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned()))),
            writable: true,
            on_disk: false,
        },
        Err(e) => Loaded {
            entries: vec![],
            notice: Some(format!("A message that was waiting to be sent when Shale closed could not be restored ({why}), and the file could not be set aside ({e}). It is left as it is.")),
            writable: false,
            on_disk: true,
        },
    }
}
