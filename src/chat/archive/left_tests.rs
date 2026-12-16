//! What a deletion could not clean is named, and a note that is left is never changed (CHAT-578, #1457): notes in a single-byte encoding are cleaned in it, notes in UTF-16, notes and
//! folders that cannot be read, and copies that cannot be written back are named in the lasting report of the purge.

use super::auto::{sync_room, Room};
use super::follow::{apply, redact_block, Redacted};
use super::open;
use super::purge::{after_deletion, scrub_trash_with, Left};
use super::render::anchor;
use super::save::tests::{consenting, demo_events, vault};
use super::NoteIo;
use crate::chat::fake::DEV;
use crate::chat::{Content, EventItem, Message, MsgKind};
use crate::git::purge::{pending, read_report, Reason, Remain};
use crate::vault::Vault;
use std::path::{Path, PathBuf};

/// The bytes of a text in Latin-1 (every character is below 256).
fn latin1(s: &str) -> Vec<u8> {
    s.chars().map(|c| u8::try_from(u32::from(c)).expect("a Latin-1 character")).collect()
}

/// The bytes of a text in UTF-16 with a byte order mark.
fn utf16(s: &str, le: bool) -> Vec<u8> {
    let mut out = if le { vec![0xff, 0xfe] } else { vec![0xfe, 0xff] };
    for u in s.encode_utf16() {
        out.extend(if le { u.to_le_bytes() } else { u.to_be_bytes() });
    }
    out
}

fn said(e: &EventItem, body: &str) -> EventItem {
    let mut e = e.clone();
    e.content = Content::Message(Message { kind: MsgKind::Text, body: body.into(), formatted: None, edited: false, attachment: None });
    e.reactions.clear();
    e
}

/// The archived room of two plain messages (the second one has umlauts): the vault, the note of their day, its text and the event that is deleted.
fn archived(tag: &str) -> (Vault, test_dir::TestDir, PathBuf, String, EventItem) {
    let mut events = demo_events("Back from lunch", "Merged");
    events[0] = said(&events[0], "Back from lunch");
    events[1] = said(&events[1], "Grüße vom Büro");
    let (mut v, d) = vault(tag);
    let mut entry = consenting();
    entry.auto_archive.push(super::AutoRoom { room: DEV.into(), since: 0, attachments: None });
    let room = Room { entry: &entry, room_id: DEV, room_name: "Development", folder: Path::new("Chat"), since: 0 };
    let note = sync_room(&mut v, &room, &events).unwrap()[0].path.clone();
    let text = std::fs::read_to_string(v.root.join(&note)).unwrap();
    (v, d, note, text, events[0].clone())
}

fn store(v: &Vault) -> PathBuf {
    NoteIo::purge_store(v).unwrap()
}

fn remain(note: &str, reason: Reason) -> Remain {
    Remain { note: note.into(), versions: 1, reason }
}

fn write(v: &Vault, rel: &str, bytes: &[u8]) {
    let p = v.root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, bytes).unwrap();
}

fn read(v: &Vault, rel: &str) -> Vec<u8> {
    std::fs::read(v.root.join(rel)).unwrap()
}

// spec: CHAT-578, DATA-026, CHAT-444
#[test]
fn chat_578_notes_in_a_single_byte_encoding_are_cleaned_in_it_the_note_itself_another_note_and_a_copy_in_the_trash() {
    // the break: in `scrub_notes_holding` read the note with `fsutil::read_to_string(..).ok()` (a note that is not UTF-8 is skipped), or in `clean_copy` leave out `decode_note` (the copy is skipped), or in `redact_block` write the note with `new.as_bytes()`
    let (mut v, _d, note, text, event) = archived("left-latin1");
    assert!(text.contains("Grüße vom Büro") && text.contains("Back from lunch"));
    let bytes = latin1(&text);
    let (other, trashed) = ("Mine/Copy.md".to_string(), format!(".trash/2026-11-28/{}", crate::vault::rel_to_string(&note)));
    for rel in [crate::vault::rel_to_string(&note), other.clone(), trashed.clone()] {
        write(&v, &rel, &bytes);
        assert!(std::str::from_utf8(&read(&v, &rel)).is_err(), "the file is not UTF-8");
    }
    assert_eq!(redact_block(&mut v, &note, &event.event_id).unwrap(), Redacted::Changed);
    let holds = |b: &[u8], p: &[u8]| b.windows(p.len()).any(|w| w == p);
    for rel in [crate::vault::rel_to_string(&note), other, trashed] {
        let now = read(&v, &rel);
        assert!(std::str::from_utf8(&now).is_err(), "{rel}: still not UTF-8");
        assert!(holds(&now, &latin1("Grüße vom Büro")), "{rel}: the other message is the same bytes");
        assert!(!holds(&now, b"Back from lunch"), "{rel}: the text is gone");
    }
    assert!(read_report(&store(&v)).is_none(), "nothing was left");
    let queued = pending(&store(&v));
    assert_eq!(queued.len(), 1);
    assert_eq!(queued[0].also.len(), 2, "the copy and the trash copy are queued for the history: {queued:?}");
}

// spec: CHAT-578, CHAT-571
#[test]
fn chat_578_a_utf16_note_with_the_block_id_is_named_and_stays_byte_for_byte_and_one_without_it_is_not_named() {
    // the break: in `seen_in` pass over a note that cannot be decoded (`Seen::Skip`), or leave out the UTF-16 forms in `vault::bytes_may_hold`
    let (mut v, _d, note, _text, event) = archived("left-utf16");
    let id = anchor(&event.event_id);
    let wide = |le| utf16(&format!("a copy\n\nhello ^{id}\n"), le);
    write(&v, "Wide LE.md", &wide(true));
    write(&v, "Wide BE.md", &wide(false));
    write(&v, "Other.md", &utf16("an unrelated note\n", true));
    write(&v, "Plain.md", b"an unrelated note\n");
    assert_eq!(redact_block(&mut v, &note, &event.event_id).unwrap(), Redacted::Changed);
    assert_eq!(read(&v, "Wide LE.md"), wide(true));
    assert_eq!(read(&v, "Wide BE.md"), wide(false));
    let report = read_report(&store(&v)).expect("the notes that were left are in the report");
    assert_eq!(report.remains, vec![remain("Wide BE.md", Reason::FileUndecodable), remain("Wide LE.md", Reason::FileUndecodable)], "only the two notes that hold the id are named");
    assert!(report.lines().iter().all(|l| !l.contains(&id) && !l.contains("Back from lunch")), "no text and no id: {:?}", report.lines());
    let queued = pending(&store(&v));
    assert!(queued[0].also.is_empty(), "a note that was left is not queued: {queued:?}");
    let open: Vec<String> = open::read(&store(&v)).unwrap().into_iter().map(|e| e.note).collect();
    assert_eq!(open, vec!["Wide BE.md".to_string(), "Wide LE.md".to_string()], "the two notes wait to be tried again");
}

// spec: CHAT-578
#[test]
fn chat_578_a_deletion_whose_own_note_cannot_be_read_names_the_note_changes_nothing_and_queues_nothing() {
    // the break: in `redact_block` return the error of `io.edit` (the deletion is then not named) or queue the deletion when the edit failed
    let (mut v, _d, note, text, event) = archived("left-own-utf16");
    let rel = crate::vault::rel_to_string(&note);
    write(&v, &rel, &utf16(&text, false));
    assert_eq!(redact_block(&mut v, &note, &event.event_id).unwrap(), Redacted::NotClean, "nothing was changed");
    assert_eq!(read(&v, &rel), utf16(&text, false), "byte for byte");
    assert_eq!(read_report(&store(&v)).unwrap().remains, vec![remain(&rel, Reason::FileUndecodable)]);
    assert!(pending(&store(&v)).is_empty(), "the note still holds the text: nothing is queued that a save would undo");
    // the same deletion twice is one entry
    redact_block(&mut v, &note, &event.event_id).unwrap();
    assert_eq!(read_report(&store(&v)).unwrap().remains.len(), 1);
}

// spec: CHAT-578, DATA-026
#[test]
fn chat_578_a_copy_that_its_encoding_cannot_hold_stays_byte_for_byte_and_is_named() {
    // the break: in `clean_copy` write the new text with `new.as_bytes()` when `encode_note` fails (the note would then be two encodings); the archive's own changes put only ASCII into a text, so the
    // test gives a change that does not
    let (v, _d, _note, _text, _event) = archived("left-unencodable");
    let copy = ".trash/2026-11-28/Chat/Day.md";
    let bytes = latin1("Grüße ^m-1\n");
    write(&v, copy, &bytes);
    let (mut files, mut also, mut left) = (vec![], vec![], Left::default());
    scrub_trash_with(&v.root, Path::new("Chat/Day.md"), "m-1", &|t| Some(t.replace("Grüße", "日本語")), &mut files, &mut also, &mut left).unwrap();
    assert_eq!(read(&v, copy), bytes);
    assert_eq!(left.remains, vec![remain(copy, Reason::FileUnencodable)]);
    assert!(also.is_empty());
    // a copy that no program touched is cleaned in its encoding
    scrub_trash_with(&v.root, Path::new("Chat/Day.md"), "m-1", &|t| Some(t.replace("Grüße", "Hallo")), &mut files, &mut also, &mut Left::default()).unwrap();
    assert_eq!(read(&v, copy), latin1("Hallo ^m-1\n"));
}

#[cfg(unix)]
mod unix {
    use super::super::follow::redact_text;
    use super::super::purge::scrub_notes_holding;
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// Gives a path its mode back when dropped, so the test folder can be removed.
    struct Restore(PathBuf);
    impl Drop for Restore {
        fn drop(&mut self) {
            let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755));
        }
    }

    // spec: CHAT-578
    #[test]
    fn chat_578_a_note_that_cannot_be_read_and_a_folder_that_cannot_be_listed_are_named() {
        // the break: in `seen_in` return `Seen::Skip` for a read error, or in `holding::notes_below_checked` leave out `unlisted.push` (the folder looks empty); the injected failure is a mode of 000
        let (v, _d, note, _text, event) = archived("left-unreadable");
        write(&v, "Locked.md", b"hello ^m-0\n");
        write(&v, "Closed/Inside.md", b"hello\n");
        let (locked, closed) = (v.root.join("Locked.md"), v.root.join("Closed"));
        let _restore = (Restore(locked.clone()), Restore(closed.clone()));
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0)).unwrap();
        std::fs::set_permissions(&closed, std::fs::Permissions::from_mode(0)).unwrap();
        if std::fs::read(&locked).is_ok() || std::fs::read_dir(&closed).is_ok() {
            return; // running as root: the mode holds nothing back
        }
        let (mut also, mut left) = (vec![], Left::default());
        scrub_notes_holding(&mut { v }, &closed.parent().unwrap().to_path_buf(), &note, &anchor(&event.event_id), &|t| redact_text(t, &event.event_id), &mut also, &mut left);
        assert_eq!(left.remains, vec![remain("Closed", Reason::FolderUnlisted), remain("Locked.md", Reason::NotRead)]);
        assert_eq!(left.open, vec![PathBuf::from("Locked.md")], "the note is tried again, the folder is only named");
        assert!(also.is_empty());
    }
}

/// The attachment of a deleted message, with `other` (a note of the person's, its path and bytes) beside it: whether the file is still there, and the report.
fn attachment_case(tag: &str, other: Option<(&str, Vec<u8>)>) -> (bool, Option<Vec<Remain>>, Vec<u8>) {
    let (mut v, _d) = vault(tag);
    let root = v.root.clone();
    let file = crate::media::save_bytes(&root, "pic.png", b"the message's own file", (2026, 11, 20)).unwrap();
    write(&v, "Chat/Day.md", b"x\n");
    if let Some((rel, bytes)) = &other {
        write(&v, rel, bytes);
    }
    let body = format!("![[{}]]", crate::vault::rel_to_string(&file));
    after_deletion(&mut v, Path::new("Chat/Day.md"), "$e:x", &body).unwrap();
    let after = other.map(|(rel, _)| read(&v, rel)).unwrap_or_default();
    (root.join(&file).exists(), read_report(&store(&v)).map(|r| r.remains), after)
}

// spec: CHAT-578, SEC-033
#[test]
fn chat_578_a_single_byte_note_decides_whether_it_names_the_file_and_one_that_cannot_be_read_keeps_it_and_is_named() {
    // the break: in `linked_elsewhere` read a note with `fsutil::read_to_string(..).ok()` (a single-byte note then counts as naming the file, or does not), or return `Link::Named` for a note that cannot be decoded
    let name = "pic.png";
    let (stays, report, _) = attachment_case("left-link-named", Some(("Mine.md", latin1(&format!("Grüße ![[{name}]]\n")))));
    assert!(stays && report.is_none(), "a Latin-1 note that names the file keeps it, without a report");
    let (stays, report, after) = attachment_case("left-link-not", Some(("Mine.md", latin1("Grüße, no picture here\n"))));
    assert!(!stays && report.is_none(), "a Latin-1 note that does not name it no longer keeps it");
    assert_eq!(after, latin1("Grüße, no picture here\n"));
    let wide = utf16("hello ^m-0\n", true);
    let (stays, report, after) = attachment_case("left-link-utf16", Some(("Wide.md", wide.clone())));
    assert!(stays, "a note that cannot be read may use the file: it stays");
    assert_eq!(report.unwrap().iter().map(|r| r.reason).collect::<Vec<_>>(), vec![Reason::FileKept]);
    assert_eq!(after, wide);
    let (stays, report, _) = attachment_case("left-link-utf16-named", Some(("Wide.md", utf16(&format!("see {name}"), false))));
    assert!(stays && report.is_none(), "a UTF-16 note whose bytes name the file keeps it without a report");
    let (stays, report, _) = attachment_case("left-link-txt", Some(("Notes.txt", latin1(&format!("Grüße {name}\n")))));
    assert!(stays && report.is_none(), "a text file in Latin-1 that names the file keeps it, without a report");
    let (stays, report, _) = attachment_case("left-link-txt-not", Some(("Notes.txt", latin1("Grüße only\n"))));
    assert!(!stays && report.is_none(), "one that does not name it does not keep it");
    let (stays, report, _) = attachment_case("left-link-txt-binary", Some(("Notes.txt", vec![0, 1, 2, 0xff, 0])));
    assert!(stays && report.unwrap().iter().map(|r| r.reason).collect::<Vec<_>>() == vec![Reason::FileKept], "a text file that cannot be read is doubt: the file stays and is named");
    let (stays, report, _) = attachment_case("left-link-none", None);
    assert!(!stays && report.is_none());
}

/// A vault whose first change of a note fails, as when another program holds the note: everything else is the vault's own.
struct FailFirst {
    v: Vault,
    fail: std::cell::Cell<bool>,
}

impl NoteIo for FailFirst {
    fn vault(&self) -> &Vault {
        &self.v
    }
    fn open_text(&self, rel: &Path) -> Option<&str> {
        NoteIo::open_text(&self.v, rel)
    }
    fn create(&mut self, rel: &Path, text: &str) -> std::io::Result<PathBuf> {
        NoteIo::create(&mut self.v, rel, text)
    }
    fn edit(&mut self, rel: &Path, f: &dyn Fn(&str) -> Option<String>) -> std::io::Result<bool> {
        if self.fail.replace(false) {
            return Err(std::io::Error::other("injected: the note was held by another program"));
        }
        NoteIo::edit(&mut self.v, rel, f)
    }
    fn save_media(&mut self, dir: &Path, name: &str, data: &[u8]) -> std::io::Result<PathBuf> {
        NoteIo::save_media(&mut self.v, dir, name, data)
    }
    fn forget_undo(&mut self, rel: &Path) {
        NoteIo::forget_undo(&mut self.v, rel);
    }
    fn forget_text(&mut self, texts: &[String]) {
        NoteIo::forget_text(&mut self.v, texts);
    }
    fn purge_store(&self) -> std::io::Result<PathBuf> {
        NoteIo::purge_store(&self.v)
    }
}

fn gone(e: &EventItem) -> EventItem {
    let mut e = e.clone();
    e.content = Content::Redacted;
    e.reactions.clear();
    e
}

// spec: CHAT-578, OWN-016
#[test]
fn chat_578_a_deletion_that_failed_once_through_the_room_sync_leaves_the_old_note_or_the_whole_deletion_never_message_deleted_without_a_queue_entry() {
    // the break: in `auto::sync_room` go on and write the note after `Standing::NotClean` (the write then makes the block "Message deleted" and nothing is queued), or in `follow::redact_block` return `Redacted::Unchanged` for a failed edit
    let mut events = demo_events("Back from lunch", "Merged");
    events[0] = said(&events[0], "Back from lunch");
    let (v, _d) = vault("left-flaky-sync");
    let mut entry = consenting();
    entry.auto_archive.push(super::AutoRoom { room: DEV.into(), since: 0, attachments: None });
    let mut io = FailFirst { v, fail: std::cell::Cell::new(false) };
    let room = Room { entry: &entry, room_id: DEV, room_name: "Development", folder: Path::new("Chat"), since: 0 };
    let note = sync_room(&mut io, &room, &events).unwrap()[0].path.clone();
    let before = read(&io.v, &crate::vault::rel_to_string(&note));
    let mut deleted = events.clone();
    deleted[0] = gone(&events[0]);
    io.fail.set(true);
    let err = sync_room(&mut io, &room, &deleted).unwrap_err();
    assert!(err.contains("was not written"), "{err}");
    assert_eq!(read(&io.v, &crate::vault::rel_to_string(&note)), before, "the note is as it was: not a byte of it was written");
    assert!(pending(&store(&io.v)).is_empty(), "nothing is queued while the note holds the text");
    assert_eq!(open::read(&store(&io.v)).unwrap().len(), 1, "the deletion waits to be tried again");
    assert_eq!(read_report(&store(&io.v)).unwrap().remains.len(), 1);
    // the next news of the room (or the retry) makes the whole deletion: the block, and the queue entry
    sync_room(&mut io, &room, &deleted).unwrap();
    let after = String::from_utf8(read(&io.v, &crate::vault::rel_to_string(&note))).unwrap();
    assert!(after.contains("*Message deleted*") && !after.contains("Back from lunch"), "{after}");
    assert_eq!(pending(&store(&io.v)).len(), 1, "queued for the history with the block");
}

// spec: CHAT-578
#[test]
fn chat_578_an_event_of_another_kind_for_a_note_that_is_not_clean_is_not_written_into_it() {
    // the break: in `follow::apply` write the events that are no deletions without looking at `not_clean`
    let mut events = demo_events("Back from lunch", "Merged");
    events[0] = said(&events[0], "Back from lunch");
    let (v, _d) = vault("left-apply-blocked");
    let mut entry = consenting();
    entry.auto_archive.push(super::AutoRoom { room: DEV.into(), since: 0, attachments: None });
    let mut io = FailFirst { v, fail: std::cell::Cell::new(false) };
    let room = Room { entry: &entry, room_id: DEV, room_name: "Development", folder: Path::new("Chat"), since: 0 };
    let note = sync_room(&mut io, &room, &events).unwrap()[0].path.clone();
    let before = read(&io.v, &crate::vault::rel_to_string(&note));
    // one batch: an edit of the second message, and the deletion of the first, which fails once
    let mut edited = said(&events[1], "Edited text");
    if let Content::Message(m) = &mut edited.content {
        m.edited = true;
    }
    io.fail.set(true);
    let written = apply(&mut io, &entry, &[edited.clone(), gone(&events[0])]).unwrap();
    assert!(written.is_empty(), "{written:?}");
    assert_eq!(read(&io.v, &crate::vault::rel_to_string(&note)), before, "the edit was not written into the note that is not clean");
    // the retry cleans the note, the deletion is queued, and the edit comes with its own delivery
    open::retry(&mut io).unwrap();
    assert!(open::read(&store(&io.v)).unwrap().is_empty() && pending(&store(&io.v)).len() == 1);
    apply(&mut io, &entry, &[edited]).unwrap();
    let after = String::from_utf8(read(&io.v, &crate::vault::rel_to_string(&note))).unwrap();
    assert!(after.contains("Edited text") && after.contains("*Message deleted*"), "{after}");
}

// spec: CHAT-578
#[test]
fn chat_578_a_note_that_was_saved_as_utf8_again_or_moved_is_cleaned_by_the_retry_and_its_history_is_queued_and_the_list_names_no_text() {
    // the break: in `open::retry_one` leave the entry when the note moved (the note is then never found), or queue nothing when the retry worked
    let (mut v, _d, note, text, event) = archived("left-retry");
    let rel = crate::vault::rel_to_string(&note);
    write(&v, &rel, &utf16(&text, true));
    assert_eq!(redact_block(&mut v, &note, &event.event_id).unwrap(), Redacted::NotClean);
    let dir = store(&v);
    let entries = open::read(&dir).unwrap();
    assert_eq!((entries.len(), entries[0].note.as_str(), entries[0].event_id.as_str()), (1, rel.as_str(), event.event_id.as_str()));
    let on_disk = std::fs::read_to_string(dir.join("open-deletions.json")).unwrap();
    assert!(!on_disk.contains("Back from lunch"), "no text in the list: {on_disk}");
    // still unreadable: the entry stays, the report has no second line, and nothing is queued
    let lines = read_report(&dir).unwrap().lines();
    open::retry(&mut v).unwrap();
    assert_eq!(open::read(&dir).unwrap().len(), 1);
    assert_eq!(read_report(&dir).unwrap().lines(), lines);
    assert!(pending(&dir).is_empty());
    // the note was saved as UTF-8 again, in another place: found by the block id, cleaned, queued, and the entry goes
    std::fs::remove_file(v.root.join(&rel)).unwrap();
    write(&v, "Moved/Day.md", text.as_bytes());
    open::retry(&mut v).unwrap();
    assert!(open::read(&dir).unwrap().is_empty());
    let queued = pending(&dir);
    assert_eq!((queued.len(), queued[0].note.as_str()), (1, "Moved/Day.md"));
    let now = String::from_utf8(read(&v, "Moved/Day.md")).unwrap();
    assert!(now.contains("*Message deleted*") && !now.contains("Back from lunch"), "{now}");
    // a deletion that nothing holds any more is dropped
    open::add(&dir, Path::new("Gone.md"), "$nobody:x", 1).unwrap();
    open::retry(&mut v).unwrap();
    assert!(open::read(&dir).unwrap().is_empty());
}

// spec: CHAT-578
#[test]
fn chat_578_the_list_of_open_deletions_is_read_like_the_questions_an_unreadable_file_is_an_error_and_a_damaged_one_is_set_aside() {
    // the break: in `open::read` return an empty list for a file that cannot be read, or write over a damaged one without `set_aside`
    let d = test_dir::TestDir::new("left-open-file");
    assert_eq!(open::count(&d), Some(0));
    open::add(&d, Path::new("A.md"), "$e:x", 5).unwrap();
    open::add(&d, Path::new("A.md"), "$e:x", 9).unwrap();
    assert_eq!(open::read(&d).unwrap(), vec![open::Entry { note: "A.md".into(), event_id: "$e:x".into(), time: 5 }], "once, the first time stays");
    std::fs::write(d.join("open-deletions.json"), b"{ not json").unwrap();
    assert_eq!(open::read(&d).unwrap(), vec![]);
    assert_eq!(open::damaged(&d).len(), 1, "what was damaged is kept");
    std::fs::create_dir(d.join("open-deletions.json")).unwrap();
    assert!(open::read(&d).is_err() && open::add(&d, Path::new("B.md"), "$f:x", 1).is_err() && open::count(&d).is_none(), "a file that cannot be read is an error, nothing is written over it");
}
