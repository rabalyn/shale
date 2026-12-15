//! The history half of OWN-016 (#1396): when the person answered Delete to the question about their text below a deleted message, the blocks and the value of the message are
//! taken out of every earlier version of its note, by the same purge as the message itself (`Redaction::blocks_of`), against real `git` and local bare repositories.

use crate::chat::archive::render::Msg;
use crate::chat::archive::transcript::{self, Doc};
use crate::git::history::{self, Reason, Request};
use crate::git::purge::*;
use crate::git::tests::{read, write, Env};
use crate::own::canon::value;
use crate::own::line::Entry;
use std::path::{Path, PathBuf};
use std::time::Duration;

const NOTE: &str = "addons/Chat/ada-x/Dev/2026/11/Dev 2026-11-27.md";
const SECRET: &str = "secret below two";
const NEIGHBOUR: &str = "neighbour below three";
const MINE: &str = "mine, above every message";
const TWO: &str = "m-0000000000000002";

fn msg(id: u64, body: &str, blocks: &[&str]) -> Msg {
    Msg { anchor: format!("m-{id:016x}"), stamp: "09:00".into(), sec: 0, name: "ada".into(), user: "@ada:x".into(), body: body.into(), blocks: blocks.iter().map(|b| b.to_string()).collect() }
}

/// A note of the archive as it is written: messages with their blocks, and the line with the value of each.
fn text(msgs: &[Msg], above: &str) -> String {
    let line = msgs.iter().map(|m| Entry { id: m.anchor.clone(), value: value(&crate::chat::archive::owned::hashed(m)) }).collect();
    transcript::render(&Doc { pre: format!("---\ndate: 2026-11-27\n---\n\n# Room{above}"), msgs: msgs.to_vec(), nav: None, line, foreign: None }, false)
}

fn versions() -> [String; 3] {
    let plain = [msg(1, "hello", &[]), msg(2, "world", &[]), msg(3, "bye", &[])];
    let blocks = [msg(1, "hello", &[]), msg(2, "world", &[SECRET]), msg(3, "bye", &[NEIGHBOUR])];
    let later = [msg(1, "hello", &[]), msg(2, "world", &[SECRET]), msg(3, "bye", &[NEIGHBOUR]), msg(4, "and later", &[])];
    let above = format!("\n\n{}\n{MINE}\n{}", crate::own::blocks::OPEN, crate::own::blocks::CLOSE);
    [text(&plain, &above), text(&blocks, &above), text(&later, &above)]
}

fn red() -> Redaction {
    Redaction { note: NOTE.into(), event_id: String::new(), also: vec![], files: vec![], blocks_of: Some(TWO.into()), blocks: vec![value(SECRET)], keep: vec![] }
}

fn all_objects(repo: &history::Repo) -> String {
    repo.run_for_test(&["cat-file", "--batch-all-objects", "--batch"])
}

// spec: OWN-016
#[test]
fn own_016_the_history_loses_the_text_the_block_and_the_value_and_nothing_else_and_a_queued_purge_survives_a_restart() {
    let env = Env::new("purge-blocks-local");
    let vault = env.folder("vault");
    let root = env.folder("data/history");
    let repo = history::locate(&env.git, &vault, &root).unwrap();
    history::ensure(&repo).unwrap();
    let snap = || history::snapshot(&repo, &env.opts("laptop"), &Request::new(Reason::Save, vec![PathBuf::from(NOTE)]), &TreeLock::default(), Duration::from_secs(5)).unwrap();
    let [v0, v1, v2] = versions();
    for v in [&v0, &v1, &v2] {
        write(&vault, NOTE, v);
        snap();
    }
    let log_before = repo.run_for_test(&["log", "--format=%H"]);
    let oldest = log_before.lines().last().unwrap().to_string();
    assert!(all_objects(&repo).contains(SECRET) && all_objects(&repo).contains(&format!("{TWO}=")));
    // the answer was Delete: queued on the device, and a restart finds it there
    let dir = env.folder("data/purge/id");
    queue_blocks(&dir, NOTE, TWO, &[value(SECRET)]).unwrap();
    queue_blocks(&dir, NOTE, TWO, &[value(SECRET)]).unwrap();
    let reds = pending(&dir);
    assert_eq!(reds, vec![red()], "once");
    let Outcome::Purged { commits, .. } = run(&repo, &env.opts("laptop"), &TreeLock::default(), &reds, &Consent::No).unwrap() else { panic!("purged") };
    assert_eq!(commits, 2, "the two versions that hold the block; the first one is untouched");
    done(&dir, &reds, 1).unwrap();
    assert!(pending(&dir).is_empty());
    let all = all_objects(&repo);
    assert!(!all.contains(SECRET) && !all.contains(&format!("{TWO}=")), "neither the text, nor the block, nor the value");
    assert!(all.contains(NEIGHBOUR) && all.contains(MINE), "the block of another message and the person's block outside stay");
    let log_after = repo.run_for_test(&["log", "--format=%H"]);
    assert_eq!(log_after.lines().last().unwrap(), oldest, "the first version is the same commit");
    let vs = history::versions(&repo, Path::new(NOTE), 10).unwrap();
    let show = |i: usize| String::from_utf8(history::content_at(&repo, &vs[i].commit, Path::new(NOTE)).unwrap()).unwrap();
    assert_eq!(show(2), v0, "byte for byte");
    for i in [0, 1] {
        let expect = crate::chat::archive::owned::redact_history(if i == 0 { &v2 } else { &v1 }, TWO, &[]).unwrap();
        assert_eq!(show(i), expect, "the rest of the version is what it was");
    }
}

// spec: OWN-016
#[test]
fn own_016_a_second_device_with_an_older_clone_does_not_bring_the_block_back() {
    let env = Env::new("purge-blocks-two");
    let remote = env.bare();
    let (a, b) = (env.vault("a", &remote), env.vault("b", &remote));
    let [v0, v1, _] = versions();
    write(&a, NOTE, &v0);
    env.sync(&a);
    write(&a, NOTE, &v1);
    env.sync(&a);
    env.sync(&b);
    assert!(read(&b, NOTE).contains(SECRET), "the older clone has it");
    // a: the person answered Delete, the block is out of the note; the history is purged and pushed
    let now = crate::chat::archive::owned::drop_blocks(&v1, TWO, &[SECRET.to_string()]).unwrap();
    write(&a, NOTE, &now);
    env.sync(&a);
    let repo = history::locate(&env.git, &a, &env.folder("data/history")).unwrap();
    let Outcome::NeedsConsent(ask) = run(&repo, &env.opts("laptop"), &TreeLock::default(), &[red()], &Consent::No).unwrap() else { panic!("asks") };
    let Outcome::Purged { pushed, .. } = run(&repo, &env.opts("laptop"), &TreeLock::default(), &[red()], &Consent::Given { tip: ask.tip.unwrap() }).unwrap() else { panic!("purged") };
    assert!(pushed);
    env.sync(&b);
    let objects = |dir: &Path| String::from_utf8_lossy(&env.git.run(dir, &[std::ffi::OsStr::new("cat-file"), std::ffi::OsStr::new("--batch-all-objects"), std::ffi::OsStr::new("--batch")]).unwrap().stdout).into_owned();
    assert!(!objects(&b).contains(SECRET), "b's old objects are gone");
    assert!(!read(&b, NOTE).contains(SECRET), "and its note");
    env.sync(&a);
    assert!(!objects(&a).contains(SECRET) && !read(&a, NOTE).contains(SECRET), "nothing brings it back");
}

// spec: CHAT-447
#[test]
fn chat_447_a_queue_that_cannot_be_read_is_never_written_over_and_a_damaged_one_is_set_aside() {
    let d = test_dir::TestDir::new("purge-queue-damaged");
    let dir = d.join("purge").join("id");
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("pending.json");
    // cannot be read (a folder where the file is): an error, nothing written
    std::fs::create_dir(&file).unwrap();
    assert!(queue_blocks(&dir, NOTE, TWO, &[value(SECRET)]).is_err() && done(&dir, &[], 1).is_err());
    assert!(pending_checked(&dir).is_err(), "an unreadable queue is not an empty one");
    assert!(file.is_dir());
    std::fs::remove_dir(&file).unwrap();
    // damaged: set aside with what it held, the queue starts new and holds the new purge
    std::fs::write(&file, b"{ \"redactions\": [ not json").unwrap();
    assert!(pending_checked(&dir).is_err() && damaged(&dir).is_empty(), "damaged is no empty queue either");
    queue_blocks(&dir, NOTE, TWO, &[value(SECRET)]).unwrap();
    assert_eq!(damaged(&dir).len(), 1);
    assert_eq!(pending_checked(&dir).unwrap(), vec![red()]);
    assert_eq!(std::fs::read(dir.join("pending.json.damaged-1")).unwrap(), b"{ \"redactions\": [ not json");
    assert_eq!(pending(&dir), vec![red()]);
}

// spec: OWN-016
#[test]
fn own_016_a_version_whose_line_cannot_be_read_is_left_as_it_is_and_said_and_is_no_reason_to_rewrite() {
    let env = Env::new("purge-blocks-unclear");
    let vault = env.folder("vault");
    let repo = history::locate(&env.git, &vault, &env.folder("data/history")).unwrap();
    history::ensure(&repo).unwrap();
    let snap = || history::snapshot(&repo, &env.opts("laptop"), &Request::new(Reason::Save, vec![PathBuf::from(NOTE)]), &TreeLock::default(), Duration::from_secs(5)).unwrap();
    let [_, v1, _] = versions();
    let foreign = v1.replace("check 1", "check 2");
    write(&vault, NOTE, &foreign);
    snap();
    // only that version holds it: nothing to rewrite, and it is not "clean"
    let out = run(&repo, &env.opts("laptop"), &TreeLock::default(), &[red()], &Consent::No).unwrap();
    assert_eq!(out, Outcome::Unclear(vec![(NOTE.to_string(), 1)]));
    assert!(all_objects(&repo).contains(SECRET), "it is left as it is");
    // a readable version next to it is cleaned, the other one is still said
    write(&vault, NOTE, &v1);
    snap();
    let Outcome::Purged { commits, unclear, .. } = run(&repo, &env.opts("laptop"), &TreeLock::default(), &[red()], &Consent::No).unwrap() else { panic!("purged") };
    assert_eq!((commits, unclear), (1, vec![(NOTE.to_string(), 1)]));
    let assess = assess(&repo, &[red()]).unwrap();
    assert_eq!((assess.commits, assess.unclear.len()), (0, 1), "what a device that adopts the rewrite checks agrees: the unclear version is no commit to clean");
}

// spec: OWN-016
#[test]
fn own_016_a_block_the_person_writes_after_the_answer_stays_in_the_current_note_and_in_the_newest_commit_while_the_purge_runs() {
    let env = Env::new("purge-blocks-after");
    let vault = env.folder("vault");
    let repo = history::locate(&env.git, &vault, &env.folder("data/history")).unwrap();
    history::ensure(&repo).unwrap();
    let snap = || history::snapshot(&repo, &env.opts("laptop"), &Request::new(Reason::Save, vec![PathBuf::from(NOTE)]), &TreeLock::default(), Duration::from_secs(5)).unwrap();
    let [v0, v1, _] = versions();
    // v0 plain, v1 with the person's block, then the answer Delete (the note without it), then a new block of the person's below the same message
    let answered = crate::chat::archive::owned::drop_blocks(&v1, TWO, &[SECRET.to_string()]).unwrap();
    let after = [msg(1, "hello", &[]), msg(2, "world", &["written after the answer"]), msg(3, "bye", &[NEIGHBOUR])];
    let newest = text(&after, "");
    for v in [&v0, &v1, &answered, &newest] {
        write(&vault, NOTE, v);
        snap();
    }
    let Outcome::Purged { .. } = run(&repo, &env.opts("laptop"), &TreeLock::default(), &[red()], &Consent::No).unwrap() else { panic!("purged") };
    let all = all_objects(&repo);
    assert!(!all.contains(SECRET), "the old version lost it");
    let vs = history::versions(&repo, Path::new(NOTE), 10).unwrap();
    let content = |i: usize| String::from_utf8(history::content_at(&repo, &vs[i].commit, Path::new(NOTE)).unwrap()).unwrap();
    assert_eq!(content(0), newest, "the newest commit is byte for byte what the person wrote after the answer");
    assert_eq!(read(&vault, NOTE), newest, "and so is the current note");
}

// spec: OWN-016
#[test]
fn own_016_the_version_with_the_block_that_a_remote_tip_still_holds_is_cut_after_consent_and_is_never_exempt() {
    // (at b9e9d0bcc every blob that a ref tip holds, the remote-tracking ones too, was exempt: this found nothing and said Clean, and the text stayed on the server for good)
    let env = Env::new("purge-blocks-remote-tip");
    let remote = env.bare();
    let a = env.vault("a", &remote);
    let [v0, v1, _] = versions();
    write(&a, NOTE, &v0);
    env.sync(&a);
    write(&a, NOTE, &v1);
    env.sync(&a);
    // the person answered Delete: the note without the block is committed here and not pushed
    let answered = crate::chat::archive::owned::drop_blocks(&v1, TWO, &[SECRET.to_string()]).unwrap();
    write(&a, NOTE, &answered);
    env.git(&a, &["add", "-A"]);
    env.git(&a, &["-c", "user.name=a", "-c", "user.email=a@x", "commit", "-q", "-m", "the answer"]);
    let repo = history::locate(&env.git, &a, &env.folder("data/history")).unwrap();
    let Outcome::NeedsConsent(ask) = run(&repo, &env.opts("laptop"), &TreeLock::default(), &[red()], &Consent::No).unwrap() else { panic!("the server's copy holds it: it asks") };
    assert!(ask.pushed && ask.commits >= 1, "{ask:?}");
    let Outcome::Purged { pushed, .. } = run(&repo, &env.opts("laptop"), &TreeLock::default(), &[red()], &Consent::Given { tip: ask.tip.unwrap() }).unwrap() else { panic!("purged") };
    assert!(pushed);
    gc(&env, &remote);
    assert!(!objects(&env, &remote).contains(SECRET) && !objects(&env, &a).contains(SECRET), "neither the server nor this device holds the block");
    assert_eq!(read(&a, NOTE), answered, "the note is as it was");
}

// spec: OWN-016
#[test]
fn own_016_a_change_that_is_not_captured_yet_does_not_keep_the_block_in_the_newest_commit() {
    // (at b9e9d0bcc HEAD itself held the block and was exempt: the outcome was Clean)
    let env = Env::new("purge-blocks-not-captured");
    let vault = env.folder("vault");
    let repo = history::locate(&env.git, &vault, &env.folder("data/history")).unwrap();
    history::ensure(&repo).unwrap();
    let snap = || history::snapshot(&repo, &env.opts("laptop"), &Request::new(Reason::Save, vec![PathBuf::from(NOTE)]), &TreeLock::default(), Duration::from_secs(5)).unwrap();
    let [v0, v1, _] = versions();
    for v in [&v0, &v1] {
        write(&vault, NOTE, v);
        snap();
    }
    let answered = crate::chat::archive::owned::drop_blocks(&v1, TWO, &[SECRET.to_string()]).unwrap();
    write(&vault, NOTE, &answered);
    let Outcome::Purged { .. } = run(&repo, &env.opts("laptop"), &TreeLock::default(), &[red()], &Consent::No).unwrap() else { panic!("purged") };
    assert!(!all_objects(&repo).contains(SECRET));
    assert_eq!(read(&vault, NOTE), answered, "the file on disk is not touched");
}

// spec: OWN-016
#[test]
fn own_016_a_second_device_keeps_a_block_of_its_own_below_the_same_message_and_loses_the_deleted_one_and_nothing_loops() {
    let env = Env::new("purge-blocks-second-device");
    let remote = env.bare();
    let (a, b) = (env.vault("a", &remote), env.vault("b", &remote));
    let [v0, v1, _] = versions();
    write(&a, NOTE, &v0);
    env.sync(&a);
    write(&a, NOTE, &v1);
    env.sync(&a);
    env.sync(&b);
    // b writes a block of its own below the same message (not synced yet)
    let own = "b wrote this after";
    let with_own = v1.replacen(&format!("{SECRET}\n{}", crate::own::blocks::CLOSE), &format!("{SECRET}\n{}\n\n{}\n{own}\n{}", crate::own::blocks::CLOSE, crate::own::blocks::OPEN, crate::own::blocks::CLOSE), 1);
    write(&b, NOTE, &with_own);
    // a answers Delete and purges with consent
    let answered = crate::chat::archive::owned::drop_blocks(&v1, TWO, &[SECRET.to_string()]).unwrap();
    write(&a, NOTE, &answered);
    env.sync(&a);
    let repo = history::locate(&env.git, &a, &env.folder("data/history")).unwrap();
    let Outcome::NeedsConsent(ask) = run(&repo, &env.opts("laptop"), &TreeLock::default(), &[red()], &Consent::No).unwrap() else { panic!("asks") };
    let Outcome::Purged { .. } = run(&repo, &env.opts("laptop"), &TreeLock::default(), &[red()], &Consent::Given { tip: ask.tip.unwrap() }).unwrap() else { panic!("purged") };
    // b takes the rewrite in: its own block is not lost, the deleted one is gone from its history, and a second sync changes nothing
    env.sync(&b);
    let objects_b = String::from_utf8_lossy(&env.git.run(&b, &[std::ffi::OsStr::new("cat-file"), std::ffi::OsStr::new("--batch-all-objects"), std::ffi::OsStr::new("--batch")]).unwrap().stdout).into_owned();
    assert!(!objects_b.contains(SECRET), "the deleted block is gone from b's objects");
    assert!(read(&b, NOTE).contains(own), "b's own block is still in its note");
    let head = env.git(&b, &["rev-parse", "HEAD"]);
    env.sync(&b);
    env.sync(&a);
    env.sync(&b);
    assert!(read(&b, NOTE).contains(own) && !objects_b.contains(SECRET));
    assert_eq!(env.git(&b, &["rev-parse", "HEAD"]).lines().count(), head.lines().count());
}
