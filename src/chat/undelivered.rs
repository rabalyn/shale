//! Chat messages that could not leave when the session ended (CHAT-565, SEC-102, #1477).
//!
//! A message the person sent (it was held, CHAT-509) and that the client did not confirm in its stored send queue (`ChatUpdate::Queued`)
//! before the program ended would be lost: the box is memory only (CHAT-502). So at the end of the program (`keep`, in `state/undelivered.rs`)
//! the messages that are held or handed over and not confirmed are written to **one file in Shale's data folder**, encrypted with AES-256-GCM
//! ([`crypt`]) under a key of 32 random bytes that the system keyring holds under a name of its own. The plain text is never on disk. Only
//! sent messages are kept, never text merely typed in a box.
//!
//! * **The key is there before it is needed.** The keyring may block or ask for a password, so it is asked on a worker thread when the
//!   first message is held, never on the window's thread and never at the end. Why then and not when the chat connects: nothing is made in the
//!   keyring for a person who never sends, a prompt does not come at the start, and the 5 seconds of the hold and all the time until the end
//!   are the key's. With no key at the end nothing is written in plain: the messages are tried as before and stderr says so (without text).
//! * **The order at the end:** the file with every held message first, then the hand over, then each confirmation takes its message out,
//!   and the file is deleted when none is left. A message handed over and not confirmed is marked "may have been sent".
//! * **Matching a confirmation.** `Queued` names only the room (the add-on sends each message from a task of its own, so their order in a
//!   room is not certain, and the protocol to the add-on carries no id; adding one would change it for every add-on). So a room's entries leave the
//!   file only when **every** entry of the room is confirmed (as many `Queued` as entries): with one message that is exact; with several the
//!   file may keep a message that was confirmed, and never drops one that was not. A refusal (`NotSent`, `NotSentIn`, `EditNotSent`) returns the
//!   message and so names it: it is matched by room and text, and kept as "not sent".
//! * **At the next start** the messages are back in their boxes (a new message, an edit, a reply, a thread's box), with a notice that names
//!   the room, and are **never sent by themselves**. The file stays until the end of that run, where it is written again with what is still
//!   in its box unchanged, so a crash right after the start loses nothing and a restart puts no text in twice.
//! * **Read back** the file is untrusted: a size limit, a strict parse, and a wrong key, a changed byte, a cut file or a lost key is a notice
//!   and the file is set aside once ([`crate::fsutil::set_aside`]); nothing is retried.

mod crypt;
#[cfg(test)]
mod tests;

use super::composer::hold::Held;
use super::composer::BoxRef;
use super::ChatRef;
use crate::secret::Secret;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::Arc;
use zeroize::Zeroizing;

/// The name of the file in Shale's data folder.
pub const FILE_NAME: &str = "chat-undelivered.bin";
/// The longest text of a field (an address) that is read back.
const MAX_FIELD_BYTES: usize = 4096;

/// Where the key lives: the system's keyring, or in a test a made-up store. Every call may block: they run on a worker thread.
pub trait Keys: Send + Sync {
    /// The key that is kept, if there is one.
    fn find(&self) -> Option<Secret>;
    /// Make a key and keep it. `None` when the keyring takes none.
    fn make(&self) -> Option<Secret>;
    /// Remove the key (the chat data is cleared).
    fn forget(&self);
}

/// The system's keyring ([`crate::secrets`]).
pub struct SystemKeys;

impl Keys for SystemKeys {
    fn find(&self) -> Option<Secret> {
        crate::secrets::chat_undelivered_key()
    }
    fn make(&self) -> Option<Secret> {
        let key = crypt::new_key().ok()?;
        crate::secrets::set_chat_undelivered_key(&key).then(|| Secret::new(&key))
    }
    fn forget(&self) {
        crate::secrets::clear_chat_undelivered_key();
    }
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
    /// what was handed over (a refusal names its message by it): for matching only, never kept
    #[serde(skip)]
    body: String,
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
            body: held.message.body.clone(),
        }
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
            && !self.text.trim().is_empty()
            && self.text.len() <= crate::limits::MAX_CHAT_UNDELIVERED_BYTES
            && self.edit.as_ref().is_none_or(|e| e.event.len() <= MAX_FIELD_BYTES)
            && self.reply.as_ref().is_none_or(|r| r.event.len() <= MAX_FIELD_BYTES)
    }
}

#[derive(Serialize)]
struct DocOut<'a> {
    entries: &'a [Entry],
}

#[derive(Deserialize)]
struct DocIn {
    entries: Vec<Entry>,
}

/// What the worker found at the start.
struct Loaded {
    entries: Result<Vec<Entry>, String>,
    key: Option<Secret>,
}

/// A message that is back in its box since this start.
pub struct Restored {
    pub entry: Entry,
    /// the window's clock when it went back into its box; none while its account is not there yet
    pub placed_at: Option<f64>,
    /// the notice that names the room was shown
    pub told: bool,
}

enum KeyState {
    NotAsked,
    Asking(Receiver<Result<Option<Secret>, String>>),
    Ready(Secret),
    /// the keyring gave none (or the worker failed): not asked again in this run
    Unavailable,
}

/// The state of the file of messages that could not leave (see the module).
pub struct Undelivered {
    /// the file; none in a window that keeps nothing (tests, screenshots)
    place: Option<PathBuf>,
    keys: Arc<dyn Keys>,
    key: KeyState,
    /// a message was held: the key is wanted
    wanted: bool,
    loading: Option<Receiver<Result<Loaded, String>>>,
    loaded: Option<Result<Vec<Entry>, String>>,
    /// handed over and not confirmed (and, at the end, refused ones, which are kept as not sent)
    pub(super) sent: Vec<Entry>,
    pub(super) restored: Vec<Restored>,
    /// the confirmations that came for a room whose entries are not all confirmed yet, by (account, room)
    confirmed: HashMap<(String, String), usize>,
    /// the file was written for this end: every change of `sent` is written again
    pub(super) ending: bool,
    /// `sent` or `restored` changed since the file was written
    pub(super) dirty: bool,
    /// the settings' accounts were given to the chat once: an entry of an account that is not among them is of a removed one
    pub(super) synced: bool,
    /// a file may be there (it was found at the start, or written)
    file_on_disk: bool,
}

impl Undelivered {
    fn blank(place: Option<PathBuf>, keys: Arc<dyn Keys>) -> Undelivered {
        Undelivered { place, keys, key: KeyState::NotAsked, wanted: false, loading: None, loaded: None, sent: vec![], restored: vec![], confirmed: HashMap::new(), ending: false, dirty: false, synced: false, file_on_disk: false }
    }

    /// A window that keeps nothing: no file, the keyring is never asked.
    pub fn none() -> Undelivered {
        Undelivered::blank(None, Arc::new(SystemKeys))
    }

    /// The real window: the file in Shale's data folder, the system's keyring.
    pub fn system() -> Undelivered {
        let place = crate::userdirs::data_dir().unwrap_or_else(crate::userdirs::no_home_dir).join("shale").join(FILE_NAME);
        Undelivered::new(place, Arc::new(SystemKeys))
    }

    /// A file at `place` and a key store. A file that is there is read on a worker thread (the keyring may block).
    pub fn new(place: PathBuf, keys: Arc<dyn Keys>) -> Undelivered {
        let mut u = Undelivered::blank(Some(place.clone()), keys.clone());
        if place.try_exists().unwrap_or(true) {
            u.file_on_disk = true;
            u.loading = Some(crate::jobs::spawn(move || load(&place, &*keys), crate::jobs::wake_window));
        }
        u
    }

    /// Does this window keep messages at all?
    pub fn is_kept(&self) -> bool {
        self.place.is_some()
    }

    /// A message is held: the key must be there before the end needs it. Asked once, on a worker thread.
    pub fn want_key(&mut self) {
        self.wanted = true;
        self.ask_key();
    }

    fn ask_key(&mut self) {
        if self.place.is_none() || !self.wanted || self.loading.is_some() || !matches!(self.key, KeyState::NotAsked) {
            return;
        }
        let keys = self.keys.clone();
        self.key = KeyState::Asking(crate::jobs::spawn(move || keys.find().or_else(|| keys.make()), crate::jobs::wake_window));
    }

    /// Take in what the workers have done (the key, the file read at the start), without waiting.
    pub fn pump(&mut self) {
        self.pump_with(false);
    }

    /// Tests: take in what the workers do, waiting for them.
    #[cfg(test)]
    pub fn settle(&mut self) {
        self.pump_with(true);
    }

    fn pump_with(&mut self, wait: bool) {
        let outcome = match &self.loading {
            None => None,
            Some(rx) => match if wait { rx.recv().map_err(|_| TryRecvError::Disconnected) } else { rx.try_recv() } {
                Ok(done) => Some(done),
                Err(TryRecvError::Empty) => None,
                // (a worker that is gone without an answer is a lost file as well)
                Err(TryRecvError::Disconnected) => Some(Err("the program that reads it stopped".to_string())),
            },
        };
        if let Some(done) = outcome {
            self.loading = None;
            self.take_loaded_result(done);
        }
        let next = match &self.key {
            KeyState::Asking(rx) => match if wait { rx.recv().map_err(|_| TryRecvError::Disconnected) } else { rx.try_recv() } {
                Ok(Ok(Some(key))) => Some(KeyState::Ready(key)),
                Ok(Ok(None)) => Some(KeyState::Unavailable),
                Ok(Err(why)) => {
                    eprintln!("shale: the key of the chat messages could not be asked for: {why}");
                    Some(KeyState::Unavailable)
                }
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => Some(KeyState::Unavailable),
            },
            _ => None,
        };
        if let Some(next) = next {
            self.key = next;
        }
        self.ask_key();
    }

    fn take_loaded_result(&mut self, done: Result<Loaded, String>) {
        match done {
            Ok(Loaded { entries, key }) => {
                if let Some(key) = key {
                    if matches!(self.key, KeyState::NotAsked | KeyState::Unavailable) {
                        self.key = KeyState::Ready(key);
                    }
                }
                if entries.is_err() {
                    // (the file was set aside by the worker)
                    self.file_on_disk = false;
                }
                self.loaded = Some(entries);
            }
            Err(why) => {
                self.file_on_disk = false;
                self.loaded = Some(Err(why));
            }
        }
    }

    /// What the file held at the start (once): the messages, or why they could not be read.
    pub fn take_loaded(&mut self) -> Option<Result<Vec<Entry>, String>> {
        self.loaded.take()
    }

    /// The file of the last run is still being read (or was read and not taken in yet): nothing may overwrite it.
    pub fn is_reading(&self) -> bool {
        self.loading.is_some() || self.loaded.is_some()
    }

    /// A held message was handed over to the client: it may be sent from now on, until the client confirms it.
    pub fn handed(&mut self, held: &Held) {
        self.sent.push(Entry::from_held(held, true));
    }

    /// A held message could not be handed over. After the file was written for the end it is kept as not sent; before, it is back in its box.
    pub fn not_handed(&mut self, held: &Held) {
        if self.ending {
            self.sent.push(Entry::from_held(held, false));
            self.dirty = true;
        }
    }

    /// The client says that a message of this room is in its stored send queue. It does not say which: see the module.
    pub fn queued(&mut self, account: &str, room: &str) {
        if !self.sent.iter().any(|e| e.in_room(account, room) && e.may_have_been_sent) {
            return;
        }
        *self.confirmed.entry((account.to_string(), room.to_string())).or_default() += 1;
        self.settle_room(account, room);
    }

    /// The client could not take a message and gave its text back. Before the end the message is in its box; at the end it stays in the file, as not sent.
    pub fn refused(&mut self, account: &str, room: &str, body: &str) {
        let Some(i) = self.sent.iter().position(|e| e.in_room(account, room) && e.may_have_been_sent && e.body == body) else { return };
        if self.ending {
            self.sent[i].may_have_been_sent = false;
        } else {
            self.sent.remove(i);
        }
        self.dirty = true;
        self.settle_room(account, room);
    }

    /// Take the entries of a room out when every one that may have been sent is confirmed.
    fn settle_room(&mut self, account: &str, room: &str) {
        let key = (account.to_string(), room.to_string());
        let open = self.sent.iter().filter(|e| e.in_room(account, room) && e.may_have_been_sent).count();
        let done = self.confirmed.get(&key).copied().unwrap_or(0);
        if open > 0 && done >= open {
            self.sent.retain(|e| !(e.in_room(account, room) && e.may_have_been_sent));
            self.dirty = true;
        }
        if open == 0 || done >= open {
            self.confirmed.remove(&key);
        }
    }

    /// The account was signed out or removed: its messages go (CHAT-565).
    pub fn forget_account(&mut self, account: &str) {
        self.sent.retain(|e| e.account != account);
        self.restored.retain(|r| r.entry.account != account);
        self.confirmed.retain(|(a, _), _| a != account);
        self.dirty = true;
    }

    /// The chat data is cleared (the last account was removed): the file and the key go.
    pub fn clear_all(&mut self) {
        let Some(place) = self.place.clone() else { return };
        self.sent.clear();
        self.restored.clear();
        self.confirmed.clear();
        self.dirty = false;
        self.ending = false;
        self.wanted = false;
        self.key = KeyState::NotAsked;
        if let Err(why) = remove_file(&place) {
            eprintln!("shale: the file of chat messages could not be removed: {why}");
        }
        self.file_on_disk = false;
        let keys = self.keys.clone();
        crate::jobs::run(move || keys.forget(), |_| {});
    }

    /// Does a file have to be looked after at the end (it is there, or the end wrote it)?
    pub fn has_file(&self) -> bool {
        self.ending || self.file_on_disk
    }

    /// Write `list` as the file, encrypted; an empty list removes the file. Needs the key (never asks for it, never waits). Nothing is written in plain.
    pub fn write(&mut self, list: &[Entry]) -> Result<(), String> {
        let place = self.place.clone().ok_or("this window keeps no messages")?;
        if self.is_reading() {
            return Err("the file of the last run is still being read".into());
        }
        if list.is_empty() {
            remove_file(&place)?;
            self.file_on_disk = false;
            self.dirty = false;
            return Ok(());
        }
        let KeyState::Ready(key) = &self.key else { return Err("the system keyring gave no key (yet)".into()) };
        let key = crypt::key_bytes(key.expose()).ok_or("the key of the keyring is not valid")?;
        let plain = Zeroizing::new(serde_json::to_vec(&DocOut { entries: list }).map_err(|e| e.to_string())?);
        let sealed = crypt::seal(&key, &plain)?;
        if let Some(dir) = place.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        crate::fsutil::write_atomic_private(&place, &sealed).map_err(|e| e.to_string())?;
        self.file_on_disk = true;
        self.dirty = false;
        Ok(())
    }
}

/// Remove the file; a file that is not there is fine.
fn remove_file(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

/// Read the file at the start (on a worker thread): the key is only looked up, never made. A file that cannot be read is set aside once.
fn load(path: &Path, keys: &dyn Keys) -> Loaded {
    let key = keys.find();
    let entries = read_entries(path, key.as_ref());
    let entries = entries.map_err(|why| match crate::fsutil::set_aside(path) {
        Ok(kept) => format!("{why}. The file was kept as {}.", kept.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned())),
        Err(e) => format!("{why}. The file could not be put aside either: {e}."),
    });
    Loaded { entries, key }
}

/// Decrypt and parse the file, strictly.
fn read_entries(path: &Path, key: Option<&Secret>) -> Result<Vec<Entry>, String> {
    let key = key.ok_or("the key is not in the system keyring any more")?;
    let key = crypt::key_bytes(key.expose()).ok_or("the key in the system keyring is not valid")?;
    let bytes = crate::fsutil::read_small(path, crate::limits::MAX_CHAT_UNDELIVERED_BYTES).ok_or("the file cannot be read, or it is too big")?;
    let plain = crypt::open(&key, &bytes)?;
    let doc: DocIn = serde_json::from_slice(&plain).map_err(|_| "the file does not hold what it should".to_string())?;
    if doc.entries.len() > crate::limits::MAX_CHAT_UNDELIVERED_ENTRIES || !doc.entries.iter().all(Entry::valid) {
        return Err("the file holds a message that is not valid".into());
    }
    Ok(doc.entries)
}
