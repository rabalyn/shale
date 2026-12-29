//! The attachments of the automatic archive (CHAT-420…CHAT-424, #796): a room that is archived by
//! itself also keeps the pictures and files of its messages in `z_media/`, one by one in the
//! background. What is done here is the part that needs no window: which files are wanted, the queue
//! with its bounds, and writing the link into the message's block. The window drives it
//! (`app/chat_archive.rs`).
//!
//! **Is a file saved already?** The archive notes are the record (CHAT-406): a block whose attachment
//! line is a link into `z_media/` is saved; a block with `_Attachment not saved: …_` is not. So a
//! restart, a re-sync or a second window never fetch a file twice: they read the same notes. A file is
//! wanted only while its block has no link, its size is known and at most the limit.

use super::index::Index;
use super::notes::{self, Kind};
use super::render::{self, anchor};
use super::save::{attachment_of, text_of};
use super::NoteIo;
use crate::chat::{ChatAccountEntry, ChatRef, EventItem, MediaKey};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};

/// The size limit per file when the settings say nothing (megabytes).
pub const DEFAULT_LIMIT_MB: u32 = 250;
/// How many files are on their way at once (being fetched, or fetched and waiting to be written, or
/// being written): at most this many files are held in memory, so with the largest allowed file about
/// this many times the limit.
pub const IN_FLIGHT: usize = 2;
/// How many files wait at most; the others are found again when these are done.
pub const QUEUE_CAP: usize = 100;

/// The limit in bytes.
pub fn limit_bytes(mb: u32) -> u64 {
    u64::from(mb) * 1024 * 1024
}

/// Where a file is on its way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Queued,
    /// asked of the source
    Fetching,
    /// here, in memory, waiting for its turn to be written
    Fetched,
    Writing,
    /// not saved, in words; Retry makes it queued again
    Failed(String),
}

/// What the write of a file answers when a folder of the vault was moved between the working out of the file's folder and the write: nothing was written.
pub const FOLDER_MOVED: &str = "a folder of the vault was moved meanwhile";

/// A file the archive wants.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Want {
    pub chat: ChatRef,
    pub event_id: String,
    pub name: String,
    pub size: u64,
    pub key: MediaKey,
}

/// A file in the queue.
pub struct Item {
    pub want: Want,
    pub status: Status,
    /// the decrypted bytes while `Fetched`
    bytes: Option<Vec<u8>>,
}

/// The end of a write in the background: the saved path or why not (the outer error: the job crashed).
pub type WriteResult = Result<Result<PathBuf, String>, String>;

/// What a write in the background is for.
struct Writing {
    chat: ChatRef,
    event_id: String,
    rx: Receiver<WriteResult>,
}

/// How many files of a room wait and how many failed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub waiting: usize,
    pub failed: usize,
}

/// The queue of the files of the automatic archive.
#[derive(Default)]
pub struct Files {
    items: Vec<Item>,
    writing: Option<Writing>,
}

impl Files {
    /// Take wanted files into the queue (those that are in it already are left as they are; no more
    /// than [`QUEUE_CAP`] in all).
    pub fn enqueue(&mut self, wants: Vec<Want>) {
        for w in wants {
            if self.items.len() >= QUEUE_CAP {
                return;
            }
            if !self.items.iter().any(|i| i.want.chat == w.chat && i.want.event_id == w.event_id) {
                self.items.push(Item { want: w, status: Status::Queued, bytes: None });
            }
        }
    }

    /// Drop what does not belong in the queue any more (a room that is not archived, a setting that is
    /// off, a file above a lowered limit). A file that is being written stays: its write ends first.
    pub fn retain(&mut self, keep: impl Fn(&Want) -> bool) {
        self.items.retain(|i| i.status == Status::Writing || keep(&i.want));
    }

    /// How many files are on their way (being fetched, or in memory).
    pub fn in_flight(&self) -> usize {
        self.items.iter().filter(|i| matches!(i.status, Status::Fetching | Status::Fetched | Status::Writing)).count()
    }

    /// The files to ask the source for now: as many as the bound allows, in the order they came.
    /// Each comes with the most bytes to read of it: the size its message claims.
    pub fn next_fetches(&mut self) -> Vec<(ChatRef, MediaKey, u64)> {
        let mut out = vec![];
        let mut room = IN_FLIGHT.saturating_sub(self.in_flight());
        for i in self.items.iter_mut().filter(|i| i.status == Status::Queued) {
            if room == 0 {
                break;
            }
            i.status = Status::Fetching;
            out.push((i.want.chat.clone(), i.want.key.clone(), i.want.size));
            room -= 1;
        }
        out
    }

    /// The source could not be asked: the file failed, in words.
    pub fn not_sent(&mut self, chat: &ChatRef, key: &MediaKey, why: &str) {
        self.fail_where(|i| i.status == Status::Fetching && i.want.chat == *chat && i.want.key == *key, why);
    }

    fn fail_where(&mut self, f: impl Fn(&Item) -> bool, why: &str) {
        for i in self.items.iter_mut().filter(|i| f(i)) {
            i.status = Status::Failed(why.to_string());
            i.bytes = None;
        }
    }

    /// The source's answer to the request for a file. An answer nobody waits for (the file was
    /// dropped meanwhile) is let go. An answer longer than the size the message claims (the size that passed the
    /// limit) is refused, its bytes dropped (SEC-059).
    pub fn arrived(&mut self, account: &str, key: &MediaKey, result: Result<Vec<u8>, String>) {
        let Some(i) = self.items.iter_mut().find(|i| i.status == Status::Fetching && i.want.chat.account == account && i.want.key == *key) else { return };
        match result {
            // the size in the message is what the sender claims; the length of what came is what counts (SEC-059)
            Ok(bytes) if bytes.len() as u64 > i.want.size => {
                i.status = Status::Failed(format!("The file is larger than its message says ({} bytes, not {}), so it is not saved", bytes.len(), i.want.size));
            }
            Ok(bytes) => {
                i.bytes = Some(bytes);
                i.status = Status::Fetched;
            }
            Err(why) => i.status = Status::Failed(why),
        }
    }

    /// Is a file here that waits to be written, with no write running?
    pub fn can_write(&self) -> bool {
        self.writing.is_none() && self.items.iter().any(|i| i.status == Status::Fetched)
    }

    /// A write runs, or has ended and was not taken in yet.
    pub fn is_writing(&self) -> bool {
        self.writing.is_some()
    }

    /// The next fetched file when no write runs, its bytes taken out (they are moved on, not copied).
    pub fn next_write(&mut self) -> Option<(Want, Vec<u8>)> {
        if self.writing.is_some() {
            return None;
        }
        let i = self.items.iter_mut().find(|i| i.status == Status::Fetched)?;
        i.status = Status::Writing;
        Some((i.want.clone(), i.bytes.take().unwrap_or_default()))
    }

    /// The write of this file runs; `rx` has its end.
    pub fn begin_write(&mut self, w: &Want, rx: Receiver<WriteResult>) {
        self.writing = Some(Writing { chat: w.chat.clone(), event_id: w.event_id.clone(), rx });
    }

    /// The end of the write, when it has come: the file and the saved path, or why not.
    pub fn poll_write(&mut self) -> Option<(Want, Result<PathBuf, String>)> {
        let w = self.writing.as_ref()?;
        let result = match w.rx.try_recv() {
            Ok(r) => r.and_then(|r| r),
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err("the write did not finish".into()),
        };
        let w = self.writing.take()?;
        let i = self.items.iter().find(|i| i.want.chat == w.chat && i.want.event_id == w.event_id)?;
        Some((i.want.clone(), result))
    }

    /// The file is saved and linked, or was not needed: it is not in the queue any more.
    pub fn done(&mut self, w: &Want) {
        self.items.retain(|i| !(i.want.chat == w.chat && i.want.event_id == w.event_id));
    }

    /// The write found that a folder of the vault was moved after the folder of the file was worked out: nothing was written, and the file goes back to the queue,
    /// to be asked for again and its folder worked out again (SYNC-145).
    pub fn requeue(&mut self, w: &Want) {
        for i in self.items.iter_mut().filter(|i| i.want.chat == w.chat && i.want.event_id == w.event_id) {
            i.status = Status::Queued;
            i.bytes = None;
        }
    }

    /// The file could not be saved, in words.
    pub fn failed(&mut self, w: &Want, why: &str) {
        self.fail_where(|i| i.want.chat == w.chat && i.want.event_id == w.event_id, why);
    }

    /// Queue the failed files again (those of one account, or all); how many.
    pub fn retry(&mut self, account: Option<&str>) -> usize {
        let mut n = 0;
        for i in self.items.iter_mut().filter(|i| matches!(i.status, Status::Failed(_)) && account.is_none_or(|a| i.want.chat.account == a)) {
            i.status = Status::Queued;
            n += 1;
        }
        n
    }

    /// What waits and what failed in a room (all rooms of the account: `room` None).
    pub fn counts(&self, account: &str, room: Option<&str>) -> Counts {
        let mut c = Counts::default();
        for i in self.items.iter().filter(|i| i.want.chat.account == account && room.is_none_or(|r| i.want.chat.room == r)) {
            match i.status {
                Status::Failed(_) => c.failed += 1,
                _ => c.waiting += 1,
            }
        }
        c
    }

    /// The failed files of an account with their words: (room, name, why).
    pub fn failures(&self, account: &str) -> Vec<(&str, &str, &str)> {
        self.items.iter().filter(|i| i.want.chat.account == account).filter_map(|i| if let Status::Failed(w) = &i.status { Some((i.want.chat.room.as_str(), i.want.name.as_str(), w.as_str())) } else { None }).collect()
    }

    /// The status of the file of an event, when it is in the queue.
    #[cfg(test)]
    pub fn status_of(&self, chat: &ChatRef, event_id: &str) -> Option<&Status> {
        self.items.iter().find(|i| i.want.chat == *chat && i.want.event_id == event_id).map(|i| &i.status)
    }

    /// Nothing is in the queue and nothing is being written.
    pub fn is_idle(&self) -> bool {
        self.items.is_empty() && self.writing.is_none()
    }
}

/// The archive note that holds the message of an event, when the block links no saved file yet.
fn unsaved_block(io: &dyn NoteIo, index: &Index, user: &str, event_id: &str) -> Option<PathBuf> {
    let (path, kind) = index.find(user, event_id)?;
    if *kind != Kind::Archive {
        return None;
    }
    let block = notes::find(&text_of(io, path)?, &anchor(event_id))?;
    render::saved_attachment_line(&block.body, &crate::media::MediaFolder::load(&io.vault().root)).is_none().then(|| path.clone())
}

/// The files of these events that the archive wants: a message that the archive holds in a daily
/// note (CHAT-409) from `since` on, whose message does not link a file, with an attachment whose size
/// is known and at most `limit` bytes. A file above the limit, or of an unknown size, is left: its
/// block keeps saying it was not saved, and it can be saved by hand (CHAT-407).
pub fn wanted(io: &dyn NoteIo, entry: &ChatAccountEntry, chat: &ChatRef, since: i64, limit: u64, events: &[EventItem]) -> Vec<Want> {
    let index = Index::read(io);
    let mut out: Vec<Want> = vec![];
    for e in events.iter().filter(|e| e.ts >= since) {
        let Some(a) = attachment_of(e).filter(|a| a.size > 0 && a.size <= limit) else { continue };
        if out.iter().any(|w| w.event_id == e.event_id) || unsaved_block(io, &index, &entry.user_id, &e.event_id).is_none() {
            continue;
        }
        out.push(Want { chat: chat.clone(), event_id: e.event_id.clone(), name: a.name.clone(), size: a.size, key: a.source.clone() });
    }
    out
}

/// The folder the file of this event is saved into: the files folder of the note that holds its message (ADDON-014).
/// None when the file is not needed (any more): the message is not archived, or its block links a file already.
pub fn files_dir(io: &dyn NoteIo, folder: &Path, entry: &ChatAccountEntry, e: &EventItem) -> Option<PathBuf> {
    unsaved_block(io, &Index::read(io), &entry.user_id, &e.event_id).map(|note| super::save::files_dir(folder, &note, e))
}

/// Put the link of a saved file into the block of its message, where the block is (CHAT-410). False
/// when the block links a file already (it is not changed).
pub fn link(io: &mut dyn NoteIo, entry: &ChatAccountEntry, e: &EventItem, file: &Path) -> Result<bool, String> {
    let user = entry.user_id.as_str();
    let index = Index::read(&*io);
    let Some(path) = unsaved_block(&*io, &index, user, &e.event_id) else { return Ok(false) };
    let line = crate::media::link_for(file);
    let link_of = |id: &str| index.find(user, id).map(|f| notes::link_target(&f.0, id));
    let Some(new) = render::message(e, Some(&line), &render::Cx { link_of: &link_of }) else { return Ok(false) };
    super::owned::edit(io, &path, &|text| notes::replace_message_owned(text, &new)).map(super::owned::Edited::changed).map_err(|err| format!("Could not add the file to {}: {err}", crate::vault::rel_to_string(&path)))
}

#[cfg(test)]
mod tests {
    use super::super::auto::{sync_room, Room};
    use super::super::render::tests::BASE;
    use super::super::save::tests::{consenting, vault};
    use super::*;
    use crate::chat::fake::{FakeData, DEV};
    use crate::chat::Content;

    const MB: u64 = 1024 * 1024;

    fn chat() -> ChatRef {
        ChatRef { account: crate::chat::fake::entry().id, room: DEV.into() }
    }

    fn all() -> Vec<EventItem> {
        FakeData::demo(BASE).events[DEV].clone()
    }

    fn want(n: usize) -> Want {
        Want { chat: chat(), event_id: format!("$e{n}"), name: format!("f{n}.bin"), size: 10, key: MediaKey(format!("mxc://x/{n}")) }
    }

    fn names(w: &[Want]) -> Vec<&str> {
        let mut n: Vec<&str> = w.iter().map(|w| w.name.as_str()).collect();
        n.sort();
        n
    }

    fn archived(tag: &str) -> (crate::vault::Vault, test_dir::TestDir, ChatAccountEntry, Vec<EventItem>) {
        let (mut v, d) = vault(tag);
        let entry = consenting();
        let events = all();
        let room = Room { entry: &entry, room_id: DEV, room_name: "Development", folder: Path::new("Chat"), since: 0 };
        sync_room(&mut v, &room, &events).unwrap();
        (v, d, entry, events)
    }

    // spec: CHAT-420
    #[test]
    fn the_files_of_archived_messages_below_the_limit_are_wanted_and_a_larger_one_or_one_of_unknown_size_is_not() {
        let (v, _d, entry, mut events) = archived("chat-files-wanted");
        let got = wanted(&v, &entry, &chat(), 0, 250 * MB, &events);
        assert_eq!(names(&got), ["build-graph.png", "old-photo.jpg", "report.pdf"], "850 MB is over 250 MB: {got:?}");
        assert_eq!(got.iter().find(|w| w.name == "report.pdf").map(|w| (w.size, w.key.0.as_str())), Some((2_400_000, "mxc://demo.test/report")));
        // a lower limit leaves the 2.4 MB report out; the limit counts bytes
        assert_eq!(names(&wanted(&v, &entry, &chat(), 0, 2 * MB, &events)), ["build-graph.png", "old-photo.jpg"]);
        assert_eq!(names(&wanted(&v, &entry, &chat(), 0, 2_400_000, &events)), ["build-graph.png", "old-photo.jpg", "report.pdf"], "exactly the limit is allowed");
        // a size that is not known is never fetched: it could be any size
        for e in &mut events {
            if let Content::Message(m) = &mut e.content {
                if let Some(a) = m.attachment.as_mut().filter(|a| a.name == "report.pdf") {
                    a.size = 0;
                }
            }
        }
        assert_eq!(names(&wanted(&v, &entry, &chat(), 0, 250 * MB, &events)), ["build-graph.png", "old-photo.jpg"]);
        // messages from before the room was switched on are not archived, so their files are not wanted
        assert!(wanted(&v, &entry, &chat(), i64::MAX, 250 * MB, &events).is_empty());
    }

    // spec: CHAT-420
    #[test]
    fn a_message_that_was_saved_by_hand_or_is_not_archived_has_no_wanted_file() {
        let (mut v, _d) = vault("chat-files-manual");
        let entry = consenting();
        let events = all();
        // nothing is archived: no block holds the file
        assert!(wanted(&v, &entry, &chat(), 0, 250 * MB, &events).is_empty());
        // the file of one message is saved by hand into a note of its own: it is not the archive's business
        let report: Vec<EventItem> = events.iter().filter(|e| matches!(&e.content, Content::Message(m) if m.attachment.as_ref().is_some_and(|a| a.name == "report.pdf"))).cloned().collect();
        let job = super::super::save::Job { entry: &entry, room_id: DEV, room_name: "Development", folder: Path::new("Chat"), scope: super::super::save::Scope::Messages, thread_root: None, events: &report, bytes: &|_| None };
        super::super::save::save(&mut v, &job).unwrap();
        let room = Room { entry: &entry, room_id: DEV, room_name: "Development", folder: Path::new("Chat"), since: 0 };
        sync_room(&mut v, &room, &events).unwrap();
        assert_eq!(names(&wanted(&v, &entry, &chat(), 0, 250 * MB, &events)), ["build-graph.png", "old-photo.jpg"]);
    }

    // spec: CHAT-410, CHAT-420
    #[test]
    fn a_linked_file_is_no_longer_wanted_and_linking_twice_changes_nothing() {
        let (mut v, d, entry, events) = archived("chat-files-link");
        let report = events.iter().find(|e| attachment_of(e).is_some_and(|a| a.name == "report.pdf")).unwrap();
        assert!(files_dir(&v, Path::new("Chat"), &entry, report).is_some());
        let rel = v.save_media(&files_dir(&v, Path::new("Chat"), &entry, report).unwrap(), "report.pdf", b"%PDF").unwrap();
        assert!(link(&mut v, &entry, report, &rel).unwrap());
        let text = |v: &crate::vault::Vault| v.notes.keys().map(|p| std::fs::read_to_string(v.root.join(p)).unwrap()).find(|t| t.contains("backup.tar.zst")).unwrap();
        let t = text(&v);
        assert!(t.contains(&format!("[[{}]]", crate::vault::rel_to_string(&rel))) && t.contains("_Attachment not saved: backup.tar.zst"), "{t}");
        assert!(files_dir(&v, Path::new("Chat"), &entry, report).is_none());
        assert_eq!(names(&wanted(&v, &entry, &chat(), 0, 250 * MB, &events)), ["build-graph.png", "old-photo.jpg"]);
        // a second link (a second window, a repeated answer) writes nothing
        assert!(!link(&mut v, &entry, report, &rel).unwrap());
        assert_eq!(text(&v), t, "not a byte changed");
        // a restart: the vault is read again, the notes are the record
        drop(v);
        let v = crate::vault::Vault::open(&d).unwrap();
        assert_eq!(names(&wanted(&v, &entry, &chat(), 0, 250 * MB, &events)), ["build-graph.png", "old-photo.jpg"]);
        // a message that is not in the archive takes no link
        let mut ghost = report.clone();
        ghost.event_id = "$ghost:x".into();
        let mut v = v;
        assert!(!link(&mut v, &entry, &ghost, &rel).unwrap());
    }

    // spec: CHAT-421
    #[test]
    fn at_most_the_bound_of_files_is_on_its_way_and_the_queue_is_capped_and_has_each_file_once() {
        let mut f = Files::default();
        f.enqueue((0..QUEUE_CAP + 20).map(want).collect());
        f.enqueue(vec![want(0), want(1)]);
        assert_eq!(f.counts(&chat().account, None).waiting, QUEUE_CAP, "no more than the cap, none twice");
        let first = f.next_fetches();
        assert_eq!(first.len(), IN_FLIGHT);
        assert_eq!(first[0].1, MediaKey("mxc://x/0".into()), "in the order they came");
        assert!(f.next_fetches().is_empty(), "the bound holds while the files are on their way");
        // one arrives: it is in memory until it is written, so it still counts
        f.arrived(&chat().account, &first[0].1, Ok(vec![1, 2, 3]));
        assert_eq!(f.in_flight(), IN_FLIGHT);
        assert!(f.next_fetches().is_empty());
        // an answer for a file that nobody waits for is let go
        f.arrived(&chat().account, &MediaKey("mxc://x/50".into()), Ok(vec![9]));
        f.arrived("nobody", &first[1].1, Ok(vec![9]));
        assert_eq!(f.in_flight(), IN_FLIGHT);
        // written one at a time, its bytes moved on
        assert!(f.can_write());
        let (w, bytes) = f.next_write().unwrap();
        assert_eq!((w.event_id.as_str(), bytes), ("$e0", vec![1, 2, 3]));
        assert!(f.next_write().is_none() && !f.can_write());
        let (tx, rx) = std::sync::mpsc::channel();
        f.begin_write(&w, rx);
        assert!(f.poll_write().is_none(), "not finished yet");
        tx.send(Ok(Ok(Path::new("z_media").join("a.bin")))).unwrap();
        let (done, saved) = f.poll_write().unwrap();
        assert_eq!((done.event_id.as_str(), saved), ("$e0", Ok(Path::new("z_media").join("a.bin"))));
        f.done(&done);
        assert_eq!(f.status_of(&chat(), "$e0"), None);
        // room for one more
        assert_eq!(f.next_fetches().len(), 1);
        assert_eq!(f.in_flight(), IN_FLIGHT);
    }

    // spec: CHAT-422
    #[test]
    fn a_failed_file_is_told_with_its_words_and_goes_back_into_the_queue_on_retry() {
        let mut f = Files::default();
        f.enqueue(vec![want(1), want(2), want(3)]);
        let asked = f.next_fetches();
        f.arrived(&chat().account, &asked[0].1, Err("The file is not on the server any more (404)".into()));
        f.not_sent(&chat(), &asked[1].1, "The account is not connected.");
        assert_eq!(f.counts(&chat().account, Some(DEV)), Counts { waiting: 1, failed: 2 });
        assert_eq!(f.counts(&chat().account, Some("!other")), Counts::default());
        assert_eq!(f.failures(&chat().account), [(DEV, "f1.bin", "The file is not on the server any more (404)"), (DEV, "f2.bin", "The account is not connected.")]);
        assert!(f.failures("nobody").is_empty());
        assert_eq!(f.retry(Some("nobody")), 0);
        assert_eq!(f.retry(Some(&chat().account)), 2);
        assert_eq!(f.status_of(&chat(), "$e1"), Some(&Status::Queued));
        assert_eq!(f.counts(&chat().account, None), Counts { waiting: 3, failed: 0 });
        // a write that does not work is a failure too, and so is one that never ends
        let a = f.next_fetches();
        f.arrived(&chat().account, &a[0].1, Ok(vec![1]));
        let (w, _) = f.next_write().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        f.begin_write(&w, rx);
        drop(tx);
        let (w, saved) = f.poll_write().unwrap();
        assert!(saved.is_err());
        f.failed(&w, "Could not save f1.bin: disk full");
        assert_eq!(f.status_of(&chat(), &w.event_id), Some(&Status::Failed("Could not save f1.bin: disk full".into())));
    }

    // spec: SEC-059
    #[test]
    fn sec_059_a_file_longer_than_its_message_says_is_refused_and_its_bytes_are_dropped() {
        let mut f = Files::default();
        f.enqueue(vec![want(1), want(2)]);
        let asked = f.next_fetches();
        // the message of f1 says 10 bytes; 11 came
        f.arrived(&chat().account, &asked[0].1, Ok(vec![0; 11]));
        assert!(matches!(f.status_of(&chat(), "$e1"), Some(Status::Failed(why)) if why.contains("larger than its message says")));
        assert!(!f.can_write(), "nothing is kept to be written");
        // exactly the claimed size is fine
        f.arrived(&chat().account, &asked[1].1, Ok(vec![0; 10]));
        assert!(f.can_write());
    }

    // spec: CHAT-420, CHAT-421
    #[test]
    fn what_does_not_belong_in_the_queue_any_more_is_dropped_but_a_file_being_written_stays() {
        let mut f = Files::default();
        f.enqueue(vec![want(1), want(2), want(3)]);
        let asked = f.next_fetches();
        f.arrived(&chat().account, &asked[0].1, Ok(vec![1]));
        let (w, _) = f.next_write().unwrap();
        f.retain(|_| false);
        assert_eq!(f.counts(&chat().account, None).waiting, 1, "the file that is being written stays: its write ends first");
        f.done(&w);
        assert!(f.is_idle());
        f.enqueue(vec![want(4)]);
        assert!(!f.is_idle());
        f.retain(|w| w.size > 10);
        assert!(f.is_idle());
    }

    // spec: SYNC-145, CHAT-420
    #[test]
    fn sync_145_a_file_whose_write_found_a_moved_folder_goes_back_to_the_queue_and_is_asked_for_again() {
        let mut files = Files::default();
        let w = want(1);
        files.enqueue(vec![w.clone()]);
        assert_eq!(files.next_fetches().len(), 1);
        files.arrived(&w.chat.account, &w.key, Ok(b"0123456789".to_vec()));
        let (taken, bytes) = files.next_write().unwrap();
        assert_eq!((taken.event_id.as_str(), bytes.len()), ("$e1", 10));
        assert!(files.next_fetches().is_empty(), "it is being written: not asked for");
        // the break: leave out the line of `requeue` that sets the status to `Queued`
        files.requeue(&w);
        assert_eq!(files.status_of(&w.chat, "$e1"), Some(&Status::Queued));
        assert_eq!(files.next_fetches().len(), 1, "asked for again, so that its folder is worked out again");
    }
}
