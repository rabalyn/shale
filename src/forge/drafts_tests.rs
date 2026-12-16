//! The file of unsent texts (FRG-187): kept private, capped without dropping a draft, a damaged file set aside, two writers that do not overwrite each other, and a write that
//! fails leaves the old file as it was.

use super::drafts::{key_of, Draft, Store, MAX_DRAFTS};
use super::{Act, ItemKind};
use shale_fsio::fault::{self, Fault, Step};
use std::path::PathBuf;

const SECRET_TEXT: &str = "the text of a draft that must stay out of every Debug output";

fn comment(repo: &str, number: u64, body: &str) -> Act {
    Act::Comment { repo: repo.into(), kind: ItemKind::Issue, number, body: body.into() }
}

fn draft(account: &str, act: Act) -> Draft {
    Draft { key: key_of(account, &act), account: account.into(), act, sending_since: None, first_press: None, updated: 1 }
}

fn store(tag: &str) -> (test_dir::TestDir, Store, PathBuf) {
    let dir = test_dir::TestDir::new(&format!("forge-drafts-{tag}"));
    let path = dir.join("forge-drafts").join("drafts.json");
    (dir, Store::at(path.clone()), path)
}

// spec: FRG-187
#[test]
fn frg_187_a_draft_is_written_read_replaced_and_removed_by_its_own_key() {
    let (_dir, s, _) = store("roundtrip");
    let a = draft("acc", comment("o/r", 1, "first"));
    let b = draft("acc", comment("o/r", 2, "second"));
    s.put(a.clone()).unwrap();
    s.put(b.clone()).unwrap();
    assert_eq!(s.get(&a.key).unwrap(), Some(a.clone()));
    let a2 = Draft { act: comment("o/r", 1, "first, longer"), ..a.clone() };
    s.put(a2.clone()).unwrap();
    assert_eq!(s.get(&a.key).unwrap(), Some(a2), "the same key is replaced, not added");
    assert_eq!(s.of_account("acc").unwrap().len(), 2);
    s.remove(&a.key).unwrap();
    assert_eq!(s.get(&a.key).unwrap(), None);
    assert_eq!(s.get(&b.key).unwrap(), Some(b), "removing one draft touches no other");
}

// spec: FRG-187
#[test]
fn frg_187_two_accounts_and_two_targets_do_not_mix() {
    let (_dir, s, _) = store("mix");
    let same_text = "the same words";
    let drafts = [draft("one", comment("o/r", 1, same_text)), draft("two", comment("o/r", 1, same_text)), draft("one", comment("o/r", 2, same_text)), draft("one", comment("o/other", 1, same_text))];
    for d in &drafts {
        s.put(d.clone()).unwrap();
    }
    let keys: std::collections::HashSet<&str> = drafts.iter().map(|d| d.key.as_str()).collect();
    assert_eq!(keys.len(), 4, "every account and target has a key of its own");
    assert_eq!(s.of_account("one").unwrap().len(), 3);
    assert_eq!(s.of_account("two").unwrap().len(), 1);
    assert_eq!(s.remove_account("one").unwrap(), 3);
    assert_eq!(s.of_account("two").unwrap().len(), 1, "removing an account removes only its drafts");
}

// spec: FRG-187
#[test]
fn frg_187_two_windows_do_not_overwrite_each_others_drafts() {
    let (_dir, a, path) = store("two-windows");
    let b = Store::at(path);
    a.put(draft("acc", comment("o/r", 1, "from the first window"))).unwrap();
    b.put(draft("acc", comment("o/r", 2, "from the second window"))).unwrap();
    a.put(draft("acc", comment("o/r", 3, "again from the first"))).unwrap();
    for store in [&a, &b] {
        assert_eq!(store.of_account("acc").unwrap().len(), 3, "each write reads the file again, so none is lost");
    }
    a.remove(&key_of("acc", &comment("o/r", 2, ""))).unwrap();
    assert_eq!(b.of_account("acc").unwrap().len(), 2);
}

// spec: FRG-187
#[test]
fn frg_187_a_full_file_says_so_and_never_drops_an_older_draft() {
    let (_dir, s, _) = store("full");
    for n in 0..MAX_DRAFTS as u64 {
        s.put(draft("acc", comment("o/r", n + 1, "text"))).unwrap();
    }
    let extra = draft("acc", comment("o/r", 9999, "one too many"));
    let err = s.put(extra.clone()).unwrap_err();
    assert!(err.contains("full"), "{err}");
    assert_eq!(s.get(&extra.key).unwrap(), None, "the new text is not saved (and the caller keeps it in its box)");
    assert_eq!(s.of_account("acc").unwrap().len(), MAX_DRAFTS, "no older draft was dropped");
    // a draft that is already there can still change
    s.put(draft("acc", comment("o/r", 1, "changed"))).unwrap();
    // and the size is capped too
    let (_dir2, s2, _) = store("big");
    let huge = "x".repeat(super::drafts::MAX_TOTAL_BYTES + 1);
    assert!(s2.put(draft("acc", comment("o/r", 1, &huge))).is_err());
    assert_eq!(s2.of_account("acc").unwrap().len(), 0);
}

// spec: FRG-187
#[test]
fn frg_187_a_damaged_file_is_set_aside_kept_and_told_never_overwritten() {
    let (_dir, s, path) = store("damaged");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, b"{ this is not json").unwrap();
    assert_eq!(s.of_account("acc").unwrap().len(), 0, "an unreadable file reads as no drafts");
    let told = s.take_problems();
    assert_eq!(told.len(), 1, "the person is told once: {told:?}");
    let kept: Vec<_> = std::fs::read_dir(path.parent().unwrap()).unwrap().filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with("drafts.json.broken-")).collect();
    assert_eq!(kept.len(), 1, "the damaged file is kept next to the new one: {kept:?}");
    assert_eq!(std::fs::read(path.parent().unwrap().join(&kept[0])).unwrap(), b"{ this is not json");
    s.put(draft("acc", comment("o/r", 1, "after"))).unwrap();
    assert_eq!(s.of_account("acc").unwrap().len(), 1);
    assert_eq!(std::fs::read(path.parent().unwrap().join(&kept[0])).unwrap(), b"{ this is not json", "the kept copy is not touched by the next write");
}

// spec: FRG-187
#[test]
fn frg_187_a_file_of_a_newer_shale_is_not_written_to() {
    let (_dir, s, path) = store("newer");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let text = r#"{"version": 99, "drafts": [], "future": true}"#;
    std::fs::write(&path, text).unwrap();
    let err = s.put(draft("acc", comment("o/r", 1, "text"))).unwrap_err();
    assert!(err.contains("newer"), "{err}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text, "it is as it was");
}

// spec: FRG-187
#[cfg(unix)]
#[test]
fn frg_187_the_file_is_owner_only_from_its_creation_and_so_is_its_folder() {
    use std::os::unix::fs::PermissionsExt;
    let (_dir, s, path) = store("private");
    // the temporary file that becomes the draft file is made with the private mode, so it is never readable by others, not even for a moment
    let armed = fault::arm(Step::Rename, 0, Fault::Crash);
    let _ = s.put(draft("acc", comment("o/r", 1, "secret-ish")));
    drop(armed);
    let leftovers: Vec<_> = std::fs::read_dir(path.parent().unwrap()).unwrap().filter_map(|e| e.ok()).collect();
    assert!(!leftovers.is_empty(), "a crash leaves the temporary file, which is what the check looks at");
    for f in &leftovers {
        let mode = f.metadata().unwrap().permissions().mode() & 0o777;
        assert_eq!(mode & 0o077, 0, "{:?} is not readable by others even when the write failed half way ({mode:o})", f.file_name());
    }
    s.put(draft("acc", comment("o/r", 1, "secret-ish"))).unwrap();
    assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    assert_eq!(std::fs::metadata(path.parent().unwrap()).unwrap().permissions().mode() & 0o777, 0o700);
}

// spec: FRG-187
#[test]
fn frg_187_a_write_that_fails_leaves_the_old_file_as_it_was_and_says_why() {
    let (_dir, s, path) = store("fails");
    s.put(draft("acc", comment("o/r", 1, "kept"))).unwrap();
    let before = std::fs::read(&path).unwrap();
    for step in [Step::OpenTemp, Step::Write, Step::SyncFile, Step::Rename] {
        let armed = fault::arm(step, 0, Fault::Error);
        let err = s.put(draft("acc", comment("o/r", 2, "lost?"))).unwrap_err();
        drop(armed);
        assert!(err.contains("could not be saved"), "{step:?}: {err}");
        assert_eq!(std::fs::read(&path).unwrap(), before, "{step:?}: the old file is untouched");
    }
    let armed = fault::arm(Step::OpenTemp, 0, Fault::NoSpace);
    assert!(s.put(draft("acc", comment("o/r", 2, "disk full"))).is_err());
    drop(armed);
    s.put(draft("acc", comment("o/r", 2, "now it works"))).unwrap();
}

// spec: FRG-187
#[test]
fn frg_187_a_file_that_would_lie_in_the_open_vault_is_never_written() {
    let dir = test_dir::TestDir::new("forge-drafts-vault");
    let vault = dir.join("vault");
    std::fs::create_dir_all(&vault).unwrap();
    let inside = vault.join(".shale").join("forge-drafts").join("drafts.json");
    let mut s = Store::at(inside.clone());
    s.set_vault(Some(&vault));
    let why = s.ready().unwrap_err();
    assert!(why.contains("inside the open vault"), "{why}");
    assert!(s.put(draft("acc", comment("o/r", 1, "text"))).is_err());
    assert!(!inside.exists() && !vault.join(".shale").exists(), "nothing was written, not even a folder");
    // a vault above Shale's folder is the same
    let mut above = Store::at(dir.join("data").join("shale").join("forge-drafts").join("drafts.json"));
    above.set_vault(Some(dir.path()));
    assert!(above.ready().is_err());
    // a vault elsewhere is no problem, and no store at all is "sending is off", in words
    let mut apart = Store::at(dir.join("data").join("drafts.json"));
    apart.set_vault(Some(&vault));
    assert!(apart.ready().is_ok());
    assert!(Store::default().ready().unwrap_err().contains("sending is off"));
    assert!(Store::default().put(draft("acc", comment("o/r", 1, "text"))).is_err());
}

// spec: FRG-187
#[test]
fn frg_187_the_default_file_is_in_the_data_folder_and_no_vault_or_sync_reads_it() {
    let path = super::drafts::default_path().expect("a data folder");
    assert!(path.starts_with(crate::userdirs::data_dir().unwrap()), "{}", path.display());
    // a vault of the person is a folder somewhere else: what the sync, the sinks and the exports walk is that folder, and the drafts are not in it
    let dir = test_dir::TestDir::new("forge-drafts-elsewhere");
    let vault = dir.join("vault");
    std::fs::create_dir_all(vault.join("notes")).unwrap();
    std::fs::write(vault.join("notes").join("a.md"), "a note").unwrap();
    let mut s = Store::at(dir.join("data").join("forge-drafts").join("drafts.json"));
    s.set_vault(Some(&vault));
    s.put(draft("acc", comment("o/r", 1, SECRET_TEXT))).unwrap();
    let mut seen = Vec::new();
    let mut todo = vec![vault.clone()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).unwrap().filter_map(|e| e.ok()) {
            let p = e.path();
            if p.is_dir() {
                todo.push(p);
            } else {
                seen.push(std::fs::read_to_string(&p).unwrap_or_default());
            }
        }
    }
    assert!(seen.iter().all(|t| !t.contains(SECRET_TEXT)), "no file of the vault holds a draft");
    assert!(!vault.join(".shale").exists(), "and the vault got no folder of its own for it");
}

// spec: FRG-187
#[test]
fn frg_187_no_debug_output_holds_the_text_of_a_draft() {
    let d = draft("acc", comment("o/r", 1, SECRET_TEXT));
    assert!(!format!("{d:?}").contains(SECRET_TEXT));
    assert!(!format!("{:?}", d.act).contains(SECRET_TEXT));
    let cmd = super::ForgeCommand::Act { send: 1, account: "acc".into(), act: d.act.clone() };
    assert!(!format!("{cmd:?}").contains(SECRET_TEXT), "a command is logged by name, not by text");
}
