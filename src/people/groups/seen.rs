//! What this device last knew of each person and group note (PPL-047 to PPL-056, #1442), kept in `groups-seen.json` beside `state.json`
//! ([`crate::device_local::local_dir`], never synced), and the comparison of that with what a note says now. Only paths, hashes and days are
//! kept, never text of a note. **When in doubt, nothing is marked**: a note seen for the first time, a note that cannot be read for sure and
//! a note that is only missing on this device change no line of anybody's note.
//!
//! The record of a note moves on only after the notes it touches were written: until then the change waits as [`Pending`] in the same file and
//! is applied again, with its day, after a crash (PPL-050).

use super::change::{self, Change, Looked};
use super::model;
use crate::vault::rel_to_string;
use crate::vault_state::Versioned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// The file, in the local state folder of the vault. The name is left out of every commit (`git.rs`, `git/history.rs`).
pub const FILE: &str = crate::device_local::GROUPS_SEEN_FILE;

/// One member of a group as last seen.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    /// the hash of the entry as written: tells whether the list still names it, without keeping a name
    pub written: String,
    /// the person note it resolved to, if any
    #[serde(default)]
    pub person: Option<String>,
}

/// What is kept of one note.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    /// the hash of [`change::comparable`]
    pub hash: String,
    /// the hashes of the entries of `identities`, to follow a renamed note (PPL-054)
    #[serde(default)]
    pub ids: Vec<String>,
    /// the day this device last saw the note differ (or saw it first)
    pub day: String,
    /// the day of the last change of this person for which this device wrote markers
    #[serde(default)]
    pub marked: Option<String>,
    /// for a group note: its members
    #[serde(default)]
    pub members: Option<Vec<Member>>,
}

/// A run whose notes are not written yet (PPL-050): what to do, and what the records say after it (`None`: the record goes).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pending {
    pub id: u64,
    pub changes: Vec<Change>,
    pub records: BTreeMap<String, Option<Record>>,
    /// its notes are written (or their failure was told); it waits only for the runs before it
    #[serde(default)]
    pub done: bool,
}

/// The whole file.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct File {
    #[serde(default)]
    pub version: u64,
    #[serde(default)]
    pub notes: BTreeMap<String, Record>,
    #[serde(default)]
    pub pending: Vec<Pending>,
}

impl Versioned for File {
    const CURRENT: u64 = 1;
    const WHAT: &'static str = "record of the contact groups";
    fn step(_: &mut Map<String, Value>, _: u64) {}
}

impl File {
    /// The record of `key` as it is after every run that waits (PPL-050).
    pub fn known(&self, key: &str) -> Option<&Record> {
        for p in self.pending.iter().rev() {
            if let Some(r) = p.records.get(key) {
                return r.as_ref();
            }
        }
        self.notes.get(key)
    }

    /// Every key that has a record, as [`File::known`] sees it.
    pub fn keys(&self) -> BTreeSet<&str> {
        let all = self.notes.keys().chain(self.pending.iter().flat_map(|p| p.records.keys())).map(String::as_str);
        all.filter(|k| self.known(k).is_some()).collect()
    }

    /// The records take what `records` says.
    pub fn apply(&mut self, records: BTreeMap<String, Option<Record>>) {
        for (key, record) in records {
            match record {
                Some(r) => {
                    self.notes.insert(key, r);
                }
                None => {
                    self.notes.remove(&key);
                }
            }
        }
    }

    /// A run waits for its notes to be written; the number to [`File::commit`] it with.
    pub fn wait(&mut self, changes: Vec<Change>, records: BTreeMap<String, Option<Record>>) -> u64 {
        let id = self.pending.iter().map(|p| p.id).max().unwrap_or(0) + 1;
        self.pending.push(Pending { id, changes, records, done: false });
        id
    }

    /// The notes of the run `id` were written, or their failure was told: its records are taken.
    pub fn commit(&mut self, id: u64) {
        if let Some(p) = self.pending.iter_mut().find(|p| p.id == id) {
            p.done = true;
        }
        // in the order the runs were recorded, so that an older run never writes over a newer record
        while self.pending.first().is_some_and(|p| p.done) {
            let done = self.pending.remove(0);
            self.apply(done.records);
        }
    }
}

#[cfg(test)]
thread_local! {
    /// how many note texts this thread hashed (the window's thread must not hash a whole address book, DEV-130)
    pub static HASHED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A hash that is the same in every version of the program and on every computer.
fn hash(text: &str) -> String {
    let digest = aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, text.as_bytes());
    digest.as_ref().iter().take(16).map(|b| format!("{b:02x}")).collect()
}

/// What one text of a note says, as far as this module cares.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct State {
    pub hash: String,
    pub ids: Vec<String>,
    /// for a group: the members as written
    pub members: Option<Vec<String>>,
    /// the target of the `own-contact` link (ZAM-065)
    pub own: Option<String>,
    /// false for a text that may be half of the note: empty, front matter that does not end, the markers of a merge conflict
    pub sure: bool,
    /// the note was anonymized (ZAM-048): nothing is kept of it
    pub anonymized: bool,
}

/// The hashes of the entries of the `identities` list (each entry with all its lines but the `synced` stamp).
fn identity_hashes(text: &str) -> Vec<String> {
    let head = crate::markdown::front_matter_head(text);
    let mut entries: Vec<String> = vec![];
    let (mut inside, mut indent) = (false, None);
    for line in head.lines() {
        let top = !line.starts_with([' ', '\t', '-', '#']) && line.contains(':');
        if top {
            inside = line.split(':').next().is_some_and(|k| k.trim().eq_ignore_ascii_case("identities"));
            continue;
        }
        if !inside || line.trim() == "---" {
            continue;
        }
        let spaces = line.len() - line.trim_start().len();
        let item = line.trim_start().strip_prefix("- ");
        if item.is_some() && *indent.get_or_insert(spaces) == spaces {
            entries.push(String::new());
        }
        let field = item.unwrap_or_else(|| line.trim_start()).trim();
        if let Some(entry) = entries.last_mut().filter(|_| !field.is_empty() && !field.starts_with("synced:")) {
            entry.push_str(field);
            entry.push('\n');
        }
    }
    entries.iter().filter(|e| !e.is_empty()).map(|e| hash(e)).collect()
}

/// What `text` says.
pub fn state_of(text: &str) -> State {
    #[cfg(test)]
    HASHED.set(HASHED.get() + 1);
    let values = crate::markdown::front_matter_values(text);
    let conflict = ["<<<<<<< ", ">>>>>>> "].iter().all(|m| text.lines().any(|l| l.starts_with(m)));
    let unended = text.starts_with("---") && crate::markdown::front_matter_head(text).is_empty();
    // `own-contact: none` holds no link; `own-contact-possible` is another key (ZAM-065)
    let own = values.iter().find(|(k, _)| k == "own-contact").and_then(|(_, v)| v.first()).and_then(|v| model::link_target(v));
    State {
        hash: hash(&change::comparable(text)),
        ids: identity_hashes(text),
        members: model::is_group(text).then(|| model::member_targets(text)),
        own,
        sure: !text.trim().is_empty() && !conflict && !unended,
        anonymized: values.iter().any(|(k, _)| k.ends_with("-anonymized")),
    }
}

/// A state and the person note each member resolves to now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub state: State,
    pub people: Vec<Option<PathBuf>>,
}

impl Note {
    fn members(&self) -> Option<Vec<Member>> {
        let written = self.state.members.as_ref()?;
        Some(written.iter().zip(&self.people).map(|(w, p)| Member { written: hash(&w.to_lowercase()), person: p.as_deref().map(rel_to_string) }).collect())
    }

    fn record(&self, day: &str, marked: Option<String>) -> Record {
        Record { hash: self.state.hash.clone(), ids: self.state.ids.clone(), day: day.to_string(), marked, members: self.members() }
    }
}

/// One note to look at.
#[derive(Clone, Debug)]
pub struct Item {
    pub rel: PathBuf,
    /// None: the note is not there any more
    pub now: Option<Note>,
    /// for a save in this window: the note as it was on disk before it
    pub before: Option<Note>,
}

/// A person whose note really changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Changed {
    pub person: PathBuf,
    /// the own-contact link of the note
    pub own: Option<String>,
    /// for a change from elsewhere (PPL-053)
    pub looked: Option<Looked>,
}

/// What a look found.
#[derive(Debug, Default)]
pub struct Found {
    /// group note, members that came, members that went
    pub groups: Vec<(PathBuf, Vec<PathBuf>, Vec<PathBuf>)>,
    pub changed: Vec<Changed>,
    /// what the records say now (only those that differ)
    pub records: BTreeMap<String, Option<Record>>,
}

impl Found {
    /// The changes of the blocks (PPL-045): `groups_of` gives the groups of a person, `day_of` the day of the change of a note (PPL-051). The records
    /// of the people that get markers are told so (PPL-053).
    pub fn changes(&mut self, file: &File, groups_of: &dyn Fn(&Path) -> Vec<PathBuf>, day_of: &dyn Fn(&Path) -> String) -> Vec<Change> {
        let mut out = vec![];
        for (group, added, removed) in &self.groups {
            out.push(Change { group: group.clone(), added: added.clone(), removed: removed.clone(), day: Some(day_of(group)), ..Change::default() });
        }
        for c in &self.changed {
            let day = day_of(&c.person);
            let groups = groups_of(&c.person);
            if groups.is_empty() {
                continue;
            }
            for group in groups {
                let seen = c.looked.iter().map(|l| (c.person.clone(), l.clone())).collect();
                out.push(Change { group, changed: vec![c.person.clone()], day: Some(day.clone()), seen, ..Change::default() });
            }
            let key = rel_to_string(&c.person);
            let record = self.records.get(&key).cloned().unwrap_or_else(|| file.known(&key).cloned());
            if let Some(mut r) = record {
                r.marked = Some(day);
                self.records.insert(key, Some(r));
            }
        }
        change::merged(out)
    }
}

/// The paths that are gone and the new paths they are now (PPL-054): the same hash or a shared identity, one to one.
fn renames(file: &File, items: &[Item]) -> BTreeMap<String, String> {
    let gone: Vec<(String, &Record)> = items.iter().filter(|i| i.now.is_none()).filter_map(|i| Some((rel_to_string(&i.rel), file.known(&rel_to_string(&i.rel))?))).collect();
    let fresh: Vec<(String, &State)> =
        items.iter().filter(|i| i.before.is_none() && file.known(&rel_to_string(&i.rel)).is_none()).filter_map(|i| Some((rel_to_string(&i.rel), &i.now.as_ref()?.state))).filter(|(_, s)| s.sure && !s.anonymized).collect();
    let same = |r: &Record, s: &State| r.hash == s.hash || r.ids.iter().any(|id| s.ids.contains(id));
    let mut out = BTreeMap::new();
    for (old, record) in &gone {
        let mut to = fresh.iter().filter(|(_, s)| same(record, s));
        let (Some((new, state)), None) = (to.next(), to.next()) else { continue };
        if gone.iter().filter(|(_, r)| same(r, state)).count() == 1 {
            out.insert(old.clone(), new.clone());
        }
    }
    out
}

/// `record` with its members following the notes that moved and without the notes that are `gone`.
fn follow(mut record: Record, moved: &BTreeMap<String, String>, gone: &BTreeSet<String>) -> Record {
    for m in record.members.iter_mut().flatten() {
        match &m.person {
            Some(p) if moved.contains_key(p) => m.person = moved.get(p).cloned(),
            Some(p) if gone.contains(p) => m.person = None,
            _ => {}
        }
    }
    record
}

/// The members that came and went between `old` and `new` (PPL-053): a removal is a member the list no longer names, not one whose note is not
/// here; an entry that was named before and resolves only now is no addition.
fn member_changes(old: &[Member], new: &[Member]) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let person = |list: &[Member], p: &str| list.iter().any(|m| m.person.as_deref() == Some(p));
    let names = |list: &[Member], w: &str| list.iter().any(|m| m.written == w);
    let added = new.iter().filter(|m| !names(old, &m.written)).filter_map(|m| m.person.as_deref().filter(|p| !person(old, p)));
    let removed = old.iter().filter(|m| !names(new, &m.written)).filter_map(|m| m.person.as_deref().filter(|p| !person(new, p)));
    (added.map(PathBuf::from).collect(), removed.map(PathBuf::from).collect())
}

/// Every path once, in the order it came.
fn once(list: &mut Vec<PathBuf>) {
    let mut had = BTreeSet::new();
    list.retain(|p| had.insert(p.clone()));
}

/// Compare what `items` say now with what was known (PPL-047 to PPL-054). `day_of` gives the day of the change of a note (PPL-051).
pub fn look(file: &File, items: &[Item], day_of: &dyn Fn(&Path) -> String) -> Found {
    let mut found = Found::default();
    let moved = renames(file, items);
    let mut gone = BTreeSet::new();
    for i in items {
        let key = rel_to_string(&i.rel);
        if i.now.as_ref().is_none_or(|n| n.state.anonymized) && file.known(&key).is_some() {
            found.records.insert(key.clone(), None);
            if !moved.contains_key(&key) {
                gone.insert(key);
            }
        }
    }
    if !moved.is_empty() || !gone.is_empty() {
        for key in file.keys() {
            if let Some(r) = file.known(key).filter(|_| !found.records.contains_key(key)) {
                let followed = follow(r.clone(), &moved, &gone);
                if followed != *r {
                    found.records.insert(key.to_string(), Some(followed));
                }
            }
        }
    }
    for item in items {
        let Some(now) = item.now.as_ref().filter(|n| !n.state.anonymized) else { continue };
        let key = rel_to_string(&item.rel);
        let from = moved.iter().find(|(_, new)| **new == key).map_or(key.as_str(), |(old, _)| old);
        let base = file.known(from).map(|r| follow(r.clone(), &moved, &gone));
        if !now.state.sure && item.before.is_none() {
            continue;
        }
        let day = day_of(&item.rel);
        if base.is_none() && item.before.is_none() {
            found.records.insert(key, Some(now.record(&day, None)));
            continue;
        }
        let before = item.before.as_ref();
        let was_group = base.as_ref().is_some_and(|b| b.members.is_some()) || before.is_some_and(|b| b.state.members.is_some());
        let members = now.members();
        let mut differs = false;
        if was_group || members.is_some() {
            // a group that another program left without its list is not taken for one whose members all went
            if members.is_none() && before.is_none() {
                continue;
            }
            let new = members.unwrap_or_default();
            let (mut added, mut removed) = (vec![], vec![]);
            let olds = [base.as_ref().map(|b| b.members.clone().unwrap_or_default()), before.map(|b| b.members().unwrap_or_default())];
            for old in olds.iter().flatten() {
                let (came, went) = member_changes(old, &new);
                added.extend(came);
                removed.extend(went);
            }
            once(&mut added);
            once(&mut removed);
            if !added.is_empty() || !removed.is_empty() {
                differs = true;
                found.groups.push((item.rel.clone(), added, removed));
            }
        } else {
            let changed = base.as_ref().is_some_and(|b| b.hash != now.state.hash) || before.is_some_and(|b| b.state.hash != now.state.hash);
            if changed {
                differs = true;
                let looked = base.as_ref().filter(|_| before.is_none()).map(|b| Looked { since: b.day.clone(), marked: b.marked.clone() });
                found.changed.push(Changed { person: item.rel.clone(), own: now.state.own.clone(), looked });
            }
        }
        let record = now.record(&day, base.as_ref().and_then(|b| b.marked.clone()));
        // a note that says the same as before keeps its record, day and all
        let same = base.as_ref().is_some_and(|b| Record { day: b.day.clone(), ..record.clone() } == *b);
        if differs || !same || from != key {
            found.records.insert(key, Some(record));
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: PPL-070
    #[test]
    fn ppl_070_reading_a_row_of_links_whole_marks_nobody_removed() {
        // what was recorded when the brackets of the first and the last link were lost: only Ben resolved
        let member = |written: &str, person: Option<&str>| Member { written: hash(&written.to_lowercase()), person: person.map(str::to_string) };
        let old = [member("[anna", None), member("Ben", Some("Ben.md")), member("Carl]", None)];
        let now = state_of("---\ntype: group\nmembers: [[Anna]], [[Ben]], [[Carl]]\n---\n").members.unwrap();
        assert_eq!(now, ["Anna", "Ben", "Carl"]);
        let new: Vec<Member> = now.iter().map(|n| member(n, Some(&format!("{n}.md")))).collect();
        let (added, removed) = member_changes(&old, &new);
        assert!(removed.is_empty(), "{removed:?}");
        assert_eq!(added, [PathBuf::from("Anna.md"), PathBuf::from("Carl.md")]);
    }
}
