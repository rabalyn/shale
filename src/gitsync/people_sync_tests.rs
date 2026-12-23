//! The merge of person and group notes in the git sync (SYNC-130, SYNC-133, SYNC-137, SYNC-139): two devices over one bare remote, real git. The merge of the bytes
//! itself is tested in `people_merge_tests`.

use super::Report;
use crate::git::tests::{assert_no_markers, read, write, Env};
use std::path::{Path, PathBuf};

pub(super) const ANNA: &str = "Adressbuch/Anna.md";

pub(super) fn person(front: &str) -> String {
    format!("---\n{front}---\nNotes.\n")
}

/// Two devices with the note `rel` holding `base`; then `a` writes `ours_of_a` and syncs (so it is on the server), and `b` writes its version and has not synced.
pub(super) fn two(tag: &str, rel: &str, base: &str, a_text: &str, b_text: &str) -> (Env, PathBuf, PathBuf, PathBuf) {
    let env = Env::new(&format!("people-{tag}"));
    let remote = env.bare();
    let (a, b) = (env.vault("a", &remote), env.vault("b", &remote));
    write(&a, rel, base);
    env.sync(&a);
    env.sync(&b);
    write(&a, rel, a_text);
    env.sync(&a);
    write(&b, rel, b_text);
    (env, remote, a, b)
}

/// The texts of the conflict copies of Anna's note in `dir`, sorted.
fn copies(dir: &Path) -> Vec<String> {
    let folder = dir.join("Adressbuch");
    let names = std::fs::read_dir(&folder).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned());
    let mut texts: Vec<String> = names.filter(|n| n.starts_with("Anna (conflict ")).map(|n| read(&folder, &n)).collect();
    texts.sort();
    texts
}

/// Both devices hold the same note, nothing is left to do, and no file has markers.
fn agree(env: &Env, remote: &Path, a: &Path, b: &Path) -> String {
    env.sync(a);
    assert_eq!(read(a, ANNA), read(b, ANNA));
    for d in [a, b] {
        assert_no_markers(d);
        assert_eq!(env.git(d, &["status", "--porcelain"]), "");
        assert_eq!(env.git(d, &["rev-parse", "HEAD"]), env.git(remote, &["rev-parse", "main"]));
    }
    read(a, ANNA)
}

fn told(r: &Report) -> Vec<Vec<String>> {
    r.differing.iter().map(|(_, k)| k.clone()).collect()
}

// spec: SYNC-130, SYNC-138
#[test]
fn sync_130_two_devices_that_edit_a_person_get_one_note_and_no_copy() {
    let base = person("city: Ulm\nnick: a\n");
    let (env, remote, a, b) = two("one-note", ANNA, &base, &person("city: Kiel\nnick: a\n"), &person("city: Ulm\nnick: bee\n"));
    let r = env.sync(&b);
    assert!(r.pushed && r.conflicts.is_empty() && r.differing.is_empty(), "{r:?}");
    assert_eq!(agree(&env, &remote, &a, &b), person("city: Kiel\nnick: bee\n"));
    assert!(copies(&b).is_empty());
}

// spec: SYNC-130
#[test]
fn sync_130_a_note_outside_the_address_books_has_the_copy_of_before() {
    let base = person("city: Ulm\nnick: a\n");
    let (env, _remote, _a, b) = two("outside", "Notes/Anna.md", &base, &person("city: Kiel\nnick: a\n"), &person("city: Ulm\nnick: bee\n"));
    let r = env.sync(&b);
    assert_eq!(r.conflicts.len(), 1, "{r:?}");
    assert_eq!(read(&b, "Notes/Anna.md"), person("city: Kiel\nnick: a\n"));
}

// spec: SYNC-130
#[test]
fn sync_130_the_address_books_are_the_ones_of_the_settings() {
    let env = Env::new("people-books");
    let remote = env.bare();
    let (a, b) = (env.vault("a", &remote), env.vault("b", &remote));
    let settings = crate::vault_state::VaultData::settings_path(&a);
    let rel = settings.strip_prefix(&a).unwrap().to_str().unwrap().to_string();
    write(&a, &rel, r#"{"people_dir":"Folk"}"#);
    write(&a, "Folk/Anna.md", &person("city: Ulm\nnick: a\n"));
    env.sync(&a);
    env.sync(&b);
    write(&a, "Folk/Anna.md", &person("city: Kiel\nnick: a\n"));
    env.sync(&a);
    write(&b, "Folk/Anna.md", &person("city: Ulm\nnick: bee\n"));
    let r = env.sync(&b);
    assert!(r.conflicts.is_empty(), "{r:?}");
    assert_eq!(read(&b, "Folk/Anna.md"), person("city: Kiel\nnick: bee\n"));
}

// spec: SYNC-133
#[test]
fn sync_133_a_field_set_differently_keeps_the_servers_value_ours_in_a_copy_and_says_so() {
    let base = person("city: Ulm\nnick: a\n");
    let ours = person("city: Bonn\nnick: b\n");
    let (env, remote, a, b) = two("differ", ANNA, &base, &person("city: Kiel\nnick: a\n"), &ours);
    let r = env.sync(&b);
    assert_eq!(told(&r), [vec!["city".to_string()]], "{r:?}");
    assert_eq!(r.conflicts.len(), 1, "{r:?}");
    assert!(r.summary().contains("“Adressbuch/Anna.md”: city differ"), "{}", r.summary());
    assert_eq!(copies(&b), [ours]);
    assert_eq!(agree(&env, &remote, &a, &b), person("city: Kiel\nnick: b\n"));
}

// spec: SYNC-134
#[test]
fn sync_134_forgetting_against_an_edit_makes_the_copy_and_says_so() {
    let base = person("identities:\n  - source: ldap\n    id: 7\ncity: Ulm\n");
    let ours = base.replace("Ulm", "Bonn");
    let (env, _remote, _a, b) = two("forgot", ANNA, &base, &person(""), &ours);
    let r = env.sync(&b);
    assert_eq!(told(&r), [vec!["city".to_string()]], "{r:?}");
    assert_eq!(read(&b, ANNA), person(""), "nothing is brought back");
    assert_eq!(copies(&b), [ours]);
}

// spec: SYNC-135
#[test]
fn sync_135_a_note_that_cannot_be_read_for_certain_gets_the_copy() {
    let base = person("city: Ulm\nnick: a\n");
    let ours = person("city: Ulm\nnick: &x bee\n");
    let (env, _remote, _a, b) = two("unclear", ANNA, &base, &person("city: Kiel\nnick: a\n"), &ours);
    let r = env.sync(&b);
    assert_eq!(r.conflicts.len(), 1, "{r:?}");
    assert_eq!(read(&b, ANNA), person("city: Kiel\nnick: a\n"));
    assert_eq!(copies(&b), [ours]);
}

/// Versions that git merges without a conflict into a note that is wrong: the same entry added at two places of a list.
fn twice() -> (String, String, String) {
    let list = |v: &[&str]| person(&format!("emails:\n{}", v.iter().map(|e| format!("  - {e}\n")).collect::<String>()));
    let base = ["a", "b", "c", "d", "e", "f", "g"];
    let mut a = base.to_vec();
    a.insert(1, "new");
    let mut b = base.to_vec();
    b.insert(6, "new");
    (list(&base), list(&a), list(&b))
}

// spec: SYNC-137
#[test]
fn sync_137_a_merge_that_git_calls_clean_is_checked_and_written_again() {
    let (base, at_a, at_b) = twice();
    let (env, remote, a, b) = two("clean", ANNA, &base, &at_a, &at_b);
    let r = env.sync(&b);
    assert!(r.pushed && r.conflicts.is_empty(), "{r:?}");
    let text = agree(&env, &remote, &a, &b);
    assert_eq!(text.matches("- new").count(), 1, "{text}");
}

// spec: SYNC-137, SYNC-133
#[test]
fn sync_137_a_key_that_git_merged_into_the_note_twice_is_settled_with_a_copy() {
    let base = person("a: 1\nb: 1\nc: 1\nd: 1\ne: 1\n");
    let at_a = person("a: 1\nnick: ay\nb: 1\nc: 1\nd: 1\ne: 1\n");
    let at_b = person("a: 1\nb: 1\nc: 1\nd: 1\nnick: bee\ne: 1\n");
    let (env, remote, a, b) = two("twice-key", ANNA, &base, &at_a, &at_b);
    let r = env.sync(&b);
    assert_eq!(told(&r), [vec!["nick".to_string()]], "{r:?}");
    assert_eq!(copies(&b), [at_b]);
    assert_eq!(agree(&env, &remote, &a, &b), at_a);
}

// spec: SYNC-137
#[test]
fn sync_137_a_clean_merge_that_cannot_be_settled_takes_the_servers_note_and_keeps_ours() {
    // git merges the two changes of the nested value into one that neither wrote
    let nested = |x: u8, y: u8| person(&format!("map:\n  x: {x}\n  a: 0\n  b: 0\n  c: 0\n  d: 0\n  e: 0\n  y: {y}\n"));
    let (env, remote, a, b) = two("nested", ANNA, &nested(0, 0), &nested(1, 0), &nested(0, 1));
    let r = env.sync(&b);
    assert_eq!(r.conflicts.len(), 1, "{r:?}");
    assert_eq!(copies(&b), [nested(0, 1)]);
    assert_eq!(agree(&env, &remote, &a, &b), nested(1, 0));
}

// spec: SYNC-137
#[test]
fn sync_137_a_clean_merge_of_the_text_below_is_left_as_git_made_it() {
    let base = person("city: Ulm\n").replace("Notes.\n", "1\n2\n3\n4\n5\n");
    let (env, remote, a, b) = two("body", ANNA, &base, &base.replace("1\n", "one\n"), &base.replace("5\n", "five\n"));
    let r = env.sync(&b);
    assert!(r.conflicts.is_empty(), "{r:?}");
    assert_eq!(agree(&env, &remote, &a, &b), base.replace("1\n", "one\n").replace("5\n", "five\n"));
}

// spec: SYNC-139, SYNC-126, DATA-003
#[test]
fn sync_139_a_note_saved_by_another_program_during_the_merge_is_kept_as_a_copy() {
    use crate::vault::race_tests::{saves, their_moments};
    let base = person("city: Ulm\nnick: a\n");
    let (twice_base, twice_a, twice_b) = twice();
    for (tag, base, at_a, at_b) in [("save-conflict", base.clone(), person("city: Kiel\nnick: a\n"), person("city: Ulm\nnick: bee\n")), ("save-clean", twice_base, twice_a, twice_b)] {
        let (env, _remote, _a, b) = two(tag, ANNA, &base, &at_a, &at_b);
        let armed = their_moments(&b.join(ANNA), &[saves("typed meanwhile\n")], false, 0);
        let r = env.sync(&b);
        drop(armed);
        assert!(copies(&b).contains(&"typed meanwhile\n".to_string()), "{tag}: {r:?} {:?}", copies(&b));
        assert_ne!(read(&b, ANNA), "typed meanwhile\n", "{tag}");
    }
}

// spec: SYNC-139, SYNC-124, SYNC-128
#[cfg(unix)]
#[test]
fn sync_139_a_write_that_fails_undoes_the_merge_and_the_next_sync_finishes() {
    use shale_fsio::fault::{self, Fault, Step};
    let (twice_base, twice_a, twice_b) = twice();
    let base = person("city: Ulm\nnick: a\n");
    for (tag, base, at_a, at_b) in [("fail-conflict", base.clone(), person("city: Kiel\nnick: a\n"), person("city: Ulm\nnick: bee\n")), ("fail-clean", twice_base, twice_a, twice_b)] {
        let mut failed_on_the_note = false;
        for skip in 0..12 {
            let (env, remote, a, b) = two(&format!("{tag}-{skip}"), ANNA, &base, &at_a, &at_b);
            let armed = fault::arm(Step::OpenTemp, skip, Fault::Error);
            let res = env.try_sync(&b);
            drop(armed);
            let Err(e) = res else { continue };
            // the write of the note itself
            if !e.contains("Anna.md") {
                continue;
            }
            failed_on_the_note = true;
            assert_eq!(read(&b, ANNA), at_b, "{tag} {skip}: the person's note is as it was: {e}");
            assert!(!b.join(".git/MERGE_HEAD").exists(), "{tag} {skip}: {e}");
            env.sync(&b);
            agree(&env, &remote, &a, &b);
            break;
        }
        assert!(failed_on_the_note, "{tag}: one of the failing writes is the note's");
    }
}

// spec: SYNC-139, SYNC-124, SYNC-137
#[test]
fn sync_139_a_merge_cut_off_before_its_commit_is_undone_and_done_again() {
    let (twice_base, twice_a, twice_b) = twice();
    for written in [false, true] {
        let (env, remote, a, b) = two(&format!("cut-{written}"), ANNA, &twice_base, &twice_a, &twice_b);
        env.git(&b, &["add", "-A"]);
        env.git(&b, &["-c", "user.name=t", "-c", "user.email=t@example.org", "commit", "-q", "-m", "local"]);
        env.git(&b, &["fetch", "-q", "origin"]);
        let ours = env.git(&b, &["rev-parse", "HEAD"]);
        let theirs = env.git(&b, &["rev-parse", "refs/remotes/origin/main"]);
        super::interrupted::begin(&env.git, &b, &ours, &theirs, &[], &[]).unwrap();
        env.git(&b, &["-c", "user.name=t", "-c", "user.email=t@example.org", "merge", "--no-ff", "--no-commit", &theirs]);
        if written {
            // the program ended after the merge of the properties was written and added
            write(&b, ANNA, &twice_a);
            env.git(&b, &["add", ANNA]);
        }
        env.sync(&b);
        let text = agree(&env, &remote, &a, &b);
        assert_eq!(text.matches("- new").count(), 1, "{written}: {text}");
        assert!(text.matches("- a").count() == 1 && text.matches("- g").count() == 1, "{written}: {text}");
    }
}
