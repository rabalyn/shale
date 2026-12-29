//! Which events are archived already, and where (CHAT-406): read from the archive notes of the vault
//! themselves, by the block ids in their text. There is no second copy of the chat on disk for it:
//! the notes are the record, so a note that is moved, renamed, edited by hand or synced from another
//! device is found as it is. A note that is open in a tab counts with the text of its buffer.
//!
//! The same read tells where the daily notes of a room are, which days it has (the neighbours of
//! a new day, CHAT-433) and what the room's notes are called (CHAT-434).

use super::notes::{self, Kind};
use super::render::anchor;
use super::NoteIo;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

/// An account (its Matrix user id) and a room id.
type RoomKey = (String, String);

/// What is archived: for each account (its Matrix user id) the notes that hold an event.
#[derive(Default, Debug)]
pub struct Index {
    events: HashMap<(String, String), (PathBuf, Kind)>,
    /// the folder that holds the notes of a room of an account
    rooms: HashMap<RoomKey, PathBuf>,
    /// the daily notes of a room by their day ("2026-11-27")
    days: HashMap<RoomKey, BTreeMap<String, PathBuf>>,
    /// the part of the name of a room's daily notes before the day
    stems: HashMap<RoomKey, String>,
    /// the events whose message a note could not show yet, by room, with the note that lists them (CHAT-439)
    waiting: HashMap<RoomKey, Vec<(String, PathBuf)>>,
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

/// The room's folder of an archive note at `rel`: a note below the date levels `<room>/<YYYY>/<MM>/` (ADDON-014) is
/// found three levels up; a daily note of the first layout, `<room>/<YYYY>-<MM>/`, two levels up; the first version's
/// note of a month lies in the room's folder itself.
fn room_dir_of(rel: &Path, daily: bool) -> Option<&Path> {
    let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let digits = |s: &str, n: usize| s.len() == n && s.bytes().all(|b| b.is_ascii_digit());
    let month = rel.parent()?;
    let year = month.parent()?;
    if digits(&name(month), 2) && digits(&name(year), 4) {
        return year.parent();
    }
    if daily {
        Some(year)
    } else {
        Some(month)
    }
}

impl Index {
    /// Read the archive notes of the vault.
    pub fn read(io: &dyn NoteIo) -> Index {
        let mut ix = Index::default();
        let mut paths: Vec<&PathBuf> = io.vault().notes.keys().collect();
        paths.sort();
        for rel in paths {
            let Some(n) = io.vault().notes.get(rel) else { continue };
            // a conflict copy holds the same block ids as its note and is never the note of an event (OWN-019)
            if rel.file_name().is_some_and(|f| crate::conflict::original_of(&f.to_string_lossy()).is_some()) {
                continue;
            }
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
        let (Kind::Archive, Some(room)) = (kind, notes::front_value(text, "room-id")) else { return };
        let key = (user, room);
        let waiting = notes::undecrypted_ids(text);
        if !waiting.is_empty() {
            self.waiting.entry(key.clone()).or_default().extend(waiting.into_iter().map(|id| (id, rel.to_path_buf())));
        }
        if let Some(dir) = room_dir_of(rel, notes::is_daily(text)) {
            self.rooms.entry(key.clone()).or_insert_with(|| dir.to_path_buf());
        }
        if !notes::is_daily(text) {
            return;
        }
        let Some(day) = notes::front_value(text, "date").and_then(|d| d.get(..10).map(String::from)) else { return };
        if let Some(stem) = rel.file_stem().map(|s| s.to_string_lossy().into_owned()).and_then(|s| s.strip_suffix(&format!(" {day}")).map(String::from)) {
            self.stems.entry(key.clone()).or_insert(stem);
        }
        self.days.entry(key).or_default().entry(day).or_insert_with(|| rel.to_path_buf());
    }

    /// The note that holds the event and its kind.
    pub fn find(&self, user: &str, event_id: &str) -> Option<&(PathBuf, Kind)> {
        self.events.get(&(user.to_string(), anchor(event_id)))
    }

    /// Is the event in a note of the automatic archive (the notes that follow the server, CHAT-438)?
    pub fn in_archive(&self, user: &str, event_id: &str) -> bool {
        self.find(user, event_id).is_some_and(|f| f.1 == Kind::Archive)
    }

    /// The block ids of all the messages of an account's automatic archive (CHAT-438).
    pub fn archive_anchors(&self, user: &str) -> HashSet<String> {
        self.events.iter().filter(|((u, _), (_, k))| u == user && *k == Kind::Archive).map(|((_, a), _)| a.clone()).collect()
    }

    /// The messages of an account the archive could not show yet (CHAT-439): room and event id, those of the newest notes first.
    pub fn undecrypted(&self, user: &str) -> Vec<(String, String)> {
        let mut all: Vec<(&PathBuf, &String, &String)> = self.waiting.iter().filter(|((u, _), _)| u == user).flat_map(|((_, room), ids)| ids.iter().map(move |(id, rel)| (rel, room, id))).collect();
        all.sort_by(|a, b| b.0.cmp(a.0).then_with(|| a.2.cmp(b.2)));
        all.into_iter().map(|(_, room, id)| (room.clone(), id.clone())).collect()
    }

    /// The link `[[Note#^m-…]]` to the message of an event in the note that holds it (CHAT-437): the note's name and the block id.
    pub fn link(&self, user: &str, event_id: &str) -> Option<String> {
        self.find(user, event_id).map(|f| format!("[[{}]]", notes::link_target(&f.0, event_id)))
    }

    /// The folder of the notes of a room, when it has some.
    pub fn room_dir(&self, user: &str, room_id: &str) -> Option<&Path> {
        self.rooms.get(&(user.to_string(), room_id.to_string())).map(PathBuf::as_path)
    }

    /// Is the folder the one of another room than this one?
    pub fn dir_taken(&self, dir: &Path, user: &str, room_id: &str) -> bool {
        self.rooms.iter().any(|((u, r), d)| d == dir && !(u == user && r == room_id))
    }

    /// The days of a room that have a daily note, oldest first, with the note.
    pub fn days(&self, user: &str, room_id: &str) -> Vec<(String, PathBuf)> {
        self.days.get(&(user.to_string(), room_id.to_string())).map(|d| d.iter().map(|(k, v)| (k.clone(), v.clone())).collect()).unwrap_or_default()
    }

    /// What the daily notes of a room are called before the day (CHAT-434): what its notes have
    /// already; else the room's name, and when another room's notes (of any account) are called
    /// so, the name with a short code of the room's id, longer until it is free. The same state of
    /// the vault always gives the same name.
    pub fn stem_for(&self, user: &str, room_id: &str, room_name: &str) -> String {
        if let Some(s) = self.stems.get(&(user.to_string(), room_id.to_string())) {
            return s.clone();
        }
        let taken: HashSet<String> = self.stems.iter().filter(|(k, _)| !(k.0 == user && k.1 == room_id)).map(|(_, s)| s.to_lowercase()).collect();
        let plain = notes::room_stem(room_name);
        if !taken.contains(&plain.to_lowercase()) {
            return plain;
        }
        (4..=16).step_by(2).map(|n| notes::room_stem_with_id(room_name, room_id, n)).find(|s| !taken.contains(&s.to_lowercase())).unwrap_or_else(|| notes::room_stem_with_id(room_name, room_id, 16))
    }
}

#[cfg(test)]
mod tests {
    use super::super::notes::{new_note, Head};
    use super::super::render::{
        message,
        tests::{demo_event, no_links},
    };
    use super::*;
    use crate::vault::Vault;

    fn note(kind: Kind, user: &str, room: &str, start: &str) -> (String, String) {
        let e = demo_event(start);
        let h = Head { kind, user_id: user, room_id: room, room_name: "Dev", thread_root: None, day: (kind == Kind::Archive).then_some((2026, 11, 27)) };
        (new_note(&h, "T", &[&e], &[message(&e, None, &no_links()).unwrap()], None), e.event_id)
    }

    fn daily(rel: &str) -> PathBuf {
        Path::new("Chat").join("Dev").join("2026-11").join(rel)
    }

    // spec: OWN-019
    #[test]
    fn own_019_a_conflict_copy_is_not_the_note_of_an_event() {
        let dir = test_dir::TestDir::new("chat-archive-index-copy");
        let mut v = Vault::open(&dir).unwrap();
        let (b, id) = note(Kind::Archive, "@ada:x", "!r:x", "Back from lunch");
        // the copy sorts before nothing and after the note, and a copy alone must not be found either
        v.create_file(crate::git::TreeGuard::shared_test(), &daily("Dev 2026-11-27 (conflict 2026-11-28 1015).md"), &b).unwrap();
        assert_eq!(Index::read(&v).find("@ada:x", &id), None, "a copy alone archives nothing");
        v.create_file(crate::git::TreeGuard::shared_test(), &daily("Dev 2026-11-27.md"), &b).unwrap();
        let ix = Index::read(&v);
        assert_eq!(ix.find("@ada:x", &id).map(|f| f.0.clone()), Some(daily("Dev 2026-11-27.md")));
        assert_eq!(ix.days("@ada:x", "!r:x").len(), 1);
    }

    // spec: CHAT-406
    #[test]
    fn the_index_reads_the_archive_notes_by_account_and_ignores_all_other_notes() {
        let dir = test_dir::TestDir::new("chat-archive-index");
        let mut v = Vault::open(&dir).unwrap();
        let (a, ida) = note(Kind::Messages, "@ada:x", "!r:x", "Release plan");
        let (b, idb) = note(Kind::Archive, "@ada:x", "!r:x", "Back from lunch");
        let (c, idc) = note(Kind::Thread, "@ben:x", "!r:x", "Agreed");
        v.create_file(crate::git::TreeGuard::shared_test(), Path::new("one.md"), &a).unwrap();
        v.create_file(crate::git::TreeGuard::shared_test(), &daily("Dev 2026-11-27.md"), &b).unwrap();
        v.create_file(crate::git::TreeGuard::shared_test(), Path::new("three.md"), &c).unwrap();
        v.create_file(crate::git::TreeGuard::shared_test(), Path::new("plain.md"), "---\ntype: note\n---\n# Hi ^m-0123456789abcdef\n").unwrap();
        let ix = Index::read(&v);
        assert_eq!(ix.find("@ada:x", &ida), Some(&(PathBuf::from("one.md"), Kind::Messages)));
        assert_eq!(ix.find("@ada:x", &idb).map(|f| f.1), Some(Kind::Archive));
        assert_eq!(ix.find("@ben:x", &idc).map(|f| f.1), Some(Kind::Thread));
        assert_eq!(ix.find("@ben:x", &ida), None, "another account has not archived it");
        assert_eq!(ix.find("@ada:x", "$nothing"), None);
        assert_eq!(ix.room_dir("@ada:x", "!r:x"), Some(Path::new("Chat").join("Dev").as_path()), "the folder of the room, not of the month");
        assert_eq!(ix.room_dir("@ada:x", "!other:x"), None);
        assert!(ix.dir_taken(&Path::new("Chat").join("Dev"), "@ada:x", "!other:x") && !ix.dir_taken(&Path::new("Chat").join("Dev"), "@ada:x", "!r:x") && !ix.dir_taken(Path::new("Chat/Else"), "@ada:x", "!other:x"));
    }

    // spec: CHAT-406, CHAT-409, CHAT-434
    #[test]
    fn a_note_of_the_first_version_holds_its_events_and_its_folder_but_is_no_day() {
        let dir = test_dir::TestDir::new("chat-archive-index-month");
        let mut v = Vault::open(&dir).unwrap();
        let e = demo_event("Back from lunch");
        let old = format!("---\ntype: chat-archive\naccount: \"@ada:x\"\nroom-id: \"!r:x\"\nmonth: 2026-11\n---\n\n# Dev – 2026-11\n\n**Ada** · 2026-11-20 14:05 · @ada:x ^{}\n\ntext\n", anchor(&e.event_id));
        v.create_file(crate::git::TreeGuard::shared_test(), &Path::new("Chat").join("Old").join("2026-11.md"), &old).unwrap();
        let ix = Index::read(&v);
        assert_eq!(ix.find("@ada:x", &e.event_id).map(|f| f.1), Some(Kind::Archive));
        assert_eq!(ix.room_dir("@ada:x", "!r:x"), Some(Path::new("Chat").join("Old").as_path()));
        assert!(ix.days("@ada:x", "!r:x").is_empty(), "a month is no day");
    }

    // spec: CHAT-406, CHAT-432
    #[test]
    fn the_events_of_all_three_layouts_are_found_the_headings_the_daily_headers_and_the_first_versions() {
        let dir = test_dir::TestDir::new("chat-archive-index-layouts");
        let mut v = Vault::open(&dir).unwrap();
        let (new, id_new) = note(Kind::Archive, "@ada:x", "!r:x", "Back from lunch");
        assert!(new.contains("\n#### ") && !new.contains("**"), "the new layout: {new}");
        let (e2, e3) = (demo_event("Release plan"), demo_event("Agreed"));
        let front = |day: &str| format!("---\ntype: chat-archive\naccount: \"@ada:x\"\nroom-id: \"!r:x\"\ndate: {day}\n---\n\n# Dev\n\n");
        // the daily layout with bold header lines, and under it a message with the time only
        let bold = format!("{}**09:12** Ben · @ben:x ^{}\n\ntext\n\n*09:14* ^{}\n\nmore\n", front("2026-11-26"), anchor(&e2.event_id), anchor("$more:x"));
        // the first version's header with the full time
        let old = format!("---\ntype: chat-archive\naccount: \"@ada:x\"\nroom-id: \"!r:x\"\nmonth: 2026-11\n---\n\n# Dev – 2026-11\n\n**Ada** · 2026-11-20 14:05 · @ada:x ^{}\n\ntext\n", anchor(&e3.event_id));
        v.create_file(crate::git::TreeGuard::shared_test(), &daily("Dev 2026-11-27.md"), &new).unwrap();
        v.create_file(crate::git::TreeGuard::shared_test(), &daily("Dev 2026-11-26.md"), &bold).unwrap();
        v.create_file(crate::git::TreeGuard::shared_test(), &Path::new("Chat").join("Dev").join("2026-11.md"), &old).unwrap();
        let ix = Index::read(&v);
        for id in [&id_new, &e2.event_id, &e3.event_id, "$more:x"] {
            assert_eq!(ix.find("@ada:x", id).map(|f| f.1), Some(Kind::Archive), "{id}");
        }
        assert_eq!(ix.days("@ada:x", "!r:x").len(), 2, "two daily notes; the month is none");
        assert_eq!(ix.link("@ada:x", &id_new), Some(format!("[[Dev 2026-11-27#^{}]]", anchor(&id_new))));
    }

    // spec: CHAT-433, CHAT-434
    #[test]
    fn the_days_of_a_room_are_listed_oldest_first_and_a_room_keeps_its_name_while_another_with_the_same_name_gets_a_code() {
        let dir = test_dir::TestDir::new("chat-archive-index-days");
        let mut v = Vault::open(&dir).unwrap();
        let (n1, _) = note(Kind::Archive, "@ada:x", "!r:x", "Back from lunch");
        let n0 = n1.replace("date: 2026-11-27", "date: 2026-11-03");
        v.create_file(crate::git::TreeGuard::shared_test(), &daily("Dev 2026-11-27.md"), &n1).unwrap();
        v.create_file(crate::git::TreeGuard::shared_test(), &daily("Dev 2026-11-03.md"), &n0).unwrap();
        let ix = Index::read(&v);
        let days = ix.days("@ada:x", "!r:x");
        assert_eq!(days.iter().map(|d| d.0.as_str()).collect::<Vec<_>>(), ["2026-11-03", "2026-11-27"]);
        assert_eq!(days[1].1, daily("Dev 2026-11-27.md"));
        assert_eq!(ix.stem_for("@ada:x", "!r:x", "Renamed room"), "Dev", "the notes of a room keep their name when the room is renamed");
        let other = ix.stem_for("@ada:x", "!other:x", "Dev");
        assert!(other.starts_with("Dev (") && other.ends_with(')'), "{other}");
        assert_eq!(other, ix.stem_for("@ada:x", "!other:x", "Dev"), "deterministic");
        let bob = ix.stem_for("@bob:x", "!r:x", "dev");
        assert!(bob.starts_with("dev (") && bob.ends_with(')'), "another account's room of that name (any case) is another room too: {bob}");
        assert_eq!(ix.stem_for("@ada:x", "!free:x", "Other name"), "Other name");
    }

    // spec: CHAT-406
    #[test]
    fn a_note_that_is_open_counts_with_the_text_of_its_buffer() {
        struct Open(Vault, String);
        impl NoteIo for Open {
            fn tree(&self) -> std::io::Result<&crate::git::TreeGuard> {
                Ok(crate::git::TreeGuard::shared_test())
            }
            fn vault(&self) -> &Vault {
                &self.0
            }
            fn open_text(&self, rel: &Path) -> Option<&str> {
                (rel == Path::new("one.md")).then_some(self.1.as_str())
            }
            fn create(&mut self, _: &Path, _: &str) -> std::io::Result<PathBuf> {
                unreachable!()
            }
            fn edit(&mut self, _: &Path, _: &dyn Fn(&crate::git::TreeGuard, &str) -> Option<String>) -> std::io::Result<bool> {
                unreachable!()
            }
            fn save_media(&mut self, _: &Path, _: &str, _: &[u8]) -> std::io::Result<PathBuf> {
                unreachable!()
            }
            fn forget_undo(&mut self, _: &Path) {
                unreachable!()
            }
            fn forget_text(&mut self, _: &[String]) {
                unreachable!()
            }
            fn purge_store(&self) -> std::io::Result<PathBuf> {
                unreachable!()
            }
        }
        let dir = test_dir::TestDir::new("chat-archive-index-open");
        let mut v = Vault::open(&dir).unwrap();
        let (a, ida) = note(Kind::Messages, "@ada:x", "!r:x", "Release plan");
        let (b, idb) = note(Kind::Messages, "@ada:x", "!r:x", "Back from lunch");
        v.create_file(crate::git::TreeGuard::shared_test(), Path::new("one.md"), &a).unwrap();
        let ix = Index::read(&Open(v, b));
        assert!(ix.find("@ada:x", &idb).is_some(), "the buffer's text");
        assert!(ix.find("@ada:x", &ida).is_none(), "the old text on disk is not what the note says now");
    }

    // spec: ADDON-014, ADDON-012
    #[test]
    fn addon_014_the_room_folder_is_found_from_a_note_below_its_date_levels_and_from_the_older_layouts() {
        let at = |p: &str, daily| room_dir_of(Path::new(p), daily).map(Path::to_path_buf);
        let room = Some(PathBuf::from("addons/Chat/ada-x/Dev"));
        assert_eq!(at("addons/Chat/ada-x/Dev/2026/11/Dev 2026-11-27.md", true), room, "<room>/<YYYY>/<MM>/");
        assert_eq!(at("addons/Chat/ada-x/Dev/2026-11/Dev 2026-11-27.md", true), room, "the first layout of the daily notes");
        assert_eq!(at("addons/Chat/ada-x/Dev/2026-11.md", false), room, "the monthly note of the first version");
        assert_eq!(at("Elsewhere/2026/11/Dev 2026-11-27.md", true), Some(PathBuf::from("Elsewhere")), "a note the person moved is found where it is");
    }
}
