//! The merge of person and group notes in the git sync (SYNC-130, SYNC-133, SYNC-137, SYNC-139): two devices over one bare remote, real git. The merge of the bytes
//! itself is tested in `people_merge_tests`.

use super::Report;
use crate::git::tests::{assert_no_markers, read, write, Env};
use crate::people::waiting::answer::{answer, Answer, Notes};
use crate::people::waiting::store::{self, Kind};
use crate::people::waiting::{list, notes_of};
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

/// The keys the report says wait for an answer.
fn asked(r: &Report) -> Vec<Vec<String>> {
    r.waiting.iter().map(|(_, k)| k.clone()).collect()
}

/// What the waiting files of the book say: the note, the field, our value and the server's.
pub(super) fn waiting(dir: &Path) -> Vec<(String, String, String, String)> {
    let books = vec!["Adressbuch".to_string()];
    let read = store::read_all(dir, &books);
    assert!(read.problems.is_empty(), "{:?}", read.problems);
    let mut out: Vec<_> = read
        .stored
        .into_iter()
        .filter_map(|s| match s.record.kind {
            Kind::Field { value, against } => Some((crate::vault::rel_to_string(&s.record.note), s.record.field, value, against)),
            Kind::Declined { .. } => None,
        })
        .collect();
    out.sort();
    out
}

pub(super) fn w(field: &str, ours: &str, theirs: &str) -> (String, String, String, String) {
    (ANNA.into(), field.into(), ours.into(), theirs.into())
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

// spec: SYNC-133, PPL-062
#[test]
fn sync_133_a_field_set_differently_keeps_the_servers_value_ours_waits_and_it_says_so() {
    let base = person("city: Ulm\nnick: a\n");
    let ours = person("city: Bonn\nnick: b\n");
    let (env, remote, a, b) = two("differ", ANNA, &base, &person("city: Kiel\nnick: a\n"), &ours);
    let r = env.sync(&b);
    assert_eq!(asked(&r), [vec!["city".to_string()]], "{r:?}");
    assert!(r.conflicts.is_empty() && r.differing.is_empty(), "{r:?}");
    assert!(r.summary().contains("“Adressbuch/Anna.md”: city differ between your devices, your values wait"), "{}", r.summary());
    assert!(copies(&b).is_empty() && ours.contains("Bonn"));
    assert_eq!(waiting(&b), [w("city", "Bonn", "Kiel")]);
    assert_eq!(agree(&env, &remote, &a, &b), person("city: Kiel\nnick: b\n"));
    assert_eq!(waiting(&a), waiting(&b), "the question is on both devices");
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
    assert_eq!(asked(&r), [vec!["nick".to_string()]], "{r:?}");
    assert!(copies(&b).is_empty() && at_b.contains("bee"));
    assert_eq!(waiting(&b), [w("nick", "bee", "ay")]);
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

/// Two changes of `city`: A's `Kiel` is on the server, B holds `Bonn`.
fn city(tag: &str) -> (Env, PathBuf, PathBuf, PathBuf) {
    two(tag, ANNA, &person("city: Ulm\nnick: a\n"), &person("city: Kiel\nnick: a\n"), &person("city: Bonn\nnick: a\n"))
}

/// The waiting files of `dir`'s book, by name.
fn waiting_files(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir.join("Adressbuch/.waiting")).into_iter().flatten().map(|e| e.unwrap().path()).collect();
    out.sort();
    out
}

/// "Bonn" lies in the note, a waiting file or a conflict copy.
fn kept(dir: &Path) -> bool {
    read(dir, ANNA).contains("Bonn") || copies(dir).iter().any(|c| c.contains("Bonn")) || waiting_files(dir).iter().any(|f| std::fs::read_to_string(f).unwrap().contains("Bonn"))
}

// spec: PPL-062
#[test]
fn ppl_062_a_write_that_fails_at_any_step_loses_no_value_and_leaves_no_waiting_file_of_an_undone_merge() {
    use shale_fsio::fault::{self, Fault, Step};
    for step in [Step::OpenTemp, Step::Rename] {
        let (mut undone, mut copied) = (0, 0);
        for skip in 0..7 {
            let (env, remote, a, b) = city(&format!("fault-{step:?}-{skip}"));
            let armed = fault::arm(step, skip, Fault::Error);
            let res = env.try_sync(&b);
            drop(armed);
            assert!(kept(&b), "{step:?} {skip}: {res:?}");
            match res {
                Err(e) => {
                    undone += 1;
                    if !b.join(".git/MERGE_HEAD").exists() {
                        assert!(waiting_files(&b).is_empty(), "{step:?} {skip}: {e}");
                    }
                }
                // the waiting file could not be written: the copy of SYNC-133 keeps our side
                Ok(r) if !copies(&b).is_empty() => {
                    copied += 1;
                    assert!(waiting_files(&b).is_empty() && !r.conflicts.is_empty(), "{step:?} {skip}: {r:?}");
                }
                Ok(_) => {}
            }
            let r = env.sync(&b);
            assert!(kept(&b), "{step:?} {skip}");
            // a sync that holds the push back ends well too: say so here, with what it held
            assert!(r.pushed, "{step:?} {skip}: {r:?}");
            agree(&env, &remote, &a, &b);
        }
        assert!(undone + copied > 0, "{step:?}: none of the faults hit");
    }
}

// spec: PPL-062, SYNC-133
#[test]
fn ppl_062_when_git_would_not_take_the_waiting_file_our_side_is_the_conflict_copy() {
    let (env, _remote, _a, b) = city("ignored");
    write(&b, ".gitignore", ".waiting/\n");
    let r = env.sync(&b);
    assert_eq!(r.conflicts.len(), 1, "{r:?}");
    assert!(r.waiting.is_empty() && told(&r) == [vec!["city".to_string()]], "{r:?}");
    assert!(waiting_files(&b).is_empty());
    assert_eq!(copies(&b), [person("city: Bonn\nnick: a\n")]);
}

// spec: PPL-062, SYNC-124
#[cfg(unix)]
#[test]
fn ppl_062_a_commit_that_fails_undoes_the_merge_with_its_waiting_files() {
    let (env, remote, a, b) = city("commit-fails");
    // the local edit is committed first, so that the commit refused is the merge's
    env.git(&b, &["add", "-A"]);
    env.git(&b, &["-c", "user.name=t", "-c", "user.email=t@example.org", "commit", "-q", "-m", "local"]);
    let script = env.folder("scripts").join("git");
    crate::test_exec::write_script(&script, "#!/bin/sh\ncase \" $* \" in\n  *\" commit --quiet -m \"*) exit 128;;\nesac\nexec git \"$@\"\n");
    let failing = crate::git::Git { program: script, env: env.git.env.clone() };
    let e = super::sync(&failing, &b, &env.opts("test"), &crate::git::TreeLock::default()).unwrap_err();
    assert!(e.contains("undone"), "{e}");
    assert!(waiting_files(&b).is_empty(), "{e}");
    assert_eq!(read(&b, ANNA), person("city: Bonn\nnick: a\n"));
    env.sync(&b);
    assert_eq!(waiting(&b), [w("city", "Bonn", "Kiel")]);
    agree(&env, &remote, &a, &b);
}

// spec: PPL-066
#[test]
fn ppl_066_an_answer_beats_a_rename_of_the_same_waiting_file() {
    for answer_first in [true, false] {
        let (env, remote, a, b) = city(&format!("answer-rename-{answer_first}"));
        env.sync(&b);
        env.sync(&a);
        let (answers, renames) = if answer_first { (&a, &b) } else { (&b, &a) };
        std::fs::remove_file(&waiting_files(answers)[0]).unwrap();
        let tree = crate::git::TreeLock::default();
        std::fs::rename(renames.join(ANNA), renames.join("Adressbuch/Anne.md")).unwrap();
        let books = ["Adressbuch".to_string()];
        store::rename(&tree.hold(), renames, &books, Path::new(ANNA), Path::new("Adressbuch/Anne.md")).unwrap();
        env.sync(&a);
        env.sync(&b);
        env.sync(&a);
        for d in [&a, &b] {
            assert!(waiting_files(d).is_empty(), "{answer_first}: {:?}", waiting(d));
            assert!(d.join("Adressbuch/Anne.md").exists(), "{answer_first}");
            assert_eq!(env.git(d, &["status", "--porcelain"]), "", "{answer_first}");
        }
        assert_eq!(env.git(&a, &["rev-parse", "HEAD"]), env.git(&remote, &["rev-parse", "main"]));
    }
}

/// Writes a note of a test directly, as an answer writes a closed one.
struct Disk<'a>(&'a Path);

impl Notes for Disk<'_> {
    fn change(&mut self, _: &crate::git::TreeGuard, rel: &Path, change: &dyn Fn(&str) -> Option<String>) -> Result<Option<(String, String)>, String> {
        let before = std::fs::read_to_string(self.0.join(rel)).map_err(|e| e.to_string())?;
        let Some(after) = change(&before) else { return Ok(None) };
        std::fs::write(self.0.join(rel), &after).map_err(|e| e.to_string())?;
        Ok(Some((before, after)))
    }
}

/// The one value that waits in `dir`, answered with `a` as the view answers it.
fn give(dir: &Path, a: Answer) {
    let books = vec!["Adressbuch".to_string()];
    let listed = list(dir, &books, &notes_of(&crate::vault::Vault::open(dir).unwrap())).entries;
    assert_eq!(listed.len(), 1, "{listed:?}");
    answer(&crate::git::TreeLock::default().hold(), dir, Path::new("Adressbuch"), &listed, &listed[0], a, &mut Disk(dir)).unwrap();
}

// spec: PPL-066
#[test]
fn ppl_066_every_pair_of_answers_on_two_devices_ends_the_same_on_both() {
    for on_a in [Answer::Take, Answer::Keep] {
        for on_b in [Answer::Take, Answer::Keep] {
            let (env, remote, a, b) = city(&format!("pair-{on_a:?}-{on_b:?}"));
            env.sync(&b);
            env.sync(&a);
            give(&a, on_a);
            give(&b, on_b);
            env.sync(&a);
            env.sync(&b);
            let note = agree(&env, &remote, &a, &b);
            let took = on_a == Answer::Take || on_b == Answer::Take;
            assert_eq!(note, person(if took { "city: Bonn\nnick: a\n" } else { "city: Kiel\nnick: a\n" }), "{on_a:?} {on_b:?}");
            assert!(waiting_files(&a).is_empty() && waiting_files(&b).is_empty(), "{on_a:?} {on_b:?}");
            assert!(copies(&a).is_empty(), "{on_a:?} {on_b:?}");
        }
    }
}

// spec: PPL-066
#[test]
fn ppl_066_an_answer_on_one_device_empties_the_list_of_the_other() {
    let (env, remote, a, b) = city("answer-one");
    env.sync(&b);
    env.sync(&a);
    assert_eq!(waiting_files(&a).len(), 1);
    give(&a, Answer::Keep);
    env.sync(&a);
    env.sync(&b);
    agree(&env, &remote, &a, &b);
    assert!(waiting_files(&b).is_empty());
}

// spec: PPL-061, SYNC-089
#[test]
fn ppl_061_a_book_that_git_ignores_keeps_its_waiting_files_out_of_every_commit_and_off_the_remote() {
    let env = Env::new("people-private-waiting");
    let remote = env.bare();
    let v = env.vault("v", &remote);
    write(&v, "Note.md", "a note\n");
    write(&v, ".gitignore", "/Adressbuch/\n");
    write(&v, ANNA, &person("city: Kiel\n"));
    let record = store::Record { note: PathBuf::from(ANNA), identities: vec![], field: "city".into(), source: "laptop".into(), day: "2026-12-01".into(), kind: Kind::Field { value: "Bonn".into(), against: "Kiel".into() } };
    store::add(&crate::git::TreeLock::default().hold(), &v, Path::new("Adressbuch"), &record).unwrap();
    env.sync(&v);
    let tracked = env.git(&remote, &["ls-tree", "-r", "--name-only", "main"]);
    assert!(tracked.contains("Note.md") && !tracked.contains("Adressbuch"), "{tracked}");
}

// spec: SYNC-130, EDIT-478
#[test]
fn edit_478_a_members_row_the_merge_refuses_keeps_both_versions() {
    let group = |members: &str| person(&format!("type: group\nmembers: {members}\n"));
    let (base, at_a, at_b) = (group("[[Anna]]"), group("[[Anna]], [[Carl]]"), group("[[Anna]], [[Dana]]"));
    let (env, _remote, _a, b) = two("member-rows", ANNA, &base, &at_a, &at_b);
    let r = env.sync(&b);
    assert_eq!(r.conflicts.len(), 1, "{r:?}");
    assert_eq!(read(&b, ANNA), at_a);
    assert_eq!(copies(&b), [at_b]);
}
