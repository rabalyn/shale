//! Follow, the window's part (FRG-203, #1336): the button of an issue or a pull request that makes its note. **A click, and only a click, makes the note**: the window hands
//! a [`ForgeCommand::Follow`] to the source, which asks the helper; the helper reads the item and proposes the note, and the host's layout merge writes it (EXT-095 to
//! EXT-101). The window writes no note, stores nothing about who is followed (**the note is the state**: a note of the family in the vault, found by `forge-account` and
//! `forge-id`, is what makes the button say "Open the note") and never writes anything to the forge.
//!
//! The button has one look at a time ([`Look`]); the draw is `detail::buttons`, the answer of the source is [`FollowState::finished`].

use super::{ForgeCommand, ItemKey, ItemKind};
use crate::vault::{NoteIndex, Vault};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

/// What the Follow button of an item shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Look {
    /// "Follow": a click makes the note. `kept_up_to_date`: the repository is in the account's list, so the index sees the item change and the note is brought up to date; when it
    /// is not, the hover text says that it will not be.
    Follow { kept_up_to_date: bool },
    /// The request is on its way.
    Busy,
    /// The host took the note and writes it as soon as the folder is allowed; the vault finds it then and the button opens it.
    Handed,
    /// The note is in the vault (vault-relative path): the button opens it.
    Open(PathBuf),
    /// No vault is open: the button is off, with the reason.
    NoVault,
}

/// The identity of a note of an item in the window's words: `owner/name#1062`, with a `!` for a merge request of a GitLab (the helper writes the same text into `forge-id`).
pub fn forge_id(key: &ItemKey, bang: bool) -> String {
    let sign = if bang && key.r.kind == ItemKind::Pull { '!' } else { '#' };
    format!("{}{sign}{}", key.r.repo, key.id)
}

/// The mark the host puts into the name of the copy it keeps of a note the person edited (`Name (my edit 2026-11-21 1424).md`, EXT-098): the same text as
/// `addons::layout_note::MY_EDIT`, which a feature does not import (ADR-0066).
const MY_EDIT: &str = " (my edit ";

/// Whether a file is a copy of a note (the copy of a version the person edited, or a conflict copy of the sync): never the note of an item.
fn is_copy(path: &std::path::Path) -> bool {
    path.file_name().is_some_and(|n| {
        let name = n.to_string_lossy();
        name.contains(MY_EDIT) || crate::conflict::original_of(&name).is_some()
    })
}

/// The notes of the vault that are notes of Follow, by account and `forge-id`: the ones that carry both keys in their front matter. A copy of a note (a conflict copy, the copy of a
/// version the person edited) is none, and of two notes of one item the one whose path sorts first is the note, so the answer does not depend on the order of the map.
pub fn scan_notes(notes: &HashMap<PathBuf, Arc<NoteIndex>>) -> HashMap<(String, String), PathBuf> {
    let mut found: HashMap<(String, String), PathBuf> = HashMap::new();
    for (path, note) in notes {
        // (the cheap test first: a note of another kind has no `forge-id` anywhere, and only the head of a note holds its front matter)
        if !note.text.starts_with("---") || !note.text.contains("forge-id") || is_copy(path) {
            continue;
        }
        let values = crate::markdown::front_matter_values(&note.text);
        let get = |key: &str| values.iter().find(|(k, _)| k == key).and_then(|(_, v)| v.first().cloned());
        if let (Some(account), Some(id)) = (get("forge-account"), get("forge-id")) {
            let at = found.entry((account, id)).or_insert_with(|| path.clone());
            if path < at {
                *at = path.clone();
            }
        }
    }
    found
}

/// What the window knows of Follow. Nothing of it is saved: a restart finds the notes in the vault again.
#[derive(Default)]
pub struct FollowState {
    /// A vault is open (the window sets it every frame): the note is made into it.
    pub vault_open: bool,
    /// The requests that are on their way, one for each item: a second click does nothing while it is.
    pending: HashSet<ItemKey>,
    /// The items whose note the host took in this session; the note itself may not be written yet.
    handed: HashSet<ItemKey>,
    /// The notes of the vault, by account and `forge-id` (vault-relative paths): what the window found of the family; the note is the state.
    notes: HashMap<(String, String), PathBuf>,
    /// The state of the vault the notes were read from: read again only when it changes (a scan merged, a note written), never every frame.
    scanned: Option<(u64, u64, u64)>,
}

impl FollowState {
    /// The notes the window found, for the tests of the button.
    #[cfg(test)]
    pub fn set_notes(&mut self, notes: HashMap<(String, String), PathBuf>) {
        self.notes = notes;
    }

    /// Finds the notes of the family in the open vault again when its state changed since the last time; without a vault there are none.
    pub fn refresh(&mut self, vault: Option<&Vault>) {
        let state = vault.map(Vault::tree_state);
        if state == self.scanned {
            return;
        }
        self.scanned = state;
        self.notes = vault.map(|v| scan_notes(&v.notes)).unwrap_or_default();
    }

    /// What the button of `key` shows. `bang`: the account is a GitLab (a merge request is `!`); `listed`: the repository is in the account's list.
    pub fn look(&self, key: &ItemKey, bang: bool, listed: bool) -> Look {
        if let Some(path) = self.notes.get(&(key.r.account.clone(), forge_id(key, bang))) {
            return Look::Open(path.clone());
        }
        if self.pending.contains(key) {
            return Look::Busy;
        }
        if !self.vault_open {
            return Look::NoVault;
        }
        if self.handed.contains(key) {
            return Look::Handed;
        }
        Look::Follow { kept_up_to_date: listed }
    }

    /// The click: the command that asks for the note, or none while a request of the item is on its way (a double click is one request) or no vault is open.
    pub fn click(&mut self, key: &ItemKey) -> Option<ForgeCommand> {
        if !self.vault_open || !self.pending.insert(key.clone()) {
            return None;
        }
        Some(ForgeCommand::Follow { key: key.clone(), update: false })
    }

    /// The answer of the source. The words to tell the person: the name of the note that was made, or why it was not (nothing was written to the forge).
    pub fn finished(&mut self, key: &ItemKey, result: &Result<String, String>) -> String {
        self.pending.remove(key);
        match result {
            Ok(id) => {
                self.handed.insert(key.clone());
                crate::i18n::tr_args("forge-follow-done", &[("name", id.as_str())])
            }
            Err(why) => crate::i18n::tr_args("forge-follow-failed", &[("why", why.as_str())]),
        }
    }

    /// Whether a request of the item is on its way.
    #[cfg(test)]
    pub fn is_pending(&self, key: &ItemKey) -> bool {
        self.pending.contains(key)
    }
}
