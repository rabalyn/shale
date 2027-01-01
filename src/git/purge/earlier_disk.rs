//! The saved chat notes of the vault on the disk, and the messages in them that are deleted (CHAT-576, #1483): what the new search of the history looks for.
//!
//! Only the vault's own notes on the disk are read (every Markdown file below the vault, not the hidden folders, no link followed), never the marker of the remote (`.shale/rewrites.json`)
//! and never a note of the history. Whether a text is a chat note and which messages of it are deleted is the registry's business (`note_rules`: the rules of an add-on that has a
//! `reach`), so nothing here names the chat. Nothing is written.

use super::earlier::{Candidate, Candidates, Gone};
use super::names;
use crate::busy::Cancel;
use std::collections::BTreeSet;
use std::io;
use std::path::Path;

/// (note, block id) of the deletions that wait in the queue of the device: a message of the queue is dealt with by its own run and is not asked about twice (CHAT-576). An entry that
/// names an event gives the block id of that event, for its note and the copies it names. No queue folder: none. A queue that cannot be read is an error.
pub fn queued_in(root: &Path) -> Result<BTreeSet<(String, String)>, String> {
    let Some(dir) = super::existing_store(root) else { return Ok(BTreeSet::new()) };
    let mut out = BTreeSet::new();
    for r in super::pending_checked(&dir)? {
        let Some(id) = (!r.event_id.is_empty()).then(|| crate::note_rules::block_id(&r.event_id)).flatten() else { continue };
        for note in std::iter::once(&r.note).chain(&r.also) {
            out.insert((note.clone(), id.clone()));
        }
    }
    Ok(out)
}

/// The notes of the vault at `root` that are saved chat notes, with the deleted messages in them that nothing vouches for as typed by a person (`note_rules::deleted_items`), and how many
/// were left out because their entry is still in a readable check line. A note that cannot be read is counted. Stops with `earlier::stopped()` when `cancel` says so.
#[cfg(test)]
pub fn on_disk(root: &Path, cancel: &Cancel) -> Result<Candidates, String> {
    on_disk_except(root, cancel, &BTreeSet::new())
}

/// [`on_disk`] without the messages in `queued` ((note, block id), see [`queued_in`]): they are in the queue and are not asked about twice.
pub fn on_disk_except(root: &Path, cancel: &Cancel, queued: &BTreeSet<(String, String)>) -> Result<Candidates, String> {
    // the chat notes on a drive that is away are not known: the search does not end as "nothing found" (CHAT-586)
    crate::git::drives::check(root)?;
    let mut paths = vec![];
    crate::git::holding::notes_below(root, Path::new(""), &mut paths);
    let mut out = Candidates::default();
    for rel in paths {
        if cancel.is_cancelled() {
            return Err(super::earlier::stopped());
        }
        let read = match crate::vault::read_note_bytes(&root.join(&rel)) {
            Ok(r) => r,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(_) => {
                out.unread += 1;
                continue;
            }
        };
        if !crate::note_rules::is_note(&read.text) {
            continue;
        }
        out.chat_notes += 1;
        let (found, typed) = crate::note_rules::deleted_items(&read.text);
        out.typed += typed;
        let note = names::key(&rel);
        let messages: Vec<Gone> = found.into_iter().filter(|(id, _)| !queued.contains(&(note.clone(), id.clone()))).map(|(id, stamp)| Gone { id, stamp }).collect();
        if !messages.is_empty() {
            out.notes.push(Candidate { note, messages });
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::own::canon::value;
    use crate::own::line::{attach, Entry};

    const HEAD: &str = "---\ntype: chat-archive\nnetwork: matrix\naccount: \"@ada:x\"\nroom-id: \"!r:x\"\ndate: 2026-11-27\n---\n\n# Dev\n\n#### 09:12 · ada:x\n\n*@ada:x*\n\nhello ^m-0000000000000001\n";
    const GONE: &str = "m-00000000000000aa";
    const TYPED: &str = "m-00000000000000bb";

    /// A day note with a live message, a deleted one (`GONE`) and one that was typed (`TYPED`, with its entry in the line).
    fn day_note() -> String {
        let text = format!("{HEAD}\n*09:13*\n\n*Message deleted* ^{GONE}\n\n*09:14*\n\n*Message deleted* ^{TYPED}\n");
        attach(&text, &[Entry::new("m-0000000000000001", value("x")), Entry::new(TYPED, value("y"))])
    }

    fn put(root: &Path, rel: &str, bytes: &[u8]) {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, bytes).unwrap();
    }

    // spec: CHAT-576
    #[test]
    fn chat_576_a_deleted_message_is_one_that_no_entry_of_a_readable_line_vouches_for_and_the_marker_and_hidden_folders_are_never_read() {
        // the break: in `reach::deleted` count a message as deleted although its entry is in the line (or leave out the check of the entry), or in `on_disk` walk the hidden folders or read the marker
        let d = test_dir::TestDir::new("earlier-disk");
        put(&d, "Chat/Dev 2026-11-27.md", day_note().as_bytes());
        // the marker of the remote, a note in a hidden folder and a note of the person's that holds the text and the id: none is a candidate
        put(&d, ".shale/rewrites.json", format!("{{\"rewrites\":[{{\"id\":\"x\",\"time\":1,\"redactions\":[{{\"note\":\"a.md\",\"block_ids\":[\"{GONE}\"]}}]}}]}}").as_bytes());
        put(&d, ".trash/2026-11-27/Dev 2026-11-27.md", day_note().as_bytes());
        put(&d, "Mine.md", format!("my words *Message deleted* ^{GONE}\n").as_bytes());
        let c = on_disk(&d, &Cancel::default()).unwrap();
        assert_eq!((c.chat_notes, c.typed, c.unread), (1, 1, 0));
        assert_eq!(c.notes.len(), 1);
        assert_eq!(c.notes[0].messages, vec![Gone { id: GONE.into(), stamp: "2026-11-27 09:13".into() }]);
        assert_eq!(c.marks(), 1);
        assert_eq!(c.notes[0].note, names::key(Path::new("Chat/Dev 2026-11-27.md")));
    }

    // spec: CHAT-576
    #[test]
    fn chat_576_a_missing_damaged_or_foreign_line_vouches_for_nothing_and_a_mark_a_single_byte_note_and_a_monthly_note_are_read() {
        // the break: in `reach::deleted` treat a missing or unreadable line as "typed", or read the text before the mark is taken off
        let d = test_dir::TestDir::new("earlier-disk-forms");
        let plain = format!("{HEAD}\n*09:13*\n\n*Message deleted* ^{GONE}\n");
        put(&d, "a/missing.md", plain.as_bytes());
        put(&d, "a/damaged.md", format!("{plain}\n<!-- shale: check 1 sha256-64 oops -->\n").as_bytes());
        put(&d, "a/foreign.md", format!("{plain}\n<!-- shale: check 2 other {TYPED}=0000000000000000 -->\n").as_bytes());
        put(&d, "a/mark.md", &[b"\xEF\xBB\xBF".as_slice(), plain.as_bytes()].concat());
        put(&d, "a/single.md", &latin1(&plain.replace("hello", "gr\u{fc}\u{df}e")));
        let monthly = format!("---\ntype: chat-archive\naccount: \"@ada:x\"\nroom-id: \"!r:x\"\nmonth: 2026-11\n---\n\n# Dev – 2026-11\n\n**Ada** · 2026-11-20 14:05 · @ada:x ^{GONE}\n\n*Message deleted*\n");
        put(&d, "a/monthly.md", monthly.as_bytes());
        put(&d, "a/utf16.md", &[0xFF, 0xFE, b'-', 0, b'-', 0]);
        let c = on_disk(&d, &Cancel::default()).unwrap();
        let by: std::collections::BTreeMap<String, Vec<String>> = c.notes.iter().map(|n| (names::show_key(&n.note), n.messages.iter().map(|m| m.stamp.clone()).collect())).collect();
        for name in ["a/missing.md", "a/damaged.md", "a/foreign.md", "a/mark.md", "a/single.md"] {
            assert_eq!(by.get(name).map(Vec::as_slice), Some(&["2026-11-27 09:13".to_string()][..]), "{name}: {by:?}");
        }
        assert_eq!(by.get("a/monthly.md").map(Vec::as_slice), Some(&["2026-11-20 14:05".to_string()][..]), "{by:?}");
        assert_eq!((c.typed, c.unread), (0, 1), "the note in UTF-16 cannot be read and is counted, not passed over");
    }

    /// The text in Latin-1 (every character of the test text is in it).
    fn latin1(text: &str) -> Vec<u8> {
        text.chars().map(|c| u8::try_from(u32::from(c)).expect("a Latin-1 character")).collect()
    }

    // spec: CHAT-576
    #[test]
    fn chat_576_a_stop_on_request_ends_the_read_and_a_vault_without_a_chat_note_has_none() {
        // the break: in `on_disk` leave out the check of `cancel`
        let d = test_dir::TestDir::new("earlier-disk-stop");
        put(&d, "Plain.md", b"# a note\n");
        let c = on_disk(&d, &Cancel::default()).unwrap();
        assert_eq!((c.chat_notes, c.marks(), c.unread), (0, 0, 0));
        let cancel = Cancel::default();
        cancel.cancel();
        assert!(super::super::earlier::is_stopped(&on_disk(&d, &cancel).unwrap_err()));
    }
}
