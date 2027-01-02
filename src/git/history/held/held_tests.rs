//! The store of held-back files (SYNC-245 to SYNC-249), with real git. Work is counted, never timed.

use super::super::*;
use super::{find, holds, root, FAIL_CHECK};
use crate::busy::Cancel;
use crate::git::seen::{OpenNotes, PARSED, WORK};
use crate::git::tests::{write, Env};
use crate::git::{known, own_server, purge, Options, TreeLock};
use crate::vault::Vault;
use std::path::{Path, PathBuf};

const PERSON: &str = "---\ntype: person\n---\nBerta Beispiel lives at the end of the road\n";
const HELD: &str = "Adressbuch/Berta Beispiel.md";

struct V {
    env: Env,
    vault: PathBuf,
    repo: Repo,
}

/// A vault with its own `.git`, a remote and one commit.
fn setup(tag: &str) -> V {
    let env = Env::new(tag);
    let remote = env.bare();
    let vault = env.vault("v", &remote);
    write(&vault, "Note.md", "one\n");
    env.git(&vault, &["add", "-A"]);
    env.git(&vault, &["-c", "user.name=t", "-c", "user.email=t@example.org", "commit", "-q", "-m", "start"]);
    let repo = locate(&env.git, &vault, &env.folder("data/history")).unwrap();
    V { env, vault, repo }
}

impl V {
    fn opts(&self) -> Options {
        Options { private_folders: vec!["Adressbuch".into(), "z_media".into()], ..self.env.opts("laptop") }
    }

    fn try_snap(&self, reason: Reason, paths: &[&str]) -> Result<Outcome, String> {
        let request = Request::new(reason, paths.iter().map(PathBuf::from).collect());
        snapshot(&self.repo, &self.opts(), &request, &TreeLock::default(), Duration::from_secs(5))
    }

    fn snap(&self, reason: Reason, paths: &[&str]) -> Outcome {
        self.try_snap(reason, paths).unwrap()
    }

    /// Every name and every message of the branch that is pushed.
    fn pushed(&self) -> String {
        self.env.git(&self.vault, &["log", "--name-only", "--format=%B", "HEAD"])
    }

    fn texts(&self, path: &str) -> Vec<String> {
        let list = versions(&self.repo, Path::new(path), 20).unwrap();
        list.iter().map(|v| String::from_utf8(content_at(&self.repo, &v.commit, &v.path).unwrap()).unwrap()).collect()
    }
}

// spec: SYNC-245, SYNC-248
#[test]
fn sync_245_a_held_note_is_kept_on_this_computer_only_and_its_versions_are_listed() {
    let t = setup("held-store");
    write(&t.vault, HELD, PERSON);
    write(&t.vault, "Note.md", "two\n");
    t.snap(Reason::Save, &[HELD, "Note.md"]);
    let pushed = t.pushed();
    assert!(pushed.contains("Note.md") && !pushed.contains("Berta"), "neither the file nor its name: {pushed}");
    assert!(find(&t.repo).unwrap().git_dir.unwrap().starts_with(root()));
    assert_eq!(t.texts(HELD), [PERSON]);
    assert!(holds(&t.repo, Path::new(HELD), PERSON.as_bytes()));
    assert_eq!(t.snap(Reason::Save, &[HELD]), Outcome::Unchanged);
}

// spec: SYNC-245, SYNC-248
#[test]
fn sync_248_later_versions_of_a_note_that_is_no_longer_held_join_the_older_ones() {
    let t = setup("held-no-longer");
    write(&t.vault, "Card.md", PERSON);
    t.snap(Reason::Save, &["Card.md"]);
    assert!(!t.pushed().contains("Card.md"));
    write(&t.vault, "Card.md", "a plain note\n");
    t.snap(Reason::Save, &["Card.md"]);
    assert!(t.pushed().contains("Card.md"));
    assert!(!t.env.git(&t.vault, &["log", "-p", "HEAD"]).contains("end of the road"));
    assert_eq!(t.texts("Card.md"), ["a plain note\n", PERSON]);
}

// spec: SYNC-248
#[test]
fn sync_248_the_history_of_a_held_note_follows_a_rename_and_a_deletion() {
    let t = setup("held-rename");
    write(&t.vault, HELD, PERSON);
    t.snap(Reason::Save, &[HELD]);
    let new = "Adressbuch/Berta B.md";
    std::fs::rename(t.vault.join(HELD), t.vault.join(new)).unwrap();
    t.snap(Reason::Rename, &[HELD, new]);
    let list = versions(&t.repo, Path::new(new), 20).unwrap();
    assert!(list.iter().any(|v| v.path == Path::new(HELD)), "{list:?}");
    std::fs::remove_file(t.vault.join(new)).unwrap();
    t.snap(Reason::Delete, &[new]);
    let gone = deleted(&t.repo, 20).unwrap();
    let entry = gone.iter().find(|d| d.path == Path::new(new)).expect("the deletion is listed");
    assert_eq!(deleted_content(&t.repo, entry).unwrap(), PERSON.as_bytes());
    assert!(!t.pushed().contains("Berta"));
}

// spec: SYNC-245
#[test]
fn sync_245_with_the_check_switched_off_for_this_server_nothing_is_kept_apart() {
    let t = setup("held-own-server");
    own_server::turn_on(&t.env.git, &t.vault).unwrap();
    write(&t.vault, HELD, PERSON);
    t.snap(Reason::Save, &[HELD]);
    assert!(t.pushed().contains("Berta"));
    assert!(find(&t.repo).is_none());
}

// spec: SYNC-246
#[test]
fn sync_246_after_one_save_only_that_note_of_fifty_is_parsed_again_and_none_is_read() {
    let t = setup("held-reads");
    for i in 0..48 {
        write(&t.vault, &format!("Note {i}.md"), "a plain note\n");
    }
    write(&t.vault, HELD, PERSON);
    let mut vault = Vault::open(&t.vault).unwrap();
    assert_eq!(vault.notes.len(), 50);
    let snap = |vault: &Vault| {
        let open = OpenNotes::of(vault, &Default::default());
        let request = Request::new(Reason::Save, vec![PathBuf::from("Note.md")]).judged_by(Some(open));
        snapshot(&t.repo, &t.opts(), &request, &TreeLock::default(), Duration::from_secs(5)).unwrap()
    };
    write(&t.vault, "Note.md", "two\n");
    vault.rescan();
    let (parsed, work) = (PARSED.get(), WORK.get());
    snap(&vault);
    assert_eq!(PARSED.get() - parsed, 50, "the first snapshot parses every note once, the second look under the hold none");
    write(&t.vault, "Note.md", "three, longer\n");
    vault.rescan();
    let parsed = PARSED.get();
    snap(&vault);
    assert_eq!(PARSED.get() - parsed, 1);
    assert_eq!(WORK.get(), work, "no vault is opened and no note is read for the check");
}

// spec: SYNC-247
#[test]
fn sync_247_a_file_the_check_cannot_read_stays_on_this_computer() {
    let t = setup("held-unread");
    let big = "a".repeat(usize::try_from(crate::limits::MAX_PERSONAL_FILE_BYTES).unwrap() + 1);
    write(&t.vault, "Big.md", &big);
    t.snap(Reason::Save, &["Big.md"]);
    assert!(!t.pushed().contains("Big.md"));
    assert_eq!(t.texts("Big.md"), [big]);
}

// spec: SYNC-247
#[test]
fn sync_247_when_the_store_cannot_be_written_nothing_is_committed() {
    let t = setup("held-no-store");
    let id = "0123456789abcdef0123456789abcdef";
    t.env.git(&t.vault, &["config", "--local", "shale.heldHistoryId", id]);
    write(&root(), id, "a file where the folder of the store belongs");
    write(&t.vault, HELD, PERSON);
    write(&t.vault, "Note.md", "two\n");
    let head = t.env.git(&t.vault, &["rev-parse", "HEAD"]);
    assert!(t.try_snap(Reason::Save, &[HELD, "Note.md"]).is_err());
    assert_eq!(t.env.git(&t.vault, &["rev-parse", "HEAD"]), head);
}

fn objects(repo: &Repo) -> String {
    repo.ok(&osv!["rev-list", "--objects", "--all"]).unwrap().text()
}

/// A text file that only the store of held-back files has, and the deletion that names it.
fn purge_setup(tag: &str) -> (V, Repo, purge::Redaction) {
    let t = setup(tag);
    let file = "z_media/export.txt";
    write(&t.vault, file, "text of a deleted message");
    t.snap(Reason::Save, &[file]);
    let held = find(&t.repo).unwrap();
    assert!(objects(&held).contains("export.txt"));
    std::fs::remove_file(t.vault.join(file)).unwrap();
    let red = purge::Redaction { note: "Chats/room.md".into(), event_id: "$event".into(), files: vec![file.into()], ..Default::default() };
    (t, held, red)
}

// spec: SYNC-245, SYNC-237
#[test]
fn sync_245_a_snapshot_of_the_old_name_alone_does_not_send_the_removal_of_a_note_that_moved_into_a_held_place() {
    let t = setup("held-old-alone");
    write(&t.vault, "Card.md", "a plain card\n");
    t.snap(Reason::Save, &["Card.md"]);
    std::fs::rename(t.vault.join("Card.md"), t.vault.join("Adressbuch.md")).unwrap();
    std::fs::create_dir_all(t.vault.join("Adressbuch")).unwrap();
    std::fs::rename(t.vault.join("Adressbuch.md"), t.vault.join("Adressbuch/Card.md")).unwrap();
    t.snap(Reason::Save, &["Card.md"]);
    let listed = |t: &V| t.env.git(&t.vault, &["ls-tree", "-r", "--name-only", "HEAD"]);
    assert!(listed(&t).contains("Card.md"), "the removal waits: {}", listed(&t));
    // the same when only the content is the same
    write(&t.vault, "Draft.md", "a draft\n");
    t.snap(Reason::Save, &["Draft.md"]);
    std::fs::rename(t.vault.join("Draft.md"), t.vault.join("Adressbuch/Other name.md")).unwrap();
    t.snap(Reason::Save, &["Draft.md"]);
    assert!(listed(&t).contains("Draft.md"), "{}", listed(&t));
    // a plain deletion is committed, also with a copy in the trash
    write(&t.vault, ".trash/Note.md", "one\n");
    std::fs::remove_file(t.vault.join("Note.md")).unwrap();
    t.snap(Reason::Delete, &["Note.md"]);
    assert!(!listed(&t).lines().any(|l| l == "Note.md"), "{}", listed(&t));
}

/// A held note and, elsewhere, a plain note of the same name, which is committed.
fn twins(tag: &str) -> V {
    let t = setup(tag);
    write(&t.vault, "Adressbuch/Note.md", PERSON);
    t.snap(Reason::Save, &["Adressbuch/Note.md"]);
    t
}

/// `Note.md` is out of the pushed branch, listed as deleted and can be brought back.
fn assert_deleted(t: &V) {
    assert!(!t.env.git(&t.vault, &["ls-tree", "-r", "--name-only", "HEAD"]).lines().any(|l| l == "Note.md"));
    let gone = deleted(&t.repo, 20).unwrap();
    let entry = gone.iter().find(|d| d.path == Path::new("Note.md")).expect("the deletion is listed");
    assert_eq!(deleted_content(&t.repo, entry).unwrap(), b"one\n");
    assert!(!t.pushed().contains("Adressbuch"));
}

// spec: SYNC-245
#[test]
fn sync_245_a_note_trashed_in_shale_is_committed_as_deleted_though_a_held_note_has_its_name() {
    let t = twins("held-trashed");
    write(&t.vault, ".trash/Note.md", "one\n");
    std::fs::remove_file(t.vault.join("Note.md")).unwrap();
    t.snap(Reason::Delete, &["Note.md"]);
    assert_deleted(&t);
}

// spec: SYNC-245
#[test]
fn sync_245_without_a_remote_a_deletion_made_outside_shale_does_not_wait() {
    let t = twins("held-no-remote");
    t.env.git(&t.vault, &["remote", "remove", "origin"]);
    known::trust(&t.vault).unwrap();
    std::fs::remove_file(t.vault.join("Note.md")).unwrap();
    t.snap(Reason::Save, &["Note.md"]);
    assert_deleted(&t);
}

// spec: SYNC-245
#[test]
fn sync_245_with_a_remote_of_any_name_a_deletion_made_outside_shale_waits() {
    let t = twins("held-outside");
    t.env.git(&t.vault, &["remote", "rename", "origin", "backup"]);
    known::trust(&t.vault).unwrap();
    std::fs::remove_file(t.vault.join("Note.md")).unwrap();
    t.snap(Reason::Save, &["Note.md"]);
    assert!(t.env.git(&t.vault, &["ls-tree", "-r", "--name-only", "HEAD"]).lines().any(|l| l == "Note.md"));
    assert!(deleted(&t.repo, 20).unwrap().is_empty());
}

// spec: SYNC-249
#[test]
fn sync_249_a_purge_takes_a_file_out_of_the_store_too() {
    let (t, held, red) = purge_setup("held-purge");
    purge::run(&t.repo, &t.opts(), &TreeLock::default(), &[red], &purge::Consent::No).unwrap();
    assert!(!objects(&held).contains("export.txt"));
}

// spec: CHAT-590
#[test]
fn chat_590_a_file_of_a_deleted_message_leaves_the_repository_of_the_vault_too() {
    // the break: in `loose::sweep` leave `files` empty: a file holds no block id, so its copy from `git add` stays in `.git`
    let (t, _held, red) = purge_setup("held-purge-loose");
    let texts = || t.repo.ok(&osv!["cat-file", "--batch-all-objects", "--batch"]).unwrap().text();
    assert!(texts().contains("text of a deleted message"), "the add of the snapshot wrote it");
    purge::run(&t.repo, &t.opts(), &TreeLock::default(), &[red], &purge::Consent::No).unwrap();
    assert!(!texts().contains("text of a deleted message"));
}

// spec: SYNC-249
#[test]
fn sync_249_a_store_that_cannot_be_written_is_said_and_the_outcome_of_the_vault_is_kept() {
    let (t, held, red) = purge_setup("held-purge-locked");
    write(held.git_dir.as_ref().unwrap(), "refs/heads/main.lock", "");
    let out = purge::run(&t.repo, &t.opts(), &TreeLock::default(), &[red], &purge::Consent::No).unwrap();
    assert!(matches!(&out, purge::Outcome::HeldLeft { rest, .. } if **rest == purge::Outcome::Clean), "{out:?}");
    assert!(objects(&held).contains("export.txt"));
}

// spec: SYNC-249
#[test]
fn sync_249_a_stop_while_the_store_is_purged_comes_out_as_stopped() {
    let (t, held, red) = purge_setup("held-purge-stop");
    let cancel = Cancel::default();
    let (stop, mut listed) = (cancel.clone(), 0);
    // (the first list is that of the vault's own history, the second that of the store)
    let _hook = purge::on_point(move |p| {
        if matches!(p, purge::Point::Listed) {
            listed += 1;
            if listed == 2 {
                stop.cancel();
            }
        }
        Ok(())
    });
    let out = purge::run_with(&t.repo, &t.opts(), &TreeLock::default(), &[red], &purge::Consent::No, &cancel).unwrap();
    assert_eq!(out, purge::Outcome::Stopped);
    assert!(objects(&held).contains("export.txt"));
}

// spec: SYNC-249
#[test]
fn sync_249_a_purge_of_the_store_that_was_cut_off_is_finished_by_the_next_run() {
    let (t, held, red) = purge_setup("held-purge-cut");
    let blob = held.ok(&osv!["log", "--all", "--format=", "--raw", "--no-abbrev", "--diff-filter=A"]).unwrap().text();
    let blob = blob.split_whitespace().nth(3).unwrap().to_string();
    let kept = || held.ok(&osv!["cat-file", "-e", blob.as_str()]).is_ok();
    {
        // (the vault's own history has nothing to move: only the store reaches this point)
        let _hook = purge::on_point(|p| if matches!(p, purge::Point::Moved) { Err(purge::CRASH.into()) } else { Ok(()) });
        let out = purge::run(&t.repo, &t.opts(), &TreeLock::default(), &[red], &purge::Consent::No).unwrap();
        assert!(matches!(out, purge::Outcome::HeldLeft { .. }), "{out:?}");
    }
    assert!(purge::note_pending(&t.repo));
    assert!(kept(), "the cut-off run left the text in the store");
    assert!(purge::finish_stopped(&t.repo, &TreeLock::default()).unwrap().is_empty());
    purge::release_note(&t.repo).unwrap();
    assert!(!purge::note_pending(&t.repo));
    assert!(!kept(), "the next run took the text out of the store");
    assert!(!objects(&held).contains("export.txt"));
}

// spec: SYNC-249, SYNC-067
#[test]
fn sync_249_the_store_is_thinned_like_every_history_in_the_data_folder() {
    let t = setup("held-thin");
    for text in ["first", "second", "third"] {
        write(&t.vault, HELD, &format!("{PERSON}{text}\n"));
        t.snap(Reason::Save, &[HELD]);
    }
    assert_eq!(t.texts(HELD).len(), 3);
    let later = u64::try_from(crate::time::now()).unwrap() + 40 * 24 * 3600;
    thin::run_if_due(&t.repo, &TreeLock::default(), Duration::from_secs(5), later).unwrap();
    assert_eq!(t.texts(HELD), [format!("{PERSON}third\n"), format!("{PERSON}first\n")]);
}

// spec: SYNC-247
#[test]
fn sync_247_when_the_check_fails_every_file_stays_on_this_computer() {
    let t = setup("held-check-fails");
    write(&t.vault, "Note.md", "two\n");
    write(&t.vault, "New.md", "new\n");
    let head = t.env.git(&t.vault, &["rev-parse", "HEAD"]);
    FAIL_CHECK.set(true);
    t.snap(Reason::Save, &["Note.md", "New.md"]);
    FAIL_CHECK.set(false);
    assert_eq!(t.env.git(&t.vault, &["rev-parse", "HEAD"]), head);
    assert_eq!(t.env.git(&t.vault, &["diff", "--cached", "--name-only"]).trim(), "");
    // (both can be of the same second, so no order is asked)
    let mut texts = t.texts("Note.md");
    texts.sort();
    assert_eq!(texts, ["one\n", "two\n"]);
    assert_eq!(t.texts("New.md"), ["new\n"]);
}

// spec: SYNC-245
#[test]
fn sync_245_two_clones_that_sync_keep_each_their_own_store() {
    let t = setup("held-clones");
    t.env.sync(&t.vault);
    let remote = t.env.git(&t.vault, &["remote", "get-url", "origin"]);
    let other = t.env.vault("w", Path::new(remote.trim()));
    let repo = locate(&t.env.git, &other, &t.env.folder("data/history")).unwrap();
    let w = V { env: t.env, vault: other, repo };
    write(&t.vault, HELD, PERSON);
    write(&w.vault, HELD, &format!("{PERSON}the other device\n"));
    // (the environment moved into `w`; the first clone is still `t.vault` and `t.repo`)
    let repo = &t.repo;
    snapshot(repo, &w.opts(), &Request::new(Reason::Save, vec![PathBuf::from(HELD)]), &TreeLock::default(), Duration::from_secs(5)).unwrap();
    w.snap(Reason::Save, &[HELD]);
    w.env.sync(&t.vault);
    w.env.sync(&w.vault);
    w.env.sync(&t.vault);
    assert_ne!(find(repo).unwrap().git_dir, find(&w.repo).unwrap().git_dir);
    assert_eq!(versions(repo, Path::new(HELD), 20).unwrap().len(), 1);
    assert_eq!(w.texts(HELD), [format!("{PERSON}the other device\n")]);
    assert!(!t.vault.join(".shale/history-id").exists() && !w.vault.join(".shale/history-id").exists());

    // the ID of a folder that is still there, in another repository (a copied folder): a store of its own
    let id = w.env.git(&t.vault, &["config", "--local", "shale.heldHistoryId"]);
    w.env.git(&w.vault, &["config", "--local", "shale.heldHistoryId", id.trim()]);
    known::trust(&w.vault).unwrap();
    assert!(find(&w.repo).is_none());
    write(&w.vault, HELD, &format!("{PERSON}after the copy\n"));
    w.snap(Reason::Save, &[HELD]);
    assert_ne!(find(repo).unwrap().git_dir, find(&w.repo).unwrap().git_dir);
}

// spec: SYNC-245
#[test]
fn sync_245_a_moved_vault_finds_its_store() {
    let t = setup("held-moved");
    write(&t.vault, HELD, PERSON);
    t.snap(Reason::Save, &[HELD]);
    let store = find(&t.repo).unwrap().git_dir;
    let moved = t.vault.with_file_name("moved");
    std::fs::rename(&t.vault, &moved).unwrap();
    known::trust(&moved).unwrap();
    let repo = locate(&t.env.git, &moved, &t.env.folder("data/history")).unwrap();
    assert_eq!(find(&repo).unwrap().git_dir, store);
    let t = V { env: t.env, vault: moved, repo };
    write(&t.vault, HELD, &format!("{PERSON}later\n"));
    t.snap(Reason::Save, &[HELD]);
    assert_eq!(t.texts(HELD), [format!("{PERSON}later\n"), PERSON.to_string()]);
}

// spec: SYNC-245, SYNC-248
#[test]
fn sync_245_the_commit_of_a_move_keeps_a_held_note_out() {
    let t = setup("held-move");
    write(&t.vault, HELD, PERSON);
    t.snap(Reason::Save, &[HELD]);
    let new = "Adressbuch/Berta Neu.md";
    std::fs::rename(t.vault.join(HELD), t.vault.join(new)).unwrap();
    std::fs::rename(t.vault.join("Note.md"), t.vault.join("Moved.md")).unwrap();
    let paths: Vec<PathBuf> = [HELD, new, "Note.md", "Moved.md"].iter().map(PathBuf::from).collect();
    crate::git::commit_move(&TreeLock::default().hold(), &t.env.git, &t.vault, &t.opts(), &paths).unwrap().unwrap();
    let pushed = t.pushed();
    assert!(pushed.contains("Moved.md") && !pushed.contains("Berta"), "{pushed}");
    let list = versions(&t.repo, Path::new(new), 20).unwrap();
    assert!(list.iter().any(|v| v.path == Path::new(HELD)) && list.iter().any(|v| v.path == Path::new(new)), "{list:?}");
}
