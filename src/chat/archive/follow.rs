//! The archive follows the server (CHAT-438…CHAT-442, #827): a message of the automatic archive is brought up to date
//! **whatever its age** and whether or not a timeline holds it now. [`sync_room`](super::auto::sync_room) only knows the
//! messages a timeline has loaded; the rest comes from here:
//!
//! - an **edit or a deletion** that the sync brings (`ChatUpdate::ArchiveTouched`) for a message the archive holds is
//!   asked of the source by its event id (`ChatCommand::ArchiveRefresh`), and the block is rewritten where it is;
//! - the messages that **could not be read** when they were archived are listed by their event ids in the front matter of
//!   their note (CHAT-439); when message keys arrive (`ChatUpdate::KeysArrived`), and once at the start, they are asked
//!   for again, in bounded batches, one command on its way per account;
//! - **at the start** the latest events of the archived rooms are looked through for edits and deletions that came while
//!   Shale was closed (`ChatCommand::ArchiveCatchUp`, CHAT-441).
//!
//! [`Follow`] holds what waits and decides what to ask ([`Follow::plan`]); [`apply`] writes the answers through
//! [`NoteIo`] like every write of the archive (CHAT-411), as a rewrite of one block that keeps what the answer does not
//! know (the quote of a reply, the reactions, the file). Nothing here sends anything to a server but reads.

use super::auto::{Partial, Written};
use super::index::Index;
use super::notes::{self, Kind};
use super::owned;
use super::render::{self, anchor, anchor_of_line, Msg};
use super::{consent, purge, transcript, NoteIo};
use crate::chat::{ChatAccountEntry, ChatCommand, Content, EventItem};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How many events one `ArchiveRefresh` asks for.
pub const BATCH: usize = 20;
/// How many unreadable messages of an account are asked for at the start of a run.
pub const START_LIMIT: usize = 200;
/// How many unreadable messages of one room are asked for when keys arrive for it.
pub const KEYS_LIMIT: usize = 500;
/// How many events of a room's latest history the start looks through (CHAT-441).
pub const CATCH_UP_EVENTS: usize = 300;
/// A command that is not answered within this long is given up: the next one goes.
pub const ANSWER_WITHIN: Duration = Duration::from_secs(90);

/// The block ids of an account's archive.
type Anchors = Arc<HashSet<String>>;

/// One event of a room of an account.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Ask {
    account: String,
    room: String,
    event: String,
}

/// An account as far as following it goes.
pub struct Acct<'a> {
    pub entry: &'a ChatAccountEntry,
    /// the connection is up (the account syncs): before that nothing is asked
    pub ready: bool,
}

/// What waits to be asked of the sources, and what was answered.
#[derive(Default)]
pub struct Follow {
    /// edits and deletions the sync brought (account, room, event), looked up in the archive when the notes are read
    touched: Vec<Ask>,
    /// the rooms that got keys (account, room), and when the last keys came
    keys: BTreeMap<(String, String), Instant>,
    /// the accounts the start was done for
    started: HashSet<String>,
    /// the events to ask for, by account, the next first
    queue: HashMap<String, VecDeque<(String, String)>>,
    /// the rooms whose latest events are looked through at the start: account, room, the block ids of the account's archive
    catch_up: HashMap<String, VecDeque<(String, Anchors)>>,
    /// when an event was asked for last
    asked: HashMap<Ask, Instant>,
    /// the account's command that is not answered yet, and when it was sent
    inflight: HashMap<String, Instant>,
    /// answers to write: account, room, events
    answers: Vec<(String, Vec<EventItem>)>,
}

impl Follow {
    /// The sync brought an edit or a deletion of these events (loaded in a timeline or not).
    pub fn touched(&mut self, account: &str, room: &str, events: Vec<String>) {
        self.touched.extend(events.into_iter().map(|event| Ask { account: account.into(), room: room.into(), event }));
    }

    /// Message keys arrived for these rooms (at `now`): the messages of those rooms that could not be read are asked
    /// for again, but only those not asked for since the keys came.
    pub fn keys_arrived(&mut self, account: &str, rooms: Vec<String>, now: Instant) {
        self.keys.extend(rooms.into_iter().map(|r| ((account.to_string(), r), now)));
    }

    /// The source answered its command.
    pub fn answered(&mut self, account: &str, events: Vec<EventItem>) {
        self.inflight.remove(account);
        if !events.is_empty() {
            self.answers.push((account.to_string(), events));
        }
    }

    /// Is there an answer that waits to be written?
    pub fn has_answers(&self) -> bool {
        !self.answers.is_empty()
    }

    /// The answers that wait to be written, by account.
    pub fn take_answers(&mut self) -> Vec<(String, Vec<EventItem>)> {
        std::mem::take(&mut self.answers)
    }

    /// Is there anything to look at in a coming frame (so the window does not sleep over it)?
    pub fn busy(&self) -> bool {
        !(self.touched.is_empty() && self.keys.is_empty() && self.answers.is_empty() && self.inflight.is_empty() && self.queue.values().all(VecDeque::is_empty) && self.catch_up.values().all(VecDeque::is_empty))
    }

    /// Forget an account (signed out, consent withdrawn): nothing of it waits any more.
    pub fn forget(&mut self, account: &str) {
        self.touched.retain(|t| t.account != account);
        self.keys.retain(|k, _| k.0 != account);
        self.started.remove(account);
        self.queue.remove(account);
        self.catch_up.remove(account);
        self.inflight.remove(account);
        self.answers.retain(|a| a.0 != account);
    }

    /// What to ask of the sources now: for each account that is up and has the consent, at most one command, and none
    /// while the one before is not answered (or given up, `ANSWER_WITHIN`). The notes are read only when there is news.
    pub fn plan(&mut self, io: &dyn NoteIo, accounts: &[Acct], now: Instant) -> Vec<(String, ChatCommand)> {
        let mut out = vec![];
        for a in accounts.iter().filter(|a| a.ready && consent::given(a.entry)) {
            let id = a.entry.id.as_str();
            let first = !self.started.contains(id);
            if first || self.touched.iter().any(|t| t.account == id) || self.keys.keys().any(|k| k.0 == id) {
                self.collect(io, a.entry, first);
            }
            if self.inflight.get(id).is_some_and(|t| now.duration_since(*t) < ANSWER_WITHIN) {
                continue;
            }
            if let Some(command) = self.next(id, now) {
                self.inflight.insert(id.to_string(), now);
                out.push((id.to_string(), command));
            } else {
                self.inflight.remove(id);
            }
        }
        out
    }

    /// Read the archive and queue what the news and the start need.
    fn collect(&mut self, io: &dyn NoteIo, entry: &ChatAccountEntry, first: bool) {
        let (id, user) = (entry.id.as_str(), entry.user_id.as_str());
        let index = Index::read(io);
        // edits and deletions of messages the archive holds go before the rest
        let mut touched = vec![];
        self.touched.retain(|t| {
            if t.account != id {
                return true;
            }
            touched.push(t.clone());
            false
        });
        // the notes that cannot be read as text are read once for this look: a message that no readable note holds may be in one of them (CHAT-578)
        let unreadable = if first || touched.iter().any(|t| !index.in_archive(user, &t.event)) { unreadable_notes(io) } else { vec![] };
        let queue = self.queue.entry(id.to_string()).or_default();
        for t in touched.into_iter().rev().filter(|t| index.in_archive(user, &t.event) || unreadable.iter().any(|(_, bytes)| may_hold(bytes, &anchor(&t.event)))) {
            if !queue.iter().any(|q| q.1 == t.event) {
                queue.push_front((t.room, t.event));
            }
        }
        // keys arrived: the unreadable messages of those rooms (the newest first)
        let rooms: Vec<(String, Instant)> = self.keys.iter().filter(|(k, _)| k.0 == id).map(|(k, at)| (k.1.clone(), *at)).collect();
        self.keys.retain(|k, _| k.0 != id);
        let waiting = index.undecrypted(user);
        for (room, came) in rooms {
            let events = waiting.iter().filter(|w| w.0 == room).take(KEYS_LIMIT);
            for (room, event) in events {
                let ask = Ask { account: id.into(), room: room.clone(), event: event.clone() };
                // what was asked for after the keys came was asked with them
                if self.asked.get(&ask).is_some_and(|t| *t >= came) || self.queue.entry(id.to_string()).or_default().iter().any(|q| q.1 == *event) {
                    continue;
                }
                self.queue.entry(id.to_string()).or_default().push_back((room.clone(), event.clone()));
            }
        }
        if first {
            self.started.insert(id.to_string());
            let queue = self.queue.entry(id.to_string()).or_default();
            for (room, event) in waiting.iter().take(START_LIMIT) {
                if !queue.iter().any(|q| q.1 == *event) {
                    queue.push_back((room.clone(), event.clone()));
                }
            }
            // (the block ids that a note which cannot be read holds are looked for too, so that a deletion in it is asked for at the start)
            let mut all = index.archive_anchors(user);
            all.extend(unreadable.iter().filter_map(|(_, bytes)| bytes.as_deref()).flat_map(block_ids_in));
            let anchors = Arc::new(all);
            if !anchors.is_empty() {
                self.catch_up.entry(id.to_string()).or_default().extend(entry.auto_archive.iter().map(|r| (r.room.clone(), anchors.clone())));
            }
        }
    }

    /// The account's next command, if there is one: events to ask for (of the room of the first, up to `BATCH`), else
    /// the next room to look through.
    fn next(&mut self, account: &str, now: Instant) -> Option<ChatCommand> {
        let queue = self.queue.get_mut(account)?;
        if let Some((room, _)) = queue.front().cloned() {
            let mut events = vec![];
            let mut rest = VecDeque::new();
            while let Some((r, e)) = queue.pop_front() {
                if r == room && events.len() < BATCH {
                    events.push(e);
                } else {
                    rest.push_back((r, e));
                }
            }
            *queue = rest;
            for e in &events {
                self.asked.insert(Ask { account: account.into(), room: room.clone(), event: e.clone() }, now);
            }
            return Some(ChatCommand::ArchiveRefresh { room, events });
        }
        let (room, anchors) = self.catch_up.get_mut(account)?.pop_front()?;
        Some(ChatCommand::ArchiveCatchUp { room, anchors, limit: CATCH_UP_EVENTS })
    }
}

/// Write what the source answered: each event the archive holds gets its block rewritten where it is (a message of the
/// notes of saved messages is not followed, CHAT-410). The consent is checked here (CHAT-400).
pub fn apply(io: &mut dyn NoteIo, entry: &ChatAccountEntry, events: &[EventItem]) -> Result<Vec<Written>, Partial> {
    if !consent::given(entry) {
        return Err(super::save::NEEDS_CONSENT.to_string().into());
    }
    let index = Index::read(&*io);
    let mut written: Vec<Written> = vec![];
    // one note that cannot be changed stops no other event (CHAT-578): what failed is named at the end (a note that cannot be cleaned is in the lasting report already, so this is
    // only for what could not be put there)
    let mut failed: Vec<String> = vec![];
    // a deletion of a message that no readable note holds: a note that cannot be read as text and may hold it is named, not passed over (CHAT-578)
    let unknown: Vec<(String, String)> = events.iter().filter(|e| matches!(e.content, Content::Redacted) && index.find(&entry.user_id, &e.event_id).is_none()).map(|e| (anchor(&e.event_id), e.event_id.clone())).collect();
    if !unknown.is_empty() {
        failed.extend(name_unreadable(io, &unknown));
    }
    // the deletions go first, and a note that is not clean after them is written by no other event of this batch: the text of the message is not to be copied or merged around
    let (deleted, others): (Vec<&EventItem>, Vec<&EventItem>) = events.iter().filter(|e| !matches!(e.content, Content::Undecryptable(_) | Content::State(_))).partition(|e| matches!(e.content, Content::Redacted));
    let mut not_clean: HashSet<std::path::PathBuf> = HashSet::new();
    for e in deleted.into_iter().chain(others) {
        let Some((rel, Kind::Archive)) = index.find(&entry.user_id, &e.event_id).cloned() else { continue };
        let did = if matches!(e.content, Content::Redacted) {
            redact_block(io, &rel, &e.event_id).map(|r| {
                if r == Redacted::NotClean {
                    not_clean.insert(rel.clone());
                }
                r == Redacted::Changed
            })
        } else if not_clean.contains(&rel) {
            continue;
        } else {
            rewrite_block(io, &rel, e)
        };
        let changed = match did {
            Ok(changed) => changed,
            Err(err) => {
                // (a deletion that failed to be put in the report leaves its note unwritten by the others too)
                if matches!(e.content, Content::Redacted) {
                    not_clean.insert(rel.clone());
                }
                failed.push(format!("Could not change {}: {err}", crate::vault::rel_to_string(&rel)));
                continue;
            }
        };
        // a note of a newer Shale: a deletion took the text out of it (OWN-027) and the rest was left, which the person is told (OWN-003)
        let left = super::save::text_of(&*io, &rel).is_some_and(|t| transcript::parse(&t).foreign.is_some());
        if changed || left {
            match written.iter_mut().find(|w| w.path == rel) {
                Some(w) => {
                    w.changed += usize::from(changed);
                    w.left |= left;
                }
                None => written.push(Written { path: rel, created: false, added: 0, changed: usize::from(changed), left }),
            }
        }
    }
    if failed.is_empty() {
        Ok(written)
    } else {
        // (what was written is returned with what failed: "a newer Shale wrote their check line" and the like are told all the same, CHAT-578)
        Err(Partial { written, failed, ran: true })
    }
}

/// The notes of the vault that could not be read as text, each with its bytes (`None` when they cannot be read at all). Read once for a whole batch (a note that is gone is left out).
fn unreadable_notes(io: &dyn NoteIo) -> Vec<(PathBuf, Option<Vec<u8>>)> {
    let root = &io.vault().root;
    let mut paths: Vec<&Path> = io.vault().notes.iter().filter(|(rel, n)| n.unreadable.is_some() && io.open_text(rel).is_none()).map(|(p, _)| p.as_path()).collect();
    paths.sort();
    paths
        .into_iter()
        .filter_map(|rel| match crate::fsutil::read(root.join(rel)) {
            Ok(bytes) => Some((rel.to_path_buf(), Some(bytes))),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(_) => Some((rel.to_path_buf(), None)),
        })
        .collect()
}

/// Whether a note of the vault cannot be read as text (it is in no buffer, and the vault could not read it or does not know it): what it holds is not known.
fn cannot_read(io: &dyn NoteIo, rel: &Path) -> bool {
    io.open_text(rel).is_none() && io.vault().notes.get(rel).is_none_or(|n| n.unreadable.is_some())
}

/// The block ids `m-` and 16 hex digits in some bytes, as UTF-8 and as UTF-16 in either byte order and at either offset (what an unreadable note may hold).
fn block_ids_in(bytes: &[u8]) -> Vec<String> {
    let mut found: Vec<String> = vec![];
    let views: Vec<Vec<u8>> = std::iter::once(bytes.to_vec()).chain(crate::git::purge::utf16_views(bytes)).collect();
    for view in &views {
        let mut from = 0;
        while let Some(p) = view[from..].windows(2).position(|w| w == b"m-") {
            let at = from + p;
            if let Some(id) = view.get(at..at + 18).and_then(|b| std::str::from_utf8(b).ok()).filter(|id| id[2..].bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))) {
                if !found.iter().any(|f| f == id) {
                    found.push(id.to_string());
                }
            }
            from = at + 1;
        }
    }
    found
}

/// Whether the bytes of an unreadable note may hold the block id `anchor` (as UTF-8 or UTF-16); `None` (not read at all) may hold anything.
fn may_hold(bytes: &Option<Vec<u8>>, anchor: &str) -> bool {
    bytes.as_ref().is_none_or(|b| crate::vault::bytes_may_hold(b, anchor))
}

/// The notes of the vault that could not be read as text and may hold one of the deleted messages `events` (the block id and the event id): each is named in the lasting report and kept in
/// the list of the open deletions, **for every message it may hold** ([`purge::note_not_cleaned`]). What could not be put there is returned.
fn name_unreadable(io: &dyn NoteIo, events: &[(String, String)]) -> Vec<String> {
    let mut failed = vec![];
    for (rel, bytes) in unreadable_notes(io) {
        let why = io::Error::other("it could not be read as text");
        for (_, event) in events.iter().filter(|(a, _)| may_hold(&bytes, a)) {
            if let Err(e) = purge::note_not_cleaned(io, &rel, event, &why) {
                failed.push(e.to_string());
            }
        }
    }
    failed
}

/// The block of an event as the source has it now (a new text, a message that can be read at last): the text and the
/// attachment are made new, the rest of the block stays ([`render::refreshed`]); the event leaves the list of the
/// messages that could not be read (CHAT-439). True when the note changed.
fn rewrite_block(io: &mut dyn NoteIo, rel: &Path, e: &EventItem) -> io::Result<bool> {
    let id = anchor(&e.event_id);
    let media = crate::media::MediaFolder::load(&io.vault().root);
    super::owned::edit(io, rel, &|text| {
        let doc = transcript::parse(text);
        let old = doc.msgs.iter().find(|m| m.anchor == id)?;
        let new = Msg { body: render::refreshed(&old.body, e, &media)?, ..old.clone() };
        let (changed, copy) = notes::replace_message_owned(text, &new).map_or((None, false), |(t, c)| (Some(t), c));
        let done = notes::track_undecrypted(changed.as_deref().unwrap_or(text), &[(e.event_id.as_str(), false)]);
        (done != text).then_some((done, copy))
    })
    .map(super::owned::Edited::changed)
}

/// The messages of `events` that are deleted at the source and that the note `rel` holds as they were: each goes through [`redact_block`], the one way a deletion goes
/// (CHAT-440, CHAT-444, OWN-016), in a write of its own. The sync of a room, a save and every other update of a note do this **before** they write the messages, so that
/// the text of a deleted message is in no copy of the note that another message makes necessary.
pub fn delete_first(io: &mut dyn NoteIo, rel: &Path, events: &[&EventItem]) -> io::Result<Standing> {
    let mut failed: Vec<String> = vec![];
    let mut standing = Standing::Clean;
    let redacted: Vec<&&EventItem> = events.iter().filter(|e| matches!(e.content, Content::Redacted)).collect();
    // a note that cannot be read cannot be told to hold the message: **every** deleted message of the batch is named for it, and it is not written (CHAT-578)
    let text = if cannot_read(io, rel) { None } else { super::save::text_of(&*io, rel) };
    let Some(text) = text else {
        for e in redacted {
            standing = Standing::NotClean;
            if let Err(err) = purge::note_not_cleaned(io, rel, &e.event_id, &io::Error::other("it could not be read")) {
                failed.push(err.to_string());
            }
        }
        return if failed.is_empty() { Ok(standing) } else { Err(io::Error::other(failed.join("; "))) };
    };
    // (the first deletion changes the note, so the text is read again for each)
    let mut text = text;
    for e in redacted {
        let id = anchor(&e.event_id);
        // (a parser that fails on the text: the note is not clean, it is named, and it is not written: DATA-034)
        let Ok(holds) = crate::vault::guarded(&text, || transcript::parse(&text).msgs.iter().any(|m| m.anchor == id && m.body != render::DELETED)) else {
            standing = Standing::NotClean;
            if let Err(err) = purge::note_not_cleaned_for(io, rel, &e.event_id, &io::Error::other("Shale had an error while reading it"), true) {
                failed.push(err.to_string());
            }
            continue;
        };
        if holds {
            // (one that fails does not stop the next: what could not be cleaned is in the lasting report and in the list of the open deletions)
            match redact_block(io, rel, &e.event_id) {
                Ok(Redacted::NotClean) => standing = Standing::NotClean,
                Ok(_) => {}
                Err(err) => {
                    standing = Standing::NotClean;
                    failed.push(err.to_string());
                }
            }
            text = super::save::text_of(&*io, rel).unwrap_or(text);
        }
    }
    if failed.is_empty() {
        Ok(standing)
    } else {
        Err(io::Error::other(failed.join("; ")))
    }
}

/// What a deletion did to the note of its message (CHAT-578).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Redacted {
    /// there was nothing to change in the note
    Unchanged,
    /// the block was changed and everything that follows from it was done ([`purge::after_deletion`])
    Changed,
    /// the note could not be changed: it is named in the lasting report and kept in the list of the open deletions, and **nothing was queued** for the history. No other write may go into the note until
    /// it is clean (the text of the message would be copied or merged around)
    NotClean,
}

/// Whether a note is clean of the deletions that were to be made in it before it is written (CHAT-578).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    Clean,
    /// a deletion could not be made in it: nothing is written into it now
    NotClean,
}

/// **The one place where an archived event turns out to be deleted** (CHAT-440, CHAT-444): its block becomes "Message
/// deleted" and leaves the list of the messages that could not be read, and then everything that Shale kept of the text
/// goes ([`purge::after_deletion`]: the saved file, the undo steps, the trash, the clipboard, the file history). A note that
/// cannot be changed is [`Redacted::NotClean`]. An error only for what could not be put in the report or the list either.
pub fn redact_block(io: &mut dyn NoteIo, rel: &Path, event_id: &str) -> io::Result<Redacted> {
    let before = purge::block_of(io, rel, event_id);
    // **the deletion is kept in the list of the open deletions before the note is changed** and leaves it only when everything that follows was done (CHAT-578): a crash or a queue that
    // cannot be written after the change cannot leave a note that reads "Message deleted" and a history that nobody is to clean. When it cannot be kept, the note is not changed.
    let fresh = match io.purge_store().and_then(|d| crate::git::purge::open::add(&d, rel, event_id, crate::time::now())) {
        Ok(fresh) => fresh,
        Err(e) => return Err(io::Error::other(format!("{}: the deletion could not be kept in the list of the open deletions ({e}); the note was not changed", crate::vault::rel_to_string(rel)))),
    };
    // what the person wrote under the message may stay as a block, and then they are asked (OWN-016): the question is written down first, so that a crash between this and the
    // change of the note cannot lose it; a record whose note shows no block is dropped later
    if before.is_some() {
        if let Err(e) = io.purge_store().and_then(|d| super::questions::record(&d, rel, &anchor(event_id), crate::time::now())) {
            return not_clean(io, rel, event_id, &e, false);
        }
    }
    // a note that cannot be changed (it cannot be read as text, cannot be written in its encoding, another program saved it meanwhile) is named in the lasting report and kept in the list of the
    // open deletions, and nothing is queued for the history: the note still holds the text, so a rewritten version would be made again by the next save and the purge would call it clean (CHAT-578)
    let panicked = std::cell::Cell::new(false);
    let changed = match io.edit(rel, &|_, text| purge::caught(&|t| redact_keeping(t, event_id), &panicked, text)) {
        Ok(_) if panicked.get() => return not_clean(io, rel, event_id, &io::Error::other("Shale had an error while reading it"), true),
        Ok(changed) => changed,
        Err(e) => return not_clean(io, rel, event_id, &e, false),
    };
    // **whenever the note was changed** what follows is done, also for a note that only quotes the message or only has its value in the check line (it has no block of it: the old body is empty);
    // an entry that was there before and a note that needs no change are what a crash left after the change of the note: what follows is done now, without the old text. Only a new entry
    // with nothing to change goes without it (the same deletion told again changes nothing twice)
    if (changed || !fresh) && purge::after_deletion(io, rel, event_id, before.as_deref().unwrap_or(""))? {
        // a drive inside the vault is away: the deletion stays in the list until it was looked at with the drive (CHAT-586)
        return Ok(if changed { Redacted::Changed } else { Redacted::Unchanged });
    }
    // everything was done: the deletion leaves the list (one that stays is only tried again, which does nothing twice)
    let _ = io.purge_store().and_then(|d| crate::git::purge::open::remove_for(&d, rel, event_id));
    Ok(if changed { Redacted::Changed } else { Redacted::Unchanged })
}

fn not_clean(io: &mut dyn NoteIo, rel: &Path, event_id: &str, e: &io::Error, panicked: bool) -> io::Result<Redacted> {
    purge::note_not_cleaned_for(io, rel, event_id, e, panicked)?;
    Ok(Redacted::NotClean)
}

/// [`redact_text`] for a note that is in use (the live note, a note saved by hand that holds the message): what the person wrote under the message or in it is kept first as a
/// block, and the person is to be asked about it (OWN-016, [`owned::questions`]). The value of the message leaves the check line (a value could confirm a guessed text).
pub fn redact_keeping(text: &str, event_id: &str) -> Option<String> {
    redacted(text, event_id, true)
}

/// The text of a note with the message of `event_id` deleted (CHAT-440): its block (when the note has it) is "Message
/// deleted", it leaves the list of the messages that could not be read, and the quote of a reply to it forgets its
/// text, also in a note that has only the reply (CHAT-444). Its value leaves the check line, and every line of the note that is one, a broken one too (OWN-016). None
/// when nothing changes. Pure: the same function rewrites the earlier versions of the note in the file history
/// (CHAT-446), which are no notes in use: no block is made there. A note of a newer Shale is changed as far as its text goes; its line, which this Shale cannot read,
/// is left as it is (OWN-027).
pub fn redact_text(text: &str, event_id: &str) -> Option<String> {
    redacted(text, event_id, false)
}

/// The one entry and exit of [`redact_text`] and [`redact_keeping`]: the text without a leading byte order mark goes in, a changed text has the mark again (#1479); no change is
/// `None`, and a text that had no mark gets none.
fn redacted(text: &str, event_id: &str, keep: bool) -> Option<String> {
    notes::behind_mark(text, |bare| redacted_bare(bare, event_id, keep))
}

fn redacted_bare(text: &str, event_id: &str, keep: bool) -> Option<String> {
    redacted_by_id(text, &anchor(event_id), &[event_id.to_string()], keep)
}

/// The text of a note with the message of the **block id** `id` deleted, for a message that was deleted earlier and whose event id is not known any more (the new search of the
/// history, CHAT-576). The same steps as [`redact_text`]; the event ids of the list of the messages that could not be read whose block id is `id` leave that list. What the person wrote
/// below the message stays (the blocks), and a note whose check line cannot be read for sure (a foreign, damaged or cut one: what is the person's cannot be told apart) is left as it
/// is: None. Pure; the byte order mark stays (`behind_mark`).
pub fn redact_by_block(text: &str, id: &str) -> Option<String> {
    notes::behind_mark(text, |bare| {
        if !owned::line_is_readable(bare) {
            return None;
        }
        let events: Vec<String> = notes::undecrypted_ids(bare).into_iter().filter(|e| anchor(e) == id).collect();
        redacted_by_id(bare, id, &events, false)
    })
}

/// The one change of a deletion, for the block id `id`; `events` are the event ids that leave the list of the messages that could not be read (the one of the deletion, or those whose
/// block id is `id`).
fn redacted_by_id(text: &str, id: &str, events: &[String], keep: bool) -> Option<String> {
    let untracked: Vec<(&str, bool)> = events.iter().map(|e| (e.as_str(), false)).collect();
    // a note of the first version (monthly) is changed where the messages are, with the same steps (OWN-017)
    if notes::front_value(text, "month").is_some() {
        let done = owned::redact_legacy(text, id, keep, &|body| forget_quote(body, id));
        let done = crate::own::line::forget(done.as_deref().unwrap_or(text), id, &|l| anchor_of_line(l).is_some());
        let done = notes::track_undecrypted(&done, &untracked);
        return (done != text).then_some(done);
    }
    let mut doc = transcript::parse(text);
    let mut changed = false;
    if let Some(i) = doc.msgs.iter().position(|m| m.anchor == id) {
        owned::delete(&mut doc, i, keep);
        changed = true;
    }
    for j in 0..doc.msgs.len() {
        if doc.msgs[j].anchor != id {
            if let Some(body) = forget_quote(&doc.msgs[j].body, id) {
                owned::rewrite(&mut doc, j, body);
                changed = true;
            }
        }
    }
    // (a value in any line of the note, a broken one too, would confirm a guessed text)
    let base = if changed { transcript::render(&doc, !notes::is_daily(text)) } else { text.to_string() };
    let done = crate::own::line::forget(&base, id, &|l| anchor_of_line(l).is_some());
    let done = notes::track_undecrypted(&done, &untracked);
    (done != text).then_some(done)
}

/// The block of a reply with the preview of the message `anchor` taken out of its quote (`[[note#^m-…|the text]]` →
/// `[[note#^m-…|message]]`); None when it quotes nothing of it.
fn forget_quote(body: &str, anchor: &str) -> Option<String> {
    let key = format!("#^{anchor}|");
    let mut changed = false;
    let lines: Vec<String> = body
        .split('\n')
        .map(|line| match line.strip_prefix("> ↩ ").and_then(|_| line.find(&key)) {
            Some(at) => {
                let from = at + key.len();
                match line[from..].find("]]") {
                    Some(len) if &line[from..from + len] != "message" => {
                        changed = true;
                        format!("{}message{}", &line[..from], &line[from + len..])
                    }
                    _ => line.to_string(),
                }
            }
            None => line.to_string(),
        })
        .collect();
    changed.then(|| lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::super::auto::{sync_room, Room};
    use super::super::save::tests::{consenting, demo_events, vault};
    use super::*;
    use crate::chat::fake::DEV;
    use crate::chat::{Message, MsgKind, UtdReason};
    use crate::vault::Vault;
    use std::path::PathBuf;

    fn room(entry: &ChatAccountEntry) -> Room<'_> {
        Room { entry, room_id: DEV, room_name: "Development", folder: Path::new("Chat"), since: 0 }
    }

    fn text(v: &Vault, rel: &Path) -> String {
        std::fs::read_to_string(v.root.join(rel)).unwrap()
    }

    /// The archived room: its events, the note of their day, and the account (with its consent and the room switched on).
    fn archived(tag: &str, events: &[EventItem]) -> (Vault, test_dir::TestDir, ChatAccountEntry, PathBuf) {
        let (mut v, d) = vault(tag);
        let mut entry = consenting();
        entry.auto_archive.push(super::super::AutoRoom { room: DEV.into(), since: 0, attachments: None });
        let w = sync_room(&mut v, &room(&entry), events).unwrap();
        (v, d, entry, w[0].path.clone())
    }

    fn unreadable(mut e: EventItem) -> EventItem {
        e.content = Content::Undecryptable(UtdReason::Historical);
        e.reactions.clear();
        e
    }

    fn said(e: &EventItem, body: &str) -> EventItem {
        let mut e = e.clone();
        e.content = Content::Message(Message { kind: MsgKind::Text, body: body.into(), formatted: None, edited: false, attachment: None });
        e
    }

    fn up<'a>(entry: &'a ChatAccountEntry) -> Vec<Acct<'a>> {
        vec![Acct { entry, ready: true }]
    }

    // spec: CHAT-439
    #[test]
    fn a_message_that_cannot_be_read_is_listed_by_its_event_id_and_read_when_the_answer_comes() {
        let mut events = demo_events("Back from lunch", "Merged");
        events[1] = unreadable(events[1].clone());
        let secret = events[1].clone();
        let (mut v, _d, entry, note) = archived("chat-follow-utd", &events);
        let t = text(&v, &note);
        assert!(t.contains(&format!("undecrypted-ids: [\"{}\"]", secret.event_id)) && t.contains("[!warning]") && !t.contains("The release candidate"), "{t}");
        assert_eq!(notes::undecrypted_ids(&t), std::slice::from_ref(&secret.event_id));
        // the room is loaded again before the keys came: the block stays as it is, and so does the list
        assert!(sync_room(&mut v, &room(&entry), &events).unwrap().is_empty());
        // the start asks for it
        let mut follow = Follow::default();
        let now = Instant::now();
        let plan = follow.plan(&v, &up(&entry), now);
        assert!(matches!(&plan[..], [(a, ChatCommand::ArchiveRefresh { room, events })] if a == &entry.id && room == DEV && events == std::slice::from_ref(&secret.event_id)), "{plan:?}");
        // the answer: the text
        let readable = said(&secret, "Merged. The release candidate is out.");
        let w = apply(&mut v, &entry, std::slice::from_ref(&readable)).unwrap();
        assert_eq!(w.iter().map(|w| w.changed).sum::<usize>(), 1);
        let t = text(&v, &note);
        assert!(t.contains("Merged. The release candidate is out.") && !t.contains("[!warning]") && !t.contains("undecrypted-ids"), "{t}");
        assert!(t.contains("Back from lunch"), "the other message is as it was");
        // asked again: nothing to write
        assert!(apply(&mut v, &entry, std::slice::from_ref(&readable)).unwrap().is_empty());
        assert_eq!(text(&v, &note), t, "not a byte changed");
    }

    // spec: CHAT-439
    #[test]
    fn a_message_the_note_shows_is_never_put_back_to_cannot_be_decrypted() {
        let events = demo_events("Back from lunch", "Merged");
        let (mut v, _d, entry, note) = archived("chat-follow-keeps-text", &events);
        let before = text(&v, &note);
        // a device without the keys loads the room: the same events, unreadable
        let locked: Vec<EventItem> = events.iter().cloned().map(unreadable).collect();
        assert!(sync_room(&mut v, &room(&entry), &locked).unwrap().is_empty());
        assert_eq!(text(&v, &note), before);
        // and one that never was read is written as unreadable, with its id listed
        let mut more = locked.clone();
        more.push(unreadable(said(&events[0], "x")));
        more[2].event_id = "$new:x".into();
        sync_room(&mut v, &room(&entry), &more).unwrap();
        assert_eq!(notes::undecrypted_ids(&text(&v, &note)), ["$new:x".to_string()]);
    }

    // spec: CHAT-439
    #[test]
    fn the_start_and_the_keys_ask_in_bounded_batches_with_one_command_on_its_way_and_a_pause_between_the_keys() {
        let mut events = vec![];
        for i in 0..(START_LIMIT + 30) {
            let mut e = unreadable(demo_events("Merged", "Merged").remove(0));
            e.event_id = format!("${i:04}:x");
            e.ts += i as i64;
            events.push(e);
        }
        let (v, _d, entry, _) = archived("chat-follow-bounds", &events);
        assert_eq!(Index::read(&v).undecrypted(&entry.user_id).len(), events.len(), "all of them are listed");
        let mut follow = Follow::default();
        let mut now = Instant::now();
        assert!(follow.plan(&v, &[Acct { entry: &entry, ready: false }], now).is_empty(), "nothing before the connection is up");
        // answers every command that goes and lists what was asked for; one command at a time
        let run = |follow: &mut Follow, now: Instant| -> (Vec<String>, usize) {
            let (mut asked, mut looked) = (vec![], 0);
            loop {
                let plan = follow.plan(&v, &up(&entry), now);
                let Some((_, command)) = plan.into_iter().next() else { return (asked, looked) };
                match command {
                    ChatCommand::ArchiveRefresh { events, .. } => {
                        assert!(events.len() <= BATCH);
                        asked.extend(events);
                    }
                    ChatCommand::ArchiveCatchUp { .. } => looked += 1,
                    other => panic!("{other:?}"),
                }
                // one command on its way: nothing else goes until it is answered
                assert!(follow.plan(&v, &up(&entry), now).is_empty());
                follow.answered(&entry.id, vec![]);
            }
        };
        let (asked, looked) = run(&mut follow, now);
        assert_eq!((asked, looked), (events[..START_LIMIT].iter().map(|e| e.event_id.clone()).collect::<Vec<_>>(), 1), "the start asks for START_LIMIT messages and looks through the room once");
        // no news: nothing more is asked
        now += Duration::from_secs(1);
        assert_eq!(run(&mut follow, now), (vec![], 0));
        // keys arrive: each message that waits is asked for once, in batches (the first START_LIMIT were asked before the keys)
        follow.keys_arrived(&entry.id, vec![DEV.into()], now);
        now += Duration::from_secs(1);
        let (asked, _) = run(&mut follow, now);
        assert_eq!(asked.len(), events.len());
        assert_eq!(asked.iter().collect::<std::collections::BTreeSet<_>>().len(), events.len(), "no message twice");
        assert_eq!(run(&mut follow, now + Duration::from_secs(1)).0, Vec::<String>::new(), "asked since the keys came: left alone");
        // more keys: asked again
        follow.keys_arrived(&entry.id, vec![DEV.into()], now + Duration::from_secs(2));
        assert_eq!(run(&mut follow, now + Duration::from_secs(3)).0.len(), events.len());
        // a command nobody answers is given up
        let mut quiet = Follow::default();
        let t0 = Instant::now();
        assert_eq!(quiet.plan(&v, &up(&entry), t0).len(), 1);
        assert!(quiet.plan(&v, &up(&entry), t0 + Duration::from_secs(10)).is_empty());
        assert_eq!(quiet.plan(&v, &up(&entry), t0 + ANSWER_WITHIN + Duration::from_secs(1)).len(), 1);
    }

    // spec: CHAT-438
    #[test]
    fn an_edit_of_an_archived_message_changes_its_block_where_it_is_and_keeps_the_reply_the_reactions_and_the_file() {
        let events = demo_events("Release plan", "Merged");
        let (mut v, _d, entry, _) = archived("chat-follow-edit", &events);
        let reply = events.iter().find(|e| e.in_reply_to.is_some()).cloned().expect("a reply in the demo");
        let note = Index::read(&v).find(&entry.user_id, &reply.event_id).unwrap().0.clone();
        let before = text(&v, &note);
        let quote = before.lines().find(|l| l.starts_with("> ↩ ")).unwrap().to_string();
        // only what the archive holds is asked: the sync of a room tells of every edit
        let mut follow = Follow::default();
        let now = Instant::now();
        follow.touched(&entry.id, DEV, vec![reply.event_id.clone(), "$somebody-elses:x".into()]);
        let plan = follow.plan(&v, &up(&entry), now);
        let asked: Vec<&String> = plan.iter().filter_map(|(_, c)| if let ChatCommand::ArchiveRefresh { events, .. } = c { Some(events) } else { None }).flatten().collect();
        // (the start asks for the demo's unreadable message as well)
        assert!(asked.contains(&&reply.event_id) && !asked.iter().any(|e| e.contains("somebody")), "{plan:?}");
        // the edit arrives, as the source sends it: the latest text, nothing of the reply or the reactions
        let mut edited = said(&reply, "Edited: yes, after lunch.");
        edited.in_reply_to = None;
        if let Content::Message(m) = &mut edited.content {
            m.edited = true;
        }
        let w = apply(&mut v, &entry, std::slice::from_ref(&edited)).unwrap();
        assert_eq!(w, [Written { path: note.clone(), created: false, added: 0, changed: 1, left: false }]);
        let t = text(&v, &note);
        assert!(t.contains("Edited: yes, after lunch. *(edited)*") && t.contains(&quote), "{t}");
        assert_eq!(notes::anchors(&t), notes::anchors(&before), "in place: the same messages in the same order");
        let again = apply(&mut v, &entry, std::slice::from_ref(&edited)).unwrap();
        assert!(again.is_empty() && text(&v, &note) == t, "nothing changed: not a byte written");
    }

    // spec: CHAT-440, CHAT-444
    #[test]
    fn a_deletion_leaves_message_deleted_and_nothing_of_the_text_and_goes_through_one_function() {
        let events = demo_events("Back from lunch", "Merged");
        let (mut v, _d, entry, note) = archived("chat-follow-redact", &events);
        let victim = events[0].clone();
        let mut gone = victim.clone();
        gone.content = Content::Redacted;
        let w = apply(&mut v, &entry, std::slice::from_ref(&gone)).unwrap();
        assert_eq!(w.len(), 1);
        let t = text(&v, &note);
        assert!(t.contains("*Message deleted*") && !t.contains("Back from lunch") && t.contains("Merged"), "{t}");
        assert!(apply(&mut v, &entry, &[gone]).unwrap().is_empty(), "the second time changes nothing");
        // a message that was not readable and is deleted before its keys came leaves the list
        let mut locked = events.clone();
        locked[1] = unreadable(locked[1].clone());
        let (mut v2, _d2, entry2, note2) = archived("chat-follow-redact-utd", &locked);
        assert!(text(&v2, &note2).contains("undecrypted-ids"));
        let mut gone = locked[1].clone();
        gone.content = Content::Redacted;
        apply(&mut v2, &entry2, &[gone]).unwrap();
        let t = text(&v2, &note2);
        assert!(t.contains("*Message deleted*") && !t.contains("undecrypted-ids") && !t.contains("[!warning]"), "{t}");
        // a message of notes the person saved is not the archive's to change
        assert_eq!(redact_block(&mut v2, &note2, "$nobody:x").unwrap(), Redacted::Unchanged, "a block that is not there is no change");
    }

    // spec: OWN-016
    #[test]
    fn own_016_a_deletion_keeps_what_the_person_wrote_below_the_message_in_a_block_and_the_value_leaves_every_line() {
        let events = demo_events("Back from lunch", "Merged");
        let (mut v, _d, entry, note) = archived("chat-follow-own-delete", &events);
        let id = anchor(&events[0].event_id);
        // the person wrote under the message, and the note holds a broken copy of the check line with the message's value in it
        let with = text(&v, &note).replacen(&format!(" ^{id}"), &format!("\n\nMy own comment ^{id}"), 1);
        v.edit_note(crate::git::TreeGuard::shared_test(), &note, |_| Some(with.clone())).unwrap();
        // the history of the note is rewritten with the same function: no block is made there, and no text of the message stays
        let old = redact_text(&with, &events[0].event_id).unwrap();
        assert!(!old.contains("Back from lunch") && !old.contains(&format!("{id}=")), "{old}");
        let mut gone = events[0].clone();
        gone.content = Content::Redacted;
        apply(&mut v, &entry, &[gone]).unwrap();
        let t = text(&v, &note);
        assert!(t.contains("*Message deleted*") && !t.contains("Back from lunch") && !t.contains(&format!("{id}=")), "{t}");
        assert!(t.contains("<!-- shale: mine -->\nMy own comment\n<!-- /shale: mine -->"), "{t}");
        assert_eq!(owned::questions(&t), std::slice::from_ref(&id), "the person is asked about it");
        // a second answer changes nothing, and the block stays
        let mut again = events[0].clone();
        again.content = Content::Redacted;
        assert!(apply(&mut v, &entry, &[again]).unwrap().is_empty());
        assert_eq!(text(&v, &note), t);
    }

    /// A note of the head `front` with one message (`kept`) and a check line that holds the value of `kept` and of the message `gone`, which the note does not have.
    fn note_with_a_value_of_no_message(front: &str, kept: &str, gone: &str) -> String {
        format!("---\n{front}---\n\n# Dev\n\n**Ada** · 2026-11-20 14:05 · @ada:x ^{kept}\n\nfirst\n\n<!-- shale: check 1 sha256-64 {kept}=aaaaaaaaaaaaaaaa {gone}=bbbbbbbbbbbbbbbb -->\n")
    }

    // spec: OWN-016
    #[test]
    fn own_016_the_value_of_a_message_leaves_the_check_line_of_a_note_that_has_no_block_of_it() {
        let event = "$gone:x";
        let gone = anchor(event);
        let kept = "m-0000000000000001";
        // nothing but the value changes here (no block, no quote), so the text of the note goes through no other step that would take the value out:
        // (the line that makes it fail: the `crate::own::line::forget` at the end of `redacted`, for a note of a day, and the one after `redact_legacy`, for a monthly note of the first version)
        for (what, front) in [("a note of a day", "type: chat-archive\ndate: 2026-11-20\n"), ("a monthly note", "type: chat-archive\nmonth: 2026-11\n")] {
            let note = note_with_a_value_of_no_message(front, kept, &gone);
            let out = redact_text(&note, event).unwrap_or_else(|| panic!("{what}: the value of the message is taken out, so the note changes"));
            assert!(!out.contains(&format!("{gone}=")), "{what}: {out}");
            assert!(out.contains(&format!("{kept}=aaaaaaaaaaaaaaaa")) && out.contains("\nfirst\n"), "{what}: the value and the text of the other message stay: {out}");
        }
    }

    /// The archived demo room with the file of its picture saved and linked: the vault, the account, the note of the
    /// picture's message, its event and the file's vault path.
    fn with_picture(tag: &str) -> (Vault, test_dir::TestDir, ChatAccountEntry, PathBuf, EventItem, PathBuf) {
        let all = crate::chat::fake::FakeData::demo(super::super::render::tests::BASE).events[DEV].clone();
        let (mut v, d, entry, _) = archived(tag, &all);
        let pic = all.iter().find(|e| matches!(&e.content, Content::Message(m) if m.attachment.as_ref().is_some_and(|a| a.name == "build-graph.png"))).unwrap().clone();
        // the file is where the archive puts it: the files folder of its note, below the chat folder (ADDON-014)
        let note = Index::read(&v).find(&entry.user_id, &pic.event_id).unwrap().0.clone();
        let dir = super::super::save::files_dir(Path::new("addons/Chat"), &note, &pic);
        let file = crate::media::in_folder::save_private(crate::git::TreeGuard::shared_test(), &v.root.clone(), &dir, "build-graph.png", b"a picture of a password", false).unwrap().0;
        assert!(super::super::files::link(&mut v, &entry, &pic, &file).unwrap());
        assert!(text(&v, &note).contains(&crate::media::link_for(&file)));
        (v, d, entry, note, pic, file)
    }

    fn gone(e: &EventItem) -> EventItem {
        let mut g = e.clone();
        g.content = Content::Redacted;
        g
    }

    // spec: CHAT-444, CHAT-445
    #[test]
    fn a_deletion_also_removes_the_saved_file_the_undo_steps_the_trash_copies_and_queues_the_history() {
        let (mut v, _d, entry, note, pic, file) = with_picture("chat-follow-purge");
        let text_before = text(&v, &note);
        // a copy of the note and of the file in the trash (the person trashed the day), and undo steps of the note
        let day = Path::new(".trash").join("2026-11-28");
        for rel in [&note, &file] {
            std::fs::create_dir_all(v.root.join(&day).join(rel).parent().unwrap()).unwrap();
        }
        std::fs::write(v.root.join(&day).join(&note), &text_before).unwrap();
        std::fs::write(v.root.join(&day).join(&file), b"a picture of a password").unwrap();
        let mut undo = crate::undo::Histories::default();
        undo.open_vault(&v.root, 1_800_000_000);
        undo.of(&note).checkpoint("one");
        undo.of(&note).checkpoint("one two");
        undo.flush_all();
        let undo_dir = crate::device_local::local_dir(&v.root).join("undo");
        assert_eq!(std::fs::read_dir(&undo_dir).unwrap().count(), 1);
        let other = text_before.lines().find(|l| l.contains("Merged")).map(str::to_string);

        let w = apply(&mut v, &entry, &[gone(&pic)]).unwrap();
        assert_eq!(w.len(), 1);
        assert!(!v.root.join(&file).exists(), "the saved file is deleted");
        assert!(!v.root.join(&day).join(&file).exists(), "and its copy in the trash");
        let trashed = std::fs::read_to_string(v.root.join(&day).join(&note)).unwrap();
        assert!(trashed.contains("*Message deleted*") && !trashed.contains("build-graph"), "the copy of the note in the trash loses the message: {trashed}");
        assert_eq!(std::fs::read_dir(&undo_dir).map_or(0, |d| d.count()), 0, "no undo step is left on disk");
        let queued = crate::git::purge::pending(&NoteIo::purge_store(&v).unwrap());
        assert_eq!(queued.len(), 1);
        let q = &queued[0];
        assert_eq!((q.note.as_str(), q.event_id.as_str()), (crate::vault::rel_to_string(&note).as_str(), pic.event_id.as_str()));
        assert_eq!(q.files, vec![crate::vault::rel_to_string(&file), crate::vault::rel_to_string(&day.join(&file))]);
        assert_eq!(q.also, vec![crate::vault::rel_to_string(&day.join(&note))]);
        assert!(!serde_json::to_string(&queued).unwrap().contains("password"), "no text is queued");
        assert!(other.is_none_or(|l| text(&v, &note).contains(&l)), "the other messages stay");
        // a second answer changes nothing and queues nothing more
        assert!(apply(&mut v, &entry, &[gone(&pic)]).unwrap().is_empty());
        assert_eq!(crate::git::purge::pending(&NoteIo::purge_store(&v).unwrap()).len(), 1);
    }

    // spec: CHAT-444, SEC-033
    #[test]
    fn a_members_text_that_names_a_file_of_the_vault_is_text_and_its_deletion_removes_none_of_the_owners_files() {
        let mut all = crate::chat::fake::FakeData::demo(super::super::render::tests::BASE).events[DEV].clone();
        let (mut v, d) = vault("chat-follow-sec033");
        let mine = crate::media::save_bytes(crate::git::TreeGuard::shared_test(), &v.root.clone(), "mine.png", b"the owner's own picture", (2026, 11, 20)).unwrap();
        let named = said(&all[0], &format!("see\n![[{}]]\n[[{}|file]]", crate::vault::rel_to_string(&mine), crate::vault::rel_to_string(&mine)));
        all[0] = named.clone();
        let mut entry = consenting();
        entry.auto_archive.push(super::super::AutoRoom { room: DEV.into(), since: 0, attachments: None });
        let w = sync_room(&mut v, &room(&entry), &all).unwrap();
        let t = text(&v, &w[0].path);
        assert!(t.contains("\\[[") && !t.contains("\n![[z_media") && !t.contains("\n[[z_media"), "the sender's links are text: {t}");
        apply(&mut v, &entry, &[gone(&named)]).unwrap();
        assert!(v.root.join(&mine).exists(), "the owner's file is still there");
        drop(d);
    }

    // spec: CHAT-444
    #[test]
    fn a_file_that_another_note_links_stays_and_a_quote_of_the_message_forgets_its_text() {
        let (mut v, _d, entry, note, pic, file) = with_picture("chat-follow-purge-keep");
        v.create_file(crate::git::TreeGuard::shared_test(), Path::new("Mine.md"), &format!("my own note with {}\n", crate::media::link_for(&file))).unwrap();
        // a reply in the same note quotes the message and links it
        let id = anchor(&pic.event_id);
        let quote = format!("> ↩ **Carla**: [[{}#^{id}|build-graph.png secret preview]]", note.file_stem().unwrap().to_string_lossy());
        let reply = transcript::parse(&text(&v, &note)).msgs.into_iter().find(|m| m.anchor != id).unwrap();
        let new = Msg { body: format!("{quote}\n\n{}", reply.body), ..reply };
        v.edit_note(crate::git::TreeGuard::shared_test(), &note, |t: &str| notes::replace_message(t, &new)).unwrap();
        assert!(text(&v, &note).contains("secret preview"));
        apply(&mut v, &entry, &[gone(&pic)]).unwrap();
        assert!(v.root.join(&file).exists(), "a person's own note links the file: it stays");
        let t = text(&v, &note);
        assert!(!t.contains("secret preview") && t.contains("|message]]"), "the quote forgets the text and keeps the link: {t}");
        let q = crate::git::purge::pending(&NoteIo::purge_store(&v).unwrap());
        assert!(q[0].files.is_empty(), "the file is not removed from the history either: {q:?}");
    }

    // spec: CHAT-444
    #[test]
    fn a_reply_on_another_day_and_a_copy_saved_by_hand_lose_the_text_of_the_deleted_message_too() {
        let (mut v, _d, entry, _note, pic, _file) = with_picture("chat-follow-purge-other-notes");
        let id = anchor(&pic.event_id);
        let head = "---\ntype: chat-archive\nnetwork: matrix\naccount: \"@ada:demo.test\"\nroom: \"Development\"\nroom-id: \"!dev:demo.test\"\ndate: 2026-11-21\n---\n\n# Dev\n\n#### 09:12 · ada:x\n\n*@ada:x*\n\n";
        v.create_file(crate::git::TreeGuard::shared_test(), Path::new("Chat/Reply.md"), &format!("{head}> ↩ **Carla**: [[X#^{id}|secret preview]]\n\nthanks ^m-0000000000000009\n")).unwrap();
        v.create_file(crate::git::TreeGuard::shared_test(), Path::new("Mine.md"), "no chat here\n").unwrap();
        apply(&mut v, &entry, &[gone(&pic)]).unwrap();
        let t = text(&v, Path::new("Chat/Reply.md"));
        assert!(!t.contains("secret preview") && t.contains("|message]]") && t.contains("thanks"), "{t}");
        assert_eq!(crate::note_props::unstamped(&text(&v, Path::new("Mine.md"))), "no chat here\n", "a note that does not hold the block id is not read as a chat");
        let q = crate::git::purge::pending(&NoteIo::purge_store(&v).unwrap());
        assert_eq!(q[0].also, vec!["Chat/Reply.md".to_string()], "the history is purged of its old versions too");
    }

    // spec: CHAT-438, CHAT-406
    #[test]
    fn what_the_archive_does_not_hold_and_what_it_is_not_allowed_to_write_is_left_alone() {
        let events = demo_events("Back from lunch", "Merged");
        let (mut v, _d, entry, note) = archived("chat-follow-alien", &events);
        let before = text(&v, &note);
        let mut stranger = said(&events[0], "not mine");
        stranger.event_id = "$stranger:x".into();
        assert!(apply(&mut v, &entry, &[stranger]).unwrap().is_empty());
        assert_eq!(text(&v, &note), before);
        // without the consent nothing is written
        let mut none = entry.clone();
        none.archive_consent = None;
        assert!(apply(&mut v, &none, &[said(&events[0], "x")]).is_err());
        assert_eq!(text(&v, &note), before);
        // and nothing is asked for an account without it
        let mut follow = Follow::default();
        follow.touched(&none.id, DEV, vec![events[0].event_id.clone()]);
        assert!(follow.plan(&v, &up(&none), Instant::now()).is_empty());
        // a note of saved messages (a person's) is not followed
        let older = super::super::render::tests::demo_event("Older message");
        let job =
            super::super::save::Job { entry: &entry, room_id: DEV, room_name: "Development", folder: Path::new("Chat"), scope: super::super::save::Scope::Messages, thread_root: None, events: std::slice::from_ref(&older), bytes: &|_| None };
        let saved = super::super::save::save(&mut v, &job).unwrap().note.expect("a note of saved messages");
        let kept = text(&v, &saved);
        assert!(apply(&mut v, &entry, &[said(&older, "changed")]).unwrap().is_empty());
        assert_eq!(text(&v, &saved), kept);
        let mut follow = Follow::default();
        follow.touched(&entry.id, DEV, vec![older.event_id]);
        let plan = follow.plan(&v, &up(&entry), Instant::now());
        assert!(plan.iter().all(|(_, c)| !matches!(c, ChatCommand::ArchiveRefresh { .. })), "{plan:?}");
    }

    // spec: CHAT-441
    #[test]
    fn the_start_looks_through_the_latest_events_of_every_archived_room_once() {
        let events = demo_events("Back from lunch", "Merged");
        let (v, _d, entry, _) = archived("chat-follow-catch-up", &events);
        let mut follow = Follow::default();
        let now = Instant::now();
        let plan = follow.plan(&v, &up(&entry), now);
        let [(_, ChatCommand::ArchiveCatchUp { room, anchors, limit })] = &plan[..] else { panic!("{plan:?}") };
        assert_eq!((room.as_str(), *limit), (DEV, CATCH_UP_EVENTS));
        assert!(events.iter().all(|e| anchors.contains(&anchor(&e.event_id))) && anchors.len() == events.len(), "the block ids of the archive, no event ids");
        follow.answered(&entry.id, vec![]);
        assert!(follow.plan(&v, &up(&entry), now).is_empty(), "once per run");
        // an account that has nothing archived has nothing to look through
        let (v2, _d2) = vault("chat-follow-catch-up-empty");
        let mut other = Follow::default();
        assert!(other.plan(&v2, &up(&entry), now).is_empty());
        // forgotten: nothing waits, and the start is done again when it comes back
        follow.touched(&entry.id, DEV, vec!["$a".into()]);
        follow.forget(&entry.id);
        assert!(!follow.busy());
        assert_eq!(follow.plan(&v, &up(&entry), now).len(), 1);
    }

    // spec: CHAT-438, CHAT-442
    #[test]
    fn answers_wait_to_be_written_and_the_window_is_kept_awake_until_they_are() {
        let mut follow = Follow::default();
        assert!(!follow.busy());
        follow.keys_arrived("a", vec!["!r:x".into()], Instant::now());
        assert!(follow.busy());
        follow.keys.clear();
        follow.answered("a", vec![said(&demo_events("Merged", "Merged")[0], "x")]);
        assert!(follow.busy());
        assert_eq!(follow.take_answers().len(), 1);
        assert!(!follow.busy());
    }
}
