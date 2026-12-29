//! Taking deleted chat messages out of the history (the core's purge, `git::purge`, with the chat rules of the
//! redaction registry, EXT-092; the git sync add-on's cycle carries the rewrite to the other device), against real `git` and local bare repositories only
//! (CHAT-446…CHAT-449). Two clones of one bare repository are two devices.

use crate::git::history::{self, Reason, Request};
use crate::git::purge::*;
use crate::git::tests::{assert_no_markers, read, write, Env};
use crate::git::*;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub(super) const NOTE: &str = "addons/Chat/ada-x/Dev/2026/11/Dev 2026-11-27.md";
pub(super) const PIC: &str = "z_media/2026/11/pw.png";
const EVENT: &str = "$secret:x";
pub(super) const SECRET: &str = "The password is hunter2";

pub(super) fn head() -> &'static str {
    "---\ntype: chat-archive\nnetwork: matrix\naccount: \"@ada:x\"\nroom-id: \"!r:x\"\ndate: 2026-11-27\n---\n\n# Dev\n\n#### 09:12 · ada:x\n\n*@ada:x*\n\nhello ^m-0000000000000001\n"
}

/// The note: hello, and the message of `EVENT` with its picture (the secret or the mark of a deleted one).
fn note(body: &str) -> String {
    format!("{}\n*09:13*\n\n{body} ^{}\n", head(), anchor(EVENT))
}

pub(super) fn secret_note() -> String {
    note(&format!("{SECRET}\n\n![[{PIC}]]"))
}

/// The front matter of a chat note of another room.
pub(super) const OTHER_ROOM: &str = "account: \"@ada:x\"\nroom-id: \"!other:x\"\ndate: 2026-11-27";

/// A chat note of another room with one quote line for each of `links` (the name of the note it links to and the preview shown).
pub(super) fn reply_lines(front: &str, links: &[(&str, &str)]) -> String {
    let id = anchor(EVENT);
    let quotes: String = links.iter().map(|(name, preview)| format!("> ↩ **Ben**: [[{name}#^{id}|{preview}]]\n")).collect();
    format!("---\ntype: chat-archive\nnetwork: matrix\n{front}\n---\n\n# Dev\n\n#### 09:12 · ada:x\n\n*@ada:x*\n\nhello ^m-0000000000000001\n\n{quotes}\nthanks ^m-0000000000000009\n")
}

pub(super) fn red() -> Redaction {
    Redaction { note: NOTE.into(), event_id: EVENT.into(), also: vec![], files: vec![PIC.into()], blocks_of: None, blocks: vec![], answered: 0, block_ids: vec![] }
}

/// Every object of the repository (also those no ref reaches) as text.
pub(super) fn objects(env: &Env, dir: &Path) -> String {
    let o = env.git.run(dir, &[OsStr::new("cat-file"), OsStr::new("--batch-all-objects"), OsStr::new("--batch")]).unwrap();
    String::from_utf8_lossy(&o.stdout).into_owned()
}

pub(super) fn gc(env: &Env, dir: &Path) {
    env.git(dir, &["reflog", "expire", "--expire=now", "--all"]);
    env.git(dir, &["gc", "--prune=now", "--quiet"]);
}

fn files(env: &Env, vault: &Path, rev: &str) -> Vec<String> {
    env.git(vault, &["ls-tree", "-r", "--name-only", rev]).lines().map(str::to_string).collect()
}

fn run_ok(repo: &history::Repo, env: &Env, reds: &[Redaction], consent: &Consent) -> Outcome {
    run(repo, &env.opts("laptop"), &TreeLock::default(), reds, consent).unwrap()
}

// spec: CHAT-444
#[test]
fn a_deleted_message_is_replaced_in_every_version_of_its_note_and_its_files_are_dropped() {
    let text = secret_note();
    let done = crate::note_rules::redact(&text, EVENT).expect("the block is found in the layout the archive writes");
    assert!(done.contains("*Message deleted*") && !done.contains("hunter2") && !done.contains(PIC) && done.contains("hello"), "{done}");
    assert_eq!(crate::note_rules::redact(&done, EVENT), None, "a second time changes nothing");
}

// spec: CHAT-446
#[test]
fn the_local_file_history_loses_the_text_from_every_commit_and_every_object_and_keeps_the_versions() {
    let env = Env::new("purge-local");
    let vault = env.folder("vault");
    let root = env.folder("data/history");
    let repo = history::locate(&env.git, &vault, &root).unwrap();
    history::ensure(&repo).unwrap();
    let snap = |why: Reason| history::snapshot(&repo, &env.opts("laptop"), &Request::new(why, vec![PathBuf::from(NOTE)]), &TreeLock::default(), Duration::from_secs(5)).unwrap();
    write(&vault, NOTE, head());
    snap(Reason::Save);
    write(&vault, NOTE, &secret_note());
    snap(Reason::Save);
    write(&vault, NOTE, &format!("{}\n*09:14*\n\nlater ^m-0000000000000009\n", secret_note().trim_end()));
    snap(Reason::Save);
    let log_before = repo.run_for_test(&["log", "--format=%H %an %ae %at %cn %ce %s"]);
    assert!(repo.run_for_test(&["cat-file", "--batch-all-objects", "--batch"]).contains("hunter2"));
    // what is deleted on disk is deleted in the history too
    scrub_tree(crate::git::TreeGuard::shared_test(), &vault, &[red()]).unwrap();
    assert!(!read(&vault, NOTE).contains("hunter2"));
    let Outcome::Purged { commits, pushed, .. } = run_ok(&repo, &env, &[red()], &Consent::No) else { panic!("purged") };
    assert_eq!((commits, pushed), (2, false), "the two versions with the text; the first one is untouched");
    let all = repo.run_for_test(&["cat-file", "--batch-all-objects", "--batch"]);
    assert!(!all.contains("hunter2") && all.contains("Message deleted"), "no object holds the text any more");
    let log_after = repo.run_for_test(&["log", "--format=%H %an %ae %at %cn %ce %s"]);
    let (b, a): (Vec<&str>, Vec<&str>) = (log_before.lines().collect(), log_after.lines().collect());
    assert_eq!(b.len(), a.len(), "every version stays");
    let tail = |l: &[&str]| l.last().unwrap().to_string();
    assert_eq!(tail(&b), tail(&a), "the oldest commit was not touched");
    let strip = |l: &[&str]| l.iter().map(|x| x.split_once(' ').unwrap().1.to_string()).collect::<Vec<_>>();
    assert_eq!(strip(&b), strip(&a), "authors, dates and subjects are kept");
    let versions = history::versions(&repo, Path::new(NOTE), 10).unwrap();
    for v in &versions[..2] {
        let t = String::from_utf8(history::content_at(&repo, &v.commit, Path::new(NOTE)).unwrap()).unwrap();
        assert!(!t.contains("hunter2") && t.contains("hello"), "{t}");
    }
    // nothing more to do: the second run finds nothing
    assert_eq!(run_ok(&repo, &env, &[red()], &Consent::No), Outcome::Clean);
}

// spec: CHAT-447
#[test]
fn the_queue_of_deletions_is_kept_on_the_device_without_the_text_and_batched() {
    let d = test_dir::TestDir::new("purge-queue");
    let dir = d.join("purge").join("id");
    assert!(pending(&dir).is_empty() && last_run(&dir) == 0);
    queue(&dir, red()).unwrap();
    queue(&dir, red()).unwrap();
    assert_eq!(pending(&dir), vec![red()], "the same deletion once");
    let kept = fs::read_to_string(dir.join("pending.json")).unwrap();
    assert!(kept.contains(EVENT) && !kept.contains("hunter2"), "{kept}");
    let other = Redaction { event_id: "$other:x".into(), ..red() };
    queue(&dir, other.clone()).unwrap();
    done(&dir, &[red()], 1_800_000_000).unwrap();
    assert_eq!((pending(&dir), last_run(&dir)), (vec![other], 1_800_000_000));
}

pub(super) struct Devices {
    pub(super) env: Env,
    pub(super) remote: PathBuf,
    pub(super) a: PathBuf,
    pub(super) b: PathBuf,
}

/// Device a archived the secret and synced it; b has it; a deleted it (the file and the text) and synced that too:
/// the remote's history holds the text.
pub(super) fn devices(tag: &str) -> Devices {
    let env = Env::new(tag);
    let remote = env.bare();
    let (a, b) = (env.vault("a", &remote), env.vault("b", &remote));
    write(&a, NOTE, head());
    env.sync(&a);
    write(&a, NOTE, &secret_note());
    write(&a, PIC, "picture of a password");
    env.sync(&a);
    env.sync(&b);
    assert!(objects(&env, &b).contains("hunter2"), "b has it, too");
    scrub_tree(crate::git::TreeGuard::shared_test(), &a, &[red()]).unwrap();
    env.sync(&a);
    let d = Devices { env, remote, a, b };
    assert!(objects(&d.env, &d.remote).contains("hunter2"));
    d
}

pub(super) fn a_repo(d: &Devices) -> history::Repo {
    history::locate(&d.env.git, &d.a, &d.env.folder("data/history")).unwrap()
}

// spec: CHAT-448
#[test]
fn a_purge_of_what_a_remote_has_asks_first_and_changes_nothing_without_the_consent() {
    let d = devices("purge-ask");
    let repo = a_repo(&d);
    let remote_before = d.env.git(&d.remote, &["rev-parse", "main"]);
    let local_before = d.env.git(&d.a, &["rev-parse", "HEAD"]);
    let Outcome::NeedsConsent(a) = run_ok(&repo, &d.env, &[red()], &Consent::No) else { panic!("asks") };
    assert!(a.pushed && a.commits == 1 && a.branch == "main" && a.tip.as_deref() == Some(remote_before.as_str()), "{a:?}");
    assert!(a.remote.is_some_and(|r| r.contains("remote.git")));
    assert_eq!(d.env.git(&d.remote, &["rev-parse", "main"]), remote_before);
    assert_eq!(d.env.git(&d.a, &["rev-parse", "HEAD"]), local_before, "not a ref moved");
    assert!(objects(&d.env, &d.a).contains("hunter2"));
}

// spec: CHAT-448, CHAT-449, SYNC-084
#[test]
fn a_confirmed_purge_rewrites_the_remote_with_a_lease_and_another_device_takes_it_in_keeping_its_own_work() {
    let d = devices("purge-synced");
    let repo = a_repo(&d);
    // b has work of its own that is not synced: a commit and a file
    write(&d.b, "Own.md", "b's own note\n");
    d.env.git(&d.b, &["add", "-A"]);
    d.env.git(&d.b, &["-c", "user.name=b", "-c", "user.email=b@x", "commit", "-q", "-m", "b's own commit"]);
    write(&d.b, "Later.md", "written, not committed\n");
    let Outcome::NeedsConsent(a) = run_ok(&repo, &d.env, &[red()], &Consent::No) else { panic!("asks") };
    let Outcome::Purged { commits, pushed, .. } = run_ok(&repo, &d.env, &[red()], &Consent::Given { tip: a.tip.clone().unwrap() }) else { panic!("purged") };
    assert!(pushed && commits == 2, "the commit with the text and the one after it");
    // the remote: rewritten, with the marker on top, and (after its own collection) without the text
    assert!(d.env.git(&d.remote, &["show", "main:.shale/rewrites.json"]).contains(EVENT));
    assert!(!files(&d.env, &d.a, "HEAD").contains(&PIC.to_string()) && !d.env.git(&d.remote, &["log", "--format=%s", "main"]).is_empty());
    gc(&d.env, &d.remote);
    assert!(!objects(&d.env, &d.remote).contains("hunter2"), "the server's copy, once it collects");
    assert!(!objects(&d.env, &d.a).contains("hunter2"), "a's own repository");
    assert_eq!(d.env.git(&d.a, &["rev-parse", "HEAD"]), d.env.git(&d.remote, &["rev-parse", "main"]), "a is on what it pushed");
    assert!(read(&d.a, NOTE).contains("*Message deleted*"));
    // b: its next sync takes the rewrite in, keeps what is its own, and ends up as the remote with its commit on top
    d.env.sync(&d.b);
    assert!(!objects(&d.env, &d.b).contains("hunter2"), "b's old objects are gone");
    assert_eq!(read(&d.b, "Own.md"), "b's own note\n");
    assert_eq!(read(&d.b, "Later.md"), "written, not committed\n");
    assert!(!read(&d.b, NOTE).contains("hunter2") && !d.b.join(PIC).exists());
    let log = d.env.git(&d.b, &["log", "--format=%s", "main"]);
    assert!(log.contains("b's own commit"), "b's commit was replayed on the rewritten branch: {log}");
    assert_eq!(d.env.git(&d.remote, &["rev-parse", "main"]), d.env.git(&d.b, &["rev-parse", "HEAD"]), "and pushed");
    assert!(d.env.git(&d.b, &["config", "--get-all", "shale.rewriteApplied"]).len() >= 16);
    // a takes b's work in without any trouble, and nothing brings the text back
    d.env.sync(&d.a);
    assert_eq!(read(&d.a, "Own.md"), "b's own note\n");
    gc(&d.env, &d.remote);
    assert!(!objects(&d.env, &d.remote).contains("hunter2") && !objects(&d.env, &d.a).contains("hunter2"));
    // the rewrite is taken in once
    assert!(!adopt(&history::Repo { git: d.env.git.clone(), vault: d.b.clone(), git_dir: None }, &d.env.opts("b"), &TreeLock::default(), None, &d.env.git(&d.remote, &["rev-parse", "main"]), &mut Adopted::default()).unwrap());
}

// spec: CHAT-449
#[test]
fn a_device_whose_commit_cannot_be_replayed_keeps_its_files_and_loses_the_text() {
    let d = devices("purge-adopt-fallback");
    let repo = a_repo(&d);
    // b changes the very message a deleted, in a commit of its own: replaying it onto the rewrite conflicts
    write(&d.b, NOTE, &read(&d.b, NOTE).replace(SECRET, &format!("{SECRET} (b's edit)")));
    write(&d.b, "Own.md", "b's own note\n");
    d.env.git(&d.b, &["add", "-A"]);
    d.env.git(&d.b, &["-c", "user.name=b", "-c", "user.email=b@x", "commit", "-q", "-m", "b edits the secret"]);
    let Outcome::NeedsConsent(a) = run_ok(&repo, &d.env, &[red()], &Consent::No) else { panic!("asks") };
    run_ok(&repo, &d.env, &[red()], &Consent::Given { tip: a.tip.unwrap() });
    d.env.sync(&d.b);
    assert!(!objects(&d.env, &d.b).contains("hunter2"), "not one object of b has the text");
    assert!(!read(&d.b, NOTE).contains("hunter2") && read(&d.b, NOTE).contains("*Message deleted*"));
    assert_eq!(read(&d.b, "Own.md"), "b's own note\n", "b's work is not lost");
    assert_eq!(d.env.git(&d.remote, &["rev-parse", "main"]), d.env.git(&d.b, &["rev-parse", "HEAD"]));
    assert!(d.env.git(&d.b, &["status", "--porcelain"]).is_empty(), "nothing is left uncommitted");
}

// spec: PPL-008, CHAT-449
#[test]
fn ppl_008_taking_in_a_rewritten_history_commits_no_cache_of_the_person_colours_and_keeps_the_file() {
    use crate::people::colour::auto::{load, save_choice, Assigned};
    let d = devices("purge-adopt-colours");
    let repo = a_repo(&d);
    let of_b = Assigned { people: [("Adressbuch/Anna Berg.md".to_string(), 3)].into() };
    save_choice(&d.b, &of_b);
    write(&d.b, "Own.md", "b's own note\n");
    let Outcome::NeedsConsent(a) = run_ok(&repo, &d.env, &[red()], &Consent::No) else { panic!("asks") };
    run_ok(&repo, &d.env, &[red()], &Consent::Given { tip: a.tip.unwrap() });
    d.env.sync(&d.b);
    assert!(files(&d.env, &d.remote, "main").contains(&"Own.md".to_string()), "b's work arrived");
    assert!(!objects(&d.env, &d.b).contains("Anna Berg") && !objects(&d.env, &d.remote).contains("Anna Berg"), "no object holds the name");
    assert_eq!(load(&d.b), of_b);
}

// spec: CHAT-449, SYNC-120
#[test]
fn a_new_device_with_its_own_commit_joins_a_purged_remote_without_deleting_the_notes_of_the_others_or_bringing_the_text_back() {
    let d = devices("purge-join");
    let repo = a_repo(&d);
    write(&d.a, "Shared.md", "shared by a\n");
    d.env.sync(&d.a);
    let Outcome::NeedsConsent(a) = run_ok(&repo, &d.env, &[red()], &Consent::No) else { panic!("asks") };
    run_ok(&repo, &d.env, &[red()], &Consent::Given { tip: a.tip.unwrap() });
    write(&d.a, "After.md", "written by a after the purge\n");
    d.env.sync(&d.a);
    // c is new, has no common past with the remote and its own commit holds a copy of the deleted text
    let c = d.env.vault("c", &d.remote);
    write(&c, NOTE, &secret_note());
    write(&c, PIC, "picture of a password");
    write(&c, "C own.md", "c's own note\n");
    d.env.sync(&c);
    // the notes of the others are all still there, here and on the remote (the line to undo: the `reset --mixed` fallback of `purge::adopt`, which committed them as deleted)
    let at_remote = files(&d.env, &d.remote, "main");
    for f in [NOTE, "Shared.md", "After.md", "C own.md", ".shale/rewrites.json"] {
        assert!(at_remote.contains(&f.to_string()), "{f} is on the remote: {at_remote:?}");
    }
    assert_eq!(read(&c, "Shared.md"), "shared by a\n");
    assert_eq!(read(&c, "After.md"), "written by a after the purge\n");
    assert_eq!(read(&c, "C own.md"), "c's own note\n");
    assert_eq!(read(&d.a, "After.md"), "written by a after the purge\n");
    // and the deleted text did not come back, in c's files, its history or the remote's
    assert!(!read(&c, NOTE).contains("hunter2") && !c.join(PIC).exists() && !at_remote.contains(&PIC.to_string()));
    assert!(!objects(&d.env, &c).contains("hunter2"), "c's own history was scrubbed before the merge");
    gc(&d.env, &d.remote);
    assert!(!objects(&d.env, &d.remote).contains("hunter2"));
    assert_no_markers(&c);
    assert!(d.env.git(&c, &["status", "--porcelain"]).is_empty());
    assert_eq!(d.env.git(&d.remote, &["rev-parse", "main"]), d.env.git(&c, &["rev-parse", "HEAD"]));
}

// spec: CHAT-449, SYNC-120
#[test]
fn a_device_whose_commit_cannot_be_replayed_merges_and_keeps_the_new_notes_and_the_edits_of_the_others() {
    let d = devices("purge-adopt-merge");
    let repo = a_repo(&d);
    write(&d.a, "Shared.md", "shared by a\n");
    d.env.sync(&d.a);
    d.env.sync(&d.b);
    // b changes Shared.md in a commit of its own, and a changes it after the purge: replaying b's commit onto the rewritten branch conflicts, so the rebase cannot be done
    write(&d.b, "Shared.md", "shared by a\nb's line\n");
    write(&d.b, "Own.md", "b's own note\n");
    d.env.git(&d.b, &["add", "-A"]);
    d.env.git(&d.b, &["-c", "user.name=b", "-c", "user.email=b@x", "commit", "-q", "-m", "b changes the shared note"]);
    let Outcome::NeedsConsent(a) = run_ok(&repo, &d.env, &[red()], &Consent::No) else { panic!("asks") };
    run_ok(&repo, &d.env, &[red()], &Consent::Given { tip: a.tip.unwrap() });
    // a goes on after the purge: a new note and an edit of a note b has not changed
    write(&d.a, "After.md", "a's new note\n");
    write(&d.a, "Shared.md", "shared by a, edited\n");
    d.env.sync(&d.a);
    d.env.sync(&d.b);
    // the line to undo: the `reset --mixed` fallback of `purge::adopt`, which reverted a's edit and deleted a's new note
    assert_eq!(read(&d.b, "After.md"), "a's new note\n", "the others' new note is not deleted");
    assert_eq!(read(&d.b, "Shared.md"), "shared by a, edited\n", "the others' edit is not reverted");
    assert_eq!(read(&d.b, "Shared (conflict 2026-11-14 1200).md"), "shared by a\nb's line\n", "and b's own version is kept next to it");
    assert_eq!(read(&d.b, "Own.md"), "b's own note\n");
    assert!(!objects(&d.env, &d.b).contains("hunter2") && !read(&d.b, NOTE).contains("hunter2"));
    let at_remote = files(&d.env, &d.remote, "main");
    assert!(["After.md", "Shared.md", "Own.md"].iter().all(|f| at_remote.contains(&f.to_string())), "{at_remote:?}");
    assert_no_markers(&d.b);
    assert!(d.env.git(&d.b, &["status", "--porcelain"]).is_empty());
    assert_eq!(d.env.git(&d.remote, &["rev-parse", "main"]), d.env.git(&d.b, &["rev-parse", "HEAD"]));
    d.env.sync(&d.a);
    assert_eq!(read(&d.a, "Own.md"), "b's own note\n");
    assert_eq!(read(&d.a, "After.md"), "a's new note\n");
}

// spec: CHAT-448, SYNC-084
#[test]
fn when_the_remote_moved_since_the_person_was_asked_nothing_is_pushed_and_nothing_is_changed() {
    let d = devices("purge-lease");
    let repo = a_repo(&d);
    let Outcome::NeedsConsent(a) = run_ok(&repo, &d.env, &[red()], &Consent::No) else { panic!("asks") };
    // another device pushes while the question is open
    d.env.sync(&d.b);
    write(&d.b, "Moved.md", "the remote moved\n");
    d.env.sync(&d.b);
    let remote_now = d.env.git(&d.remote, &["rev-parse", "main"]);
    let local_before = d.env.git(&d.a, &["rev-parse", "HEAD"]);
    let marker_before = d.a.join(MARKER).exists();
    let e = run(&repo, &d.env.opts("a"), &TreeLock::default(), &[red()], &Consent::Given { tip: a.tip.clone().unwrap() }).unwrap_err();
    assert!(e.contains("nothing was changed"), "{e}");
    assert_eq!(d.env.git(&d.remote, &["rev-parse", "main"]), remote_now, "the remote is as b left it");
    assert_eq!(d.env.git(&d.a, &["rev-parse", "HEAD"]), local_before, "a's branch is back");
    assert_eq!(d.env.git(&d.a, &["rev-parse", "refs/remotes/origin/main"]), a.tip.unwrap());
    assert_eq!(d.a.join(MARKER).exists(), marker_before, "no marker is left");
    assert!(d.env.git(&d.a, &["status", "--porcelain"]).is_empty());
    // and a run after a sync, with a fresh question, works
    d.env.sync(&d.a);
    let Outcome::NeedsConsent(a) = run_ok(&repo, &d.env, &[red()], &Consent::No) else { panic!("asks again") };
    assert!(matches!(run_ok(&repo, &d.env, &[red()], &Consent::Given { tip: a.tip.unwrap() }), Outcome::Purged { pushed: true, .. }));
}

// spec: CHAT-448
#[test]
fn a_purge_needs_a_device_that_has_taken_in_what_the_remote_has() {
    let d = devices("purge-behind");
    let repo = a_repo(&d);
    let e = run(&repo, &d.env.opts("a"), &TreeLock::default(), &[red()], &Consent::Given { tip: "0".repeat(40) }).unwrap_err();
    assert!(e.contains("sync first"), "{e}");
}

// spec: CHAT-446
#[test]
fn commits_that_never_left_the_device_are_rewritten_without_asking_even_in_a_synced_vault() {
    let env = Env::new("purge-unpushed");
    let remote = env.bare();
    let a = env.vault("a", &remote);
    write(&a, NOTE, head());
    env.sync(&a);
    // the text is committed here and not pushed
    write(&a, NOTE, &secret_note());
    env.git(&a, &["add", "-A"]);
    env.git(&a, &["-c", "user.name=a", "-c", "user.email=a@x", "commit", "-q", "-m", "local only"]);
    scrub_tree(crate::git::TreeGuard::shared_test(), &a, &[red()]).unwrap();
    let repo = history::locate(&env.git, &a, &env.folder("data/history")).unwrap();
    let out = run_ok(&repo, &env, &[red()], &Consent::No);
    let Outcome::Purged { commits, pushed, .. } = out else { panic!("purged: {out:?}") };
    assert_eq!((commits, pushed), (1, false));
    assert!(!objects(&env, &a).contains("hunter2"));
    assert!(env.git(&a, &["status", "--porcelain"]).is_empty(), "the files are as they were");
    assert!(env.sync(&a).pushed, "and the next sync pushes it like any change");
}

// spec: CHAT-449
#[test]
fn a_device_with_nothing_unsynced_and_a_new_clone_take_the_rewrite_in_and_hold_no_text() {
    let d = devices("purge-adopt-plain");
    let repo = a_repo(&d);
    let Outcome::NeedsConsent(a) = run_ok(&repo, &d.env, &[red()], &Consent::No) else { panic!("asks") };
    run_ok(&repo, &d.env, &[red()], &Consent::Given { tip: a.tip.unwrap() });
    // b has no work of its own: it goes to the rewritten branch
    d.env.sync(&d.b);
    assert!(!objects(&d.env, &d.b).contains("hunter2") && !read(&d.b, NOTE).contains("hunter2") && !d.b.join(PIC).exists());
    assert_eq!(d.env.git(&d.b, &["rev-parse", "HEAD"]), d.env.git(&d.remote, &["rev-parse", "main"]));
    // a new clone has no old history to take in; the marker is noted and its files hold nothing
    let c = d.env.vault("c", &d.remote);
    d.env.sync(&c);
    assert!(!objects(&d.env, &c).contains("hunter2") && !read(&c, NOTE).contains("hunter2"));
    assert!(d.env.git(&c, &["config", "--get-all", "shale.rewriteApplied"]).len() >= 16);
    // a vault without the marker is left alone
    let e = Env::new("purge-no-marker");
    let remote = e.bare();
    let (x, y) = (e.vault("x", &remote), e.vault("y", &remote));
    write(&x, "One.md", "one\n");
    e.sync(&x);
    write(&y, "Two.md", "two\n");
    e.sync(&y);
    e.sync(&x);
    assert_eq!(read(&x, "Two.md"), "two\n");
    assert!(!e.git.run(&x, &[OsStr::new("config"), OsStr::new("--get-all"), OsStr::new("shale.rewriteApplied")]).unwrap().ok, "nothing was taken in");
}

// spec: CHAT-446
#[test]
fn a_history_that_was_never_made_holds_nothing_to_purge() {
    let env = Env::new("purge-no-history");
    let vault = env.folder("vault");
    let repo = history::locate(&env.git, &vault, &env.folder("data/history")).unwrap();
    assert_eq!(run_ok(&repo, &env, &[red()], &Consent::No), Outcome::Clean);
    assert!(!repo.git_dir.unwrap().join("HEAD").exists(), "nothing was made for it");
}

const OTHER: &str = "addons/Chat/ada-x/Dev/2026/11/Dev 2026-11-28.md";

/// A note of another day with a reply that quotes the message (the link carries its block id).
fn reply_note() -> String {
    format!("{}\n> ↩ **Ben**: [[Dev 2026-11-27#^{}|The password is hunter2]]\n\nthanks ^m-0000000000000009\n", head(), anchor(EVENT))
}

// spec: CHAT-444, CHAT-446
#[test]
fn the_quote_of_a_deleted_message_in_another_note_is_gone_from_the_note_and_from_every_object() {
    let env = Env::new("purge-quote");
    let vault = env.folder("vault");
    let repo = history::locate(&env.git, &vault, &env.folder("data/history")).unwrap();
    history::ensure(&repo).unwrap();
    let snap = |p: &str| history::snapshot(&repo, &env.opts("laptop"), &Request::new(Reason::Save, vec![PathBuf::from(p)]), &TreeLock::default(), Duration::from_secs(5)).unwrap();
    write(&vault, OTHER, head());
    snap(OTHER);
    write(&vault, OTHER, &reply_note());
    snap(OTHER);
    let red = Redaction { also: vec![OTHER.into()], files: vec![], ..red() };
    scrub_tree(crate::git::TreeGuard::shared_test(), &vault, std::slice::from_ref(&red)).unwrap();
    let now = read(&vault, OTHER);
    assert!(!now.contains("hunter2") && now.contains("|message]]") && now.contains("thanks"), "{now}");
    assert!(matches!(run_ok(&repo, &env, std::slice::from_ref(&red), &Consent::No), Outcome::Purged { commits: 1, pushed: false, .. }));
    assert!(!repo.run_for_test(&["cat-file", "--batch-all-objects", "--batch"]).contains("hunter2"));
}

// spec: CHAT-448
#[test]
fn an_interrupted_synced_rewrite_is_rolled_back_by_the_next_sync_and_asks_again() {
    let d = devices("purge-crash");
    let repo = a_repo(&d);
    let remote_before = d.env.git(&d.remote, &["rev-parse", "main"]);
    let local_before = d.env.git(&d.a, &["rev-parse", "HEAD"]);
    let Outcome::NeedsConsent(a) = run_ok(&repo, &d.env, &[red()], &Consent::No) else { panic!("asks") };
    // the program dies after the refs moved and the marker was committed, before the push
    tests_crash::arm();
    let e = run(&repo, &d.env.opts("a"), &TreeLock::default(), &[red()], &Consent::Given { tip: a.tip.clone().unwrap() }).unwrap_err();
    assert_eq!(e, tests_crash::MESSAGE);
    assert_ne!(d.env.git(&d.a, &["rev-parse", "HEAD"]), local_before, "a is left on the rewritten branch");
    assert!(d.a.join(MARKER).exists());
    // the next sync rolls it back before it does anything else, and pushes nothing of the rewrite
    d.env.sync(&d.a);
    assert_eq!(d.env.git(&d.a, &["rev-parse", "HEAD"]), local_before);
    assert_eq!(d.env.git(&d.remote, &["rev-parse", "main"]), remote_before);
    assert!(!d.a.join(MARKER).exists() && d.env.git(&d.a, &["status", "--porcelain"]).is_empty());
    assert!(!recover(&repo, &TreeLock::default()).unwrap(), "nothing more to roll back");
    // the deletion is still queued: the person is asked again before any push
    assert!(matches!(run_ok(&repo, &d.env, &[red()], &Consent::No), Outcome::NeedsConsent(_)));
}

// spec: SYNC-125, CHAT-450
#[test]
fn a_purge_keeps_the_stashes_of_the_repository_and_tells_when_they_still_hold_the_deleted_text() {
    let d = devices("purge-stash");
    let repo = a_repo(&d);
    // b has two stashes of unfinished work on the note that holds the secret
    let stash = |what: &str| {
        write(&d.b, NOTE, &format!("{}\n{what}\n", read(&d.b, NOTE)));
        d.env.git(&d.b, &["-c", "user.name=b", "-c", "user.email=b@x", "stash", "push", "-q", "-m", what]);
    };
    stash("draft one");
    stash("draft two");
    assert_eq!(d.env.git(&d.b, &["stash", "list"]).lines().count(), 2);
    let Outcome::NeedsConsent(a) = run_ok(&repo, &d.env, &[red()], &Consent::No) else { panic!("asks") };
    run_ok(&repo, &d.env, &[red()], &Consent::Given { tip: a.tip.unwrap() });
    let r = d.env.sync(&d.b);
    // the line to undo: `collect` in `purge.rs` listing the reflogs to expire (`reflog expire --all` empties the stash list)
    let list = d.env.git(&d.b, &["stash", "list"]);
    assert_eq!(list.lines().count(), 2, "both stashes are still there: {list}");
    assert!(list.contains("draft one") && list.contains("draft two"));
    assert_eq!(r.stashes_with_deleted_text, 2, "the person is told: {r:?}");
    assert!(r.summary().contains("2 git stash(es) still hold deleted chat text"), "{}", r.summary());
    // everything else of the old history is gone from b, as before
    assert!(!read(&d.b, NOTE).contains("hunter2"));
    d.env.git(&d.b, &["stash", "drop", "-q"]);
    d.env.git(&d.b, &["stash", "drop", "-q"]);
    gc(&d.env, &d.b);
    assert!(!objects(&d.env, &d.b).contains("hunter2"), "without the stashes no object holds the text");
}

// spec: CHAT-448, SYNC-124
#[test]
fn the_roll_back_of_an_interrupted_rewrite_leaves_a_commit_made_since_on_the_branch() {
    let d = devices("purge-crash-newer");
    let repo = a_repo(&d);
    let Outcome::NeedsConsent(a) = run_ok(&repo, &d.env, &[red()], &Consent::No) else { panic!("asks") };
    tests_crash::arm();
    run(&repo, &d.env.opts("a"), &TreeLock::default(), &[red()], &Consent::Given { tip: a.tip.unwrap() }).unwrap_err();
    // a snapshot of the file history (or a commit of the person) lands on the rewritten branch before the next sync
    write(&d.a, "Newer.md", "written after the crash\n");
    d.env.git(&d.a, &["add", "-A"]);
    d.env.git(&d.a, &["-c", "user.name=a", "-c", "user.email=a@x", "commit", "-q", "-m", "a newer snapshot"]);
    // the line to undo: the `left_by_us` test in `purge::recover` (without it the branch goes back over the newer commit)
    assert!(recover(&repo, &TreeLock::default()).unwrap());
    let log = d.env.git(&d.a, &["log", "--format=%s", "main"]);
    assert!(log.contains("a newer snapshot"), "the commit made since is still on the branch: {log}");
    assert_eq!(read(&d.a, "Newer.md"), "written after the crash\n");
    assert!(!recover(&repo, &TreeLock::default()).unwrap(), "the note of the rewrite is gone");
}

// spec: SEC-032
#[test]
fn a_redaction_names_only_plain_notes_and_files_below_the_media_folder_or_the_trash() {
    for ok in [NOTE, ".trash/2026-11-28/Chat/Day.md", "Day.md"] {
        assert!(note_path(ok).is_some(), "{ok}");
    }
    let outside = Path::new("a").join("b").join("..").join("c.md").to_string_lossy().into_owned();
    let absolute = std::env::temp_dir().join("x.md").to_string_lossy().into_owned();
    for bad in ["", "../x.md", "a/../x.md", outside.as_str(), absolute.as_str(), "x.txt", ".git/config.md", ".shale/rewrites.md", "a\0b.md", "a//b.md", "/a.md", "./a.md"] {
        assert!(note_path(bad).is_none(), "{bad:?}");
    }
    // the rule of CHAT-563 (the check is made on the bytes): a line break is a name like any other, a backslash is one except where it is a separator
    assert!(note_path("a\nb.md").is_some() && note_path("a\rb.md").is_some() && note_path("q\"x.md").is_some());
    assert_eq!(note_path("a\\b.md").is_some(), cfg!(not(windows)));
    for ok in [PIC, ".trash/2026-11-28/z_media/a.png"] {
        assert!(file_path(ok, &crate::media::MediaFolder::default(), "addons").is_some(), "{ok}");
    }
    for bad in ["", "z_media", "z_media/../x", "../z_media/a.png", "Notes/a.png", "x.png", absolute.as_str(), ".git/HEAD"] {
        assert!(file_path(bad, &crate::media::MediaFolder::default(), "addons").is_none(), "{bad:?}");
    }
}

// spec: VAULT-053, SEC-032
#[test]
fn a_redaction_may_remove_files_below_the_chosen_media_folder_and_the_old_default_but_not_the_folder_itself() {
    let media = crate::media::MediaFolder { dir: "Pics/chat".into(), dated: false };
    for ok in ["Pics/chat/a.png", "Pics/chat/2026/a.png", "z_media/2026/11/a.png", ".trash/x/a.png"] {
        assert!(file_path(ok, &media, "addons").is_some(), "{ok}");
    }
    for bad in ["Pics/chat", "Pics", "Pics/other.png", "z_media", "Pics/chat/../x.png", "Other/Pics/chat/a.png"] {
        assert!(file_path(bad, &media, "addons").is_none(), "{bad:?}");
    }
}

// spec: SEC-032
#[test]
fn a_redaction_of_paths_outside_the_allowed_folders_changes_nothing_in_the_vault_or_beside_it() {
    let d = test_dir::TestDir::new("purge-paths");
    let vault = d.join("vault");
    fs::create_dir_all(vault.join("z_media")).unwrap();
    let beside = d.join("beside.md");
    fs::write(&beside, secret_note()).unwrap();
    let keep = vault.join("Keep.txt");
    fs::write(&keep, "keep").unwrap();
    let escape = Path::new("..").join("beside.md").to_string_lossy().into_owned();
    let hostile = Redaction {
        note: beside.to_string_lossy().into_owned(),
        event_id: EVENT.into(),
        also: vec![escape.clone()],
        files: vec![keep.to_string_lossy().into_owned(), "Keep.txt".into(), escape],
        blocks_of: None,
        blocks: vec![],
        answered: 0,
        block_ids: vec![],
    };
    scrub_tree(crate::git::TreeGuard::shared_test(), &vault, std::slice::from_ref(&hostile)).unwrap();
    assert_eq!(fs::read_to_string(&beside).unwrap(), secret_note());
    assert!(keep.exists());
}

// spec: SEC-032
#[cfg(unix)]
#[test]
fn a_redaction_does_not_follow_a_link_out_of_the_vault() {
    let d = test_dir::TestDir::new("purge-links");
    let vault = d.join("vault");
    let outside = d.join("outside");
    fs::create_dir_all(vault.join("z_media")).unwrap();
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("a.png"), "keep").unwrap();
    std::os::unix::fs::symlink(&outside, vault.join("z_media").join("2026")).unwrap();
    std::os::unix::fs::symlink(outside.join("a.png"), vault.join("z_media").join("b.png")).unwrap();
    let r = Redaction { note: NOTE.into(), event_id: EVENT.into(), also: vec![], files: vec!["z_media/2026/a.png".into(), "z_media/b.png".into()], blocks_of: None, blocks: vec![], answered: 0, block_ids: vec![] };
    scrub_tree(crate::git::TreeGuard::shared_test(), &vault, &[r]).unwrap();
    assert!(outside.join("a.png").exists());
}

// spec: SEC-033
#[test]
fn a_marker_of_a_remote_that_was_not_rewritten_is_not_taken_in_and_deletes_nothing() {
    let d = devices("purge-forged");
    // a marker that names a file of the vault is committed on top of the history, which is not rewritten
    let marker = serde_json::json!({"rewrites": [{"id": "feedfeed", "time": 1, "redactions": [{"note": NOTE, "event_id": EVENT, "also": [], "files": ["z_media/mine.png"]}]}]});
    write(&d.a, MARKER, &marker.to_string());
    d.env.sync(&d.a);
    write(&d.b, "z_media/mine.png", "the device's own file");
    d.env.sync(&d.b);
    assert_eq!(read(&d.b, "z_media/mine.png"), "the device's own file");
    let applied = d.env.git.run(&d.b, &[OsStr::new("config"), OsStr::new("--get-all"), OsStr::new("shale.rewriteApplied")]).unwrap();
    assert!(!String::from_utf8_lossy(&applied.stdout).contains("feedfeed"), "the marker is not taken in");
}

// spec: SEC-032, CHAT-444, ADDON-019
#[test]
fn sec_032_chat_444_a_file_below_the_addons_folder_may_be_removed_by_a_redaction_and_one_outside_it_may_not() {
    let media = crate::media::MediaFolder::default();
    for ok in ["addons/Chat/data/2026/12/Day files/a.png", "addons/Mail/data/2026/12/x.pdf"] {
        assert!(file_path(ok, &media, "addons").is_some(), "{ok}");
    }
    for bad in ["addons", "addons/../x.png", "Other/a.png", "addons-old/a.png", "Notes/a.png"] {
        assert!(file_path(bad, &media, "addons").is_none(), "{bad:?}");
    }
    assert!(file_path("addons/Chat/data/a.png", &media, "").is_none(), "no usable addons folder: only z_media/ and the trash");
    assert!(file_path("Quellen/Chat/data/a.png", &media, "Quellen").is_some(), "the setting names the folder");
    // the vault's own setting is read, and the file is removed; a link below the folder is not followed
    let d = test_dir::TestDir::new("purge-addons-file");
    let vault = d.join("vault");
    let file = "addons/Chat/data/2026/12/Day files/a.png";
    fs::create_dir_all(vault.join("addons/Chat/data/2026/12/Day files")).unwrap();
    fs::write(vault.join(file), "png").unwrap();
    fs::write(vault.join("addons/Chat/data/2026/12/Day files/keep.png"), "png").unwrap();
    assert_eq!(addons_of(&vault), "addons");
    let r = Redaction { note: NOTE.into(), event_id: EVENT.into(), also: vec![], files: vec![file.into()], blocks_of: None, blocks: vec![], answered: 0, block_ids: vec![] };
    scrub_tree(crate::git::TreeGuard::shared_test(), &vault, &[r]).unwrap();
    assert!(!vault.join(file).exists() && vault.join("addons/Chat/data/2026/12/Day files/keep.png").exists());
    // another addons folder from the vault's settings
    fs::create_dir_all(vault.join(".shale")).unwrap();
    fs::write(vault.join(".shale/settings.json"), "{\"version\": 1, \"addons_folder\": \"Quellen\"}").unwrap();
    assert_eq!(addons_of(&vault), "Quellen");
    fs::create_dir_all(vault.join("Quellen/Chat/data")).unwrap();
    fs::write(vault.join("Quellen/Chat/data/b.png"), "png").unwrap();
    let r = Redaction { note: NOTE.into(), event_id: EVENT.into(), also: vec![], files: vec!["Quellen/Chat/data/b.png".into(), file.into()], blocks_of: None, blocks: vec![], answered: 0, block_ids: vec![] };
    scrub_tree(crate::git::TreeGuard::shared_test(), &vault, &[r]).unwrap();
    assert!(!vault.join("Quellen/Chat/data/b.png").exists());
}

/// The block id of a chat message, as the archive writes it (`m-` and 16 hex digits of the event id's hash).
fn anchor(event_id: &str) -> String {
    format!("m-{:016x}", crate::digest::fnv(event_id))
}

// spec: SEC-047, SEC-056, SEC-079
#[cfg(unix)]
#[test]
fn sec_056_the_rewrites_marker_is_not_written_through_a_link() {
    let d = devices("purge-marker-link");
    let repo = a_repo(&d);
    let Outcome::NeedsConsent(a) = run_ok(&repo, &d.env, &[red()], &Consent::No) else { panic!("asks") };
    let outside = test_dir::TestDir::new("purge-marker-outside");
    fs::write(outside.join("target"), "keep").unwrap();
    fs::create_dir_all(d.a.join(".shale")).unwrap();
    let marker = d.a.join(MARKER);
    let _ = fs::remove_file(&marker);
    std::os::unix::fs::symlink(outside.join("target"), &marker).unwrap();
    let r = run(&repo, &d.env.opts("laptop"), &TreeLock::default(), &[red()], &Consent::Given { tip: a.tip.clone().unwrap() });
    assert!(r.is_err(), "the purge stops at a linked marker");
    assert_eq!(fs::read_to_string(outside.join("target")).unwrap(), "keep", "nothing was written behind the link");
}

// spec: SYNC-128, CHAT-448
#[test]
fn a_write_of_the_purge_that_fails_puts_everything_back_and_the_next_run_purges() {
    use shale_fsio::fault::{self, Fault, Step};
    // the writes of a synced purge, in order: the note of the refs (0), where the refs stand after the rewrite (1), the marker file (2), the note with the marker commit (3)
    for skip in 0..4 {
        let d = devices(&format!("purge-fault-{skip}"));
        let repo = a_repo(&d);
        let Outcome::NeedsConsent(a) = run_ok(&repo, &d.env, &[red()], &Consent::No) else { panic!("asks") };
        let tip = a.tip.unwrap();
        let (remote_before, local_before) = (d.env.git(&d.remote, &["rev-parse", "main"]), d.env.git(&d.a, &["rev-parse", "HEAD"]));
        let marker_before = d.a.join(MARKER).exists();
        let armed = fault::arm(Step::OpenTemp, skip, Fault::Error);
        let e = run(&repo, &d.env.opts("a"), &TreeLock::default(), &[red()], &Consent::Given { tip: tip.clone() }).unwrap_err();
        assert!(fault::seen().iter().filter(|s| **s == Step::OpenTemp).count() > skip, "write {skip} was tried: {:?}", fault::seen());
        drop(armed);
        assert!(!e.is_empty(), "the error is shown");
        assert_eq!(d.env.git(&d.remote, &["rev-parse", "main"]), remote_before, "write {skip}: nothing was pushed");
        assert_eq!(d.env.git(&d.a, &["rev-parse", "HEAD"]), local_before, "write {skip}: the branch is where it was");
        assert_eq!(d.a.join(MARKER).exists(), marker_before, "write {skip}: no marker is left");
        assert!(!d.a.join(".git").join("shale-purge-recovery.json").exists(), "write {skip}: nothing is left to roll back");
        assert!(objects(&d.env, &d.a).contains("hunter2"), "write {skip}: the history is as it was");
        assert!(d.env.git(&d.a, &["status", "--porcelain"]).is_empty());
        // the next run, without the fault, purges
        let out = run_ok(&repo, &d.env, &[red()], &Consent::Given { tip });
        assert!(matches!(out, Outcome::Purged { pushed: true, .. }), "write {skip}: {out:?}");
    }
}

/// `(ref, commit)` of every branch, tag and remote-tracking branch, as `purge::recover` keeps them.
fn refs_of(d: &Devices) -> Vec<(String, String)> {
    d.env
        .git(&d.a, &["for-each-ref", "--format=%(refname) %(objectname)", "refs/heads", "refs/tags", "refs/remotes"])
        .lines()
        .filter_map(|l| l.split_once(' '))
        .filter(|(n, _)| !n.ends_with("/HEAD"))
        .map(|(n, s)| (n.to_string(), s.to_string()))
        .collect()
}

fn write_note(d: &Devices, refs: &[(String, String)], moved: &[(String, String)], marker: Option<&str>) {
    let note = serde_json::json!({ "refs": refs, "moved": moved, "marker": marker });
    fs::write(d.a.join(".git").join("shale-purge-recovery.json"), note.to_string()).unwrap();
}

/// What a state of `purge::recover` is checked for: the file's bytes, the branch tip, the stash.
struct Seen {
    keep: String,
    stashes: usize,
    refs: Vec<(String, String)>,
}

fn before_the_purge(tag: &str) -> (Devices, history::Repo, Seen) {
    let d = devices(tag);
    let repo = a_repo(&d);
    // a stash and an uncommitted file of the person, which no state of the purge may touch
    write(&d.a, "Tracked.md", "tracked\n");
    d.env.git(&d.a, &["add", "-A"]);
    d.env.git(&d.a, &["-c", "user.name=a", "-c", "user.email=a@x", "commit", "-q", "-m", "tracked"]);
    write(&d.a, "Tracked.md", "tracked, changed for the stash\n");
    d.env.git(&d.a, &["-c", "user.name=a", "-c", "user.email=a@x", "stash", "push", "-q", "-m", "mine"]);
    // a tag on a commit the rewrite does not touch (the first one): a ref that never moved, which `recover` must leave alone and not count as a skipped one
    let root = d.env.git(&d.a, &["rev-list", "--max-parents=0", "HEAD"]);
    d.env.git(&d.a, &["tag", "v0", &root]);
    write(&d.a, "Keep.md", "uncommitted bytes of the person\n");
    let seen = Seen { keep: read(&d.a, "Keep.md"), stashes: d.env.git(&d.a, &["stash", "list"]).lines().count(), refs: vec![] };
    let seen = Seen { refs: refs_of(&d), ..seen };
    (d, repo, seen)
}

fn after_recover(d: &Devices, repo: &history::Repo, seen: &Seen, tip_expected: &str, what: &str) {
    assert!(recover(repo, &TreeLock::default()).unwrap(), "{what}: there was a note");
    assert_eq!(d.env.git(&d.a, &["rev-parse", "HEAD"]), tip_expected, "{what}: the branch tip");
    assert_eq!(read(&d.a, "Keep.md"), seen.keep, "{what}: the person's file");
    assert_eq!(d.env.git(&d.a, &["stash", "list"]).lines().count(), seen.stashes, "{what}: the stash");
    assert!(!d.a.join(".git").join("shale-purge-recovery.json").exists(), "{what}: the note is gone");
    assert!(!recover(repo, &TreeLock::default()).unwrap(), "{what}: nothing more to do");
}

// spec: SYNC-128, CHAT-448
#[test]
fn recover_finds_a_purge_cut_off_before_the_rewrite_and_changes_nothing() {
    let (d, repo, seen) = before_the_purge("recover-before");
    let tip = d.env.git(&d.a, &["rev-parse", "HEAD"]);
    write_note(&d, &seen.refs, &[], None);
    after_recover(&d, &repo, &seen, &tip, "before the rewrite");
    assert_eq!(refs_of(&d), seen.refs, "no ref moved");
}

// spec: SYNC-128, CHAT-448
#[test]
fn recover_puts_the_branches_back_after_a_rewrite_that_was_cut_off_before_it_noted_where_the_refs_stood() {
    let (d, repo, seen) = before_the_purge("recover-rewritten");
    let tip = d.env.git(&d.a, &["rev-parse", "HEAD"]);
    write_note(&d, &seen.refs, &[], None);
    let done = rewrite(&repo, &[red()]).unwrap();
    assert!(done.commits > 0 && d.env.git(&d.a, &["rev-parse", "HEAD"]) != tip, "the refs were moved");
    // (the line to undo: `early` in `recover`)
    after_recover(&d, &repo, &seen, &tip, "after the rewrite, before the note of the moved refs");
    assert_eq!(refs_of(&d), seen.refs);
}

// spec: SYNC-128, CHAT-448
#[test]
fn recover_puts_the_branches_back_while_they_stand_where_the_rewrite_left_them_or_on_the_marker_commit() {
    // (a) the refs as the rewrite left them
    let (d, repo, seen) = before_the_purge("recover-moved");
    let tip = d.env.git(&d.a, &["rev-parse", "HEAD"]);
    let done = rewrite(&repo, &[red()]).unwrap();
    let after = refs_of(&d);
    let moved: Vec<(String, String)> = done.old_refs.iter().filter_map(|(n, _)| after.iter().find(|(m, _)| m == n).cloned()).collect();
    write_note(&d, &seen.refs, &moved, None);
    // (the line to undo: the `moved` clause of `left_by_us`)
    after_recover(&d, &repo, &seen, &tip, "the refs as the rewrite left them");
    assert_eq!(refs_of(&d), seen.refs);
    // (b) the marker commit on top of the rewritten branch
    let (d, repo, seen) = before_the_purge("recover-marker");
    let tip = d.env.git(&d.a, &["rev-parse", "HEAD"]);
    let done = rewrite(&repo, &[red()]).unwrap();
    let after = refs_of(&d);
    let moved: Vec<(String, String)> = done.old_refs.iter().filter_map(|(n, _)| after.iter().find(|(m, _)| m == n).cloned()).collect();
    write(&d.a, MARKER, "{\"rewrites\":[]}\n");
    d.env.git(&d.a, &["add", MARKER]);
    d.env.git(&d.a, &["-c", "user.name=a", "-c", "user.email=a@x", "commit", "-q", "-m", "marker", "--only", "--", MARKER]);
    let marker = d.env.git(&d.a, &["rev-parse", "HEAD"]);
    write_note(&d, &seen.refs, &moved, Some(&marker));
    // (the line to undo: the `marker` clause of `left_by_us`)
    after_recover(&d, &repo, &seen, &tip, "on the marker commit");
    assert_eq!(refs_of(&d), seen.refs);
    assert!(!d.a.join(MARKER).exists(), "the marker file is not left: {}", d.env.git(&d.a, &["for-each-ref"]));
}

// spec: SYNC-128, CHAT-448
#[test]
fn recover_never_moves_the_branch_back_over_a_commit_the_person_made_on_top() {
    let (d, repo, seen) = before_the_purge("recover-newer");
    let done = rewrite(&repo, &[red()]).unwrap();
    let after = refs_of(&d);
    let moved: Vec<(String, String)> = done.old_refs.iter().filter_map(|(n, _)| after.iter().find(|(m, _)| m == n).cloned()).collect();
    write_note(&d, &seen.refs, &moved, None);
    write(&d.a, "Newer.md", "written after the crash\n");
    d.env.git(&d.a, &["add", "Newer.md"]);
    d.env.git(&d.a, &["-c", "user.name=a", "-c", "user.email=a@x", "commit", "-q", "-m", "a newer snapshot", "--only", "--", "Newer.md"]);
    let newer = d.env.git(&d.a, &["rev-parse", "HEAD"]);
    // (the line to undo: `left_by_us` in `recover`, which then moves the branch back and the commit is off it)
    after_recover(&d, &repo, &seen, &newer, "a newer commit on top");
    assert!(d.env.git(&d.a, &["log", "--format=%s", "main"]).contains("a newer snapshot"));
    assert_eq!(read(&d.a, "Newer.md"), "written after the crash\n");
    // the remote-tracking branch, which still stood where the rewrite left it, is back
    let tracking = |refs: &[(String, String)]| refs.iter().find(|(n, _)| n == "refs/remotes/origin/main").cloned();
    assert_eq!(tracking(&refs_of(&d)), tracking(&seen.refs));
}

// spec: SYNC-128, CHAT-449, SYNC-124
#[cfg(unix)]
#[test]
fn a_rebase_abort_that_git_refuses_in_the_adoption_stops_the_sync_and_the_next_one_finishes_with_nothing_lost() {
    let mut d = devices("purge-abort-refused");
    let repo = a_repo(&d);
    write(&d.a, "Shared.md", "shared by a\n");
    d.env.sync(&d.a);
    d.env.sync(&d.b);
    write(&d.b, "Shared.md", "shared by a\nb's line\n");
    write(&d.b, "Own.md", "b's own note\n");
    d.env.git(&d.b, &["add", "-A"]);
    d.env.git(&d.b, &["-c", "user.name=b", "-c", "user.email=b@x", "commit", "-q", "-m", "b changes the shared note"]);
    let b_commit = d.env.git(&d.b, &["rev-parse", "HEAD"]);
    let Outcome::NeedsConsent(a) = run_ok(&repo, &d.env, &[red()], &Consent::No) else { panic!("asks") };
    run_ok(&repo, &d.env, &[red()], &Consent::Given { tip: a.tip.unwrap() });
    write(&d.a, "After.md", "a's new note\n");
    write(&d.a, "Shared.md", "shared by a, edited\n");
    d.env.sync(&d.a);
    // b's sync: the rebase of its commit conflicts, and git refuses to abort it
    let real = d.env.git.clone();
    let scratch = d.env.folder("scripts");
    d.env.git = super::no_loss_fault_tests::refusing_git(&d.env, &scratch, " rebase --abort ");
    let e = d.env.try_sync(&d.b).unwrap_err();
    assert!(e.contains("could not undo a rebase"), "the message says what happened: {e}");
    assert!(d.b.join(".git").join("shale-rebase.json").exists(), "the note of the rebase stays");
    assert_eq!(d.env.git(&d.b, &["show", &format!("{b_commit}:Shared.md")]), "shared by a\nb's line", "b's text is in its commit");
    assert!(d.env.git(&d.remote, &["log", "--format=%s", "main"]).lines().all(|l| l != "b changes the shared note"), "nothing of the half state was pushed");
    // the next sync, with a real git, undoes the rebase and goes on as it always did
    d.env.git = real;
    d.env.sync(&d.b);
    assert_eq!(read(&d.b, "After.md"), "a's new note\n");
    assert_eq!(read(&d.b, "Shared.md"), "shared by a, edited\n");
    assert_eq!(read(&d.b, "Shared (conflict 2026-11-14 1200).md"), "shared by a\nb's line\n");
    assert_eq!(read(&d.b, "Own.md"), "b's own note\n");
    assert!(!objects(&d.env, &d.b).contains("hunter2"), "{}", d.env.git(&d.b, &["reflog", "--all", "--format=%gd %H %gs"]) + d.env.git(&d.b, &["for-each-ref"]).as_str() + d.env.git(&d.b, &["fsck", "--lost-found", "--no-reflogs"]).as_str());
    assert!(!d.b.join(".git").join("shale-rebase.json").exists());
    assert_no_markers(&d.b);
    assert_eq!(d.env.git(&d.remote, &["rev-parse", "main"]), d.env.git(&d.b, &["rev-parse", "HEAD"]));
}

/// The tip that the note `shale-before.json` of a vault names (None: none, or no note).
fn taken_in_tip(vault: &Path) -> Option<String> {
    let text = fs::read_to_string(vault.join(".git").join("shale-before.json")).ok()?;
    serde_json::from_str::<serde_json::Value>(&text).ok()?["tip"].as_str().map(str::to_string)
}

// spec: SEC-033, CHAT-449, SYNC-128
#[test]
fn a_marker_on_a_plain_continuation_that_names_what_only_unpushed_local_commits_hold_deletes_and_rewrites_nothing() {
    let env = Env::new("hostile-continuation");
    let remote = env.bare();
    let (a, b) = (env.vault("a", &remote), env.vault("b", &remote));
    write(&a, "Plain.md", "plain\n");
    env.sync(&a);
    env.sync(&b);
    // b has a commit that was never pushed: a file below the media folder, and the chat note with a message block; the remote holds neither
    write(&b, "z_media/plan.pdf", "plan bytes");
    write(&b, NOTE, &secret_note());
    env.git(&b, &["add", "-A"]);
    env.git(&b, &["-c", "user.name=b", "-c", "user.email=b@x", "commit", "-q", "-m", "b's own, not pushed"]);
    let own = env.git(&b, &["rev-parse", "HEAD"]);
    // anybody who can push appends an ordinary commit with a marker that names both
    let evil = serde_json::json!({ "rewrites": [{ "id": "evil", "time": 1, "redactions": [{ "note": NOTE, "event_id": EVENT, "also": [], "files": ["z_media/plan.pdf"] }] }] });
    write(&a, MARKER, &evil.to_string());
    env.sync(&a);
    // the line to undo: the continuation test of `really_rewritten` weakened (a rewrite when this device's own commits hold what the marker names)
    let r = env.sync(&b);
    assert_eq!(read(&b, "z_media/plan.pdf"), "plan bytes", "the file is still there");
    assert!(read(&b, NOTE).contains(SECRET), "and the message too: nothing was scrubbed");
    env.git(&b, &["merge-base", "--is-ancestor", &own, "HEAD"]);
    assert!(!env.git.run(&b, &[OsStr::new("config"), OsStr::new("--get-all"), OsStr::new("shale.rewriteApplied")]).unwrap().ok, "no rewrite was taken in");
    assert!(r.pushed, "{r:?}");
    assert!(files(&env, &remote, "main").contains(&"z_media/plan.pdf".to_string()), "pushed as it was");
    // the note stays and says the tip b took in: the remote's, which is b's now
    assert_eq!(taken_in_tip(&b), Some(env.git(&remote, &["rev-parse", "main"])));
}

// spec: CHAT-449, SYNC-128
#[test]
fn a_try_that_ended_after_the_fetch_or_a_fetch_by_hand_leaves_the_tip_it_had_and_the_next_sync_takes_the_rewrite_in() {
    let d = devices("purge-crash-fetch");
    let repo = a_repo(&d);
    write(&d.b, "Own.md", "b's own note\n");
    d.env.git(&d.b, &["add", "-A"]);
    d.env.git(&d.b, &["-c", "user.name=b", "-c", "user.email=b@x", "commit", "-q", "-m", "b's own commit"]);
    let Outcome::NeedsConsent(a) = run_ok(&repo, &d.env, &[red()], &Consent::No) else { panic!("asks") };
    run_ok(&repo, &d.env, &[red()], &Consent::Given { tip: a.tip.unwrap() });
    // b's sync wrote its note, fetched, and ended before it took the rewrite in (its note, then a fetch)
    let old = d.env.git(&d.b, &["rev-parse", "refs/remotes/origin/main"]);
    let kept: serde_json::Value = serde_json::from_str(&fs::read_to_string(d.b.join(".git").join("shale-before.json")).unwrap()).unwrap();
    assert_eq!(kept["tip"].as_str(), Some(old.as_str()), "the earlier sync of b left the tip it took in");
    // (a `git fetch` by hand, as a person may run it, moves the remote-tracking branch and not the note)
    d.env.git(&d.b, &["fetch", "-q", "origin"]);
    assert_ne!(d.env.git(&d.b, &["rev-parse", "refs/remotes/origin/main"]), old);
    // the line to undo: `taken_in::before` in `cycle` (without it the tip the fetch left counts as what the device had: a "continuation", and the old history is merged back)
    d.env.sync(&d.b);
    assert!(!objects(&d.env, &d.b).contains("hunter2"), "the old text is gone from b");
    assert_eq!(read(&d.b, "Own.md"), "b's own note\n");
    assert!(d.env.git(&d.b, &["config", "--get-all", "shale.rewriteApplied"]).len() >= 16, "the rewrite was taken in");
    assert_eq!(d.env.git(&d.remote, &["rev-parse", "main"]), d.env.git(&d.b, &["rev-parse", "HEAD"]));
    gc(&d.env, &d.remote);
    assert!(!objects(&d.env, &d.remote).contains("hunter2"), "and nothing of it went back to the remote");
    assert_eq!(taken_in_tip(&d.b), Some(d.env.git(&d.remote, &["rev-parse", "main"])), "the note moved on to the tip taken in");
}

// spec: CHAT-449, SYNC-128, SEC-033
#[test]
fn a_sync_that_failed_after_its_fetch_and_before_the_rewrite_was_taken_in_does_not_lose_the_rewrite_to_the_next_sync() {
    use shale_fsio::fault::{self, Fault, Step};
    let mut reached = 0;
    // a write of the sync fails, one more each round: the rounds in which it is the sync of b that fetched and then stopped without taking the rewrite in are the ones that count
    for skip in 0..12 {
        let d = devices(&format!("purge-failed-after-fetch-{skip}"));
        let repo = a_repo(&d);
        write(&d.b, "Own.md", "b's own note\n");
        d.env.git(&d.b, &["add", "-A"]);
        d.env.git(&d.b, &["-c", "user.name=b", "-c", "user.email=b@x", "commit", "-q", "-m", "b's own commit"]);
        let Outcome::NeedsConsent(a) = run_ok(&repo, &d.env, &[red()], &Consent::No) else { panic!("asks") };
        run_ok(&repo, &d.env, &[red()], &Consent::Given { tip: a.tip.unwrap() });
        let old = d.env.git(&d.b, &["rev-parse", "refs/remotes/origin/main"]);
        let armed = fault::arm(Step::OpenTemp, skip, Fault::Error);
        let first = d.env.try_sync(&d.b);
        drop(armed);
        if first.is_ok() {
            break; // the sync has fewer writes than `skip`: no later round can fail one
        }
        let tracking = d.env.git(&d.b, &["rev-parse", "refs/remotes/origin/main"]);
        let applied = d.env.git.run(&d.b, &[OsStr::new("config"), OsStr::new("--get-all"), OsStr::new("shale.rewriteApplied")]).unwrap().ok;
        if tracking == old || applied {
            continue; // it stopped before the fetch, or after the rewrite was taken in: not the case
        }
        reached += 1;
        assert_eq!(tracking, d.env.git(&d.remote, &["rev-parse", "main"]), "the fetch went through");
        // the next sync, without the fault: the tracking branch is the rewritten one now, and only the note of the tip taken in tells that it is a rewrite
        // (the line to undo: `taken_in::before` in `cycle`, `let mut before = taken_in::before(...)?;` as `let mut before = current.clone();`)
        d.env.sync(&d.b);
        assert!(!objects(&d.env, &d.b).contains("hunter2"), "round {skip}: the old text is gone from b's history");
        assert!(!read(&d.b, NOTE).contains("hunter2") && !d.b.join(PIC).exists(), "round {skip}: and from b's files");
        assert_eq!(read(&d.b, "Own.md"), "b's own note\n", "round {skip}: b's own note is kept");
        assert!(d.env.git(&d.b, &["config", "--get-all", "shale.rewriteApplied"]).len() >= 16, "round {skip}: the rewrite was taken in");
        assert_eq!(d.env.git(&d.remote, &["rev-parse", "main"]), d.env.git(&d.b, &["rev-parse", "HEAD"]), "round {skip}: and b is level with the remote");
    }
    assert!(reached > 0, "no write of the sync of b came after its fetch and before the rewrite was taken in: the test has no case to judge");
}

// spec: SEC-033, SYNC-128
#[test]
fn after_a_purge_of_its_own_a_forged_marker_on_a_plain_continuation_still_deletes_nothing() {
    let d = devices("purge-own-forged");
    let repo = a_repo(&d);
    let Outcome::NeedsConsent(a) = run_ok(&repo, &d.env, &[red()], &Consent::No) else { panic!("asks") };
    run_ok(&repo, &d.env, &[red()], &Consent::Given { tip: a.tip.unwrap() });
    let kept = |dir: &Path| -> Option<String> { serde_json::from_str::<serde_json::Value>(&fs::read_to_string(dir.join(".git").join("shale-before.json")).ok()?).ok()?["tip"].as_str().map(str::to_string) };
    // (the line to undo: the `moved_on` after a synced purge: the tip before the rewrite is no ancestor of the new one)
    assert_eq!(kept(&d.a), Some(d.env.git(&d.remote, &["rev-parse", "main"])), "a's note moved on to the tip it pushed");
    // a has a commit that was never pushed; b takes the rewrite in and pushes a forged marker on top of it
    write(&d.a, "z_media/plan.pdf", "plan bytes");
    d.env.git(&d.a, &["add", "-A"]);
    d.env.git(&d.a, &["-c", "user.name=a", "-c", "user.email=a@x", "commit", "-q", "-m", "a's own, not pushed"]);
    d.env.sync(&d.b);
    let evil = serde_json::json!({ "rewrites": [{ "id": "evil", "time": 1, "redactions": [{ "note": NOTE, "event_id": EVENT, "also": [], "files": ["z_media/plan.pdf"] }] }] });
    write(&d.b, MARKER, &evil.to_string());
    d.env.sync(&d.b);
    let r = d.env.sync(&d.a);
    assert_eq!(read(&d.a, "z_media/plan.pdf"), "plan bytes", "the file is still there");
    assert!(!d.env.git(&d.a, &["config", "--get-all", "shale.rewriteApplied"]).contains("evil") && r.pushed, "{r:?}");
    assert!(files(&d.env, &d.remote, "main").contains(&"z_media/plan.pdf".to_string()));
}

// spec: SEC-033, SYNC-128
#[test]
fn a_commit_made_after_the_push_and_before_the_note_does_not_make_a_forged_marker_count_as_a_rewrite() {
    let env = Env::new("hostile-after-push");
    let remote = env.bare();
    let (a, b) = (env.vault("a", &remote), env.vault("b", &remote));
    write(&a, "Plain.md", "plain\n");
    env.sync(&a);
    env.sync(&b);
    // a commit that was never pushed (a snapshot, or the person's own) lands, and the note is asked to move on to it
    write(&a, "z_media/plan.pdf", "plan bytes");
    env.git(&a, &["add", "-A"]);
    env.git(&a, &["-c", "user.name=a", "-c", "user.email=a@x", "commit", "-q", "-m", "after the push"]);
    let own = env.git(&a, &["rev-parse", "HEAD"]);
    crate::git::taken_in::moved_on(&env.git, &a, "main", &own, false).unwrap();
    // another device pushes a forged marker on a plain continuation
    let evil = serde_json::json!({ "rewrites": [{ "id": "evil", "time": 1, "redactions": [{ "note": NOTE, "event_id": EVENT, "also": [], "files": ["z_media/plan.pdf"] }] }] });
    write(&b, MARKER, &evil.to_string());
    env.sync(&b);
    let r = env.sync(&a);
    assert_eq!(read(&a, "z_media/plan.pdf"), "plan bytes", "the file is still there");
    assert!(!env.git.run(&a, &[OsStr::new("config"), OsStr::new("--get-all"), OsStr::new("shale.rewriteApplied")]).unwrap().ok, "no rewrite was taken in");
    assert!(r.pushed, "{r:?}");
}

// spec: CHAT-444, DATA-026
#[test]
fn data_026_the_text_of_a_deleted_message_is_taken_out_of_a_note_that_starts_with_a_byte_order_mark_and_the_mark_and_the_rest_stay() {
    let env = Env::new("purge-mark");
    let vault = env.folder("vault");
    let other = |name: &str| format!("addons/Chat/ada-x/Dev/2026/11/{name}.md");
    let legacy = format!("\u{feff}---\ntype: chat-archive\naccount: \"@ada:x\"\nroom-id: \"!r:x\"\nmonth: 2026-11\n---\n\n# Dev – 2026-11\n\n**Ada** · 2026-11-20 14:05 · @ada:x ^{}\n\n{SECRET}\n", anchor(EVENT));
    let untouched = format!("\u{feff}{}", head());
    let bare = format!("\u{feff}**Ada** · 2026-11-20 14:05 · @ada:x ^{}\n\n{SECRET}\n", anchor(EVENT));
    write(&vault, &other("Bare"), &bare);
    write(&vault, NOTE, &format!("\u{feff}{}", secret_note()));
    write(&vault, &other("Legacy"), &legacy);
    write(&vault, &other("Untouched"), &untouched);
    let reds: Vec<Redaction> = [NOTE.to_string(), other("Legacy"), other("Bare"), other("Untouched")].into_iter().map(|note| Redaction { note, ..red() }).collect();
    // the break: in `chat::archive::follow::redacted` call `redacted_bare` at once (no `behind_mark`): only the note saved by hand (`Bare`, first line a message head at byte 0) fails, its message is not found behind the mark and its text stays; the current and the legacy note keep their mark and lose their text without `behind_mark` too
    scrub_tree(crate::git::TreeGuard::shared_test(), &vault, &reds).unwrap();
    let bytes = |rel: &str| fs::read(vault.join(rel)).unwrap();
    for rel in [NOTE.to_string(), other("Legacy"), other("Bare")] {
        let b = bytes(&rel);
        let text = String::from_utf8(b.clone()).unwrap();
        assert!(b.starts_with("\u{feff}".as_bytes()) && !b[3..].starts_with("\u{feff}".as_bytes()), "{rel}: one mark");
        assert!(!text.contains("hunter2"), "{rel}: {text}");
    }
    assert!(read(&vault, NOTE).contains("Message deleted") && read(&vault, NOTE).contains("hello"));
    assert_eq!(bytes(&other("Untouched")), untouched.as_bytes(), "a note the deletion does not touch is not written");
}
