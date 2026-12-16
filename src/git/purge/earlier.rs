//! The one-time new search of the history for messages that were deleted earlier (#1483, CHAT-576).
//!
//! A message that is deleted in a note shows "Message deleted" there, and older versions of the note in the history may hold what it said while nothing in the queue names it
//! (the mark may come from a sync, from another program or from a note that was copied). This is the part of the search that is not about a note or a chat: it takes the messages that the
//! chat side found on the disk ([`Candidates`]: the block id and the time of each, never a text, never an event id), searches the history for them by the search that every purge
//! uses (`search`, [`Mode::Own`](super::search::Mode), the same identity, the same exact id, the same limits, everything that is counted there is counted here) and says what it
//! found ([`Found`]). **The search changes nothing and writes nothing**: no object, no ref, no queue entry (`scan_with` without its store).
//!
//! What was asked is what is rewritten: [`Found::asked`] holds the digest of the set that the person was shown (the messages, the versions that change and the first commits
//! that hold them, never the other commits: an autosave on top holds the same versions and changes nothing of the set), [`Expect`] carries it into a run
//! (`purge::run_asked`), which checks it again before it searches, and under the lock before the refs move (`local::check`).

use super::control;
use super::report::Remain;
use super::{addons_of, commit_refs, names, search, targets, tips, MediaFolder, Redaction, Repo, Scan, Targets};
use crate::busy::Cancel;
use std::collections::{BTreeSet, HashSet};

/// One message of a note on the disk that is deleted and that nothing vouches for as typed by a person: its block id and its time as the note shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gone {
    pub id: String,
    /// "2026-11-27 09:13"
    pub stamp: String,
}

/// The messages of one note of the disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    /// the note (`names::key`)
    pub note: String,
    pub messages: Vec<Gone>,
}

/// What the chat side found on the disk (CHAT-576): the notes with deleted messages, and what was left out or not read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Candidates {
    pub notes: Vec<Candidate>,
    /// deleted messages that were left out because their note says that a person typed the text (their entry is still in a readable check line)
    pub typed: usize,
    /// how many chat notes the vault holds
    pub chat_notes: usize,
    /// notes that could not be read
    pub unread: usize,
}

impl Candidates {
    /// How many deleted messages the notes hold that are searched for.
    pub fn marks(&self) -> usize {
        self.notes.iter().map(|n| n.messages.len()).sum()
    }

    /// One deletion for each note, by block ids: the note, and no event id. In the order of the notes, so that the same disk gives the same list.
    pub fn redactions(&self) -> Vec<Redaction> {
        let mut notes: Vec<&Candidate> = self.notes.iter().filter(|n| !n.messages.is_empty()).collect();
        notes.sort_by(|a, b| a.note.cmp(&b.note));
        notes.into_iter().map(|n| Redaction { note: n.note.clone(), block_ids: n.messages.iter().map(|m| m.id.clone()).collect(), ..Default::default() }).collect()
    }

    /// Only the messages of `keep` ((note, block id)): what a yes runs, the messages that were shown and nothing else.
    pub fn only(&self, keep: &BTreeSet<(String, String)>) -> Candidates {
        let notes = self
            .notes
            .iter()
            .filter_map(|n| {
                let messages: Vec<Gone> = n.messages.iter().filter(|m| keep.contains(&(n.note.clone(), m.id.clone()))).cloned().collect();
                (!messages.is_empty()).then(|| Candidate { note: n.note.clone(), messages })
            })
            .collect();
        Candidates { notes, ..self.clone() }
    }

    /// (note, block id) of every message: what a run checks again under the lock.
    pub fn pairs(&self) -> BTreeSet<(String, String)> {
        self.notes.iter().flat_map(|n| n.messages.iter().map(|m| (n.note.clone(), m.id.clone()))).collect()
    }

    /// The time of the message `id` of `note` as the note shows it.
    fn stamp(&self, note: &str, id: &str) -> String {
        self.notes.iter().filter(|n| n.note == note).flat_map(|n| &n.messages).find(|m| m.id == id).map(|m| m.stamp.clone()).unwrap_or_default()
    }
}

/// The set that a person is asked about, as a digest, and the messages in it (note, block id): what a run holds against what it finds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Asked {
    pub digest: String,
    pub touched: BTreeSet<(String, String)>,
}

/// What the search found: numbers and the list of the messages (the note as a person reads it, and the time), never a text, an event id or a block id.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    /// the messages whose text an older version holds, by note and time
    pub messages: Vec<(String, String)>,
    /// how many notes those messages are in
    pub notes: usize,
    /// how many versions of notes change (every distinct content once)
    pub versions: usize,
    /// how many commits hold such a version
    pub commits: usize,
    /// how many versions of notes the search looked at
    pub looked: usize,
    /// the other notes whose quote of one of these messages loses the quoted text too, as a person reads their names
    pub quoting: Vec<String>,
    /// what holds a block id of these messages and is counted, not changed (CHAT-571): never passed over
    pub remains: Vec<Remain>,
    /// the deleted messages searched for (the notes of the disk)
    pub marks: usize,
    pub typed: usize,
    pub unread: usize,
    pub chat_notes: usize,
    pub asked: Asked,
}

impl Found {
    /// What a vault with these notes has to say before any history is looked at: the numbers of the disk.
    pub fn of(c: &Candidates) -> Found {
        Found { marks: c.marks(), typed: c.typed, unread: c.unread, chat_notes: c.chat_notes, ..Default::default() }
    }

    /// Is there something to ask about: a message whose text older versions hold, and a version that changes?
    pub fn something(&self) -> bool {
        self.versions > 0 && !self.messages.is_empty()
    }
}

/// The digest of what a search found of the deletions `t`: the messages (note, block id), the versions that change (path, old blob) and the **first** commits that hold them (the
/// commits that hold a changing version and none of whose parents does). A commit that comes on top later and holds the same versions (an autosave) is none of these.
pub(super) fn digest(t: &Targets, s: &Scan) -> String {
    let mut parts: Vec<String> = vec![];
    for (d, id) in &s.touched {
        parts.push(format!("m {} {id}", t.deletions[*d].red.note));
    }
    for (path, blob) in s.fixed.keys() {
        let hex: String = path.iter().map(|b| format!("{b:02x}")).collect();
        parts.push(format!("v {hex} {blob}"));
    }
    let bad: HashSet<&str> = s.commits.iter().filter(|c| c.bad(&s.fixed)).map(|c| c.sha.as_str()).collect();
    for c in s.commits.iter().filter(|c| bad.contains(c.sha.as_str()) && !c.parents.iter().any(|p| bad.contains(p.as_str()))) {
        parts.push(format!("c {}", c.sha));
    }
    parts.sort();
    crate::digest::sha256_hex(parts.join("\n").as_bytes())
}

/// What a search found, as numbers and a list.
fn fill(found: &mut Found, cands: &Candidates, t: &Targets, s: &Scan) {
    let mut listed: BTreeSet<(String, String, String)> = BTreeSet::new();
    let mut touched: BTreeSet<(String, String)> = BTreeSet::new();
    for (d, id) in &s.touched {
        let note = &t.deletions[*d].red.note;
        touched.insert((note.clone(), id.clone()));
        listed.insert((names::show_key(note), cands.stamp(note, id), id.clone()));
    }
    found.messages = listed.into_iter().map(|(note, stamp, _)| (note, stamp)).collect();
    found.notes = found.messages.iter().map(|m| m.0.as_str()).collect::<BTreeSet<_>>().len();
    found.versions = s.fixed.len();
    found.commits = s.commits.iter().filter(|c| c.bad(&s.fixed)).count();
    found.looked = s.looked;
    found.quoting = s.quoting.iter().map(|p| String::from_utf8_lossy(p).into_owned()).collect::<BTreeSet<_>>().into_iter().collect();
    found.remains = s.remains.clone();
    found.asked = Asked { digest: digest(t, s), touched };
}

/// Whether `e` is the error of a search that was stopped on request: nothing was changed.
pub fn is_stopped(e: &str) -> bool {
    e == control::STOPPED
}

/// The error of a search that was stopped on request (see [`is_stopped`]).
pub fn stopped() -> String {
    control::STOPPED.into()
}

/// Search the history of `repo` for the messages of `cands` (CHAT-576): by the search of every purge, in this device's own mode, **without writing anything**. A history that was never
/// made holds nothing. Stops with the error [`is_stopped`] knows when `cancel` says so.
pub fn look(repo: &Repo, cands: &Candidates, cancel: &Cancel) -> Result<Found, String> {
    let _watch = control::watch(cancel);
    let mut found = Found::of(cands);
    let reds = cands.redactions();
    if reds.is_empty() || repo.git_dir.as_ref().is_some_and(|g| !g.join("HEAD").exists()) {
        return Ok(found);
    }
    let t = targets(&reds, &MediaFolder::load(&repo.vault), &addons_of(&repo.vault));
    let refs = commit_refs(repo)?;
    let scope = search::scope(repo, &t, search::Mode::Own)?;
    let s = search::scan_with(repo, &t, &tips(&refs), &scope, &mut |_: &search::Visit<'_>| {}, false)?;
    fill(&mut found, cands, &t, &s);
    // a version that changes and that no listed message explains is never asked about and never rewritten: it is an error that is said
    if found.versions > 0 && found.messages.is_empty() {
        return Err(format!("{} version(s) of notes would change that no message of the list explains; nothing was changed", found.versions));
    }
    Ok(found)
}

/// What a run holds against what it finds (CHAT-576): the digest of the set that was asked about, and the messages in it, which must still be messages that nothing vouches for
/// as typed (`fresh` reads the notes of the disk again).
pub struct Expect<'a> {
    pub asked: Asked,
    pub fresh: &'a dyn Fn() -> Result<BTreeSet<(String, String)>, String>,
}

impl Expect<'_> {
    /// Is the set that a search found the one that was asked about? The error [`control::DIFFERS`] says it is not: nothing was changed.
    pub(super) fn agrees(&self, digest: &str) -> Result<(), String> {
        if self.asked.digest == digest {
            Ok(())
        } else {
            Err(control::DIFFERS.into())
        }
    }

    /// Are the messages of the asked set still deleted messages in the notes of the disk that nothing vouches for as typed?
    pub(super) fn still(&self) -> Result<bool, String> {
        if self.asked.touched.is_empty() {
            return Ok(true);
        }
        let now = (self.fresh)()?;
        Ok(self.asked.touched.iter().all(|p| now.contains(p)))
    }
}

/// What a run for an asked set came to: it ran, or the set is not the one that was asked about and nothing was changed.
#[derive(Debug)]
pub enum Asking {
    Ran(super::Outcome),
    Different,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gone(id: &str, stamp: &str) -> Gone {
        Gone { id: id.into(), stamp: stamp.into() }
    }

    // spec: CHAT-576
    #[test]
    fn chat_576_the_disk_makes_one_deletion_for_each_note_in_the_order_of_the_notes_and_names_no_event() {
        // the break: in `redactions` set `event_id` to something, or skip the sort (the same disk then gives another list and another digest), or make one deletion for all notes
        let c = Candidates {
            notes: vec![
                Candidate { note: "b.md".into(), messages: vec![gone("m-0000000000000002", "2026-11-27 09:13")] },
                Candidate { note: "a.md".into(), messages: vec![gone("m-0000000000000001", "2026-11-26 10:00"), gone("m-0000000000000003", "2026-11-26 10:01")] },
                Candidate { note: "c.md".into(), messages: vec![] },
            ],
            ..Default::default()
        };
        let reds = c.redactions();
        assert_eq!(reds.len(), 2, "a note without a deleted message has none");
        assert_eq!((reds[0].note.as_str(), reds[1].note.as_str()), ("a.md", "b.md"));
        assert_eq!(reds[0].block_ids, vec!["m-0000000000000001".to_string(), "m-0000000000000003".to_string()]);
        assert!(reds.iter().all(|r| r.event_id.is_empty() && r.also.is_empty() && r.files.is_empty() && r.blocks_of.is_none()));
        assert_eq!(c.marks(), 3);
        assert_eq!(c.pairs().len(), 3);
        assert_eq!(c.stamp("a.md", "m-0000000000000003"), "2026-11-26 10:01");
        assert_eq!(c.stamp("a.md", "m-00000000000000ff"), "");
        // a yes runs the messages that were shown and none of the others
        // the break: in `only` keep every message of a note that has one of them
        let keep: BTreeSet<(String, String)> = [("a.md".to_string(), "m-0000000000000003".to_string())].into();
        let one = c.only(&keep);
        assert_eq!(one.pairs(), keep);
        assert_eq!(one.redactions()[0].block_ids, vec!["m-0000000000000003".to_string()]);
    }

    // spec: CHAT-576
    #[test]
    fn chat_576_the_asked_set_is_the_one_found_and_its_messages_must_still_be_there() {
        // the break: in `agrees` return Ok for any digest, or in `still` return true without reading the notes again
        let asked = Asked { digest: "aa".into(), touched: [("a.md".to_string(), "m-1".to_string())].into() };
        let now: BTreeSet<(String, String)> = [("a.md".to_string(), "m-1".to_string()), ("b.md".to_string(), "m-2".to_string())].into();
        let fresh = || -> Result<BTreeSet<(String, String)>, String> { Ok(now.clone()) };
        let e = Expect { asked: asked.clone(), fresh: &fresh };
        assert!(e.agrees("aa").is_ok());
        assert_eq!(e.agrees("bb"), Err(control::DIFFERS.to_string()));
        assert_eq!(e.still(), Ok(true), "a message that is new on the disk is none of the asked set");
        let typed_now = || -> Result<BTreeSet<(String, String)>, String> { Ok([("b.md".to_string(), "m-2".to_string())].into()) };
        let e = Expect { asked, fresh: &typed_now };
        assert_eq!(e.still(), Ok(false), "a message that nothing vouches for any more is not cleaned");
        let broken = || -> Result<BTreeSet<(String, String)>, String> { Err("the note cannot be read".to_string()) };
        let e = Expect { asked: Asked::default(), fresh: &broken };
        assert_eq!(e.still(), Ok(true), "nothing asked, nothing to check");
        let e = Expect { asked: Asked { digest: String::new(), touched: [("x".to_string(), "y".to_string())].into() }, fresh: &broken };
        assert!(e.still().is_err(), "a note that cannot be read is an error, never a yes");
    }

    // spec: CHAT-576
    #[test]
    fn chat_576_found_asks_only_when_a_message_and_a_version_are_there() {
        // the break: in `something` look at the versions alone: a change that no listed message explains would be asked about with an empty list
        let mut f = Found::default();
        assert!(!f.something());
        f.versions = 2;
        assert!(!f.something(), "versions that no message explains are never rewritten on a yes");
        f.messages.push(("a.md".into(), "2026-11-27 09:13".into()));
        assert!(f.something());
        f.versions = 0;
        assert!(!f.something());
    }
}
