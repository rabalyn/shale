//! What a deletion could not clean is named, and a note that is left is never changed (CHAT-578, #1457): notes in a single-byte encoding are cleaned in it, notes in UTF-16, notes and
//! folders that cannot be read, and copies that cannot be written back are named in the lasting report of the purge.

use super::auto::{sync_room, Room};
use super::follow::{apply, delete_first, redact_block, Acct, Follow, Redacted, Standing};
use super::open;
use super::purge::{after_deletion, scrub_trash_with, Left};
use super::render::anchor;
use super::save::tests::{consenting, demo_events, vault};
use super::NoteIo;
use crate::chat::fake::DEV;
use crate::chat::{Content, EventItem, Message, MsgKind};
use crate::git::drives;
use crate::git::purge::open as list;
use crate::git::purge::{pending, read_report, Reason, Remain};
use crate::vault::Vault;
use std::path::{Path, PathBuf};

/// The bytes of a text in Latin-1.
fn latin1(s: &str) -> Vec<u8> {
    // (a character that Latin-1 does not have, like the dash of a title, becomes a question mark: the tests look at the bytes of the other characters)
    s.chars().map(|c| u8::try_from(u32::from(c)).unwrap_or(b'?')).collect()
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
    let open: Vec<String> = list::read(&store(&v)).unwrap().into_iter().map(|e| e.note).collect();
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
    scrub_trash_with(crate::git::TreeGuard::shared_test(), &v.root, (Path::new("Chat/Day.md"), "m-1"), &|t| Some(t.replace("Grüße", "日本語")), &mut files, &mut also, &mut left).unwrap();
    assert_eq!(read(&v, copy), bytes);
    assert_eq!(left.remains, vec![remain(copy, Reason::FileUnencodable)]);
    assert!(also.is_empty());
    // a copy that no program touched is cleaned in its encoding
    scrub_trash_with(crate::git::TreeGuard::shared_test(), &v.root, (Path::new("Chat/Day.md"), "m-1"), &|t| Some(t.replace("Grüße", "Hallo")), &mut files, &mut also, &mut Left::default()).unwrap();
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
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o0)).unwrap();
        std::fs::set_permissions(&closed, std::fs::Permissions::from_mode(0o0)).unwrap();
        if std::fs::read(&locked).is_ok() || std::fs::read_dir(&closed).is_ok() {
            return; // running as root: the mode holds nothing back
        }
        let (mut also, mut left) = (vec![], Left::default());
        scrub_notes_holding(&mut { v }, closed.parent().unwrap(), &note, &anchor(&event.event_id), &|t| redact_text(t, &event.event_id), &mut also, &mut left);
        assert_eq!(left.remains, vec![remain("Closed", Reason::FolderUnlisted), remain("Locked.md", Reason::NotRead)]);
        assert_eq!(left.open, vec![PathBuf::from("Locked.md")], "the note is tried again, the folder is only named");
        assert!(also.is_empty());
    }
}

/// The attachment of a deleted message, with `other` (a note of the person's, its path and bytes) beside it: whether the file is still there, and the report.
fn attachment_case(tag: &str, other: Option<(&str, Vec<u8>)>) -> (bool, Option<Vec<Remain>>, Vec<u8>) {
    let (mut v, _d) = vault(tag);
    let root = v.root.clone();
    let file = crate::media::save_bytes(crate::git::TreeGuard::shared_test(), &root, "pic.png", b"the message's own file", (2026, 11, 20)).unwrap();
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
    // (the file `media::save_bytes` makes of `pic.png` on that day)
    let name = "261120_pic.png";
    let (stays, report, _) = attachment_case("left-link-named", Some(("Mine.md", latin1(&format!("Grüße ![[{name}]]\n")))));
    assert!(stays && report.is_none(), "a Latin-1 note that names the file keeps it, without a report: {stays} {report:?}");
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

/// The vault of [`vault`] with the drive `Far` in it, which holds the note `Mine.md`, noted as one of its own. Dropping it forgets the drive.
struct WithDrive {
    v: Vault,
    _d: test_dir::TestDir,
    beside: test_dir::TestDir,
}

impl WithDrive {
    fn new(tag: &str, mine: &str) -> WithDrive {
        let (v, _d) = vault(tag);
        write(&v, "Far/Mine.md", mine.as_bytes());
        drives::testing::mount(&v.root.join("Far"));
        drives::note_listed(&v.root, || Ok(b"Far/Mine.md\0".to_vec())).unwrap();
        WithDrive { v: reopened(&v), _d, beside: test_dir::TestDir::new(&format!("{tag}-beside")) }
    }

    /// The drive is away: nothing is at its place, or an empty folder.
    fn unplug(&mut self, mount_point: bool) {
        let far = self.v.root.join("Far");
        drives::testing::unmount(&far);
        std::fs::rename(&far, self.beside.join("Far")).unwrap();
        if mount_point {
            std::fs::create_dir(&far).unwrap();
        }
        self.v = reopened(&self.v);
    }

    fn plug_in(&mut self) {
        let far = self.v.root.join("Far");
        if far.exists() {
            std::fs::remove_dir(&far).unwrap();
        }
        std::fs::rename(self.beside.join("Far"), &far).unwrap();
        drives::testing::mount(&far);
        self.v = reopened(&self.v);
    }
}

impl Drop for WithDrive {
    fn drop(&mut self) {
        drives::testing::unmount(&self.v.root.join("Far"));
    }
}

// spec: CHAT-586, SEC-033
#[test]
fn chat_586_the_saved_file_stays_while_a_drive_is_away_and_the_retry_decides_when_it_is_back() {
    // the break: let `holding::notes_of_vault` leave out `drives::not_seen` (the file is removed at once), or leave `add_with` out of `after_deletion` (the entry goes, and the file is never looked at again)
    for (tag, mount_point, named) in [("away-gone", false, false), ("away-empty", true, false), ("away-gone-named", false, true), ("away-empty-named", true, true)] {
        let mut w = WithDrive::new(tag, if named { "my words ![[261120_pic.png]]\n" } else { "my words\n" });
        let root = w.v.root.clone();
        let file = crate::media::save_bytes(crate::git::TreeGuard::shared_test(), &root, "pic.png", b"the message's own file", (2026, 11, 20)).unwrap();
        let key = crate::vault::rel_to_string(&file);
        assert!(key.ends_with("261120_pic.png"), "{key}");
        write(&w.v, "Chat/Day.md", b"x\n");
        w.unplug(mount_point);
        let dir = store(&w.v);
        assert!(after_deletion(&mut w.v, Path::new("Chat/Day.md"), "$e:x", &format!("![[{key}]]")).unwrap(), "{tag}: it waits");
        let waits = |v: &Vault, when: &str| {
            assert!(root.join(&file).exists(), "{tag}, {when}: the file stays");
            let open = list::read(&dir).unwrap();
            assert_eq!(open.iter().map(|e| (e.note.as_str(), e.files.clone())).collect::<Vec<_>>(), [("Chat/Day.md", vec![key.clone()])], "{tag}, {when}");
            assert!(pending(&store(v)).iter().all(|r| r.files.is_empty()), "{tag}, {when}: the history is not to lose the file");
        };
        waits(&w.v, "at first");
        let remains = read_report(&dir).unwrap().remains;
        assert!(remains.contains(&remain(&key, Reason::FileKept)) && remains.contains(&remain("Far", Reason::FolderUnlisted)), "{tag}: {remains:?}");
        open::retry(&mut w.v).unwrap();
        waits(&w.v, "after a retry while it is away");
        w.plug_in();
        open::retry(&mut w.v).unwrap();
        assert!(list::read(&dir).unwrap().is_empty(), "{tag}: the deletion is done");
        assert_eq!(root.join(&file).exists(), named, "{tag}: the note of the drive decides");
        assert_eq!(pending(&dir).iter().any(|r| r.files.contains(&key)), !named, "{tag}");
    }
}

// spec: CHAT-586
#[test]
fn chat_586_a_deletion_while_every_drive_is_there_ends_at_once_as_before() {
    let mut w = WithDrive::new("away-not", "my words\n");
    let root = w.v.root.clone();
    let file = crate::media::save_bytes(crate::git::TreeGuard::shared_test(), &root, "pic.png", b"the message's own file", (2026, 11, 20)).unwrap();
    write(&w.v, "Chat/Day.md", b"x\n");
    let body = format!("![[{}]]", crate::vault::rel_to_string(&file));
    assert!(!after_deletion(&mut w.v, Path::new("Chat/Day.md"), "$e:x", &body).unwrap());
    assert!(!root.join(&file).exists() && list::read(&store(&w.v)).unwrap().is_empty() && read_report(&store(&w.v)).is_none());
}

// spec: CHAT-586, CHAT-578
#[test]
fn chat_586_a_cleaned_note_keeps_its_entry_until_the_drive_was_looked_at_and_a_copy_on_it_is_cleaned_then() {
    // the break: in `follow::redact_block` go on to `remove_for` although `after_deletion` says that it waits, or in `find_holders` walk without the drives that are away (the retry ends)
    let (v, _d, note, text, event) = archived("away-copy");
    write(&v, "Far/Mine.md", text.as_bytes());
    drives::testing::mount(&v.root.join("Far"));
    drives::note_listed(&v.root, || Ok(b"Far/Mine.md\0".to_vec())).unwrap();
    let mut w = WithDrive { v, _d, beside: test_dir::TestDir::new("away-copy-beside") };
    w.unplug(true);
    let dir = store(&w.v);
    assert_eq!(redact_block(&mut w.v, &note, &event.event_id).unwrap(), Redacted::Changed);
    assert_eq!(list::read(&dir).unwrap().len(), 1);
    open::retry(&mut w.v).unwrap();
    assert_eq!(list::read(&dir).unwrap().len(), 1, "it is not known that nothing holds the message");
    w.plug_in();
    open::retry(&mut w.v).unwrap();
    assert!(list::read(&dir).unwrap().is_empty());
    let mine = String::from_utf8(read(&w.v, "Far/Mine.md")).unwrap();
    assert!(mine.contains("*Message deleted*") && !mine.contains("Back from lunch"), "{mine}");
}

/// A vault whose first change of a note fails, as when another program holds the note: everything else is the vault's own.
struct FailFirst {
    v: Vault,
    fail: std::cell::Cell<bool>,
}

impl NoteIo for FailFirst {
    fn tree(&self) -> std::io::Result<&crate::git::TreeGuard> {
        Ok(crate::git::TreeGuard::shared_test())
    }
    fn vault(&self) -> &Vault {
        &self.v
    }
    fn open_text(&self, rel: &Path) -> Option<&str> {
        NoteIo::open_text(&self.v, rel)
    }
    fn create(&mut self, rel: &Path, text: &str) -> std::io::Result<PathBuf> {
        NoteIo::create(&mut self.v, rel, text)
    }
    fn edit(&mut self, rel: &Path, f: &dyn Fn(&crate::git::TreeGuard, &str) -> Option<String>) -> std::io::Result<bool> {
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
    assert!(err.to_string().contains("was not written"), "{err}");
    assert!(err.written.is_empty() && err.ran, "the room was looked at: {err:?}");
    assert_eq!(read(&io.v, &crate::vault::rel_to_string(&note)), before, "the note is as it was: not a byte of it was written");
    assert!(pending(&store(&io.v)).is_empty(), "nothing is queued while the note holds the text");
    assert_eq!(list::read(&store(&io.v)).unwrap().len(), 1, "the deletion waits to be tried again");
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
    assert!(list::read(&store(&io.v)).unwrap().is_empty() && pending(&store(&io.v)).len() == 1);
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
    let entries = list::read(&dir).unwrap();
    assert_eq!((entries.len(), entries[0].note.as_str(), entries[0].event_id.as_str()), (1, rel.as_str(), event.event_id.as_str()));
    let on_disk = std::fs::read_to_string(dir.join("open-deletions.json")).unwrap();
    assert!(!on_disk.contains("Back from lunch"), "no text in the list: {on_disk}");
    // still unreadable: the entry stays, the report has no second line, and nothing is queued
    let lines = read_report(&dir).unwrap().lines();
    open::retry(&mut v).unwrap();
    assert_eq!(list::read(&dir).unwrap().len(), 1);
    assert_eq!(read_report(&dir).unwrap().lines(), lines);
    assert!(pending(&dir).is_empty());
    // the note was saved as UTF-8 again, in another place: found by the block id, cleaned, queued, and the entry goes
    std::fs::remove_file(v.root.join(&rel)).unwrap();
    write(&v, "Moved/Day.md", text.as_bytes());
    open::retry(&mut v).unwrap();
    assert!(list::read(&dir).unwrap().is_empty());
    let queued = pending(&dir);
    // (both are queued: the note that was changed, and the path of the entry with the moved note as a copy; the second finds nothing to do in the history that the first cleaned)
    let mut notes: Vec<&str> = queued.iter().map(|q| q.note.as_str()).collect();
    notes.sort();
    let mut want = vec!["Moved/Day.md", rel.as_str()];
    want.sort();
    assert_eq!(notes, want, "{queued:?}");
    assert!(queued.iter().all(|q| q.event_id == event.event_id), "{queued:?}");
    let now = String::from_utf8(read(&v, "Moved/Day.md")).unwrap();
    assert!(now.contains("*Message deleted*") && !now.contains("Back from lunch"), "{now}");
    // a deletion that nothing holds any more is dropped
    list::add(&dir, Path::new("Gone.md"), "$nobody:x", 1).unwrap();
    open::retry(&mut v).unwrap();
    assert!(list::read(&dir).unwrap().is_empty());
}

// spec: CHAT-578
#[test]
fn chat_578_the_list_of_open_deletions_is_read_like_the_questions_an_unreadable_file_is_an_error_and_a_damaged_one_is_set_aside() {
    // the break: in `list::read` return an empty list for a file that cannot be read, or write over a damaged one without `set_aside`
    let d = test_dir::TestDir::new("left-open-file");
    assert_eq!(list::count(&d), Some(0));
    list::add(&d, Path::new("A.md"), "$e:x", 5).unwrap();
    list::add(&d, Path::new("A.md"), "$e:x", 9).unwrap();
    assert_eq!(list::read(&d).unwrap(), vec![list::Entry { note: "A.md".into(), event_id: "$e:x".into(), time: 5, files: vec![] }], "once, the first time stays");
    std::fs::write(d.join("open-deletions.json"), b"{ not json").unwrap();
    assert_eq!(list::read(&d).unwrap(), vec![]);
    assert_eq!(list::damaged(&d).len(), 1, "what was damaged is kept");
    std::fs::create_dir(d.join("open-deletions.json")).unwrap();
    assert!(list::read(&d).is_err() && list::add(&d, Path::new("B.md"), "$f:x", 1).is_err() && list::count(&d).is_none(), "a file that cannot be read is an error, nothing is written over it");
}

/// The vault of the test again, as it is on the disk now: a note that was written as UTF-16 is one that cannot be read.
fn reopened(v: &Vault) -> Vault {
    Vault::open(&v.root).unwrap()
}

// spec: CHAT-578
#[test]
fn chat_578_the_retry_keeps_an_entry_while_a_note_that_cannot_be_read_may_hold_the_message_and_ends_when_it_does_not() {
    // the break: in `open::retry_one` remove the entry although `holders.unknown` (the note is then never looked at again), or in `purge::find_holders` pass over a note that cannot be decoded
    let (mut v, _d, note, _text, event) = archived("left-retry-unknown");
    assert_eq!(redact_block(&mut v, &note, &event.event_id).unwrap(), Redacted::Changed);
    let dir = store(&v);
    assert!(list::read(&dir).unwrap().is_empty());
    // an entry of the list, and a note that cannot be read and may hold the message
    list::add(&dir, &note, &event.event_id, 1).unwrap();
    write(&v, "Wide.md", &utf16(&format!("a copy ^{}\n", anchor(&event.event_id)), true));
    open::retry(&mut v).unwrap();
    assert_eq!(list::read(&dir).unwrap().len(), 1, "it is not known that nothing holds the message");
    // the note is gone: nothing holds it, what follows the change is done once more and the entry goes
    std::fs::remove_file(v.root.join("Wide.md")).unwrap();
    open::retry(&mut v).unwrap();
    assert!(list::read(&dir).unwrap().is_empty());
    assert_eq!(pending(&dir).len(), 1);
}

// spec: CHAT-578
#[test]
fn chat_578_a_message_that_moved_to_another_note_is_cleaned_there_and_the_old_note_is_not_touched() {
    // the break: in `open::retry_one` take `Unchanged` of the note of the entry for "done" (the note that now holds the message is then never cleaned)
    let (mut v, _d, note, text, event) = archived("left-retry-moved");
    let rel = crate::vault::rel_to_string(&note);
    write(&v, &rel, &utf16(&text, true));
    assert_eq!(redact_block(&mut v, &note, &event.event_id).unwrap(), Redacted::NotClean);
    // the old note is a plain note now; the message is in another one
    write(&v, &rel, b"just a note\n");
    write(&v, "Moved/Copy.md", text.as_bytes());
    let dir = store(&v);
    open::retry(&mut v).unwrap();
    let moved = String::from_utf8(read(&v, "Moved/Copy.md")).unwrap();
    assert!(moved.contains("*Message deleted*") && !moved.contains("Back from lunch"), "{moved}");
    assert_eq!(read(&v, &rel), b"just a note\n", "the old note is as it was");
    assert!(list::read(&dir).unwrap().is_empty());
    assert!(pending(&dir).iter().any(|r| r.note == "Moved/Copy.md"));
}

// spec: CHAT-578
#[test]
fn chat_578_a_retry_over_a_block_that_reads_deleted_ends_and_queues_the_history_once() {
    // the break: in `purge::find_holders` count a note as holding the message because it has the block id (a deleted block has it): the retry then never ends
    let (mut v, _d, note, _text, event) = archived("left-retry-deleted");
    assert_eq!(redact_block(&mut v, &note, &event.event_id).unwrap(), Redacted::Changed);
    let dir = store(&v);
    list::add(&dir, &note, &event.event_id, 1).unwrap();
    open::retry(&mut v).unwrap();
    assert!(list::read(&dir).unwrap().is_empty(), "nothing holds the message undeleted");
    assert_eq!(pending(&dir).len(), 1, "the deletion is queued once");
    open::retry(&mut v).unwrap();
    assert!(list::read(&dir).unwrap().is_empty() && pending(&dir).len() == 1);
}

// spec: CHAT-578
#[test]
fn chat_578_a_queue_that_failed_after_the_note_was_changed_is_made_by_the_retry() {
    // the break: in `follow::redact_block` write the entry of the list after the change of the note, or remove it before `after_deletion` has returned
    let (mut v, _d, note, _text, event) = archived("left-retry-queue");
    let dir = store(&v);
    // a queue that cannot be written: a folder where its file is
    std::fs::create_dir_all(dir.join("pending.json")).unwrap();
    assert!(redact_block(&mut v, &note, &event.event_id).is_err(), "the queue could not be written");
    let now = String::from_utf8(read(&v, &crate::vault::rel_to_string(&note))).unwrap();
    assert!(now.contains("*Message deleted*"), "the note was changed");
    assert_eq!(list::read(&dir).unwrap().len(), 1, "the deletion stays in the list");
    assert!(pending(&dir).is_empty());
    std::fs::remove_dir(dir.join("pending.json")).unwrap();
    open::retry(&mut v).unwrap();
    assert!(list::read(&dir).unwrap().is_empty());
    assert_eq!(pending(&dir).len(), 1, "the retry queued it");
}

// spec: CHAT-578
#[test]
fn chat_578_two_deletions_in_one_note_that_cannot_be_read_give_two_entries_and_one_line_of_the_report() {
    // the break: in `follow::delete_first` leave the loop after the first deleted message of a note that cannot be read
    let (v, _d, note, text, first) = archived("left-two");
    let second = said(&demo_events("Back from lunch", "Merged")[1], "Grüße vom Büro");
    write(&v, &crate::vault::rel_to_string(&note), &utf16(&text, false));
    let mut v = reopened(&v);
    let events = [gone(&first), gone(&second)];
    let refs: Vec<&EventItem> = events.iter().collect();
    assert_eq!(delete_first(&mut v, &note, &refs).unwrap(), Standing::NotClean);
    let mut ids: Vec<String> = list::read(&store(&v)).unwrap().into_iter().map(|e| e.event_id).collect();
    ids.sort();
    let mut want = vec![first.event_id.clone(), second.event_id.clone()];
    want.sort();
    assert_eq!(ids, want);
    assert_eq!(read_report(&store(&v)).unwrap().remains.len(), 1, "one line for the note");
}

// spec: CHAT-578, CHAT-438
#[test]
fn chat_578_a_touched_event_whose_note_is_utf16_is_asked_for_and_named_and_the_catch_up_looks_for_its_block_id() {
    // the break: in `Follow::collect` keep only the touched events that `index.in_archive` knows, or leave the block ids of the unreadable notes out of the anchors of the catch-up
    let (v, _d, note, text, event) = archived("left-follow");
    write(&v, &crate::vault::rel_to_string(&note), &utf16(&text, true));
    let mut v = reopened(&v);
    let mut entry = consenting();
    entry.auto_archive.push(super::AutoRoom { room: DEV.into(), since: 0, attachments: None });
    let mut follow = Follow::default();
    follow.touched(&entry.id, DEV, vec![event.event_id.clone()]);
    let accounts = [Acct { entry: &entry, ready: true }];
    let plan = follow.plan(&v, &accounts, std::time::Instant::now());
    assert!(plan.iter().any(|(_, c)| matches!(c, crate::chat::ChatCommand::ArchiveRefresh { events, .. } if events.contains(&event.event_id))), "{plan:?}");
    follow.answered(&entry.id, vec![]);
    let plan = follow.plan(&v, &accounts, std::time::Instant::now());
    assert!(plan.iter().any(|(_, c)| matches!(c, crate::chat::ChatCommand::ArchiveCatchUp { anchors, .. } if anchors.contains(&anchor(&event.event_id)))), "{plan:?}");
    // the answer: the note is named, not changed
    assert!(apply(&mut v, &entry, &[gone(&event)]).unwrap().is_empty());
    assert_eq!(read(&v, &crate::vault::rel_to_string(&note)), utf16(&text, true));
    assert_eq!(list::read(&store(&v)).unwrap().len(), 1);
    assert_eq!(read_report(&store(&v)).unwrap().remains.len(), 1);
}

// spec: CHAT-578
#[test]
fn chat_578_a_stuck_day_does_not_stop_the_others_what_was_written_is_returned_and_the_failure_reads_the_same_each_time() {
    // the break: in `auto::sync_room` return the first error with `?` (the days after it are not written and `written` is lost), or put the time or a count into the message
    let e0 = said(&demo_events("Back from lunch", "Merged")[0], "Back from lunch");
    let mut e1 = said(&demo_events("Back from lunch", "Merged")[1], "Second day");
    e1.ts = e0.ts + 2 * 86_400;
    let mut e2 = said(&e1, "Third day");
    e2.event_id = "$third:x".into();
    e2.ts = e0.ts + 4 * 86_400;
    let (v, _d) = vault("left-stuck-day");
    let mut entry = consenting();
    entry.auto_archive.push(super::AutoRoom { room: DEV.into(), since: 0, attachments: None });
    let room = Room { entry: &entry, room_id: DEV, room_name: "Development", folder: Path::new("Chat"), since: 0 };
    let mut io = v;
    let first = sync_room(&mut io, &room, &[e0.clone(), e1.clone()]).unwrap();
    // the note of the first day cannot be read any more
    let first_day = first.iter().map(|w| w.path.clone()).min().unwrap();
    let text_of_first = std::fs::read_to_string(io.root.join(&first_day)).unwrap();
    write(&io, &crate::vault::rel_to_string(&first_day), &utf16(&text_of_first, true));
    let mut io = reopened(&io);
    let events = [gone(&e0), e1.clone(), e2.clone()];
    let told = |io: &mut Vault| sync_room(io, &room, &events).unwrap_err();
    let p = told(&mut io);
    assert!(p.ran && p.written.iter().any(|w| w.created), "the third day was written: {p:?}");
    assert_eq!(p.failed.len(), 1, "{p:?}");
    assert!(p.failed[0].contains("was not written"), "{p:?}");
    assert_eq!(read(&io, &crate::vault::rel_to_string(&first_day)), utf16(&text_of_first, true), "the stuck note is as it was");
    // (the same failure reads the same: the window tells it once)
    let again = told(&mut io);
    assert_eq!(again.failed, p.failed);
}

/// The text of a note with the marker that makes Shale's own reading of it fail under test (DATA-034, `vault::PANIC_MARKER`): its bytes decode well.
fn failing(text: &str) -> String {
    format!("{text}\n{}\n", crate::vault::PANIC_MARKER)
}

// spec: CHAT-578, DATA-034
#[test]
fn chat_578_a_note_that_shales_own_reading_failed_on_is_not_written_named_kept_in_the_list_and_cleaned_by_the_retry_when_it_reads_again() {
    // the break: in `purge::why_left` leave out `read_failed` (the note is named as one that could not be changed), or in `follow::delete_first` take `text_of` of the index (an empty text) for a clean note, or write it in `redact_block` with a writer that has no `refuse_failed_read`
    let (v, _d, note, text, event) = archived("left-read-failed");
    let rel = crate::vault::rel_to_string(&note);
    let bad = failing(&text);
    write(&v, &rel, bad.as_bytes());
    let mut v = reopened(&v);
    assert!(v.read_failed(&note), "the reading of the vault failed on it");
    let dir = store(&v);
    assert_eq!(delete_first(&mut v, &note, &[&gone(&event)]).unwrap(), Standing::NotClean);
    assert_eq!(read(&v, &rel), bad.as_bytes(), "byte for byte");
    assert_eq!(read_report(&dir).unwrap().remains, vec![remain(&rel, Reason::ReadFailed)]);
    assert_eq!(list::read(&dir).unwrap().len(), 1);
    assert!(pending(&dir).is_empty(), "nothing is queued while the note holds the text");
    // the same through `redact_block`: the writer of the vault refuses it
    assert_eq!(redact_block(&mut v, &note, &event.event_id).unwrap(), Redacted::NotClean);
    assert_eq!(read(&v, &rel), bad.as_bytes());
    // it reads again (the marker is gone): the retry cleans it and queues the history
    write(&v, &rel, text.as_bytes());
    open::retry(&mut v).unwrap();
    let now = String::from_utf8(read(&v, &rel)).unwrap();
    assert!(now.contains("*Message deleted*") && !now.contains("Back from lunch"), "{now}");
    assert!(list::read(&dir).unwrap().is_empty());
    assert_eq!(pending(&dir).len(), 1);
}

// spec: CHAT-578, DATA-034
#[test]
fn chat_578_a_marker_from_another_device_does_not_write_a_note_that_the_reading_failed_on_and_says_so() {
    // the break: in `purge::scrubbed` leave out the `failed.holds` refusal and the guarded `redact_note` (the note is written over, or the panic ends the run)
    let (v, _d, note, text, event) = archived("left-marker-read-failed");
    let rel = crate::vault::rel_to_string(&note);
    let bad = failing(&text);
    write(&v, &rel, bad.as_bytes());
    let v = reopened(&v);
    let red = crate::git::purge::Redaction { note: rel.clone(), event_id: event.event_id.clone(), ..Default::default() };
    let mut remains = vec![];
    crate::git::purge::scrub_tree_report(crate::git::TreeGuard::shared_test(), &v.root, std::slice::from_ref(&red), &mut remains, &mut vec![], &v.failed_texts()).unwrap();
    assert_eq!(read(&v, &rel), bad.as_bytes(), "the file is as it was");
    assert_eq!(remains, vec![remain(&rel, Reason::ReadFailed)]);
    // a text that reads again is cleaned as any note
    write(&v, &rel, text.as_bytes());
    let mut remains = vec![];
    crate::git::purge::scrub_tree_report(crate::git::TreeGuard::shared_test(), &v.root, std::slice::from_ref(&red), &mut remains, &mut vec![], &v.failed_texts()).unwrap();
    assert!(remains.is_empty());
    assert!(!String::from_utf8(read(&v, &rel)).unwrap().contains("Back from lunch"));
}

// spec: CHAT-578, DATA-034, SEC-033
#[test]
fn chat_578_an_attachment_that_only_a_note_that_the_reading_failed_on_may_name_stays_and_is_named() {
    // the break: in `purge::linked_elsewhere` run `markdown::find_links` on the text without `vault::guarded` (the panic ends the run), or take a panic for "no link"
    let marker = crate::vault::PANIC_MARKER;
    let (stays, report, _) = attachment_case("left-link-failed-named", Some(("Mine.md", format!("{marker}\nsee 261120_pic.png\n").into_bytes())));
    assert!(stays && report.is_none(), "it names the file in its text: it stays, without a word: {stays} {report:?}");
    let (stays, report, _) = attachment_case("left-link-failed-doubt", Some(("Mine.md", format!("{marker}\nnothing here\n").into_bytes())));
    assert!(stays, "a note whose reading fails may link it: in doubt it stays");
    assert_eq!(report.unwrap().iter().map(|r| r.reason).collect::<Vec<_>>(), vec![Reason::FileKept]);
}

// spec: CHAT-578, DATA-034
#[test]
fn chat_578_a_touched_event_whose_note_the_reading_failed_on_is_asked_for_and_named_with_its_own_reason() {
    // the break: in `follow::unreadable_notes` leave out the notes that have `unreadable` for the reading that failed, or in `Follow::collect` keep only the events that `index.in_archive` knows
    let (v, _d, note, text, event) = archived("left-follow-failed");
    write(&v, &crate::vault::rel_to_string(&note), failing(&text).as_bytes());
    let mut v = reopened(&v);
    let mut entry = consenting();
    entry.auto_archive.push(super::AutoRoom { room: DEV.into(), since: 0, attachments: None });
    let mut follow = Follow::default();
    follow.touched(&entry.id, DEV, vec![event.event_id.clone()]);
    let plan = follow.plan(&v, &[Acct { entry: &entry, ready: true }], std::time::Instant::now());
    assert!(plan.iter().any(|(_, c)| matches!(c, crate::chat::ChatCommand::ArchiveRefresh { events, .. } if events.contains(&event.event_id))), "{plan:?}");
    assert!(apply(&mut v, &entry, &[gone(&event)]).unwrap().is_empty());
    assert_eq!(read_report(&store(&v)).unwrap().remains, vec![remain(&crate::vault::rel_to_string(&note), Reason::ReadFailed)]);
    assert_eq!(list::read(&store(&v)).unwrap().len(), 1);
}

// spec: CHAT-578
#[test]
fn chat_578_a_deletion_told_again_makes_good_what_a_crash_left_and_a_new_entry_with_nothing_to_change_goes_without_it() {
    // the break: in `follow::redact_block` run `after_deletion` only when the note was changed (`if changed`), so that an entry that waited for its queue is dropped without it
    let (mut v, _d, note, _text, event) = archived("left-told-again");
    let dir = store(&v);
    assert_eq!(redact_block(&mut v, &note, &event.event_id).unwrap(), Redacted::Changed);
    // a crash between the change of the note and the queue: the note reads deleted, the entry waits, nothing is queued
    std::fs::remove_file(dir.join("pending.json")).unwrap();
    list::add(&dir, &note, &event.event_id, 1).unwrap();
    // the server tells the deletion again before the retry: nothing to change in the note, and the entry was there: the history is queued
    assert_eq!(redact_block(&mut v, &note, &event.event_id).unwrap(), Redacted::Unchanged);
    assert_eq!(pending(&dir).len(), 1, "the work of the entry was done");
    assert!(list::read(&dir).unwrap().is_empty());
    // the same again, with no entry and nothing to change: it does nothing twice
    std::fs::remove_file(dir.join("pending.json")).unwrap();
    assert_eq!(redact_block(&mut v, &note, &event.event_id).unwrap(), Redacted::Unchanged);
    assert!(pending(&dir).is_empty() && list::read(&dir).unwrap().is_empty());
}

// spec: CHAT-578, OWN-016
#[test]
fn chat_578_a_note_that_only_quotes_the_message_is_followed_by_its_steps_and_the_retry_queues_its_history() {
    // the break: in `follow::redact_block` run `after_deletion` only `if let (true, Some(old)) = (changed, before)`: a note with no block of the message (a quote, a value in the check line) queues nothing
    let (mut v, _d, note, _text, event) = archived("left-quote-only");
    let id = anchor(&event.event_id);
    write(&v, "Quote.md", &utf16(&format!("a quote ^{id}\n"), true));
    assert_eq!(redact_block(&mut v, &note, &event.event_id).unwrap(), Redacted::Changed);
    let dir = store(&v);
    assert_eq!(list::read(&dir).unwrap().iter().map(|e| e.note.as_str()).collect::<Vec<_>>(), ["Quote.md"], "the quote that cannot be read waits");
    // it was saved as UTF-8 later: a note with the quote of the message and no block of it
    let head = "---\ntype: chat-archive\nnetwork: matrix\naccount: \"@ada:demo.test\"\nroom: \"Development\"\nroom-id: \"!dev:demo.test\"\ndate: 2026-11-21\n---\n\n# Dev\n\n#### 09:12 · ada:x\n\n*@ada:x*\n\n";
    write(&v, "Quote.md", format!("{head}> ↩ **Carla**: [[X#^{id}|secret preview]]\n\nthanks ^m-0000000000000009\n").as_bytes());
    open::retry(&mut v).unwrap();
    let now = String::from_utf8(read(&v, "Quote.md")).unwrap();
    assert!(!now.contains("secret preview") && now.contains("|message]]"), "{now}");
    assert!(pending(&dir).iter().any(|r| r.note == "Quote.md"), "its history is queued: {:?}", pending(&dir));
    assert!(list::read(&dir).unwrap().is_empty());
}

/// The vault, whose drive `far` goes as soon as the search has listed its notes and reads the first of them.
struct GoesAway<'a> {
    v: &'a mut Vault,
    far: PathBuf,
}

impl NoteIo for GoesAway<'_> {
    fn vault(&self) -> &Vault {
        self.v
    }
    fn tree(&self) -> std::io::Result<&crate::git::TreeGuard> {
        Ok(crate::git::TreeGuard::shared_test())
    }
    fn open_text(&self, rel: &Path) -> Option<&str> {
        drives::testing::unmount(&self.far);
        NoteIo::open_text(&*self.v, rel)
    }
    fn create(&mut self, rel: &Path, text: &str) -> std::io::Result<PathBuf> {
        NoteIo::create(self.v, rel, text)
    }
    fn edit(&mut self, rel: &Path, f: &dyn Fn(&crate::git::TreeGuard, &str) -> Option<String>) -> std::io::Result<bool> {
        NoteIo::edit(self.v, rel, f)
    }
    fn save_media(&mut self, dir: &Path, name: &str, data: &[u8]) -> std::io::Result<PathBuf> {
        NoteIo::save_media(self.v, dir, name, data)
    }
    fn forget_undo(&mut self, rel: &Path) {
        NoteIo::forget_undo(self.v, rel);
    }
    fn forget_text(&mut self, texts: &[String]) {
        NoteIo::forget_text(self.v, texts);
    }
    fn purge_store(&self) -> std::io::Result<PathBuf> {
        NoteIo::purge_store(&*self.v)
    }
}

// spec: CHAT-586
#[test]
fn chat_586_the_saved_file_stays_when_a_drive_goes_while_the_notes_are_searched() {
    // the break: in `after_deletion` take the answer of `linked_elsewhere` as it is: the file is removed although a drive went while it was looked for
    let mut w = WithDrive::new("away-during", "my words\n");
    let root = w.v.root.clone();
    let file = crate::media::save_bytes(crate::git::TreeGuard::shared_test(), &root, "pic.png", b"the message's own file", (2026, 11, 20)).unwrap();
    let key = crate::vault::rel_to_string(&file);
    write(&w.v, "Chat/Day.md", b"x\n");
    let dir = store(&w.v);
    let mut io = GoesAway { v: &mut w.v, far: root.join("Far") };
    assert!(after_deletion(&mut io, Path::new("Chat/Day.md"), "$e:x", &format!("![[{key}]]")).unwrap(), "it waits");
    assert!(root.join(&file).exists(), "the file stays");
    assert_eq!(list::read(&dir).unwrap().iter().map(|e| e.files.clone()).collect::<Vec<_>>(), [vec![key.clone()]]);
}
