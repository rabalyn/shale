//! A version that only git's staging area holds is kept before Shale replaces it (SYNC-153, #1528): real git in temporary folders.

use super::{connect, sync};
use crate::git::history::{self, Reason, Request};
use crate::git::staged::{make, take_for, Kept, KEEP_RUNS};
use crate::git::tests::{media, read, write, Env};
use crate::git::{lfs, TreeLock};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

const PERSON: [&str; 4] = ["-c", "user.name=T", "-c", "user.email=t@example.org"];
/// The version that is staged and then edited away.
const STAGED_TEXT: &str = "the staged version\n";
const LATER: &str = "edited after git add\n";

fn person(env: &Env, v: &Path, words: &[&str]) -> String {
    let all: Vec<&str> = PERSON.iter().chain(words).copied().collect();
    env.git(v, &all)
}

/// A repository with `Note.md` and `Other.md` committed.
fn vault(env: &Env) -> PathBuf {
    let v = env.folder("vault");
    env.git(&v, &["init", "--quiet"]);
    write(&v, "Note.md", "one\n");
    write(&v, "Other.md", "other\n");
    env.git(&v, &["add", "-A"]);
    person(env, &v, &["commit", "--quiet", "-m", "first"]);
    v
}

/// Stage one version of `rel` and write another over it.
fn stage_then_edit(env: &Env, v: &Path, rel: &str) {
    write(v, rel, STAGED_TEXT);
    env.git(v, &["add", "--", rel]);
    write(v, rel, LATER);
}

fn refs(env: &Env, v: &Path) -> Vec<String> {
    env.git(v, &["for-each-ref", "--format=%(refname)", "refs/shale/staged"]).lines().map(str::to_string).collect()
}

/// The text of `rel` in the one kept commit.
fn kept_text(env: &Env, v: &Path, rel: &str) -> String {
    let refs = refs(env, v);
    assert_eq!(refs.len(), 1, "one kept commit: {refs:?}");
    env.git(v, &["show", &format!("{}:{rel}", refs[0])])
}

fn index_of(env: &Env, v: &Path) -> String {
    env.git(v, &["ls-files", "--stage"])
}

fn snapshot(env: &Env, v: &Path, rel: &str) -> Result<history::Outcome, String> {
    let repo = history::Repo { git: env.git.clone(), vault: v.to_path_buf(), git_dir: None };
    history::snapshot(&repo, &env.opts("laptop"), &Request::new(Reason::Save, vec![PathBuf::from(rel)]), &TreeLock::default(), Duration::from_secs(30))
}

fn kept(env: &Env, v: &Path) -> Option<Kept> {
    make(crate::git::TreeGuard::shared_test(), &env.git, v, &[]).unwrap()
}

// spec: SYNC-153, SYNC-006
#[test]
fn sync_153_a_sync_keeps_the_staged_version_before_it_adds_the_newer_text_and_says_so_once() {
    let env = Env::new("staged-sync");
    let v = vault(&env);
    stage_then_edit(&env, &v, "Note.md");
    let head = env.git(&v, &["rev-parse", "HEAD"]);
    env.sync(&v);
    assert_eq!(kept_text(&env, &v, "Note.md"), STAGED_TEXT.trim_end());
    let r = &refs(&env, &v)[0];
    assert!(r.starts_with("refs/shale/staged/"), "{r}");
    assert_eq!(env.git(&v, &["rev-parse", &format!("{r}^")]), head, "HEAD of before is its parent");
    assert_eq!(env.git(&v, &["log", "-1", "--format=%an <%ae>", r]), "Shale <shale@localhost>", "without an identity of the person");
    assert_eq!(env.git(&v, &["show", "HEAD:Note.md"]), LATER.trim_end(), "the sync went on");
    let told = take_for(&v);
    assert_eq!(told.len(), 1);
    assert_eq!((told[0].reference.as_str(), told[0].files), (r.as_str(), 1));
    let words = told[0].words();
    assert!(words.contains(r.as_str()) && words.contains("git show") && !words.contains("Note.md"), "{words}");
    write(&v, "Note.md", "and again\n");
    env.sync(&v);
    assert_eq!(refs(&env, &v).len(), 1);
    assert!(take_for(&v).is_empty(), "not said at every sync");
}

// spec: SYNC-153, SYNC-033
#[test]
fn sync_153_a_history_snapshot_keeps_the_staged_version_of_the_note_it_takes_and_looks_at_no_other() {
    let env = Env::new("staged-snapshot");
    let v = vault(&env);
    stage_then_edit(&env, &v, "Note.md");
    stage_then_edit(&env, &v, "Other.md");
    let other = env.git(&v, &["rev-parse", ":Other.md"]);
    assert!(matches!(snapshot(&env, &v, "Note.md").unwrap(), history::Outcome::Committed(_)));
    assert_eq!(kept_text(&env, &v, "Note.md"), STAGED_TEXT.trim_end());
    assert_eq!(env.git(&v, &["rev-parse", ":Other.md"]), other, "the staging of the other file stays");

    // only a file the snapshot does not take is staged: nothing is replaced, nothing is kept
    let env = Env::new("staged-snapshot-other");
    let v = vault(&env);
    stage_then_edit(&env, &v, "Other.md");
    write(&v, "Note.md", "two\n");
    assert!(matches!(snapshot(&env, &v, "Note.md").unwrap(), history::Outcome::Committed(_)));
    assert!(refs(&env, &v).is_empty());
}

// spec: SYNC-153
#[test]
fn sync_153_the_keeping_changes_neither_the_index_nor_the_files_and_keeps_a_part_staged_with_add_p() {
    let env = Env::new("staged-untouched");
    let v = vault(&env);
    // (an index blob that is neither the committed nor the saved text, as `git add -p` makes one)
    write(&v, "Note.md", "one\nstaged line\n");
    env.git(&v, &["add", "Note.md"]);
    write(&v, "Note.md", "one\nstaged line\nnot staged line\n");
    let index = index_of(&env, &v);
    let head = env.git(&v, &["rev-parse", "HEAD"]);
    assert_eq!(kept(&env, &v).unwrap().files, 1);
    assert_eq!(kept_text(&env, &v, "Note.md"), "one\nstaged line");
    assert_eq!(index_of(&env, &v), index);
    assert_eq!(read(&v, "Note.md"), "one\nstaged line\nnot staged line\n");
    assert_eq!(env.git(&v, &["rev-parse", "HEAD"]), head);
    let left: Vec<_> = fs::read_dir(v.join(".git")).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with("shale-staged-")).collect();
    assert!(left.is_empty(), "the temporary index is removed: {left:?}");
}

// spec: SYNC-153
#[test]
fn sync_153_without_a_commit_and_on_a_detached_head_the_staged_version_is_kept() {
    let env = Env::new("staged-unborn");
    let v = env.folder("vault");
    env.git(&v, &["init", "--quiet"]);
    stage_then_edit(&env, &v, "Note.md");
    kept(&env, &v).unwrap();
    assert_eq!(kept_text(&env, &v, "Note.md"), STAGED_TEXT.trim_end());
    assert_eq!(env.git(&v, &["rev-list", "--count", &refs(&env, &v)[0]]), "1", "a commit without a parent");

    let env = Env::new("staged-detached");
    let v = vault(&env);
    env.git(&v, &["checkout", "--quiet", "--detach"]);
    stage_then_edit(&env, &v, "Note.md");
    kept(&env, &v).unwrap();
    assert_eq!(kept_text(&env, &v, "Note.md"), STAGED_TEXT.trim_end());
}

// spec: SYNC-153
#[test]
fn sync_153_nothing_is_kept_when_nothing_would_be_lost() {
    let env = Env::new("staged-nothing");
    let v = vault(&env);
    assert_eq!(kept(&env, &v), None, "nothing is staged");
    write(&v, "Note.md", "two\n");
    assert_eq!(kept(&env, &v), None, "an edit that is not staged");
    env.git(&v, &["add", "Note.md"]);
    assert_eq!(kept(&env, &v), None, "what is staged is the file");
    // a staged deletion holds no version, with the file gone or put back
    env.git(&v, &["rm", "--quiet", "--cached", "Other.md"]);
    assert_eq!(kept(&env, &v), None);
    // `git add -N` holds no version either
    write(&v, "Intent.md", "only the intent\n");
    env.git(&v, &["add", "-N", "Intent.md"]);
    assert_eq!(kept(&env, &v), None);
    assert!(refs(&env, &v).is_empty());
}

// spec: SYNC-153
#[test]
fn sync_153_a_staged_rename_and_a_staged_file_that_is_gone_from_the_disk_are_kept() {
    let env = Env::new("staged-rename");
    let v = vault(&env);
    env.git(&v, &["mv", "Note.md", "Renamed.md"]);
    write(&v, "Renamed.md", STAGED_TEXT);
    env.git(&v, &["add", "Renamed.md"]);
    write(&v, "Renamed.md", LATER);
    write(&v, "New.md", STAGED_TEXT);
    env.git(&v, &["add", "New.md"]);
    fs::remove_file(v.join("New.md")).unwrap();
    write(&v, "Intent.md", "only the intent\n");
    env.git(&v, &["add", "-N", "Intent.md"]);
    assert_eq!(kept(&env, &v).unwrap().files, 2);
    let r = &refs(&env, &v)[0];
    let files = env.git(&v, &["ls-tree", "-r", "--name-only", r]);
    assert_eq!(files.lines().collect::<Vec<_>>(), ["New.md", "Other.md", "Renamed.md"], "the index as it is");
    assert_eq!(env.git(&v, &["show", &format!("{r}:New.md")]), STAGED_TEXT.trim_end());
    env.sync(&v);
    assert_eq!(env.git(&v, &["show", &format!("{r}:Renamed.md")]), STAGED_TEXT.trim_end());
}

// spec: SYNC-153
#[test]
fn sync_153_during_a_merge_the_staged_version_of_another_file_is_kept_and_the_unmerged_entries_stay() {
    let env = Env::new("staged-unmerged");
    let v = vault(&env);
    env.git(&v, &["checkout", "--quiet", "-b", "side"]);
    write(&v, "Note.md", "side\n");
    person(&env, &v, &["commit", "--quiet", "-am", "side"]);
    env.git(&v, &["checkout", "--quiet", "main"]);
    write(&v, "Note.md", "main\n");
    person(&env, &v, &["commit", "--quiet", "-am", "main"]);
    let merge: Vec<&std::ffi::OsStr> = ["merge", "side"].iter().map(std::ffi::OsStr::new).collect();
    assert!(!env.git.run(&v, &merge).unwrap().ok, "a conflict");
    stage_then_edit(&env, &v, "Other.md");
    let index = index_of(&env, &v);
    kept(&env, &v).unwrap();
    assert_eq!(kept_text(&env, &v, "Other.md"), STAGED_TEXT.trim_end());
    assert_eq!(index_of(&env, &v), index, "the unmerged entries are as before");
}

// spec: SYNC-153
#[test]
fn sync_153_a_submodule_entry_stays_an_entry_in_the_kept_commit() {
    let env = Env::new("staged-submodule");
    let v = vault(&env);
    let head = env.git(&v, &["rev-parse", "HEAD"]);
    env.git(&v, &["update-index", "--add", "--cacheinfo", &format!("160000,{head},sub")]);
    stage_then_edit(&env, &v, "Note.md");
    kept(&env, &v).unwrap();
    let r = &refs(&env, &v)[0];
    assert!(env.git(&v, &["ls-tree", r, "sub"]).starts_with(&format!("160000 commit {head}")));
}

// spec: SYNC-153
#[cfg(target_os = "linux")]
#[test]
fn sync_153_a_name_that_is_not_utf_8_is_kept_under_its_bytes() {
    use std::os::unix::ffi::OsStrExt;
    let env = Env::new("staged-bytes");
    let v = vault(&env);
    let name = std::ffi::OsStr::from_bytes(b"caf\xe9.md");
    fs::write(v.join(name), STAGED_TEXT).unwrap();
    env.git(&v, &["add", "-A"]);
    fs::write(v.join(name), LATER).unwrap();
    assert_eq!(kept(&env, &v).unwrap().files, 1);
    let r = &refs(&env, &v)[0];
    let args: Vec<&std::ffi::OsStr> = ["ls-tree", "-r", "-z", "--name-only", r.as_str()].into_iter().map(std::ffi::OsStr::new).collect();
    let out = env.git.ok(&v, &args).unwrap().stdout;
    assert!(out.split(|b| *b == 0).any(|n| n == b"caf\xe9.md"), "{out:?}");
    assert_eq!(kept(&env, &v), None, "held already");
}

// spec: SYNC-153
#[test]
fn sync_153_the_same_version_is_kept_once_and_a_new_one_under_a_ref_of_its_own() {
    let env = Env::new("staged-once");
    let v = vault(&env);
    stage_then_edit(&env, &v, "Note.md");
    let first = kept(&env, &v).unwrap().reference;
    let first_commit = env.git(&v, &["rev-parse", &first]);
    assert_eq!(kept(&env, &v), None);
    write(&v, "Note.md", "a second staged version\n");
    env.git(&v, &["add", "Note.md"]);
    write(&v, "Note.md", LATER);
    let second = kept(&env, &v).unwrap().reference;
    assert_ne!(first, second, "within one second too");
    assert_eq!(env.git(&v, &["rev-parse", &first]), first_commit, "no ref is overwritten");
    assert_eq!(refs(&env, &v).len(), 2);
}

// spec: SYNC-153
#[test]
fn sync_153_when_the_version_cannot_be_kept_nothing_is_added_and_the_files_are_untouched() {
    let env = Env::new("staged-fails");
    let v = vault(&env);
    stage_then_edit(&env, &v, "Note.md");
    // a file where the folder of the refs has to be
    fs::write(v.join(".git/refs/shale"), "in the way\n").unwrap();
    let index = index_of(&env, &v);
    let head = env.git(&v, &["rev-parse", "HEAD"]);
    for error in [env.try_sync(&v).map(|_| ()).unwrap_err(), snapshot(&env, &v, "Note.md").map(|_| ()).unwrap_err()] {
        assert!(error.contains("could not be kept"), "{error}");
        assert!(!error.contains(STAGED_TEXT.trim_end()));
    }
    assert_eq!(index_of(&env, &v), index);
    assert_eq!(env.git(&v, &["rev-parse", "HEAD"]), head);
    assert_eq!(read(&v, "Note.md"), LATER);
    assert!(take_for(&v).is_empty());
}

// spec: SYNC-153
#[test]
fn sync_153_with_nothing_staged_a_sync_and_a_snapshot_start_one_git_more() {
    let env = Env::new("staged-cost");
    let v = vault(&env);
    write(&v, "Note.md", "two\n");
    let count = || KEEP_RUNS.with(std::cell::Cell::get);
    let before = count();
    env.sync(&v);
    assert_eq!(count() - before, 1);
    write(&v, "Note.md", "three\n");
    let before = count();
    snapshot(&env, &v, "Note.md").unwrap();
    assert_eq!(count() - before, 1);
}

// spec: SYNC-153
#[test]
fn sync_153_a_kept_ref_is_never_pushed_and_never_fetched() {
    let env = Env::new("staged-remote");
    let remote = env.bare();
    let v = env.vault("v", &remote);
    write(&v, "Note.md", "one\n");
    env.sync(&v);
    stage_then_edit(&env, &v, "Note.md");
    env.sync(&v);
    assert_eq!(refs(&env, &v).len(), 1);
    assert_eq!(env.git(&remote, &["for-each-ref", "--format=%(refname)"]), "refs/heads/main");
    // one on the server, of another device's making, does not come in
    env.git(&remote, &["update-ref", "refs/shale/staged/elsewhere", "refs/heads/main"]);
    let other = env.vault("other", &remote);
    env.sync(&other);
    env.sync(&v);
    assert!(refs(&env, &other).is_empty());
    assert_eq!(refs(&env, &v).len(), 1);
}

// spec: SYNC-153, ADDON-023
#[test]
fn sync_153_the_commit_of_the_move_to_the_addons_folder_keeps_the_staged_version() {
    let env = Env::new("staged-move");
    let v = vault(&env);
    env.sync(&v);
    stage_then_edit(&env, &v, "Note.md");
    let tree = TreeLock::default();
    let guard = tree.hold();
    crate::git::commit_move(&guard, &env.git, &v, &env.opts("laptop"), &[PathBuf::from("Note.md")]).unwrap().unwrap();
    assert_eq!(kept_text(&env, &v, "Note.md"), STAGED_TEXT.trim_end());
}

// spec: SYNC-153, SYNC-063
#[test]
fn sync_153_before_the_repository_moves_out_the_staged_version_is_kept_and_moves_with_it() {
    let env = Env::new("staged-moveout");
    let v = vault(&env);
    stage_then_edit(&env, &v, "Note.md");
    let target = super::moveout::move_out(&env.git, &v, &env.folder("history"), &TreeLock::default(), Duration::from_secs(30)).unwrap();
    let told = take_for(&v);
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].git_dir.as_deref(), Some(target.as_path()));
    assert!(told[0].words().contains("--git-dir="));
    let repo = history::Repo { git: env.git.clone(), vault: v.clone(), git_dir: Some(target) };
    assert_eq!(repo.run_for_test(&["show", &format!("{}:Note.md", told[0].reference)]), STAGED_TEXT);
}

// spec: SYNC-153, SYNC-063
#[test]
fn sync_153_a_move_that_fails_still_says_what_it_kept_in_the_vault_s_repository() {
    let env = Env::new("staged-moveout-fails");
    let v = vault(&env);
    stage_then_edit(&env, &v, "Note.md");
    let root = env.folder("history");
    // a file where the copy has to be made
    let target = history::local_git_dir(&v, &root).unwrap();
    fs::write(format!("{}.moving", target.display()), "in the way\n").unwrap();
    let index = index_of(&env, &v);
    let head = env.git(&v, &["rev-parse", "HEAD"]);
    super::moveout::move_out(&env.git, &v, &root, &TreeLock::default(), Duration::from_secs(30)).unwrap_err();
    assert!(!target.exists());
    assert_eq!(index_of(&env, &v), index);
    assert_eq!(env.git(&v, &["rev-parse", "HEAD"]), head);
    assert_eq!(read(&v, "Note.md"), LATER);
    let told = take_for(&v);
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].git_dir, None);
    let words = told[0].words();
    assert!(words.contains("git show refs/shale/staged/") && !words.contains("--git-dir"), "{words}");
    assert_eq!(env.git(&v, &["show", &format!("{}:Note.md", told[0].reference)]), STAGED_TEXT.trim_end());
}

/// A repository whose history holds `Note.md` twice, one of them on a branch `side` that conflicts.
fn two_branches(env: &Env) -> (PathBuf, String, String) {
    let v = vault(env);
    env.git(&v, &["checkout", "--quiet", "-b", "side"]);
    write(&v, "Note.md", "side\n");
    person(env, &v, &["commit", "--quiet", "-am", "side"]);
    env.git(&v, &["checkout", "--quiet", "main"]);
    write(&v, "Note.md", "main\n");
    person(env, &v, &["commit", "--quiet", "-am", "main"]);
    let (ours, theirs) = (env.git(&v, &["rev-parse", "main"]), env.git(&v, &["rev-parse", "side"]));
    (v, ours, theirs)
}

fn run_that_conflicts(env: &Env, v: &Path, words: &[&str]) {
    let all: Vec<&std::ffi::OsStr> = PERSON.iter().chain(words).map(std::ffi::OsStr::new).collect();
    assert!(!env.git.run(v, &all).unwrap().ok, "{words:?} conflicts");
}

// spec: SYNC-153, SYNC-124
#[test]
fn sync_153_before_a_cut_off_merge_of_the_sync_is_undone_the_staged_version_is_kept() {
    let env = Env::new("staged-merge-cut");
    let (v, ours, theirs) = two_branches(&env);
    run_that_conflicts(&env, &v, &["merge", "side"]);
    fs::write(v.join(".git/shale-merge.json"), format!("{{\"ours\":\"{ours}\",\"theirs\":\"{theirs}\"}}")).unwrap();
    stage_then_edit(&env, &v, "Other.md");
    let _ = env.try_sync(&v);
    assert_eq!(kept_text(&env, &v, "Other.md"), STAGED_TEXT.trim_end());
}

// spec: SYNC-153, SYNC-124
#[test]
fn sync_153_before_a_cut_off_rebase_of_the_sync_is_undone_the_staged_version_is_kept() {
    let env = Env::new("staged-rebase-cut");
    let (v, ours, theirs) = two_branches(&env);
    run_that_conflicts(&env, &v, &["rebase", "side"]);
    fs::write(v.join(".git/shale-rebase.json"), format!("{{\"orig\":\"{ours}\",\"onto\":\"{theirs}\"}}")).unwrap();
    stage_then_edit(&env, &v, "Other.md");
    let _ = env.try_sync(&v);
    assert_eq!(kept_text(&env, &v, "Other.md"), STAGED_TEXT.trim_end());
}

// spec: SYNC-153, SYNC-018
#[test]
fn sync_153_the_setup_and_the_conversion_of_git_lfs_keep_the_staged_version() {
    let Some(env) = Env::lfs("staged-lfs") else { return };
    let v = env.folder("vault");
    env.git(&v, &["init", "--quiet"]);
    fs::write(v.join("sound.mp3"), media(1)).unwrap();
    // (a picture that is in the history as a plain file, which only the conversion moves)
    fs::write(v.join("picture.png"), media(2)).unwrap();
    env.git(&v, &["add", "-A"]);
    person(&env, &v, &["commit", "--quiet", "-m", "first"]);
    stage_then_edit(&env, &v, "Note.md");
    lfs::setup(&env.git, &v, &env.opts("laptop"), &TreeLock::default()).unwrap();
    assert_eq!(kept_text(&env, &v, "Note.md"), STAGED_TEXT.trim_end());

    // the conversion of the pictures
    write(&v, "Note.md", "a second staged version\n");
    env.git(&v, &["add", "Note.md"]);
    write(&v, "Note.md", LATER);
    lfs::convert_documents(&env.git, &v, &env.opts("laptop"), &TreeLock::default()).unwrap();
    let all = refs(&env, &v);
    assert_eq!(all.len(), 2, "{all:?}");
    assert!(all.iter().any(|r| env.git(&v, &["show", &format!("{r}:Note.md")]) == "a second staged version"));
}

// spec: SYNC-153
#[test]
fn sync_153_a_vault_that_is_connected_keeps_as_well_and_a_folder_without_git_has_no_look() {
    let env = Env::new("staged-connect");
    let remote = env.bare();
    let v = env.folder("vault");
    connect(crate::git::TreeGuard::shared_test(), &env.git, &v, remote.to_str().unwrap()).unwrap();
    write(&v, "Note.md", "one\n");
    stage_then_edit(&env, &v, "Note.md");
    sync(&env.git, &v, &env.opts("laptop"), &TreeLock::default()).unwrap();
    assert_eq!(kept_text(&env, &v, "Note.md"), STAGED_TEXT.trim_end());
}

// spec: SYNC-153
#[test]
fn sync_153_a_notice_about_a_vault_that_is_not_shown_names_it() {
    let env = Env::new("staged-named");
    let (mine, other) = (env.folder("mine"), env.folder("other"));
    let kept = Kept { vault: mine.clone(), reference: "refs/shale/staged/2026-01-02-030405".into(), files: 1, git_dir: None };
    assert_eq!(kept.words_for(Some(&mine)), kept.words(), "the vault that is open is not named");
    for open in [Some(other.as_path()), None] {
        let said = kept.words_for(open);
        assert!(said.contains(&mine.display().to_string()) && said.contains(&kept.words()), "{said}");
    }
}
