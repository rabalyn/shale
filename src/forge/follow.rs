//! Follow, the window's part (FRG-203, #1336): the button of an issue or a pull request that makes its note. **A click, and only a click, makes the note**: the window hands
//! a [`ForgeCommand::Follow`] to the source, which asks the helper; the helper reads the item and proposes the note, and the host's layout merge writes it (EXT-095 to
//! EXT-101). The window writes no note, stores nothing about who is followed (**the note is the state**: a note of the family in the vault, found by `forge-account` and
//! `forge-id`, is what makes the button say "Open the note") and never writes anything to the forge.
//!
//! The button has one look at a time ([`Look`]); the draw is `detail::buttons`, the answer of the source is [`FollowState::finished`].
//!
//! **Updates.** A note that exists is brought up to date: after a run of the index ended well, and when a vault opens, [`FollowState::compare`] looks at each note of the family and
//! the item the host's index holds for it, and queues the notes whose `forge-updated` is older than the index's time (parsed times; one that cannot be read counts as old; an item the
//! index does not have is left alone). [`FollowState::next_update`] hands the requests out one after the other, one in flight, so the views are not held up. An update is a
//! [`ForgeCommand::Follow`] with `update: true`, which the host's layout merge never turns into a new note (EXT-312); it shows no message, and a failure is tried again at the next
//! event, never at once. The comparison happens on those two events only, never per frame, and reads no file and asks nobody.

use super::{ForgeCommand, ForgeRef, ItemKey, ItemKind};
use crate::i18n::tr;
use crate::property_doc::Property;
use crate::vault::{NoteIndex, Vault};
use std::collections::hash_map::Entry;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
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

/// A note of the family the vault holds, as the window found it in the front matter: where it is and the time the forge gave when it was written (`forge-updated`, as text).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundNote {
    pub path: PathBuf,
    pub updated: Option<String>,
}

/// The notes of the vault that are notes of Follow, by account and `forge-id`: the ones that carry both keys in their front matter (only the front matter is read: a note is not
/// searched as a whole). A copy of a note (a conflict copy, the copy of a version the person edited) is none, and of two notes of one item the one whose path sorts first is the
/// note, so the answer does not depend on the order of the map.
pub fn scan_notes(notes: &HashMap<PathBuf, Arc<NoteIndex>>) -> HashMap<(String, String), FoundNote> {
    let mut found: HashMap<(String, String), FoundNote> = HashMap::new();
    for (path, note) in notes {
        // (the cheap test first: a note without front matter, or whose front matter has no `forge-id`, is none)
        if !note.text.starts_with("---") || is_copy(path) {
            continue;
        }
        let head = crate::markdown::front_matter_head(&note.text);
        if !head.contains("forge-id") {
            continue;
        }
        let values = crate::markdown::front_matter_values(head);
        let get = |key: &str| values.iter().find(|(k, _)| k == key).and_then(|(_, v)| v.first().cloned());
        if let (Some(account), Some(id)) = (get("forge-account"), get("forge-id")) {
            let this = FoundNote { path: path.clone(), updated: get("forge-updated") };
            let at = found.entry((account, id)).or_insert_with(|| this.clone());
            if this.path < at.path {
                *at = this;
            }
        }
    }
    found
}

/// A note of the vault that the index may know a newer state of (FRG-203): what `forge-id` says, and the time `forge-updated` says, parsed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Followed {
    pub account: String,
    pub repo: String,
    /// The number of the issue or pull request.
    pub number: String,
    /// `owner/name!7`: a GitLab merge request, so a pull request and no issue.
    pub bang: bool,
    pub forge_id: String,
    /// The time the note was written for, in seconds; none when it cannot be read (the note counts as old).
    pub updated: Option<i64>,
}

/// `owner/name#1062` or `owner/name!7` as (repository, number, bang); none for a text that is neither.
fn split_id(id: &str) -> Option<(&str, &str, bool)> {
    let at = id.rfind(['#', '!'])?;
    let (repo, number) = (&id[..at], &id[at + 1..]);
    (!repo.is_empty() && !number.is_empty() && number.chars().all(|c| c.is_ascii_alphanumeric())).then_some((repo, number, id[at..].starts_with('!')))
}

/// A click can reach the writer before the helper's RPC reply reaches the window.
enum Pending {
    Click { id: String, refused: bool },
    Update,
}

/// What the window knows of Follow. Nothing of it is saved: a restart finds the notes in the vault again.
#[derive(Default)]
pub struct FollowState {
    /// A vault is open (the window sets it every frame): the note is made into it.
    pub vault_open: bool,
    /// The folder of the open vault: everything below is dropped when it changes (a late answer, a queue, a mark of a note on its way belong to the vault they were made in).
    root: Option<PathBuf>,
    /// The requests that are on their way, one for each item: a second click does nothing while it is.
    pending: HashMap<ItemKey, Pending>,
    /// The items whose note the host took in this session, with the name the note carries; the note itself may not be written yet. An item leaves when its note was seen, when the
    /// host refused the proposal and when the vault changes.
    handed: HashMap<ItemKey, String>,
    /// The notes of the vault, by account and `forge-id`: what the window found of the family; the note is the state.
    notes: HashMap<(String, String), FoundNote>,
    /// The state of the vault the notes were read from: read again only when it changes (a scan merged, a note written), never every frame.
    scanned: Option<(u64, u64, u64)>,
    /// The vault was opened and has not been looked at for notes yet: the first look that finds notes asks for a comparison (a note that came with the vault may be old).
    after_open: bool,
    /// A comparison of the notes with the index is due: a run of the index ended well, or the vault opened (FRG-203). Never set by a frame.
    check: bool,
    /// The notes that are older than the index, waiting for their update: one is on its way at a time.
    queue: VecDeque<ItemKey>,
    /// The update on its way, if any.
    updating: Option<ItemKey>,
}

impl FollowState {
    /// Whether a request is on its way.
    pub fn waiting(&self) -> bool {
        !self.pending.is_empty()
    }

    /// The notes the window found, for the tests of the button.
    #[cfg(test)]
    pub fn set_notes(&mut self, notes: HashMap<(String, String), FoundNote>) {
        self.notes = notes;
    }

    /// Every frame, cheap: the vault that is open. Another vault (or none) drops everything that belongs to the old one: the notes, the marks of notes on their way, the requests that
    /// are on their way (their answers are ignored), the queue of updates and what the vault's notes were compared with.
    pub fn vault_seen(&mut self, vault: Option<&Vault>) {
        let root = vault.map(|v| v.root.as_path());
        if root == self.root.as_deref() {
            return;
        }
        *self = FollowState { vault_open: self.vault_open, root: root.map(Path::to_path_buf), after_open: root.is_some(), ..FollowState::default() };
    }

    /// Finds the notes of the family in the open vault again when its state changed since the last time, and only when someone looks: a forge view is on screen (`showing`), a
    /// comparison with the index is due, or the vault just opened. Without a vault there are none. A note that was seen ends the mark "on its way" of its item.
    pub fn refresh(&mut self, vault: Option<&Vault>, showing: bool) {
        if !(showing || self.check || self.after_open) {
            return;
        }
        let state = vault.map(Vault::tree_state);
        if state == self.scanned {
            return;
        }
        self.scanned = state;
        self.notes = vault.map(|v| scan_notes(&v.notes)).unwrap_or_default();
        let notes = &self.notes;
        self.handed.retain(|k, id| !notes.contains_key(&(k.r.account.clone(), id.clone())));
        // the first look at a vault that holds notes: those of the family may be older than the index (a note that was written on another computer, or while Shale was closed)
        if self.after_open && vault.is_some_and(|v| !v.notes.is_empty()) {
            self.after_open = false;
            self.check = !self.notes.is_empty();
        }
    }

    /// A run of the index ended well: the notes are compared with it at the next look (FRG-203).
    pub fn run_ended(&mut self) {
        self.check = self.vault_open;
    }

    /// Whether a comparison with the index is due.
    pub fn check_due(&self) -> bool {
        self.check
    }

    /// The notes of the vault with the keys that make them known to the index (`forge-id`, `forge-updated`), in the order of their names.
    pub fn followed(&self) -> Vec<Followed> {
        let mut all: Vec<Followed> = self
            .notes
            .iter()
            .filter_map(|((account, id), note)| {
                let (repo, number, bang) = split_id(id)?;
                Some(Followed { account: account.clone(), repo: repo.to_string(), number: number.to_string(), bang, forge_id: id.clone(), updated: note.updated.as_deref().and_then(super::parse_time) })
            })
            .collect();
        all.sort_by(|a, b| (&a.account, &a.forge_id).cmp(&(&b.account, &b.forge_id)));
        all
    }

    /// The comparison, once for the event that made it due and never per frame: for each note of the family `index` says the kind of the item and the time the index has it
    /// updated at, in seconds (none: the index does not have it, and nothing happens). A note whose time is older (or cannot be read) is queued for an update, one entry for each
    /// note. It reads no file and asks nobody; [`FollowState::next_update`] hands the requests out one at a time.
    pub fn compare(&mut self, index: impl Fn(&Followed) -> Option<(ItemKind, i64)>) {
        self.check = false;
        if !self.vault_open {
            return;
        }
        for f in self.followed() {
            let Some((kind, indexed)) = index(&f) else { continue };
            if f.updated.is_some_and(|note| indexed <= note) {
                continue;
            }
            let key = ItemKey { r: ForgeRef::new(&f.account, &f.repo, kind), id: f.number.clone() };
            if !self.pending.contains_key(&key) && !self.queue.contains(&key) {
                self.queue.push_back(key);
            }
        }
    }

    /// The next update to ask for: none while one is on its way (the notes are brought up to date one after the other, so the views are not held up), none without a vault, and
    /// none for an item whose request is on its way already (a click and an update of one item are one request).
    pub fn next_update(&mut self) -> Option<ForgeCommand> {
        if self.updating.is_some() || !self.vault_open {
            return None;
        }
        while let Some(key) = self.queue.pop_front() {
            if let Entry::Vacant(entry) = self.pending.entry(key.clone()) {
                entry.insert(Pending::Update);
                self.updating = Some(key.clone());
                return Some(ForgeCommand::Follow { key, update: true, vault: None });
            }
        }
        None
    }

    /// What the button of `key` shows. `bang`: the account is a GitLab (a merge request is `!`); `listed`: the repository is in the account's list.
    pub fn look(&self, key: &ItemKey, bang: bool, listed: bool) -> Look {
        if let Some(note) = self.notes.get(&(key.r.account.clone(), forge_id(key, bang))) {
            return Look::Open(note.path.clone());
        }
        if self.pending.contains_key(key) {
            return Look::Busy;
        }
        if !self.vault_open {
            return Look::NoVault;
        }
        if self.handed.contains_key(key) {
            return Look::Handed;
        }
        Look::Follow { kept_up_to_date: listed }
    }

    /// The click: the command that asks for the note, or none while a request of the item is on its way (a double click is one request, an update of the item too) or no vault is
    /// open.
    pub fn click(&mut self, key: &ItemKey, bang: bool) -> Option<ForgeCommand> {
        if !self.vault_open {
            return None;
        }
        let Entry::Vacant(entry) = self.pending.entry(key.clone()) else { return None };
        entry.insert(Pending::Click { id: forge_id(key, bang), refused: false });
        Some(ForgeCommand::Follow { key: key.clone(), update: false, vault: self.root.clone() })
    }

    /// The answer of the source. For a click: the words to tell the person, the name of the note that was made or why it was not (nothing was written to the forge). For an update:
    /// no words at all, and no mark "on its way" (the note is there); a failure goes to the log without title or text and is tried again at the next run. An answer for a request
    /// that is not on its way (the vault changed in between) sets no mark; that a click of the old vault made no note is still told (EXT-324).
    pub fn finished(&mut self, key: &ItemKey, update: bool, result: &Result<String, String>) -> Option<String> {
        let failed = |why: &String| Some(crate::i18n::tr_args("forge-follow-failed", &[("why", why.as_str())]));
        let Some(pending) = self.pending.remove(key) else {
            return result.as_ref().err().filter(|_| !update).and_then(failed);
        };
        if matches!(pending, Pending::Click { refused: true, .. }) {
            return None;
        }
        if self.updating.as_ref() == Some(key) {
            self.updating = None;
        }
        match (update, result) {
            (true, Ok(_)) => None,
            (true, Err(_)) => {
                tracing::warn!("a followed note of a forge item could not be brought up to date: the next run of the index asks again");
                None
            }
            (false, Ok(id)) => {
                self.handed.insert(key.clone(), id.clone());
                Some(crate::i18n::tr_args("forge-follow-done", &[("name", id.as_str())]))
            }
            (false, Err(why)) => failed(why),
        }
    }

    /// The writer refused this click's proposal. Clear a handed-off mark or remember the refusal until the helper replies.
    pub fn refused(&mut self, account: &str, id: &str) {
        self.handed.retain(|key, name| key.r.account != account || name.as_str() != id);
        for (key, pending) in &mut self.pending {
            let Pending::Click { id: name, refused } = pending else { continue };
            if key.r.account == account && name.as_str() == id {
                *refused = true;
            }
        }
    }

    /// Whether a request of the item is on its way.
    #[cfg(test)]
    pub fn is_pending(&self, key: &ItemKey) -> bool {
        self.pending.contains_key(key)
    }

    /// The updates that wait.
    #[cfg(test)]
    pub fn queued(&self) -> usize {
        self.queue.len()
    }
}

/// The properties of a note read here (EDIT-485).
pub const PROPERTIES: &[Property] = &[Property::new("forge-account", || tr("property-forge-account")), Property::new("forge-id", || tr("property-forge-id")), Property::new("forge-updated", || tr("property-forge-updated"))];
