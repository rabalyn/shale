//! Which events are archived already, and where (CHAT-406): read from the archive notes of the vault
//! themselves, by the block ids in their text. There is no second copy of the chat on disk for it:
//! the notes are the record, so a note that is moved, renamed, edited by hand or synced from another
//! device is found as it is. A note that is open in a tab counts with the text of its buffer.

use super::notes::{self, Kind};
use super::render::anchor;
use super::NoteIo;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// What is archived: for each account (its Matrix user id) the notes that hold an event.
#[derive(Default, Debug)]
pub struct Index {
    events: HashMap<(String, String), (PathBuf, Kind)>,
    /// the folder that holds the monthly notes of a room of an account
    rooms: HashMap<(String, String), PathBuf>,
}

/// A note that may be an archive note: its front matter says so (a quick look before it is read).
pub(crate) fn looks_like_archive(text: &str) -> bool {
    if !text.starts_with("---") {
        return false;
    }
    let mut end = text.len().min(600);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let head = &text[..end];
    head.contains("type: chat-") || head.contains("type: \"chat-")
}

impl Index {
    /// Read the archive notes of the vault.
    pub fn read(io: &dyn NoteIo) -> Index {
        let mut ix = Index::default();
        let mut paths: Vec<&PathBuf> = io.vault().notes.keys().collect();
        paths.sort();
        for rel in paths {
            let Some(n) = io.vault().notes.get(rel) else { continue };
            if !looks_like_archive(&n.text) {
                continue;
            }
            let text = io.open_text(rel).unwrap_or(n.text.as_str());
            ix.add(rel, text);
        }
        ix
    }

    /// Take the events of a note into the index (a note that is no archive note is left out).
    pub fn add(&mut self, rel: &Path, text: &str) {
        let (Some(kind), Some(user)) = (notes::kind_of(text), notes::front_value(text, "account")) else { return };
        for id in notes::anchors(text) {
            // an event in two notes is found in the first by path (paths come in order)
            self.events.entry((user.clone(), id)).or_insert_with(|| (rel.to_path_buf(), kind));
        }
        if let (Kind::Month, Some(room), Some(dir)) = (kind, notes::front_value(text, "room-id"), rel.parent()) {
            self.rooms.entry((user, room)).or_insert_with(|| dir.to_path_buf());
        }
    }

    /// The note that holds the event and its kind.
    pub fn find(&self, user: &str, event_id: &str) -> Option<&(PathBuf, Kind)> {
        self.events.get(&(user.to_string(), anchor(event_id)))
    }

    /// The folder of the monthly notes of a room, when it has some.
    pub fn room_dir(&self, user: &str, room_id: &str) -> Option<&Path> {
        self.rooms.get(&(user.to_string(), room_id.to_string())).map(PathBuf::as_path)
    }

    /// Is the folder the monthly notes of another room than this one?
    pub fn dir_taken(&self, dir: &Path, user: &str, room_id: &str) -> bool {
        self.rooms.iter().any(|((u, r), d)| d == dir && !(u == user && r == room_id))
    }
}

#[cfg(test)]
mod tests {
    use super::super::notes::{new_note, Head};
    use super::super::render::{
        block,
        tests::{demo_event, no_links},
    };
    use super::*;
    use crate::vault::Vault;

    fn note(kind: Kind, user: &str, room: &str, start: &str) -> (String, String) {
        let e = demo_event(start);
        let h = Head { kind, user_id: user, room_id: room, room_name: "Dev", thread_root: None, month: (kind == Kind::Month).then_some((2026, 11)) };
        (new_note(&h, "T", &[&e], &[block(&e, None, &no_links()).unwrap()]), e.event_id)
    }

    // spec: CHAT-406
    #[test]
    fn the_index_reads_the_archive_notes_by_account_and_ignores_all_other_notes() {
        let dir = test_dir::TestDir::new("chat-archive-index");
        let mut v = Vault::open(&dir).unwrap();
        let (a, ida) = note(Kind::Messages, "@ada:x", "!r:x", "Release plan");
        let (b, idb) = note(Kind::Month, "@ada:x", "!r:x", "Back from lunch");
        let (c, idc) = note(Kind::Thread, "@ben:x", "!r:x", "Agreed");
        v.create_file(Path::new("one.md"), &a).unwrap();
        v.create_file(&Path::new("Chat").join("Dev").join("2026-11.md"), &b).unwrap();
        v.create_file(Path::new("three.md"), &c).unwrap();
        v.create_file(Path::new("plain.md"), "---\ntype: note\n---\n# Hi ^m-0123456789abcdef\n").unwrap();
        let ix = Index::read(&v);
        assert_eq!(ix.find("@ada:x", &ida), Some(&(PathBuf::from("one.md"), Kind::Messages)));
        assert_eq!(ix.find("@ada:x", &idb).map(|f| f.1), Some(Kind::Month));
        assert_eq!(ix.find("@ben:x", &idc).map(|f| f.1), Some(Kind::Thread));
        assert_eq!(ix.find("@ben:x", &ida), None, "another account has not archived it");
        assert_eq!(ix.find("@ada:x", "$nothing"), None);
        assert_eq!(ix.room_dir("@ada:x", "!r:x"), Some(Path::new("Chat").join("Dev").as_path()));
        assert_eq!(ix.room_dir("@ada:x", "!other:x"), None);
        assert!(ix.dir_taken(&Path::new("Chat").join("Dev"), "@ada:x", "!other:x") && !ix.dir_taken(&Path::new("Chat").join("Dev"), "@ada:x", "!r:x") && !ix.dir_taken(Path::new("Chat/Else"), "@ada:x", "!other:x"));
    }

    // spec: CHAT-406
    #[test]
    fn a_note_that_is_open_counts_with_the_text_of_its_buffer() {
        struct Open(Vault, String);
        impl NoteIo for Open {
            fn vault(&self) -> &Vault {
                &self.0
            }
            fn open_text(&self, rel: &Path) -> Option<&str> {
                (rel == Path::new("one.md")).then_some(self.1.as_str())
            }
            fn create(&mut self, _: &Path, _: &str) -> std::io::Result<PathBuf> {
                unreachable!()
            }
            fn edit(&mut self, _: &Path, _: &dyn Fn(&str) -> Option<String>) -> std::io::Result<bool> {
                unreachable!()
            }
            fn save_media(&mut self, _: &str, _: &[u8], _: (i32, u32, u32)) -> std::io::Result<PathBuf> {
                unreachable!()
            }
        }
        let dir = test_dir::TestDir::new("chat-archive-index-open");
        let mut v = Vault::open(&dir).unwrap();
        let (a, ida) = note(Kind::Messages, "@ada:x", "!r:x", "Release plan");
        let (b, idb) = note(Kind::Messages, "@ada:x", "!r:x", "Back from lunch");
        v.create_file(Path::new("one.md"), &a).unwrap();
        let ix = Index::read(&Open(v, b));
        assert!(ix.find("@ada:x", &idb).is_some(), "the buffer's text");
        assert!(ix.find("@ada:x", &ida).is_none(), "the old text on disk is not what the note says now");
    }
}
