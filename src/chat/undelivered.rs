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
//!   the room, and are **never sent by themselves**. A message that came back **stays in the file with its first text** until a message is sent from
//!   its box (it leaves the file when that is handed over) or its box is empty at the end. The entries of an account that is not there stay, unplaced.
//! * **A missing key is not a lost key.** At the start the file is read with the key the keyring gives; with none the file **waits, untouched**
//!   (nothing may write or remove it) and one notice says so. When a message is held the worker asks again: a key found reads the file now; still none
//!   means that it is gone, and the file is set aside before a new key is made. Only the Shale with the instance lock uses the file at all.
//! * **A confirmation that never comes** (a source that was replaced) freezes the unconfirmed entries of its account: kept, out of the count.
//! * **Read back** the file is untrusted: a size limit, a strict parse, and a wrong key, a changed byte or a cut file is a notice and the file
//!   is set aside once ([`crate::fsutil::set_aside`]); nothing is retried. The writer keeps the newest messages that the reader accepts.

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
    /// Does the keyring answer now (it takes and gives back a probe value)? A key that cannot be found is only gone when it does.
    fn answers(&self) -> bool;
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
    fn answers(&self) -> bool {
        crate::secrets::chat_undelivered_probe()
    }
    fn forget(&self) {
        crate::secrets::clear_chat_undelivered_key();
    }
}

/// Does this window keep messages in the file? A real window of the Shale that holds the lock of the single instance (a second Shale would restore the
/// same messages and overwrite the file).
pub fn keeps(real: bool, owner: bool) -> bool {
    real && owner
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
            body: held.message.body.clone(),
            frozen: false,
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

/// What a worker found: at the start (the file of the last run), or when a message is held (the key).
struct Loaded {
    /// the messages of the file, or why they could not be read; none: there was nothing to report
    entries: Option<Result<Vec<Entry>, String>>,
    key: Option<Secret>,
    /// a file is there that was not read, because the keyring gave no key: it stays untouched (CHAT-565)
    waiting: bool,
}

/// A message that is back in its box since this start.
pub struct Restored {
    pub entry: Entry,
    /// the window's clock when it went back into its box; none while its account is not there
    pub placed_at: Option<f64>,
    /// the notice that names the room was shown
    pub told: bool,
}

enum KeyState {
    NotAsked,
    Asking(Receiver<Result<Loaded, String>>),
    Ready(Secret),
    /// the keyring gave none (or the worker failed): not asked again in this run
    Unavailable,
}

/// The state of the file of messages that could not leave (see the module).
pub struct Undelivered {
    /// the file; none in a window that keeps nothing (tests, screenshots, a second Shale)
    place: Option<PathBuf>,
    keys: Arc<dyn Keys>,
    key: KeyState,
    /// a message was held: the key is wanted
    wanted: bool,
    /// a file is there and was not read, because the keyring gave no key (yet): nothing may write or remove it
    waiting: bool,
    /// the key is being asked for by `acquire` (not by the start)
    acquiring: bool,
    /// the notice about a waiting file was made (once)
    waiting_told: bool,
    waiting_notice: bool,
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
    /// a file may be there (it was found at the start, or written)
    file_on_disk: bool,
}

impl Undelivered {
    fn blank(place: Option<PathBuf>, keys: Arc<dyn Keys>) -> Undelivered {
        Undelivered {
            place,
            keys,
            key: KeyState::NotAsked,
            wanted: false,
            waiting: false,
            acquiring: false,
            waiting_told: false,
            waiting_notice: false,
            loaded: None,
            sent: vec![],
            restored: vec![],
            confirmed: HashMap::new(),
            ending: false,
            dirty: false,
            file_on_disk: false,
        }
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
            u.key = KeyState::Asking(crate::jobs::spawn(move || load(&place, &*keys), crate::jobs::wake_window));
        }
        u
    }

    /// Does this window keep messages at all?
    pub fn is_kept(&self) -> bool {
        self.place.is_some()
    }

    /// A message is held: the key must be there before the end needs it. Asked on a worker thread, not again while it is being asked.
    pub fn want_key(&mut self) {
        self.wanted = true;
        self.ask_key();
    }

    fn ask_key(&mut self) {
        let Some(place) = self.place.clone() else { return };
        if !self.wanted || !matches!(self.key, KeyState::NotAsked) {
            return;
        }
        let (keys, waiting) = (self.keys.clone(), self.waiting);
        self.acquiring = true;
        self.key = KeyState::Asking(crate::jobs::spawn(move || acquire(&place, &*keys, waiting), crate::jobs::wake_window));
    }

    /// Take in what the worker has done (the key, the file read at the start), without waiting.
    pub fn pump(&mut self) {
        self.pump_with(false);
    }

    /// Tests: take in what the worker does, waiting for it.
    #[cfg(test)]
    pub fn settle(&mut self) {
        self.pump_with(true);
    }

    fn pump_with(&mut self, wait: bool) {
        let got = match &self.key {
            KeyState::Asking(rx) => {
                let answer = if wait { rx.recv().map_err(|_| TryRecvError::Disconnected) } else { rx.try_recv() };
                match answer {
                    Ok(done) => Some(done),
                    Err(TryRecvError::Empty) => None,
                    Err(TryRecvError::Disconnected) => Some(Err("the worker of the key stopped".to_string())),
                }
            }
            _ => None,
        };
        if let Some(done) = got {
            self.take_result(done);
        }
        self.ask_key();
    }

    fn take_result(&mut self, done: Result<Loaded, String>) {
        let acquired = std::mem::take(&mut self.acquiring);
        let Loaded { entries, key, waiting } = match done {
            Ok(l) => l,
            Err(why) => {
                eprintln!("shale: the key of the chat messages could not be asked for: {why}");
                // (what the worker did to the file is not known: it is left alone)
                self.waiting = self.file_on_disk;
                self.key = KeyState::Unavailable;
                return;
            }
        };
        self.waiting = waiting;
        self.key = match key {
            Some(k) => KeyState::Ready(k),
            // (a file that waits and nothing said about it: the key is asked for again when a message is held; any other answer is final for this run)
            None if waiting && entries.is_none() => KeyState::NotAsked,
            None => KeyState::Unavailable,
        };
        if waiting && entries.is_none() && acquired {
            // (the keyring did not answer: only the next held message asks again, not every frame)
            self.wanted = false;
        }
        if waiting && entries.is_none() && !self.waiting_told {
            self.waiting_told = true;
            self.waiting_notice = true;
        }
        if matches!(entries, Some(Err(_))) && !waiting {
            // (the worker set the file aside)
            self.file_on_disk = false;
        }
        if entries.is_some() {
            self.loaded = entries;
        }
    }

    /// What the file held (once): the messages, or why they could not be read.
    pub fn take_loaded(&mut self) -> Option<Result<Vec<Entry>, String>> {
        self.loaded.take()
    }

    /// The start found a file and the keyring gave no key: true once, for one notice.
    pub fn take_waiting_notice(&mut self) -> bool {
        std::mem::take(&mut self.waiting_notice)
    }

    /// The file of the last run is still being read, or waits for a key, or was read and not taken in yet: nothing may overwrite or remove it.
    pub fn blocked(&self) -> bool {
        self.waiting || matches!(self.key, KeyState::Asking(_)) || self.loaded.is_some()
    }

    /// A held message was handed over to the client: it may be sent from now on, until the client confirms it. A message that came back at the start and
    /// is in this box has gone out with it (the text of the box is what was sent): it leaves the file now, not only at the end.
    pub fn handed(&mut self, held: &Held) {
        let b = held.boxref();
        let before = self.restored.len();
        self.restored.retain(|r| !(r.placed_at.is_some() && r.entry.boxref() == b));
        self.dirty |= self.restored.len() < before;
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
        if !self.sent.iter().any(|e| e.counts(account, room)) {
            return;
        }
        *self.confirmed.entry((account.to_string(), room.to_string())).or_default() += 1;
        self.settle_room(account, room);
    }

    /// The client could not take a message and gave its text back. At the end it stays in the file, as not sent. Before the end the text is in its box: when a
    /// file is kept it stays there as a message that came back, until it is sent or the box is empty.
    pub fn refused(&mut self, account: &str, room: &str, body: &str) {
        let Some(i) = self.sent.iter().position(|e| e.counts(account, room) && e.body == body) else { return };
        if self.ending {
            self.sent[i].may_have_been_sent = false;
        } else {
            let mut entry = self.sent.remove(i);
            if self.file_on_disk {
                entry.may_have_been_sent = false;
                self.restored.push(Restored { entry, placed_at: Some(0.0), told: true });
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
    pub fn source_replaced(&mut self, account: &str) {
        for e in self.sent.iter_mut().filter(|e| e.account == account) {
            e.frozen = true;
        }
        self.confirmed.retain(|(a, _), _| a != account);
    }

    /// The account was signed out or removed: its messages go (CHAT-565).
    pub fn forget_account(&mut self, account: &str) {
        self.sent.retain(|e| e.account != account);
        self.restored.retain(|r| r.entry.account != account);
        self.confirmed.retain(|(a, _), _| a != account);
        self.dirty = true;
    }

    /// The chat data is cleared (the last account was removed): the file and the key go, also a file that waited for its key.
    pub fn clear_all(&mut self) {
        let Some(place) = self.place.clone() else { return };
        self.sent.clear();
        self.restored.clear();
        self.confirmed.clear();
        self.dirty = false;
        self.ending = false;
        self.wanted = false;
        self.waiting = false;
        self.loaded = None;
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

    /// Write `list` as the file, encrypted; an empty list removes the file. Needs the key (never asks for it, never waits), and never touches a file that
    /// waits for its key or is being read. Nothing is written in plain. What does not fit the limits of the reader (the newest are kept) is told on stderr.
    pub fn write(&mut self, list: &[Entry]) -> Result<(), String> {
        let place = self.place.clone().ok_or("this window keeps no messages")?;
        if self.waiting {
            return Err("an earlier file of messages waits for the key of the keyring and is left as it is".into());
        }
        if self.blocked() {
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
        let (start, plain) = fit(list)?;
        if start > 0 {
            eprintln!("shale: {start} chat message(s) did not fit in the file and are not kept (the newest are)");
        }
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

impl Entry {
    /// Does a confirmation of this room count for this entry?
    fn counts(&self, account: &str, room: &str) -> bool {
        self.in_room(account, room) && self.may_have_been_sent && !self.frozen
    }
}

/// The messages that the reader accepts: the newest ones (the end of the list) of at most the allowed number and size. How many of the oldest were left out
/// and the serialized text.
fn fit(list: &[Entry]) -> Result<(usize, Zeroizing<Vec<u8>>), String> {
    // (the tag and the header come on top of the text)
    let room = crate::limits::MAX_CHAT_UNDELIVERED_BYTES - 64;
    let mut start = list.len().saturating_sub(crate::limits::MAX_CHAT_UNDELIVERED_ENTRIES);
    loop {
        let plain = Zeroizing::new(serde_json::to_vec(&DocOut { entries: &list[start..] }).map_err(|e| e.to_string())?);
        if plain.len() <= room {
            return Ok((start, plain));
        }
        if start >= list.len() {
            return Err("nothing fits in the file".into());
        }
        start += 1;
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

/// The name of a file that was set aside, for a notice.
fn kept_as(kept: &Path) -> String {
    kept.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}

/// Read the file at the start (on a worker thread): the key is only looked up, never made. With no key the file is **left alone**: the keyring may have
/// refused, or started later, or timed out, and the key may still be there (CHAT-565).
fn load(path: &Path, keys: &dyn Keys) -> Loaded {
    match keys.find() {
        None => Loaded { entries: None, key: None, waiting: true },
        Some(key) => Loaded { entries: Some(read_aside(path, &key)), key: Some(key), waiting: false },
    }
}

/// Read the file with a key; a file that cannot be read is set aside once.
fn read_aside(path: &Path, key: &Secret) -> Result<Vec<Entry>, String> {
    read_entries(path, key).map_err(|why| match crate::fsutil::set_aside(path) {
        Ok(kept) => format!("{why}. The file was kept as {}.", kept_as(&kept)),
        Err(e) => format!("{why}. The file could not be put aside either: {e}."),
    })
}

/// The key of a message that is held (on a worker thread). With a file that waits, the keyring is asked again: a key that is found reads the file now; **no key
/// again, with a keyring that answers, means the key is gone**: the file is set aside and told, and only then a new key is made (never while a file waits).
fn acquire(path: &Path, keys: &dyn Keys, waiting: bool) -> Loaded {
    let found = keys.find();
    if !waiting {
        let key = found.or_else(|| keys.make());
        return Loaded { entries: None, key, waiting: false };
    }
    if let Some(key) = found {
        return Loaded { entries: Some(read_aside(path, &key)), key: Some(key), waiting: false };
    }
    // no key is no proof that it is gone: the keyring may refuse (a prompt dismissed, locked, a timeout). It must answer first, and then be asked once more.
    if !keys.answers() {
        return Loaded { entries: None, key: None, waiting: true };
    }
    if let Some(key) = keys.find() {
        return Loaded { entries: Some(read_aside(path, &key)), key: Some(key), waiting: false };
    }
    match crate::fsutil::set_aside(path) {
        Ok(kept) => Loaded { entries: Some(Err(format!("the key is not in the system keyring any more. The file was kept as {}.", kept_as(&kept)))), key: keys.make(), waiting: false },
        Err(_) if !path.exists() => Loaded { entries: None, key: keys.make(), waiting: false },
        Err(e) => Loaded { entries: Some(Err(format!("the key is not in the system keyring, and the file could not be put aside: {e}. It is left as it is."))), key: None, waiting: true },
    }
}

/// Decrypt and parse the file, strictly.
fn read_entries(path: &Path, key: &Secret) -> Result<Vec<Entry>, String> {
    let key = crypt::key_bytes(key.expose()).ok_or("the key in the system keyring is not valid")?;
    let bytes = crate::fsutil::read_small(path, crate::limits::MAX_CHAT_UNDELIVERED_BYTES).ok_or("the file cannot be read, or it is too big")?;
    let plain = crypt::open(&key, &bytes)?;
    let doc: DocIn = serde_json::from_slice(&plain).map_err(|_| "the file does not hold what it should".to_string())?;
    if doc.entries.len() > crate::limits::MAX_CHAT_UNDELIVERED_ENTRIES || !doc.entries.iter().all(Entry::valid) {
        return Err("the file holds a message that is not valid".into());
    }
    Ok(doc.entries)
}
