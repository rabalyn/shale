//! Which notes the trail lists and what happened to them since this device looked last (SYNC-215,
//! SYNC-219, SYNC-220). **Nothing here writes into the vault.**

use super::format::{Kind, Record};
use super::keys::{Id, Keys};
use crate::git::{names, Git};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::ffi::OsStr;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// The most notes the trail lists.
pub const MAX_NOTES: usize = 20_000;
/// The most bytes of a listed note.
pub const MAX_NOTE: u64 = 2 << 20;
/// The front matter property of a contact that a source numbered.
const NUMBER: &str = "zammad-user-id";

/// What this device saw last of one note. Kept outside the vault.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    pub note: Id,
    pub source: Option<Id>,
    pub value: Id,
    size: u64,
    /// Nanoseconds since 1970 of the file's modification.
    modified: u128,
}

impl Seen {
    fn day(&self, today: u16) -> u16 {
        u16::try_from(self.modified / 1_000_000_000 / 86_400).unwrap_or(today).min(today)
    }
}

/// By the path as git's lists keep it (`names::key`).
pub type State = BTreeMap<String, Seen>;

/// The listed notes of the vault now.
#[derive(Default)]
pub struct Scan {
    pub now: State,
    /// Listed or maybe listed, but not looked into: what was seen last stays, and there is no record.
    pub kept: HashSet<String>,
    /// Notes that are not listed because they are too big or too many.
    pub left_out: usize,
}

/// The address book folders of the vault.
pub fn books(vault: &Path) -> Vec<String> {
    crate::vault_state::VaultData::load(vault).0.settings.books().into_iter().map(|b| b.folder).filter(|f| !f.trim().is_empty()).collect()
}

/// The git-ignored `.md` files that lie in no hidden folder.
fn ignored_notes(git: &Git, vault: &Path) -> Result<Vec<PathBuf>, String> {
    let args: [&OsStr; 5] = ["ls-files", "--others", "--ignored", "--exclude-standard", "-z"].map(OsStr::new);
    let out = git.ok(vault, &args)?;
    let mut found = Vec::new();
    for name in out.stdout.split(|b| *b == 0).filter(|s| !s.is_empty()) {
        let path = names::path_of(name)?;
        let note = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("md"));
        if note && !path.components().any(|c| c.as_os_str().to_string_lossy().starts_with('.')) {
            found.push(path);
        }
    }
    found.sort();
    Ok(found)
}

/// The number a source gave the contact of this note.
pub fn number(text: &str) -> Option<String> {
    let text = crate::vault::without_mark(text);
    if !text.trim_start().starts_with("---") {
        return None;
    }
    let (_, values) = crate::markdown::front_matter_values(text).into_iter().find(|(k, _)| k == NUMBER)?;
    values.into_iter().map(|v| v.trim().trim_matches(['"', '\'']).to_string()).find(|v| !v.is_empty())
}

/// What the note is now; `Ok(None)` when it is not one the trail lists.
fn look(keys: &Keys, vault: &Path, rel: &Path, book: Option<&str>, size: u64, modified: u128) -> std::io::Result<Option<Seen>> {
    let mut bytes = Vec::new();
    crate::fsutil::open_read(vault.join(rel))?.take(MAX_NOTE + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_NOTE {
        return Err(std::io::ErrorKind::FileTooLarge.into());
    }
    let text = String::from_utf8_lossy(&bytes);
    if book.is_none() && crate::git::guard::private_type(&text).is_none() {
        return Ok(None);
    }
    let source = book.zip(number(&text)).map(|(b, n)| keys.source_id(b, &n));
    Ok(Some(Seen { note: keys.note_id(rel), source, value: keys.version(&bytes), size, modified }))
}

/// Looks at the listed notes. A note whose size and time are those of `before` is not read again.
pub fn scan(git: &Git, vault: &Path, keys: &Keys, before: &State) -> Result<Scan, String> {
    let books = books(vault);
    let mut scan = Scan::default();
    for rel in ignored_notes(git, vault)? {
        let key = names::key(&rel);
        // a link is no note of this vault
        let Ok(meta) = std::fs::symlink_metadata(vault.join(&rel)) else {
            scan.kept.insert(key);
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let modified = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos());
        let book = books.iter().find(|b| crate::people::books::in_books(&rel, std::slice::from_ref(b)));
        let same = before.get(&key).filter(|s| s.size == meta.len() && s.modified == modified);
        let seen = match same {
            Some(s) => Some(s.clone()),
            None => match look(keys, vault, &rel, book.map(String::as_str), meta.len(), modified) {
                Ok(s) => s,
                Err(e) => {
                    scan.left_out += usize::from(e.kind() == std::io::ErrorKind::FileTooLarge);
                    scan.kept.insert(key);
                    continue;
                }
            },
        };
        let Some(seen) = seen else { continue };
        if scan.now.len() == MAX_NOTES {
            scan.left_out += 1;
            scan.kept.insert(key);
            continue;
        }
        scan.now.insert(key, seen);
    }
    Ok(scan)
}

#[cfg(test)]
thread_local! {
    /// Names made lower case by `changes` on this thread (the work SYNC-220 bounds).
    static LOWERED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn lowered(key: &str) -> String {
    #[cfg(test)]
    LOWERED.with(|n| n.set(n.get() + 1));
    key.to_lowercase()
}

/// The records of what changed from `before` to the scan, and what this device has seen then.
pub fn changes(vault: &Path, before: &State, scan: Scan, today: u16) -> (Vec<Record>, State) {
    let Scan { mut now, kept, .. } = scan;
    for key in &kept {
        if let Some(s) = before.get(key) {
            now.insert(key.clone(), s.clone());
        }
    }
    let exists = |key: &str| names::path_of_key(key).is_none_or(|p| vault.join(p).symlink_metadata().is_ok());
    // the notes that are not there any more, by value: a new note of the same value is the old one renamed
    let mut gone: BTreeMap<Id, Vec<&str>> = BTreeMap::new();
    let there: HashSet<String> = now.keys().map(|k| lowered(k)).collect();
    for (key, s) in before.iter().filter(|(k, _)| !now.contains_key(*k)) {
        // (a rename that only changed the case leaves the old name "there" on some disks)
        let case_only = there.contains(&lowered(key));
        if case_only || !exists(key) {
            gone.entry(s.value).or_default().push(key);
        }
    }
    let mut records = Vec::new();
    for (key, s) in &now {
        let record = |kind, earlier, previous| Record { note: s.note, source: s.source, earlier, value: Some(s.value), previous, day: s.day(today), kind };
        match before.get(key) {
            Some(old) if old.value == s.value => {}
            Some(old) => records.push(record(Kind::Changed, None, Some(old.value))),
            None => match gone.get_mut(&s.value).and_then(Vec::pop) {
                Some(old) => records.push(record(Kind::Renamed, before.get(old).map(|o| o.note), Some(s.value))),
                None => records.push(record(Kind::FirstSeen, None, None)),
            },
        }
    }
    for key in gone.into_values().flatten() {
        // a name that only changed its case is the renamed note, not a deleted one
        if let Some(old) = before.get(key).filter(|_| !exists(key)) {
            records.push(Record { note: old.note, source: old.source, earlier: None, value: None, previous: Some(old.value), day: today, kind: Kind::Deleted });
        }
    }
    (records, now)
}

#[cfg(test)]
mod tests {
    use super::super::keys::tests::keys;
    use super::*;
    use crate::git::tests::{read, write, Env};

    const TODAY: u16 = 30_000;

    fn vault(env: &Env) -> PathBuf {
        let v = env.folder("vault");
        env.git(&v, &["init", "--quiet"]);
        write(&v, ".gitignore", "People/\nmail/\n.hidden/\n");
        write(&v, "People/Ada.md", "---\ntype: person\nzammad-user-id: 7\n---\nAda\n");
        write(&v, "People/.waiting/Ada.md", "waiting\n");
        write(&v, "People/photo.png", "png");
        write(&v, "mail/Hi.md", "---\ntype: email\n---\nhi\n");
        write(&v, "mail/Chat.md", "---\ntype: chat-archive\n---\nc\n");
        write(&v, "mail/Plain.md", "no type\n");
        write(&v, ".hidden/Bob.md", "---\ntype: person\n---\n");
        write(&v, "Synced.md", "---\ntype: person\n---\n");
        let settings = r#"{"address_books":[{"name":"People","folder":"People","kind":"own"}]}"#;
        write(&v, ".shale/settings.json", settings);
        v
    }

    fn step(env: &Env, v: &Path, before: &State) -> (Vec<Record>, State) {
        let s = scan(&env.git, v, &keys(1), before).unwrap();
        changes(v, before, s, TODAY)
    }

    // spec: SYNC-215, SYNC-219
    #[test]
    fn sync_215_only_ignored_private_notes_are_listed_and_none_is_changed() {
        let env = Env::new("trail-listed");
        let v = vault(&env);
        let before = read(&v, "People/Ada.md");
        let (records, state) = step(&env, &v, &State::new());
        assert_eq!(state.keys().cloned().collect::<Vec<_>>(), ["People/Ada.md", "mail/Hi.md"].map(|p| names::key(Path::new(p))));
        assert_eq!(records.len(), 2);
        assert!(records.iter().all(|r| r.kind == Kind::FirstSeen && r.previous.is_none()));
        assert_eq!(records[0].source, Some(keys(1).source_id("People", "7")));
        assert_eq!(read(&v, "People/Ada.md"), before);
        assert_eq!(step(&env, &v, &state).0, vec![], "nothing changed, nothing new");
    }

    // spec: SYNC-220
    #[test]
    fn sync_220_changed_renamed_and_deleted_are_recorded_and_a_note_that_is_now_synced_is_not() {
        let env = Env::new("trail-changes");
        let v = vault(&env);
        let (_, first) = step(&env, &v, &State::new());
        write(&v, "People/Ada.md", "---\ntype: person\n---\nAda, changed\n");
        std::fs::rename(v.join("mail").join("Hi.md"), v.join("mail").join("Hello.md")).unwrap();
        let (records, second) = step(&env, &v, &first);
        assert_eq!(records.iter().map(|r| r.kind).collect::<Vec<_>>(), [Kind::Changed, Kind::Renamed]);
        let ada = &first[&names::key(Path::new("People/Ada.md"))];
        assert_eq!(records[0].previous, Some(ada.value));
        assert_eq!(records[1].earlier, Some(keys(1).note_id(Path::new("mail/Hi.md"))));
        std::fs::remove_file(v.join("People").join("Ada.md")).unwrap();
        write(&v, ".gitignore", "People/\n.hidden/\n");
        let (records, third) = step(&env, &v, &second);
        assert_eq!(records.iter().map(|r| (r.kind, r.day, r.value)).collect::<Vec<_>>(), [(Kind::Deleted, TODAY, None)], "the mail note is synced now: no record");
        assert!(third.is_empty());
    }

    // spec: SYNC-220
    #[test]
    fn sync_220_a_note_too_big_keeps_what_was_seen_and_has_no_record() {
        let env = Env::new("trail-big");
        let v = vault(&env);
        let (_, first) = step(&env, &v, &State::new());
        write(&v, "People/Ada.md", &"x".repeat(MAX_NOTE as usize + 1));
        let s = scan(&env.git, &v, &keys(1), &first).unwrap();
        assert_eq!(s.left_out, 1);
        let (records, state) = changes(&v, &first, s, TODAY);
        assert_eq!(records, vec![]);
        assert_eq!(state, first);
    }

    // spec: SYNC-220
    #[test]
    fn sync_220_many_deleted_among_many_present_are_compared_once_each() {
        let dir = test_dir::TestDir::new("trail-many");
        let seen = |n: u32| Seen { note: [n.to_le_bytes()[0]; 16], source: None, value: [n.to_le_bytes()[1]; 16], size: 1, modified: 1 };
        for notes in [500, 1000] {
            let before: State = (0..notes).map(|n| (format!("gone/{n}.md"), seen(n))).collect();
            let now: State = (0..notes).map(|n| (format!("here/{n}.md"), seen(n + 40_000))).collect();
            LOWERED.with(|l| l.set(0));
            changes(dir.path(), &before, Scan { now, ..Default::default() }, TODAY);
            assert_eq!(LOWERED.with(std::cell::Cell::get), 2 * notes as usize, "one for each name, not one for each pair");
        }
    }
}
