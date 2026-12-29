//! The status of the notes (XWIKI-097, XWIKI-098, EXT-138): after every run, also one that stopped or was cancelled, the add-on leaves `status.json` in
//! its output folder, in the source-neutral shape `{at, entries: [{entry, state, sent, text, url}]}`, and the host draws the marks of the file list from it
//! **without knowing the add-on**. `sent` is the hash of the plan entry as it was sent, the same hash the host computes for a plan entry, so there is no
//! hashing of the add-on's own here: the host derives N, M, in sync and grey from it with no run, and this file only says `refused`, `failed`, `orphan`
//! and what was sent.

use crate::push::{Outcome, State as Pushed};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// The most orphan entries that are kept; the host keeps the same number and counts the rest (XWIKI-099).
pub const MAX_ORPHANS: usize = 2000;
/// The longest `text` of an entry, in characters.
pub const MAX_TEXT: usize = 80;

/// What the add-on says of an entry (EXT-138): `pushed` and `unchanged` are no states, the counts of the result keep them.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// sent, and `sent` is the hash of the plan entry that was sent
    InSync,
    /// not sent because it was changed in the XWiki by somebody else
    Refused,
    /// not sent for another reason
    Failed,
    /// in the XWiki, and the note is gone: the entry is a former vault path
    Orphan,
}

/// One entry.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// the plan key of the note; for an orphan a former one
    pub entry: String,
    pub state: State,
    /// the hash of the plan entry as it was sent; none: never sent
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent: Option<String>,
    /// the add-on's words, at most [`MAX_TEXT`] characters; plain text
    #[serde(default)]
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

/// The status of the add-on for one vault.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    /// when the run ended, seconds since 1970 (UTC)
    pub at: i64,
    pub entries: Vec<Entry>,
}

fn cut(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).take(MAX_TEXT).collect()
}

/// A key as the host takes it for a vault path: relative, with `/`, no empty part, no `..`.
fn key_ok(key: &str) -> bool {
    !key.is_empty() && !key.contains(['\\', '\0']) && !key.starts_with('/') && key.split('/').all(|p| !p.is_empty() && p != "." && p != "..")
}

/// The entries of a run: for every note of the plan that was refused or failed, or whose entry hash is stored (sent at some push), and for every stored
/// page whose note is not in the plan an orphan entry with the former vault path. A note with no stored hash and no problem has no entry (never sent: N).
/// `state` is what the run keeps (a dry run keeps nothing, so it says what the last push sent). `pages` are the pages of the plan: note key and reference.
pub fn entries(pages: &[(String, String)], state: &Pushed, out: &Outcome) -> Vec<Entry> {
    let mut entries = Vec::new();
    let mut keys = HashSet::new();
    let mut planned = HashSet::new();
    for (note, reference) in pages {
        planned.insert(reference.as_str());
        let refused = out.refused.iter().find(|p| &p.note == note);
        let failed = out.failed.iter().find(|p| &p.note == note);
        let sent = state.pages.get(reference).map(|s| s.sent.clone()).filter(|h| !h.is_empty());
        let (kind, text) = match (refused, failed) {
            (Some(p), _) => (State::Refused, cut(&p.why)),
            (None, Some(p)) => (State::Failed, cut(&p.why)),
            (None, None) if sent.is_some() => (State::InSync, String::new()),
            (None, None) => continue,
        };
        // a refused or failed note that was sent before still says what it sent
        if key_ok(note) && keys.insert(note.clone()) {
            entries.push(Entry { entry: note.clone(), state: kind, sent, text, url: None });
        }
    }
    // XWIKI-004, XWIKI-099: a page whose note is gone stays in the XWiki; its former vault path is the key, only drawn
    let mut orphans = 0;
    // EXT-204: a page whose note exists and is not sent in this run is no orphan: the note has no entry
    let not_sent: HashSet<&str> = out.not_sent.iter().map(|(page, _)| page.as_str()).collect();
    for (reference, stored) in &state.pages {
        if orphans >= MAX_ORPHANS {
            break;
        }
        if !planned.contains(reference.as_str()) && !not_sent.contains(reference.as_str()) && key_ok(&stored.note) && keys.insert(stored.note.clone()) {
            orphans += 1;
            entries.push(Entry { entry: stored.note.clone(), state: State::Orphan, sent: None, text: cut(reference), url: None });
        }
    }
    entries
}

/// The status after a run: the time `at` and the entries.
pub fn status(at: i64, pages: &[(String, String)], state: &Pushed, out: &Outcome) -> Status {
    Status { at, entries: entries(pages, state, out) }
}
