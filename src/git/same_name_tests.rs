//! Two names that the disk takes as one (#1415, SYNC-142, SYNC-143): the pure finder, the names of a merge's result, the disk's own answer, the words and what git is told.
//! Every test names in `// the break:` the line that makes it fail. The whole syncs are in `gitsync/same_name_sync_tests.rs`.

use super::same_name::*;
use super::tests::Env;
use std::cell::RefCell;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

fn paths(list: &[&str]) -> Vec<PathBuf> {
    list.iter().map(PathBuf::from).collect()
}

fn pair(a: &str, b: &str) -> Pair {
    Pair { first: PathBuf::from(a), second: PathBuf::from(b) }
}

fn yes(_: &Path, _: &OsStr, _: &OsStr) -> bool {
    true
}

fn no(_: &Path, _: &OsStr, _: &OsStr) -> bool {
    false
}

// spec: SYNC-143
#[test]
fn sync_143_names_that_differ_in_case_or_in_the_form_of_an_accent_are_a_pair_when_the_disk_agrees() {
    // the break: in `component_key` return the name as it is (no `vault::name_key`): `Note.md` and `note.md` have two keys and nothing is a candidate
    assert_eq!(find_pairs(&paths(&["Note.md", "Other.md", "note.md"]), &yes), vec![pair("Note.md", "note.md")]);
    assert_eq!(find_pairs(&paths(&["Ärger.md", "ärger.md"]), &yes), vec![pair("Ärger.md", "ärger.md")], "umlauts");
    // one letter é, or an e and the accent after it
    assert_eq!(find_pairs(&paths(&["caf\u{e9}.md", "cafe\u{301}.md"]), &yes).len(), 1, "the two Unicode forms of one name");
    // the break: in `find_pairs` leave the `confirmed` call out of the filter: a disk that tells the names apart still gives a pair
    assert!(find_pairs(&paths(&["Note.md", "note.md"]), &no).is_empty(), "a disk that says they are two names makes no pair");
    assert!(find_pairs(&paths(&["Note.md", "Other.md", "Note 2.md"]), &yes).is_empty(), "different names are no candidates, the disk is not even asked");
}

// spec: SYNC-143
#[test]
fn sync_143_three_names_of_one_key_and_a_file_against_a_folder_are_found_and_the_disk_is_asked_once_for_each_pair_of_names() {
    // the break: in `find_pairs` build the candidates of one key group only for the first two names (`group[1..2]`): the third name is missed
    let three = find_pairs(&paths(&["NOTE.md", "Note.md", "note.md"]), &yes);
    assert_eq!(members(&three), paths(&["NOTE.md", "Note.md", "note.md"]));
    // `Note` is a file and `note/x.md` is below a folder of the same key
    let asked = RefCell::new(vec![]);
    let record = |dir: &Path, a: &OsStr, b: &OsStr| {
        asked.borrow_mut().push((dir.to_path_buf(), a.to_os_string(), b.to_os_string()));
        true
    };
    // the break: in `find_pairs` take the loop "a file against a folder of the same key" out: `Note` and `note/x.md` are no pair
    let found = find_pairs(&paths(&["Note", "Other.md", "note/x.md", "note/y.md"]), &record);
    assert_eq!(members(&found), paths(&["Note", "note/x.md", "note/y.md"]));
    assert_eq!(asked.borrow().len(), 1, "the disk answers once for `Note` and `note`, whatever the number of files below: {:?}", asked.borrow());
    assert_eq!(asked.borrow()[0], (PathBuf::new(), OsStr::new("Note").to_os_string(), OsStr::new("note").to_os_string()));
}

// spec: SYNC-143
#[test]
fn sync_143_a_folder_spelled_two_ways_is_a_pair_only_for_the_same_file_and_every_differing_name_must_be_one_name_for_the_disk() {
    // `A/x.md` and `a/y.md` are two files in one folder
    // the break: in `find_pairs` look at the folders only (a key of the parent folders): two different files of one folder are a pair
    assert!(find_pairs(&paths(&["A/x.md", "a/y.md"]), &yes).is_empty());
    assert_eq!(find_pairs(&paths(&["A/x.md", "a/x.md"]), &yes), vec![pair("A/x.md", "a/x.md")], "the same file in both spellings of the folder");
    let asked = RefCell::new(vec![]);
    let record = |dir: &Path, a: &OsStr, b: &OsStr| {
        asked.borrow_mut().push((dir.to_path_buf(), a.to_string_lossy().into_owned(), b.to_string_lossy().into_owned()));
        true
    };
    assert_eq!(find_pairs(&paths(&["A/B/x.md", "a/b/x.md"]), &record).len(), 1);
    // each name that differs is asked, with the folder above it
    assert_eq!(*asked.borrow(), vec![(PathBuf::new(), "A".to_string(), "a".to_string()), (PathBuf::from("A"), "B".to_string(), "b".to_string())]);
    // the disk takes the top folders as one and the lower ones as two: no pair
    // the break: in `confirmed` return true as soon as one name was confirmed
    let top_only = |dir: &Path, _: &OsStr, _: &OsStr| dir.as_os_str().is_empty();
    assert!(find_pairs(&paths(&["A/B/x.md", "a/b/x.md"]), &top_only).is_empty());
}

// spec: SYNC-143
#[cfg(unix)]
#[test]
fn sync_143_a_name_that_is_not_utf8_never_panics_and_is_compared_by_its_bytes() {
    use std::os::unix::ffi::OsStrExt;
    let bad = |bytes: &[u8]| PathBuf::from(OsStr::from_bytes(bytes));
    // the break: in `component_key` use `to_string_lossy` for a name that is not text: `café` with U+FFFD and `CAF\xe9` become one key
    assert!(find_pairs(&[bad(b"caf\xe9.md"), bad(b"CAF\xe9.md")], &yes).is_empty(), "no folding of a name that is not text");
    assert!(find_pairs(&[PathBuf::from("caf\u{fffd}.md"), bad(b"caf\xe9.md")], &yes).is_empty(), "a name with the replacement sign is not the name with the byte");
    assert_eq!(find_pairs(&[bad(b"A/caf\xe9.md"), bad(b"a/caf\xe9.md")], &yes).len(), 1, "the same bytes below a folder spelled two ways");
}

// spec: SYNC-143
#[test]
fn sync_143_the_work_grows_with_the_number_of_names_and_the_disk_is_asked_about_candidates_only() {
    let calls = RefCell::new(0usize);
    let count = |_: &Path, _: &OsStr, _: &OsStr| {
        *calls.borrow_mut() += 1;
        true
    };
    let mut distinct: Vec<PathBuf> = (0..2000).map(|i| PathBuf::from(format!("dir{}/file{i}.md", i % 7))).collect();
    // the break: in `find_pairs` call `same` for every pair of names (a loop in a loop): the count is not 0
    assert!(find_pairs(&distinct, &count).is_empty());
    assert_eq!(*calls.borrow(), 0, "no candidate, no question to the disk");
    let mut asked_for = vec![];
    for n in [50usize, 100, 200] {
        distinct.truncate(0);
        for i in 0..n {
            distinct.push(PathBuf::from(format!("A/x{i}.md")));
            distinct.push(PathBuf::from(format!("a/x{i}.md")));
            distinct.push(PathBuf::from(format!("B/own{i}.md")));
        }
        *calls.borrow_mut() = 0;
        assert_eq!(find_pairs(&distinct, &count).len(), n);
        asked_for.push(*calls.borrow());
    }
    assert_eq!(asked_for, vec![1, 1, 1], "n pairs of names in two spellings of one folder are one question, not n");
}

fn tree(list: &[(&str, &str)]) -> Tree {
    list.iter().map(|(p, id)| (PathBuf::from(p), id.to_string())).collect()
}

fn pairs_of(names: &[PathBuf]) -> usize {
    find_pairs(names, &yes).len()
}

// spec: SYNC-143
#[test]
fn sync_143_the_names_of_a_merges_result_follow_what_each_side_changed_since_the_base() {
    // a rename only in case of one note: one name, and it goes through as before
    // the break: in `result_names` treat a name only one side has as always in the result (no `survives`): `Note.md` stays and the pair appears
    let only_case = result_names(Some(&tree(&[("Note.md", "1")])), &tree(&[("Note.md", "1")]), &tree(&[("note.md", "1")]));
    assert_eq!(only_case, paths(&["note.md"]));
    assert_eq!(pairs_of(&only_case), 0);
    // changed here, renamed there: the merge keeps the changed file and adds the renamed one
    let both = result_names(Some(&tree(&[("Note.md", "1")])), &tree(&[("Note.md", "2")]), &tree(&[("note.md", "1")]));
    assert_eq!(both, paths(&["Note.md", "note.md"]));
    assert_eq!(pairs_of(&both), 1);
    // each side made one new note
    let new_on_both = result_names(Some(&tree(&[("x.md", "1")])), &tree(&[("Note.md", "2"), ("x.md", "1")]), &tree(&[("note.md", "3"), ("x.md", "1")]));
    assert_eq!(pairs_of(&new_on_both), 1);
    // no base: the names of both sides
    // the break: in `result_names` give no name for `base` None
    let none = result_names(None, &tree(&[("Note.md", "1")]), &tree(&[("note.md", "1")]));
    assert_eq!(none, paths(&["Note.md", "note.md"]));
    // the other device renamed one name of an old pair away: the pair is gone from the result
    let renamed = result_names(Some(&tree(&[("Note.md", "1"), ("note.md", "2")])), &tree(&[("Note.md", "1"), ("note.md", "2")]), &tree(&[("Note.md", "1"), ("other.md", "2")]));
    assert_eq!(renamed, paths(&["Note.md", "other.md"]));
    assert_eq!(pairs_of(&renamed), 0);
    // a name deleted here (it is in the base) and not changed there is not in the result
    assert!(result_names(Some(&tree(&[("a.md", "1")])), &tree(&[]), &tree(&[("a.md", "1")])).is_empty());
    // a name deleted there and changed here stays
    assert_eq!(result_names(Some(&tree(&[("a.md", "1")])), &tree(&[("a.md", "2")]), &tree(&[])), paths(&["a.md"]));
}

// spec: SYNC-143
#[test]
fn sync_143_the_words_name_both_notes_say_nothing_was_changed_and_what_to_do_and_for_an_old_pair_that_the_one_file_is_in_no_commit() {
    // the break: in `words` leave out one of the two names, or the sentence that nothing here was changed
    let w = words(Path::new("Notes/Note.md"), Path::new("Notes/note.md"), false);
    for part in [
        "“Notes/Note.md”",
        "“Notes/note.md”",
        "as one name",
        "only one of the two notes could be kept here",
        "Nothing here was changed",
        "Your local changes are in the last commit",
        "safe on the devices that can hold both",
        "differ in more than upper and lower case",
        "if only one of the two is on this device, rename it here",
        "then sync again",
    ] {
        assert!(w.contains(part), "{part}: {w}");
    }
    assert!(!w.contains("in no commit") && !w.contains('—'), "{w}");
    // the break: in `words` give the same sentence about the last commit for `held`: an edit of the one file is in no commit
    let old = words(Path::new("Note.md"), Path::new("note.md"), true);
    for part in ["Your other local changes are in the last commit", "in no commit", "only in the file here", "the file was left as it is", "then sync again"] {
        assert!(old.contains(part), "{part}: {old}");
    }
    assert!(!old.contains("Your local changes are in the last commit"), "{old}");
}

// spec: SYNC-143
#[test]
fn sync_143_a_disk_that_takes_some_names_of_one_key_as_one_and_not_others_still_finds_the_pair_whatever_the_order() {
    // case is told apart, the Unicode form is not: `e` + accent is `é`, and `E` + accent is `É`; the first of the sorted names has no partner
    let norm = |name: &OsStr| name.to_string_lossy().replace("e\u{301}", "\u{e9}").replace("E\u{301}", "\u{c9}");
    let folds_form = |_: &Path, a: &OsStr, b: &OsStr| norm(a) == norm(b);
    let names = ["E\u{301}.md", "e\u{301}.md", "\u{e9}.md"];
    // the break: in `find_pairs` compare a name with `group[0]` only (the first of the sorted group) instead of the first name of every class found so far
    for order in [[0, 1, 2], [2, 1, 0], [1, 2, 0]] {
        let list: Vec<PathBuf> = order.iter().map(|i| PathBuf::from(names[*i])).collect();
        assert_eq!(find_pairs(&list, &folds_form), vec![pair("e\u{301}.md", "\u{e9}.md")], "{order:?}");
    }
    // a disk that folds everything: still one question per name
    let asked = RefCell::new(0usize);
    let all = |_: &Path, _: &OsStr, _: &OsStr| {
        *asked.borrow_mut() += 1;
        true
    };
    let found = find_pairs(&paths(&["NOTE.md", "Note.md", "note.md"]), &all);
    assert_eq!((found.len(), *asked.borrow()), (2, 2));
}

// spec: SYNC-143
#[test]
fn sync_143_the_probe_says_two_really_different_names_are_two_and_leaves_nothing_behind() {
    let d = test_dir::TestDir::new("same-name-probe");
    // the break: in `probe` take the `remove_dir_all` out: the hidden folder stays in the vault
    assert!(!probe(&d, Path::new(""), OsStr::new("a.md"), OsStr::new("b.md")).unwrap());
    assert_eq!(fs::read_dir(&d).unwrap().count(), 0, "nothing left behind");
    // the nearest folder that exists is used, and nothing is made below it
    fs::create_dir(d.join("x")).unwrap();
    assert!(!probe(&d, Path::new("x/y/z"), OsStr::new("a.md"), OsStr::new("b.md")).unwrap());
    assert_eq!(fs::read_dir(d.join("x")).unwrap().count(), 0);
    assert_eq!(fs::read_dir(&d).unwrap().count(), 1, "only `x`");
    // a disk that tells case apart (Linux) says "two"
    #[cfg(target_os = "linux")]
    {
        assert!(!probe(&d, Path::new(""), OsStr::new("Note.md"), OsStr::new("note.md")).unwrap());
        assert_eq!(fs::read_dir(&d).unwrap().count(), 1);
    }
}

// spec: SYNC-143
#[test]
fn sync_143_a_probe_that_fails_is_the_same_name_and_is_removed_whatever_happened() {
    let d = test_dir::TestDir::new("same-name-probe-error");
    // a name with a `/` cannot be made in the temporary folder: the folder was made, the file fails
    // the break: in `probe` use `?` on the answer before the removal (the folder stays after an error), or in `disk_takes_as_one` use `unwrap_or(false)`
    assert!(probe(&d, Path::new(""), OsStr::new("x/y"), OsStr::new("z")).is_err());
    assert_eq!(fs::read_dir(&d).unwrap().count(), 0, "the folder of the failed probe is gone");
    assert!(disk_takes_as_one(&d, Path::new(""), OsStr::new("x/y"), OsStr::new("z")), "an error is the safe answer");
    // a vault that is not there
    assert!(disk_takes_as_one(&d.join("missing"), Path::new(""), OsStr::new("a.md"), OsStr::new("b.md")));
}

// spec: SYNC-143
#[test]
fn sync_143_the_probe_folder_has_a_hidden_name_so_nothing_commits_or_backs_it_up() {
    let d = test_dir::TestDir::new("same-name-probe-hidden");
    // the break: in `make_probe_folder` name the folder `same-…` without the prefix of `shale_fsio::TMP_PREFIX`
    let folder = make_probe_folder(&d, &d).unwrap();
    let name = folder.file_name().unwrap().to_string_lossy().into_owned();
    assert!(shale_fsio::is_hidden_name(&name), "{name}");
    assert!(shale_fsio::HIDDEN_GLOBS.iter().any(|g| name.starts_with(g.trim_end_matches('*'))), "{name}");
    let second = make_probe_folder(&d, &d).unwrap();
    assert_ne!(folder, second, "a folder that is there is never adopted");
}

// spec: SYNC-142
#[test]
fn sync_142_the_setting_follows_the_look_up_of_the_git_folder_under_its_other_spelling() {
    // the break: swap the `Ok` and `NotFound` arms of `ignore_case_setting`
    assert_eq!(ignore_case_setting(Ok(())), Some("core.ignorecase=true"));
    assert_eq!(ignore_case_setting(Err(std::io::ErrorKind::NotFound)), Some("core.ignorecase=false"));
    assert_eq!(ignore_case_setting(Err(std::io::ErrorKind::PermissionDenied)), None, "no clear answer: nothing is set");
    assert_eq!(ignore_case_setting(Err(std::io::ErrorKind::Other)), None);
}

// spec: SYNC-142
#[test]
fn sync_142_every_git_call_of_a_vault_is_told_what_its_disk_does_and_a_folder_that_is_no_repository_is_told_nothing() {
    let env = Env::new("sync-142-args");
    let v = env.folder("v");
    let list = |dir: &Path| -> Vec<String> { env.git.command(dir, &[OsStr::new("status")]).get_args().map(|a| a.to_string_lossy().into_owned()).collect() };
    // the break: in `core_ignorecase` drop the `is_repo` test: a folder with no repository gets the setting too
    assert!(!list(&v).iter().any(|a| a.starts_with("core.ignorecase=")), "{:?}", list(&v));
    env.git.ok(&v, &[OsStr::new("init"), OsStr::new("--quiet")]).unwrap();
    let all = list(&v);
    let want = if v.join(".GIT").exists() { "core.ignorecase=true" } else { "core.ignorecase=false" };
    let at = all.iter().position(|a| a == want).unwrap_or_else(|| panic!("{want} in {all:?}"));
    assert_eq!(all[at - 1], "-c");
    assert!(at < all.iter().position(|a| a == "-C").unwrap(), "the setting comes before the command");
    // the repository's own configuration is not written by a call
    let config = fs::read_to_string(v.join(".git").join("config")).unwrap();
    env.git.ok(&v, &[OsStr::new("status"), OsStr::new("--short")]).unwrap();
    assert_eq!(fs::read_to_string(v.join(".git").join("config")).unwrap(), config);
}
