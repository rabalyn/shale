//! The purge of a local history without the tree lock for its long parts, the recovery note, and a stop at any step (CHAT-573, CHAT-446, CHAT-447, CHAT-448), against real `git`.
//! Both kinds of history folder are used: a vault's own `.git` and Shale's own folder outside the vault. The named points of a run (`purge::Point`) are where a test acts or ends
//! the run as if the program had died; no test looks at a clock, only at what the run did.

use super::purge_blocks_tests::{red as blocks_red, with_blocks, ANSWERED, DRAFT, SECRET as BLOCK_SECRET};
use super::purge_sync_tests::{a_repo, devices, head, red, secret_note, NOTE, SECRET};
use crate::busy::Cancel;
use crate::git::history::{self, Reason as Why, Request};
use crate::git::purge::*;
use crate::git::tests::{write, Env};
use crate::git::TreeLock;
use std::cell::{Cell, RefCell};
use std::ffi::OsString;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

struct Rig {
    env: Env,
    remote: PathBuf,
    repo: history::Repo,
    own: bool,
}

/// A repository with no history yet: the vault's own `.git` (with a remote that has nothing), or Shale's own folder outside the vault.
fn rig(tag: &str, own: bool) -> Rig {
    let env = Env::new(&format!("purge-lock-{tag}-{own}"));
    let remote = env.bare();
    let vault = if own { env.vault("v", &remote) } else { env.folder("vault") };
    let repo = history::locate(&env.git, &vault, &env.folder("data/history")).unwrap();
    if !own {
        history::ensure(&repo).unwrap();
    }
    Rig { env, remote, repo, own }
}

/// Run git in the repository; panics on failure.
fn g(repo: &history::Repo, args: &[&str]) -> String {
    let a: Vec<OsString> = args.iter().map(OsString::from).collect();
    repo.ok(&a).unwrap_or_else(|e| panic!("git {args:?}: {e}")).text()
}

/// A commit of the note with `text` (what the person's save or the autosave makes).
fn commit_with(repo: &history::Repo, text: &str, msg: &str) {
    write(&repo.vault, NOTE, text);
    g(repo, &["add", "-A"]);
    g(repo, &["-c", "user.name=a", "-c", "user.email=a@x", "-c", "commit.gpgsign=false", "commit", "-q", "--no-verify", "-m", msg]);
}

fn save(r: &Rig, text: &str) {
    if r.own {
        commit_with(&r.repo, text, "save");
    } else {
        write(&r.repo.vault, NOTE, text);
        history::snapshot(&r.repo, &r.env.opts("laptop"), &Request::new(Why::Save, vec![PathBuf::from(NOTE)]), &TreeLock::default(), Duration::from_secs(5)).unwrap();
    }
}

fn later() -> String {
    format!("{}\n*09:14*\n\nlater ^m-0000000000000009\n", secret_note().trim_end())
}

/// Three versions of the note: the first one clean, the next two with the secret. The note on disk is scrubbed, as the deletion does it.
fn history3(r: &Rig) {
    save(r, head());
    save(r, &secret_note());
    save(r, &later());
    scrub_tree(&r.repo.vault, &[red()]).unwrap();
}

fn all(r: &Rig) -> String {
    r.repo.run_for_test(&["cat-file", "--batch-all-objects", "--batch"])
}

fn gitdir(r: &Rig) -> PathBuf {
    r.repo.git_dir.clone().unwrap_or_else(|| r.repo.vault.join(".git"))
}

fn note_file(r: &Rig) -> PathBuf {
    gitdir(r).join("shale-purge-recovery.json")
}

fn temp_refs(r: &Rig) -> Vec<String> {
    g(&r.repo, &["for-each-ref", "--format=%(refname)", "refs/shale"]).lines().map(String::from).collect()
}

fn tip(r: &Rig, name: &str) -> String {
    g(&r.repo, &["rev-parse", name])
}

fn count(r: &Rig, rev: &str) -> usize {
    g(&r.repo, &["rev-list", "--count", rev]).parse().unwrap()
}

fn note_at(r: &Rig, rev: &str) -> String {
    r.repo.run_for_test(&["show", &format!("{rev}:{NOTE}")])
}

fn go(r: &Rig, tree: &TreeLock) -> Outcome {
    run(&r.repo, &r.env.opts("laptop"), tree, &[red()], &Consent::No).unwrap()
}

// spec: CHAT-573
#[test]
fn chat_573_saves_are_not_held_up_while_the_history_is_searched_built_and_collected_and_wait_while_the_refs_move() {
    for own in [false, true] {
        let r = rig("lock", own);
        history3(&r);
        let tree = TreeLock::default();
        let seen: Rc<RefCell<Vec<(Point, bool)>>> = Rc::default();
        let (t, log, repo) = (tree.clone(), seen.clone(), r.repo.clone());
        // the hook asks for the lock without waiting at every named point: a save would get it where the answer is yes. In the middle of the collection it makes a commit at once.
        let _hook = on_point(move |p| {
            let free = match t.try_hold() {
                Some(guard) => {
                    if p == Point::Collected {
                        commit_with(&repo, &format!("{}\nsaved while it collects\n", crate::note_rules::redact(&secret_note(), "$secret:x").unwrap()), "saved while it collects");
                    }
                    drop(guard);
                    true
                }
                None => false,
            };
            log.borrow_mut().push((p, free));
            Ok(())
        });
        // the break: in `local::prepare` take the lock before `make` (or in `recovery::finish` let it go after the collection): a point in the middle is then not free, or the three that hold the refs are
        let out = go(&r, &tree);
        assert!(matches!(out, Outcome::Purged { pushed: false, .. }), "own {own}: {out:?}");
        let want = [
            (Point::Searched, true),
            (Point::Built, true),
            (Point::Locked, false),
            (Point::NoteWritten, false),
            (Point::Moved, false),
            (Point::Cleaned, false),
            (Point::Released, true),
            (Point::Collected, true),
            (Point::Checked, true),
            (Point::Looked, true),
        ];
        assert_eq!(*seen.borrow(), want, "own {own}: free while it searches, builds and collects; held while the refs move");
        assert!(!all(&r).contains(SECRET));
        assert!(g(&r.repo, &["log", "--format=%s", "main"]).starts_with("saved while it collects"), "own {own}: the save made in the middle is on the branch");
        assert!(!note_file(&r).exists() && temp_refs(&r).is_empty());
    }
}

// spec: CHAT-573
#[test]
fn chat_573_a_commit_made_during_the_build_is_kept_and_a_ref_that_moves_at_every_try_ends_with_the_lock_held() {
    for own in [false, true] {
        // one commit meanwhile: the second try builds only what is new, and the text of that commit is gone too
        let r = rig("meanwhile", own);
        history3(&r);
        let tree = TreeLock::default();
        let done = Rc::new(Cell::new(false));
        let (t, d, repo) = (tree.clone(), done.clone(), r.repo.clone());
        let hook = on_point(move |p| {
            if p == Point::Built && !d.replace(true) {
                let guard = t.try_hold().expect("the lock is free while it builds");
                commit_with(&repo, &format!("{}\nmade meanwhile\n", secret_note()), "made meanwhile");
                drop(guard);
            }
            Ok(())
        });
        // the break: in `local::check` leave out the comparison of `commit_refs` with `built.seen`: the first try moves the refs over the new commit, which is lost, and the number of tries is 1
        let out = go(&r, &tree);
        drop(hook);
        assert!(matches!(out, Outcome::Purged { .. }), "own {own}: {out:?}");
        assert_eq!(TRIES_MADE.with(Cell::get), 2, "own {own}");
        assert!(!all(&r).contains(SECRET), "own {own}: no text is left, the commit made meanwhile included");
        let now = note_at(&r, "main");
        assert!(now.contains("made meanwhile") && now.contains("Message deleted"), "own {own}: {now}");
        assert_eq!(count(&r, "main"), 4, "own {own}: the commit made meanwhile is on the branch");

        // a commit at every try: the last try holds the lock from the start, and ends
        let r = rig("every-try", own);
        history3(&r);
        let tree = TreeLock::default();
        let n = Rc::new(Cell::new(0));
        let (t, c, repo) = (tree.clone(), n.clone(), r.repo.clone());
        let hook = on_point(move |p| {
            if p == Point::Built {
                if let Some(guard) = t.try_hold() {
                    c.set(c.get() + 1);
                    commit_with(&repo, &format!("{}\nmade {}\n", secret_note(), c.get()), "made again");
                    drop(guard);
                }
            }
            Ok(())
        });
        // the break: in `local::run` make the loop `1..` without the last try (or let `prepare` take the lock only when `throughout` is false): the run never ends, or ends without the commits
        let out = go(&r, &tree);
        drop(hook);
        assert!(matches!(out, Outcome::Purged { .. }), "own {own}: {out:?}");
        assert_eq!(TRIES_MADE.with(Cell::get), crate::git::purge::TRIES_LIMIT + 1, "own {own}");
        assert_eq!(n.get(), crate::git::purge::TRIES_LIMIT, "own {own}: a commit at each of the tries without the lock");
        assert!(!all(&r).contains(SECRET), "own {own}");
        assert!(note_at(&r, "main").contains(&format!("made {}", n.get())), "own {own}: the last commit made is on the branch");
        assert_eq!(count(&r, "main"), 3 + n.get());
    }
}

// spec: CHAT-573, OWN-016
#[test]
fn chat_573_a_note_saved_during_the_build_that_changes_what_was_read_makes_a_new_try() {
    let env = Env::new("purge-lock-read");
    let vault = env.folder("vault");
    let repo = history::locate(&env.git, &vault, &env.folder("data/history")).unwrap();
    history::ensure(&repo).unwrap();
    let r = Rig { env, remote: PathBuf::new(), repo, own: false };
    // the older draft, the deleted block, and the note on disk with a block of its own
    for text in [with_blocks(&[DRAFT]), with_blocks(&[BLOCK_SECRET])] {
        save(&r, &text);
    }
    write(&r.repo.vault, super::purge_blocks_tests::NOTE, &with_blocks(&["N written after the answer"]));
    let reds = [blocks_red()];
    assert_eq!(reds[0].answered, ANSWERED);
    let tree = TreeLock::default();
    let done = Rc::new(Cell::new(false));
    let (d, vault) = (done.clone(), r.repo.vault.clone());
    let _hook = on_point(move |p| {
        if p == Point::Built && !d.replace(true) {
            // the person types the text of the older draft again: it is theirs now, and the list that was made must not cut it
            write(&vault, super::purge_blocks_tests::NOTE, &with_blocks(&[DRAFT]));
        }
        Ok(())
    });
    // the break: in `local::check` leave out the comparison of `held_sets` with `held`: the first list is used, the person's text is cut from the history and the number of tries is 1
    let out = run(&r.repo, &r.env.opts("laptop"), &tree, &reds, &Consent::No).unwrap();
    assert!(matches!(out, Outcome::Purged { .. }), "{out:?}");
    assert_eq!(TRIES_MADE.with(Cell::get), 2);
    let objects = all(&r);
    assert!(!objects.contains(BLOCK_SECRET), "the deleted block is gone");
    assert!(objects.contains(DRAFT), "the text that the person holds again is not cut");
}

#[derive(Clone, Copy, Debug)]
enum Stop {
    At(Point),
    SomeRefsMoved,
}

/// What the run that stops leaves: the refs of a history of two branches, the old tips.
fn stopped_run(r: &Rig, stop: Stop) -> (String, String) {
    let (old_main, old_side) = (tip(r, "main"), tip(r, "side"));
    let repo = r.repo.clone();
    let gd = gitdir(r);
    let _hook = on_point(move |p| match (stop, p) {
        (Stop::At(q), p) if q == p => Err(CRASH.into()),
        (Stop::SomeRefsMoved, Point::NoteWritten) => {
            // the process was cut off inside the transaction: one ref is at its new id, the other at the old one
            let note: serde_json::Value = serde_json::from_slice(&std::fs::read(gd.join("shale-purge-recovery.json")).unwrap()).unwrap();
            let first = &note["moves"][0];
            g(&repo, &["update-ref", first[0].as_str().unwrap(), first[2].as_str().unwrap(), first[1].as_str().unwrap()]);
            Err(CRASH.into())
        }
        _ => Ok(()),
    });
    let e = run(&r.repo, &r.env.opts("laptop"), &TreeLock::default(), &[red()], &Consent::No).unwrap_err();
    assert_eq!(e, CRASH, "{stop:?}");
    (old_main, old_side)
}

// spec: CHAT-573, CHAT-446
#[test]
fn chat_573_a_run_that_was_stopped_at_any_step_is_finished_by_the_next_run_for_both_kinds_of_history_folder() {
    let stops = [Stop::At(Point::NoteWritten), Stop::SomeRefsMoved, Stop::At(Point::Moved), Stop::At(Point::Cleaned), Stop::At(Point::Released), Stop::At(Point::Collected), Stop::At(Point::Looked)];
    for own in [false, true] {
        for stop in stops {
            let what = format!("own {own}, {stop:?}");
            let r = rig("stop", own);
            history3(&r);
            g(&r.repo, &["branch", "side", "HEAD~1"]);
            let (old_main, old_side) = stopped_run(&r, stop);
            assert!(note_file(&r).exists(), "{what}: the note is there");
            let moved = tip(&r, "main") != old_main;
            assert_eq!(moved, !matches!(stop, Stop::At(Point::NoteWritten)), "{what}: the refs are where the stop left them");
            // the next run, with nothing hooked
            let out = go(&r, &TreeLock::default());
            // (a stop before any ref moved is a run that purges from the start, any other one has nothing left to purge)
            match stop {
                Stop::At(Point::NoteWritten) => assert!(matches!(out, Outcome::Purged { .. }), "{what}: {out:?}"),
                _ => assert_eq!(out, Outcome::Clean, "{what}"),
            }
            // the break: in `recovery::finish_stopped` return `Ok(vec![])` for a local note without finishing it (the next run then finds a clean history, says `Clean`, and the old objects stay)
            assert!(!all(&r).contains(SECRET), "{what}: no object holds the text");
            assert!(!note_file(&r).exists() && temp_refs(&r).is_empty(), "{what}: the note and the temporary refs are gone");
            let refs = g(&r.repo, &["for-each-ref", "--format=%(refname)", "refs/heads"]);
            assert_eq!(refs.lines().collect::<Vec<_>>(), ["refs/heads/main", "refs/heads/side"], "{what}: no ref is lost");
            assert_ne!(tip(&r, "main"), old_main, "{what}: main is the rewritten one");
            assert_ne!(tip(&r, "side"), old_side, "{what}: side is the rewritten one");
            assert_eq!((count(&r, "main"), count(&r, "side")), (3, 2), "{what}: every version stays");
            assert!(note_at(&r, "main").contains("Message deleted") && !note_at(&r, "side").contains(SECRET), "{what}");
        }
    }
}

// spec: CHAT-573, CHAT-447, CHAT-448
#[test]
fn chat_573_a_note_with_nothing_queued_is_finished_and_a_ref_of_the_person_is_left_alone() {
    for own in [false, true] {
        // a stop after the refs moved, then a commit of the person on top of the new tip: that ref is neither at the old nor at the new id
        let r = rig("person", own);
        history3(&r);
        g(&r.repo, &["branch", "side", "HEAD~1"]);
        let (old_main, _) = stopped_run(&r, Stop::At(Point::Moved));
        assert_ne!(tip(&r, "main"), old_main);
        commit_with(&r.repo, &format!("{}\nthe person's own commit\n", note_at(&r, "main")), "the person's");
        let theirs = tip(&r, "main");
        // the sync tells the two kinds of note apart: a local note whose refs moved is left for the next run (it collects nothing), and is no rollback
        assert!(!recover(&r.repo).unwrap(), "own {own}");
        assert!(note_file(&r).exists());
        // the run that nothing is queued for: `finish_stopped` is all it does, and it is a file test when there is no note
        assert!(note_pending(&r.repo));
        let kept = finish_stopped(&r.repo, &TreeLock::default()).unwrap();
        // the break: in `recovery::settle_refs` count a ref that is at neither id as an old one (the note is then removed without the clean-up, or the ref is moved back)
        assert!(kept.is_empty(), "own {own}: {kept:?}");
        assert_eq!(tip(&r, "main"), theirs, "own {own}: the person's ref was not touched");
        assert!(!all(&r).contains(SECRET), "own {own}: the old objects are gone");
        assert!(!note_pending(&r.repo) && temp_refs(&r).is_empty());
        assert!(note_at(&r, "main").contains("the person's own commit"));
        assert!(finish_stopped(&r.repo, &TreeLock::default()).unwrap().is_empty(), "nothing more to do");

        // a stop before any ref moved: the sync removes the note (all at the old ids), and the objects of the new history are left to the next collection
        let r = rig("person-early", own);
        history3(&r);
        stopped_run_single(&r, Stop::At(Point::NoteWritten));
        assert!(recover(&r.repo).unwrap(), "own {own}: rolled back");
        assert!(!note_file(&r).exists() && temp_refs(&r).is_empty());
        assert!(all(&r).contains(SECRET), "own {own}: nothing was purged");
    }
}

/// [`stopped_run`] for a history of one branch.
fn stopped_run_single(r: &Rig, stop: Stop) {
    g(&r.repo, &["branch", "side", "HEAD~1"]);
    stopped_run(r, stop);
}

/// The loose objects are made an hour old, so that a collection of what is older than the cut takes all of them whatever the second the test runs in: the clock is no part of what a
/// test looks at.
#[cfg(unix)]
fn age_objects(r: &Rig) {
    let past = std::time::SystemTime::now() - Duration::from_secs(3600);
    for dir in std::fs::read_dir(gitdir(r).join("objects")).unwrap().flatten().filter(|d| d.file_name().len() == 2) {
        for file in std::fs::read_dir(dir.path()).unwrap().flatten() {
            std::fs::File::open(file.path()).unwrap().set_modified(past).unwrap();
        }
    }
}

#[cfg(not(unix))]
fn age_objects(_: &Rig) {}

fn there(r: &Rig, id: &str) -> bool {
    r.repo.run(&[OsString::from("cat-file"), OsString::from("-e"), OsString::from(id)]).unwrap().ok
}

// spec: CHAT-573
#[test]
fn chat_573_a_blob_written_after_the_cut_stays_the_same_content_written_in_between_goes_with_the_second_collection_and_a_stash_is_said() {
    for own in [false, true] {
        // (a) a blob that a save writes after the lock was let go, with no commit yet, is newer than the cut and stays
        let r = rig("cut-new", own);
        history3(&r);
        age_objects(&r);
        let tmp = r.env.root.join("fresh.txt");
        std::fs::write(&tmp, "written after the cut").unwrap();
        let fresh = g(&r.repo, &["hash-object", tmp.to_str().unwrap()]);
        let (repo, t2) = (r.repo.clone(), tmp.clone());
        let hook = on_point(move |p| {
            if p == Point::Released {
                g(&repo, &["hash-object", "-w", t2.to_str().unwrap()]);
            }
            Ok(())
        });
        // the break: in `recovery::finish` collect with `--prune=now` right after the lock is let go, instead of `--prune=@cut`: the fresh blob is gone
        let out = go(&r, &TreeLock::default());
        drop(hook);
        assert!(matches!(out, Outcome::Purged { .. }), "own {own}: {out:?}");
        assert!(there(&r, &fresh), "own {own}: what was written after the cut stays");
        assert!(!all(&r).contains(SECRET), "own {own}");

        // (b) the bytes of an old version, written in between, freshen the old blob: the first collection keeps it, the second one takes it
        let r = rig("cut-old", own);
        history3(&r);
        age_objects(&r);
        std::fs::write(&tmp, secret_note()).unwrap();
        let old = g(&r.repo, &["hash-object", tmp.to_str().unwrap()]);
        let (repo, t2, o2) = (r.repo.clone(), tmp.clone(), old.clone());
        let kept_by_first = Rc::new(Cell::new(false));
        let k2 = kept_by_first.clone();
        let hook = on_point(move |p| {
            match p {
                Point::Released => {
                    g(&repo, &["hash-object", "-w", t2.to_str().unwrap()]);
                }
                Point::Collected => k2.set(repo.run(&[OsString::from("cat-file"), OsString::from("-e"), OsString::from(&o2)]).unwrap().ok),
                _ => {}
            }
            Ok(())
        });
        // the break: in `recovery::finish` leave out the second collection (the `if !left.is_empty()` block): the old blob stays in the repository
        let out = go(&r, &TreeLock::default());
        drop(hook);
        assert!(matches!(out, Outcome::Purged { .. }), "own {own}: {out:?}");
        assert!(kept_by_first.get(), "own {own}: git kept the old blob that was written again (the premise of the second collection)");
        assert!(!there(&r, &old) && !all(&r).contains(SECRET), "own {own}: the second collection took the old blob");
    }
    // a stash holds an old version: it stays, and is said by the name of its note, never by an id
    let r = rig("stash", true);
    history3(&r);
    write(&r.repo.vault, NOTE, &secret_note());
    g(&r.repo, &["-c", "user.name=a", "-c", "user.email=a@x", "stash", "push", "-q"]);
    scrub_tree(&r.repo.vault, &[red()]).unwrap();
    let out = go(&r, &TreeLock::default());
    let Outcome::Left { remains, rest, .. } = out else { panic!("said: {out:?}") };
    assert!(matches!(*rest, Outcome::Purged { stashes: 1, .. }), "{rest:?}");
    assert_eq!(remains.len(), 1);
    // (the stash hangs on the old tip, so both old versions of the note are kept)
    assert_eq!((remains[0].note.as_str(), remains[0].versions, remains[0].reason), (NOTE, 2, Reason::KeptByGit));
    let words = remains[0].words();
    assert!(words.contains(NOTE) && !words.chars().collect::<Vec<_>>().windows(40).any(|w| w.iter().all(char::is_ascii_hexdigit)), "no id in the report: {words}");
}

// spec: CHAT-573
// (a file that git wrote read-only can be unlinked where the folder allows it; on Windows it cannot, so the test is for the systems that have the unix rules)
#[cfg(unix)]
#[test]
fn chat_573_a_missing_new_object_moves_nothing_and_the_next_try_builds_it_again() {
    for own in [false, true] {
        let r = rig("missing", own);
        history3(&r);
        let old_main = tip(&r, "main");
        let (repo, gd) = (r.repo.clone(), gitdir(&r));
        let calls = Rc::new(Cell::new(0));
        let (c, moved) = (calls.clone(), Rc::new(Cell::new(None)));
        let m2 = moved.clone();
        let _hook = on_point(move |p| {
            if p == Point::Built {
                c.set(c.get() + 1);
                if c.get() == 1 {
                    // an object of the new history is lost before the lock is taken
                    let id = g(&repo, &["rev-parse", "refs/shale/purge/0"]);
                    std::fs::remove_file(gd.join("objects").join(&id[..2]).join(&id[2..])).unwrap();
                } else {
                    // the second try starts where the first one ended: nothing was moved
                    m2.set(Some(g(&repo, &["rev-parse", "main"])));
                }
            }
            Ok(())
        });
        // the break: in `local::check` leave out the `complete_history` look (`update-ref` takes the id of an object that is not there): the refs move to a commit that is missing
        let out = go(&r, &TreeLock::default());
        assert!(matches!(out, Outcome::Purged { .. }), "own {own}: {out:?}");
        assert_eq!((calls.get(), TRIES_MADE.with(Cell::get)), (2, 2), "own {own}");
        assert_eq!(moved.take(), Some(old_main), "own {own}: the refs had not moved");
        assert!(!all(&r).contains(SECRET));
        assert_eq!(count(&r, "main"), 3);
    }
}

// spec: CHAT-573, CHAT-447
#[test]
fn chat_573_cancel_during_the_build_changes_nothing_and_leaves_no_temporary_ref() {
    for own in [false, true] {
        let r = rig("cancel", own);
        history3(&r);
        let before = g(&r.repo, &["for-each-ref"]);
        let cancel = Cancel::default();
        let c2 = cancel.clone();
        let hook = on_point(move |p| {
            if p == Point::Searched {
                // Cancel in the indicator, while the objects are built
                c2.cancel();
            }
            Ok(())
        });
        // the break: in `build::hash_blobs` and `build::rebuild` leave out `check_cancel()`: the build goes on, the refs move and the run is `Purged`
        let out = run_with(&r.repo, &r.env.opts("laptop"), &TreeLock::default(), &[red()], &Consent::No, &cancel).unwrap();
        drop(hook);
        assert_eq!(out, Outcome::Stopped, "own {own}");
        assert_eq!(g(&r.repo, &["for-each-ref"]), before, "own {own}: no ref moved, no temporary ref is left");
        assert!(!note_file(&r).exists() && all(&r).contains(SECRET), "own {own}: nothing was changed");
        // asked before it starts: it does not start
        let out = run_with(&r.repo, &r.env.opts("laptop"), &TreeLock::default(), &[red()], &Consent::No, &cancel).unwrap();
        assert_eq!(out, Outcome::Stopped);
        // and a run that nobody stops purges
        assert!(matches!(go(&r, &TreeLock::default()), Outcome::Purged { .. }));
    }
}

// spec: CHAT-573
#[test]
fn chat_573_no_temporary_ref_is_searched_or_pushed() {
    let r = rig("temp", true);
    history3(&r);
    let (searched, sent) = (Rc::new(Cell::new(usize::MAX)), Rc::new(Cell::new(false)));
    let (repo, env_git, vault, s2, p2) = (r.repo.clone(), r.env.git.clone(), r.repo.vault.clone(), searched.clone(), sent.clone());
    let (remote, opts, hook_reds) = (r.remote.clone(), r.env.opts("laptop"), [red()]);
    let first = Rc::new(Cell::new(true));
    let _hook = on_point(move |p| {
        if p == Point::Built && first.replace(false) {
            // a commit that holds the secret and that no branch reaches, under a temporary ref: a search that saw the temporary refs would count it
            let tree = g(&repo, &["rev-parse", "HEAD~1^{tree}"]);
            let orphan = g(&repo, &["-c", "user.name=a", "-c", "user.email=a@x", "commit-tree", &tree, "-m", "orphan"]);
            g(&repo, &["update-ref", "refs/shale/purge/99", &orphan]);
            s2.set(assess(&repo, &hook_reds).unwrap().commits);
            // a sync while the temporary refs are there: it pushes the branch, and nothing of refs/shale
            let _ = crate::gitsync::sync(&env_git, &vault, &opts, &TreeLock::default());
            let refs = env_git.run(&remote, &[std::ffi::OsStr::new("for-each-ref"), std::ffi::OsStr::new("--format=%(refname)")]).unwrap().text();
            p2.set(refs.lines().any(|l| l.contains("shale")));
            assert!(refs.contains("refs/heads/main"), "the sync did push the branch: {refs}");
        }
        Ok(())
    });
    // the break: in `search::own_tips` and `commit_refs` list `refs/shale` too (or in `build::set_temp` name the refs `refs/heads/shale-purge-<n>`): the count is 3 and the remote has the ref
    let out = go(&r, &TreeLock::default());
    assert_eq!(searched.get(), 2, "the search counts the two commits of the branch that hold the text, not the one under a temporary ref");
    assert!(!sent.get(), "no temporary ref reached the remote");
    // the sync pushed the old commits, so the run asks first and takes its temporary refs away
    assert!(matches!(out, Outcome::NeedsConsent(_)), "{out:?}");
    assert!(temp_refs(&r).is_empty(), "the temporary refs are removed at the end of every run");
}

/// The number of git programs a local purge of a history of `n` versions starts.
fn runs_of_a_purge(n: usize) -> usize {
    let r = rig(&format!("work-{n}"), false);
    for i in 0..n {
        save(&r, &format!("{}\nversion {i}\n", secret_note()));
    }
    scrub_tree(&r.repo.vault, &[red()]).unwrap();
    let before = history::GIT_RUNS.with(Cell::get);
    let out = go(&r, &TreeLock::default());
    let runs = history::GIT_RUNS.with(Cell::get) - before;
    assert!(matches!(out, Outcome::Purged { commits, .. } if commits == n), "{out:?}");
    runs
}

// spec: CHAT-573
#[test]
fn chat_573_the_git_processes_of_a_rewrite_grow_linearly_with_the_commits() {
    let (small, double) = (runs_of_a_purge(10), runs_of_a_purge(20));
    // the break: in `build::rebuild` read the tree of a commit with a program that goes over every earlier commit (a `rev-list` or `log` per commit): the count of 2n is then more than twice that of n
    assert!(small >= 10, "at least a program for each commit: {small}");
    assert!(double <= 2 * small, "n: {small}, 2n: {double}");
}

// spec: CHAT-573, CHAT-448
#[test]
fn chat_573_a_synced_rewrite_that_was_cut_off_after_the_push_is_finished_forward_and_the_sync_tells_the_two_notes_apart() {
    let d = devices("purge-forward");
    let repo = a_repo(&d);
    let opts = d.env.opts("a");
    let Outcome::NeedsConsent(a) = run(&repo, &opts, &TreeLock::default(), &[red()], &Consent::No).unwrap() else { panic!("asks") };
    // the program ends after the push went through, before anything is finished
    let hook = on_point(|p| if p == Point::Pushed { Err(CRASH.into()) } else { Ok(()) });
    let e = run(&repo, &opts, &TreeLock::default(), &[red()], &Consent::Given { tip: a.tip.unwrap() }).unwrap_err();
    drop(hook);
    assert_eq!(e, CRASH);
    let remote_tip = d.env.git(&d.remote, &["rev-parse", "main"]);
    assert_eq!(d.env.git(&d.a, &["rev-parse", "HEAD"]), remote_tip, "a is on what the remote has");
    let note = d.a.join(".git").join("shale-purge-recovery.json");
    assert!(note.exists());
    // the next sync does not put the refs back over a push that went through (it did before)
    d.env.sync(&d.a);
    // the break: in `recovery::recover` leave out the `pushed_through` look (a synced note is then rolled back whatever the remote has: the branch goes back to the old tip, which the remote lacks)
    assert_eq!(d.env.git(&d.a, &["rev-parse", "HEAD"]), remote_tip, "the rewrite was not rolled back");
    assert!(note.exists(), "the note stays until the clean-up is done");
    assert!(d.env.git(&d.a, &["config", "--get-all", "shale.rewriteApplied"]).len() >= 16, "the rewrite is recorded as applied");
    assert!(objects(&d).contains("hunter2"), "nothing was collected yet");
    // the next run finishes it: the old objects go, the note goes, and the deletion finds a clean history
    assert_eq!(run(&repo, &opts, &TreeLock::default(), &[red()], &Consent::No).unwrap(), Outcome::Clean);
    assert!(!objects(&d).contains("hunter2") && !note.exists());
    assert_eq!(d.env.git(&d.a, &["rev-parse", "HEAD"]), remote_tip);
    assert!(d.env.git(&d.a, &["status", "--porcelain"]).is_empty());
}

fn objects(d: &super::purge_sync_tests::Devices) -> String {
    super::purge_sync_tests::objects(&d.env, &d.a)
}
