//! Archiving Matrix chats into the vault (CHAT-400…CHAT-416, #762): messages become notes, on request
//! (a range, a thread, an attachment) or by themselves (a room, one note per day), and nothing is
//! written before the person typed the consent of the account (the one mail asks for, ADR-0011).
//!
//! - `render`: one event as a message of a note (pure).
//! - `transcript`: the layout of a note: messages in time order, a heading per sender group, days, the line to the neighbouring days (pure).
//! - `notes`: the front matter and title of a note, and the changes made to the text of one (pure).
//! - `index`: which events are archived already, read from the notes of the vault.
//! - `save` (on request) and `auto` (by itself): what is written, through [`NoteIo`].
//! - `follow`: the archive follows the server: messages that could not be read, edits and deletions of any age (CHAT-438…CHAT-441).
//! - `purge`: what a deletion removes besides the block: the saved file, undo steps, trash copies, the clipboard, the history (CHAT-444…CHAT-449).
//! - `open`: the deletions whose note could not be cleaned yet, kept outside the vault and tried again (CHAT-578).
//! - `rules`: the archive's text rules in the core's redaction registry (EXT-092): what its notes are, how a deleted message is taken out.
//! - `consent`: the typed consent of an account and the rooms it archives by itself.
//! - `state`: what the window keeps between frames (selection, a save that waits for its files).
//! - `search`: the messages that are loaded, searched in memory.
//! - `ui`: the selection bar, the consent prompt and the settings of the archive.
//!
//! Read-only toward the server: nothing here sends a command to a source except the request for a
//! file that a save needs.

pub mod auto;
pub mod consent;
pub mod files;
pub mod follow;
pub mod index;
#[cfg(test)]
mod left_tests;
pub mod notes;
pub mod open;
pub mod owned;
pub mod purge;
pub mod questions;
mod raw_diagram;
pub mod reach;
pub mod render;
pub mod rules;
pub mod save;
pub mod search;
pub mod state;
pub mod transcript;
#[cfg(test)]
mod transcript_own_tests;
pub mod ui;

use crate::vault::Vault;
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};

/// A room an account archives by itself (CHAT-409).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutoRoom {
    pub room: String,
    /// unix seconds: the messages from this time on are archived (the start of the month it was
    /// switched on in), older ones only when the person saves them
    pub since: i64,
    /// the room's own say about saving attachments (CHAT-461): Some(true) on, Some(false) off, None as the account
    /// (`chat_archive_attachments`, CHAT-420). An old file has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attachments: Option<bool>,
}

/// What the archive writes through: the vault, and where a note is open in a tab, its buffer
/// (CHAT-411). The window gives its own, the tests the vault itself.
pub trait NoteIo {
    fn vault(&self) -> &Vault;
    /// The lock on the vault's files that the writes of this are made under (SYNC-160); an error for one that only reads.
    fn tree(&self) -> io::Result<&crate::git::TreeGuard>;
    /// The text of a note that is open in a tab, when it is (its buffer may hold more than the file).
    fn open_text(&self, rel: &Path) -> Option<&str>;
    /// Every file that is open (notes, drawings, text files, diagrams), as it stands in the window, saved or not; without a text when it has unsaved changes and what it holds cannot
    /// be told (#1889). None where nothing is open.
    fn open_files(&self) -> Vec<(PathBuf, Option<String>)> {
        vec![]
    }
    /// Make a note; never replaces one.
    fn create(&mut self, rel: &Path, text: &str) -> io::Result<PathBuf>;
    /// Change a note: `f` gets its text as it is now and returns the new text, or None for no change.
    /// True when it changed.
    fn edit(&mut self, rel: &Path, f: &dyn Fn(&crate::git::TreeGuard, &str) -> Option<String>) -> io::Result<bool>;
    /// Save a file in the vault folder `dir`, the files folder of the note it belongs to (ADDON-014; a number is added
    /// when the name is taken). `dir` was checked by the caller (ADDON-006).
    fn save_media(&mut self, dir: &Path, name: &str, data: &[u8]) -> io::Result<PathBuf>;
    /// A message of the note was deleted: the undo steps of the note are dropped (the buffer's and the files'), so no
    /// step brings the text back (CHAT-444).
    fn forget_undo(&mut self, rel: &Path);
    /// The texts of a deleted message: whatever the window keeps of them besides notes (the clipboard) is emptied (CHAT-444).
    fn forget_text(&mut self, texts: &[String]);
    /// The device-local folder that queues the deletions for the history (`git::purge`, CHAT-446).
    fn purge_store(&self) -> io::Result<PathBuf>;
}

#[cfg(test)]
impl NoteIo for Vault {
    fn vault(&self) -> &Vault {
        self
    }
    fn tree(&self) -> io::Result<&crate::git::TreeGuard> {
        Ok(crate::git::TreeGuard::shared_test())
    }
    fn open_text(&self, _: &Path) -> Option<&str> {
        None
    }
    fn create(&mut self, rel: &Path, text: &str) -> io::Result<PathBuf> {
        self.create_file_private(crate::git::TreeGuard::shared_test(), rel, text)
    }
    fn edit(&mut self, rel: &Path, f: &dyn Fn(&crate::git::TreeGuard, &str) -> Option<String>) -> io::Result<bool> {
        self.edit_note(crate::git::TreeGuard::shared_test(), rel, |t| f(crate::git::TreeGuard::shared_test(), t))
    }
    fn save_media(&mut self, dir: &Path, name: &str, data: &[u8]) -> io::Result<PathBuf> {
        crate::media::in_folder::save_private(crate::git::TreeGuard::shared_test(), &self.root.clone(), dir, name, data, false).map(|r| r.0)
    }
    fn forget_undo(&mut self, rel: &Path) {
        crate::undo::forget_on_disk(&self.root, rel);
    }
    fn forget_text(&mut self, _: &[String]) {}
    fn purge_store(&self) -> io::Result<PathBuf> {
        Ok(self.root.join(".shale").join("purge-test"))
    }
}

/// Where the notes of a room go: `<folder>/<account>/<room>` (CHAT-412), every part a name that any
/// file system takes, whatever the room is called.
pub fn room_dir(folder: &Path, user_id: &str, room_name: &str) -> PathBuf {
    let part = |s: &str, fallback: &str| {
        let n = crate::markdown::sanitize_note_name(s);
        if n.is_empty() {
            fallback.to_string()
        } else {
            n
        }
    };
    folder.join(part(user_id.trim_start_matches('@'), "account")).join(part(room_name, "room"))
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: CHAT-412
    #[test]
    fn a_room_folder_is_built_from_parts_that_every_file_system_takes() {
        let d = room_dir(Path::new("Chat"), "@ada:demo.test", "Dev/Ops: \"all\"? *");
        assert_eq!(d.parent().unwrap(), Path::new("Chat").join("ada-demo.test"));
        assert!(d.file_name().unwrap().to_string_lossy().starts_with("Dev-Ops- -all"), "{d:?}");
        assert_eq!(room_dir(Path::new("Chat"), "@a:x", "...").file_name().unwrap(), "room");
        assert_eq!(room_dir(Path::new("A").join("B").as_path(), "@a:x", "CON").parent().unwrap(), Path::new("A").join("B").join("a-x"));
        for part in d.components() {
            assert!(!part.as_os_str().to_string_lossy().contains(['<', '>', ':', '"', '|', '?', '*']));
        }
    }
}
