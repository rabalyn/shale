//! The history half of OWN-016 (#1396): when the person answered Delete to the question about their text below a deleted message, the blocks and the value of the message are
//! taken out of every earlier version of its note, by the same purge as the message itself (`Redaction::blocks_of`), against real `git` and local bare repositories.

use super::purge_sync_tests::{gc, objects};
use crate::chat::archive::render::Msg;
use crate::chat::archive::transcript::{self, Doc};
use crate::git::history::{self, Reason, Request};
use crate::git::purge::*;
use crate::git::tests::{read, write, Env};
use crate::git::TreeLock;
use crate::own::canon::value;
use crate::own::line::Entry;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub(super) const NOTE: &str = "addons/Chat/ada-x/Dev/2026/11/Dev 2026-11-27.md";
pub(super) const SECRET: &str = "secret below two";
const NEIGHBOUR: &str = "neighbour below three";
const MINE: &str = "mine, above every message";
pub(super) const TWO: &str = "m-0000000000000002";
/// An answer that is later than every commit of a test: all the history is "older than the answer".
pub(super) const ANSWERED: i64 = 4_000_000_000;

pub(super) fn msg(id: u64, body: &str, blocks: &[&str]) -> Msg {
    Msg { anchor: format!("m-{id:016x}"), stamp: "09:00".into(), sec: 0, name: "ada".into(), user: "@ada:x".into(), body: body.into(), blocks: blocks.iter().map(|b| b.to_string()).collect() }
}

/// A note of the archive as it is written: messages with their blocks, and the line with the value of each.
pub(super) fn text(msgs: &[Msg], above: &str) -> String {
    let line = msgs.iter().map(|m| Entry::new(m.anchor.clone(), value(&crate::chat::archive::owned::hashed(m)))).collect();
    transcript::render(&Doc { pre: format!("---\ntype: chat-archive\ndate: 2026-11-27\n---\n\n# Room{above}"), msgs: msgs.to_vec(), own: vec![], nav: None, line, foreign: None }, false)
}

fn versions() -> [String; 3] {
    let plain = [msg(1, "hello", &[]), msg(2, "world", &[]), msg(3, "bye", &[])];
    let blocks = [msg(1, "hello", &[]), msg(2, "world", &[SECRET]), msg(3, "bye", &[NEIGHBOUR])];
    let later = [msg(1, "hello", &[]), msg(2, "world", &[SECRET]), msg(3, "bye", &[NEIGHBOUR]), msg(4, "and later", &[])];
    let above = format!("\n\n{}\n{MINE}\n{}", crate::own::blocks::OPEN, crate::own::blocks::CLOSE);
    [text(&plain, &above), text(&blocks, &above), text(&later, &above)]
}

pub(super) fn red() -> Redaction {
    Redaction { note: NOTE.into(), event_id: String::new(), also: vec![], files: vec![], blocks_of: Some(TWO.into()), blocks: vec![value(SECRET)], answered: ANSWERED, block_ids: vec![] }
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
    queue_blocks(&dir, NOTE, TWO, &[value(SECRET)], ANSWERED).unwrap();
    queue_blocks(&dir, NOTE, TWO, &[value(SECRET)], ANSWERED).unwrap();
    let reds = pending(&dir);
    assert_eq!(reds, vec![red()], "once");
    let Outcome::Purged { commits, .. } = run(&repo, &env.opts("laptop"), &TreeLock::default(), &reds, &Consent::No).unwrap() else { panic!("purged") };
    assert_eq!(commits, 2, "the two versions that hold the block; the first one is untouched");
    done(&dir, &reds, 1).unwrap();
    assert!(pending(&dir).is_empty());
    let all = all_objects(&repo);
    assert!(!all.contains(SECRET), "neither the text nor the block of the person is in any object");
    assert!(all.contains(NEIGHBOUR) && all.contains(MINE), "the block of another message and the person's block outside stay");
    let log_after = repo.run_for_test(&["log", "--format=%H"]);
    assert_eq!(log_after.lines().last().unwrap(), oldest, "the first version is the same commit");
    let vs = history::versions(&repo, Path::new(NOTE), 10).unwrap();
    let show = |i: usize| String::from_utf8(history::content_at(&repo, &vs[i].commit, Path::new(NOTE)).unwrap()).unwrap();
    assert_eq!(show(2), v0, "byte for byte");
    // (only the block purge ran: message 2 itself, "world", and its value stay in the first version, which was not touched; the value says nothing that the text beside it does not say.
    // The purge of the message takes both out: `own_016_the_purge_of_the_message_takes_the_text_and_the_value_out_of_every_version_the_first_included`)
    assert!(!show(0).contains(&format!("{TWO}=")) && !show(1).contains(&format!("{TWO}=")), "no version that was rewritten has the value of message 2 (the check line forgot it with the blocks)");
    // the expected text is made independently of the code under test: the version as `text()` renders it from the same messages without the block of the secret, with the
    // entry of message 2 taken out of the check line by plain string replacement (its value is the one of the message without the block); the neighbour's block and mine stay
    let above = format!("\n\n{}\n{MINE}\n{}", crate::own::blocks::OPEN, crate::own::blocks::CLOSE);
    let entry_of_two = format!(" {TWO}={}", value(&crate::chat::archive::owned::hashed(&msg(2, "world", &[]))));
    let expected = |msgs: &[Msg]| {
        let rendered = text(msgs, &above);
        assert!(rendered.contains(&entry_of_two), "the check line of the rendering holds the entry of message 2: {rendered}");
        rendered.replace(&entry_of_two, "")
    };
    let newest = [msg(1, "hello", &[]), msg(2, "world", &[]), msg(3, "bye", &[NEIGHBOUR]), msg(4, "and later", &[])];
    let middle = [msg(1, "hello", &[]), msg(2, "world", &[]), msg(3, "bye", &[NEIGHBOUR])];
    assert_eq!(show(0), expected(&newest), "the rest of the newest version is what it was");
    assert_eq!(show(1), expected(&middle), "the rest of the middle version is what it was");
}

/// The note of three messages, the second one the message of `event`, with the line of every message.
fn event_versions(event: &str) -> [String; 2] {
    let id = |n: u64| if n == 2 { crate::chat::archive::render::anchor(event) } else { format!("m-{n:016x}") };
    let m = |n: u64, body: &str, blocks: &[&str]| Msg { anchor: id(n), ..msg(n, body, blocks) };
    let plain = [m(1, "hello", &[]), m(2, "world", &[]), m(3, "bye", &[])];
    let blocks = [m(1, "hello", &[]), m(2, "world", &[SECRET]), m(3, "bye", &[NEIGHBOUR])];
    [text(&plain, ""), text(&blocks, "")]
}

// spec: OWN-016
#[test]
fn own_016_the_purge_of_the_message_takes_the_text_and_the_value_out_of_every_version_the_first_included() {
    let env = Env::new("purge-blocks-event");
    let vault = env.folder("vault");
    let repo = history::locate(&env.git, &vault, &env.folder("data/history")).unwrap();
    history::ensure(&repo).unwrap();
    let snap = || history::snapshot(&repo, &env.opts("laptop"), &Request::new(Reason::Save, vec![PathBuf::from(NOTE)]), &TreeLock::default(), Duration::from_secs(5)).unwrap();
    let event = "$two:x";
    let anchor = crate::chat::archive::render::anchor(event);
    let [v0, v1] = event_versions(event);
    for v in [&v0, &v1] {
        write(&vault, NOTE, v);
        snap();
    }
    assert!(all_objects(&repo).contains(&format!("{anchor}=")) && all_objects(&repo).contains("world"));
    // the message was deleted and the person answered Delete: the note has the tombstone and no block now, and the purge names the event and the block
    let gone = crate::chat::archive::follow::redact_text(&v1, event).expect("the message is taken out of the note");
    let gone = crate::chat::archive::owned::drop_blocks(&gone, &anchor, &[value(SECRET)]).unwrap_or(gone);
    write(&vault, NOTE, &gone);
    snap();
    let reds = [Redaction { note: NOTE.into(), event_id: event.into(), also: vec![], files: vec![], blocks_of: Some(anchor.clone()), blocks: vec![value(SECRET)], answered: ANSWERED, block_ids: vec![] }];
    run(&repo, &env.opts("laptop"), &TreeLock::default(), &reds, &Consent::No).unwrap();
    let all = all_objects(&repo);
    // (the line that makes it fail: leave `crate::own::line::forget` out of `follow::redact_text`, or the first version out of the purge)
    assert!(!all.contains(SECRET) && !all.contains(&format!("{anchor}=")) && !all.contains("world"), "no version holds the text, the block or the value of the message, the first one included");
    assert!(all.contains("hello") && all.contains("bye") && all.contains(NEIGHBOUR), "the other messages stay");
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
    assert!(queue_blocks(&dir, NOTE, TWO, &[value(SECRET)], ANSWERED).is_err() && done(&dir, &[], 1).is_err());
    assert!(pending_checked(&dir).is_err(), "an unreadable queue is not an empty one");
    assert!(file.is_dir());
    std::fs::remove_dir(&file).unwrap();
    // damaged: set aside with what it held, the queue starts new and holds the new purge
    std::fs::write(&file, b"{ \"redactions\": [ not json").unwrap();
    assert!(pending_checked(&dir).is_err() && damaged(&dir).is_empty(), "damaged is no empty queue either");
    queue_blocks(&dir, NOTE, TWO, &[value(SECRET)], ANSWERED).unwrap();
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
    // (it is a remain of the lasting report as well: the deletion leaves the queue with it, CHAT-571)
    let unclear = Remain { note: NOTE.to_string(), versions: 1, reason: crate::git::purge::Reason::Unclear };
    assert_eq!(out, Outcome::Left { paths: vec![], remains: vec![unclear.clone()], rest: Box::new(Outcome::Unclear(vec![(NOTE.to_string(), 1)])) });
    assert!(all_objects(&repo).contains(SECRET), "it is left as it is");
    // a readable version next to it is cleaned, the other one is still said
    write(&vault, NOTE, &v1);
    snap();
    let Outcome::Left { remains, rest, .. } = run(&repo, &env.opts("laptop"), &TreeLock::default(), &[red()], &Consent::No).unwrap() else { panic!("left") };
    let Outcome::Purged { commits, unclear: said, .. } = *rest else { panic!("purged") };
    assert_eq!((commits, said, remains), (1, vec![(NOTE.to_string(), 1)], vec![unclear]));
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

pub(super) const DRAFT: &str = "an older draft of it";
const NEW: &str = "N written after the answer";
const COPY_ONLY: &str = "only a copy on device b holds this";

fn objects_of(env: &Env, dir: &Path) -> String {
    String::from_utf8_lossy(&env.git.run(dir, &[std::ffi::OsStr::new("cat-file"), std::ffi::OsStr::new("--batch-all-objects"), std::ffi::OsStr::new("--batch")]).unwrap().stdout).into_owned()
}

pub(super) fn with_blocks(blocks: &[&str]) -> String {
    text(&[msg(1, "hello", &[]), msg(2, "world", blocks), msg(3, "bye", &[NEIGHBOUR])], "")
}

/// Device a: the draft, the deleted block, the answer and then a block N below the same message; the purge with consent. Returns the note as a leaves it.
fn a_answers_and_purges(env: &Env, remote: &Path, a: &Path, between: impl FnOnce()) -> String {
    write(a, NOTE, &with_blocks(&[DRAFT]));
    env.sync(a);
    write(a, NOTE, &with_blocks(&[SECRET]));
    env.sync(a);
    between();
    let after = with_blocks(&[NEW]);
    write(a, NOTE, &after);
    env.sync(a);
    let repo = history::locate(&env.git, a, &env.folder("data/history-a")).unwrap();
    let reds = [Redaction { blocks: vec![value(SECRET)], ..red() }];
    let Outcome::NeedsConsent(ask) = run(&repo, &env.opts("laptop"), &TreeLock::default(), &reds, &Consent::No).unwrap() else { panic!("asks") };
    let Outcome::Purged { pushed, .. } = run(&repo, &env.opts("laptop"), &TreeLock::default(), &reds, &Consent::Given { tip: ask.tip.unwrap() }).unwrap() else { panic!("purged") };
    assert!(pushed);
    gc(env, remote);
    let all = objects_of(env, remote);
    assert!(!all.contains(SECRET) && !all.contains(DRAFT), "neither the deleted block nor its older draft is on the server");
    assert!(all.contains(NEW), "the block written after the answer is");
    after
}

// spec: OWN-016
#[test]
fn own_016_a_block_written_after_the_answer_stays_in_both_histories_and_the_older_draft_goes_on_a_clean_second_device_and_nothing_moves_after_that() {
    // (at 2d5212268 the second device's note did not hold N: its `keep` lacked it, the rewrite of device a was "bad", and the normal merge brought the secret back)
    let env = Env::new("purge-blocks-list-clean");
    let remote = env.bare();
    let (a, b) = (env.vault("a", &remote), env.vault("b", &remote));
    let after = a_answers_and_purges(&env, &remote, &a, || {
        env.sync(&b);
    });
    env.sync(&b);
    let all_b = objects_of(&env, &b);
    assert!(!all_b.contains(SECRET) && !all_b.contains(DRAFT), "b's objects are clean");
    assert!(all_b.contains(NEW) && read(&b, NOTE) == after, "N is in b's note and in its history");
    let heads = |d: &Path| env.git(d, &["rev-parse", "HEAD"]);
    // b takes the rewritten history in with a commit of its own first ("before taking in the rewritten history", SYNC-128), so a and b are the same one round later: they sync until
    // they are, within a bound, and then nothing moves any more
    for _ in 0..3 {
        if heads(&a) == heads(&b) {
            break;
        }
        env.sync(&a);
        env.sync(&b);
    }
    assert_eq!(heads(&a), heads(&b), "both devices end at the same commit within three rounds");
    let before = (heads(&a), heads(&b));
    for _ in 0..2 {
        env.sync(&a);
        env.sync(&b);
    }
    assert_eq!((heads(&a), heads(&b)), before, "two more syncs on each side move no HEAD");
    assert!(read(&a, NOTE).contains(NEW) && read(&b, NOTE).contains(NEW));
}

// spec: OWN-016
#[test]
fn own_016_a_second_device_with_unsynced_commits_takes_the_rewrite_in_keeps_its_work_and_the_block_after_the_answer() {
    let env = Env::new("purge-blocks-list-unsynced");
    let remote = env.bare();
    let (a, b) = (env.vault("a", &remote), env.vault("b", &remote));
    let after = a_answers_and_purges(&env, &remote, &a, || {
        env.sync(&b);
        // b's own commit that is not synced
        write(&b, "Own.md", "b's own note\n");
        env.git(&b, &["add", "-A"]);
        env.git(&b, &["-c", "user.name=b", "-c", "user.email=b@x", "commit", "-q", "-m", "b's own commit"]);
    });
    env.sync(&b);
    let all_b = objects_of(&env, &b);
    assert!(!all_b.contains(SECRET) && !all_b.contains(DRAFT), "b's objects are clean");
    assert!(all_b.contains(NEW) && read(&b, NOTE) == after && read(&b, "Own.md") == "b's own note\n");
    let heads = |d: &Path| env.git(d, &["rev-parse", "HEAD"]);
    env.sync(&a);
    env.sync(&b);
    let before = (heads(&a), heads(&b));
    for _ in 0..2 {
        env.sync(&a);
        env.sync(&b);
    }
    assert_eq!((heads(&a), heads(&b)), before, "two more syncs on each side move no HEAD");
    assert!(objects_of(&env, &a).contains(NEW) && !objects_of(&env, &a).contains(SECRET));
}

// spec: OWN-016
#[test]
fn own_016_a_block_that_only_a_copy_on_the_second_device_holds_survives_the_adoption_byte_for_byte() {
    // (at 2d5212268 `scrub_tree` cut it from the copy with the `keep` of the main note, and nothing had another copy)
    let env = Env::new("purge-blocks-copy-only");
    let remote = env.bare();
    let (a, b) = (env.vault("a", &remote), env.vault("b", &remote));
    let copy = "addons/Chat/ada-x/Dev/2026/11/Dev 2026-11-27 (conflict 2026-12-01 1015).md";
    let mine = with_blocks(&[COPY_ONLY]);
    a_answers_and_purges(&env, &remote, &a, || {
        env.sync(&b);
        write(&b, copy, &mine);
    });
    env.sync(&b);
    assert_eq!(read(&b, copy), mine, "the copy is as it was, byte for byte");
    assert!(!objects_of(&env, &b).contains(SECRET));
}

// spec: OWN-016
#[test]
fn own_016_a_note_that_cannot_be_read_stops_the_purge_and_changes_nothing() {
    let env = Env::new("purge-blocks-unreadable");
    let vault = env.folder("vault");
    let repo = history::locate(&env.git, &vault, &env.folder("data/history")).unwrap();
    history::ensure(&repo).unwrap();
    let [_, v1, _] = versions();
    write(&vault, NOTE, &v1);
    history::snapshot(&repo, &env.opts("laptop"), &Request::new(Reason::Save, vec![PathBuf::from(NOTE)]), &TreeLock::default(), Duration::from_secs(5)).unwrap();
    let before = repo.run_for_test(&["log", "--format=%H"]);
    // a folder where the note is: it cannot be read, so the list of what goes cannot be made
    fs::remove_file(vault.join(NOTE)).unwrap();
    fs::create_dir(vault.join(NOTE)).unwrap();
    let out = run(&repo, &env.opts("laptop"), &TreeLock::default(), &[red()], &Consent::No);
    assert!(out.is_err(), "{out:?}");
    assert_eq!(repo.run_for_test(&["log", "--format=%H"]), before, "nothing was rewritten");
    assert!(all_objects(&repo).contains(SECRET));
}

// spec: OWN-016
#[test]
fn own_016_a_second_answer_for_the_same_message_joins_the_queued_one_and_an_answer_that_comes_while_the_purge_runs_stays_queued() {
    let d = test_dir::TestDir::new("purge-blocks-second-answer");
    let dir = d.join("purge").join("id");
    let (first, second) = (value("first text"), value("second text"));
    queue_blocks(&dir, NOTE, TWO, std::slice::from_ref(&first), 100).unwrap();
    let started_with = pending(&dir);
    // the person answers again while the run goes: the values join the entry, the earliest time stays
    queue_blocks(&dir, NOTE, TWO, std::slice::from_ref(&second), 50).unwrap();
    queue_blocks(&dir, NOTE, TWO, std::slice::from_ref(&second), 200).unwrap();
    let queued = pending(&dir);
    assert_eq!(queued.len(), 1);
    assert_eq!((queued[0].blocks.clone(), queued[0].answered), (vec![first.clone(), second.clone()], 50));
    // the run ends with the list it started with: the entry has a value that was not in it, so it stays
    done(&dir, &started_with, 1).unwrap();
    assert_eq!(pending(&dir).len(), 1, "the second answer is not forgotten");
    done(&dir, &queued, 2).unwrap();
    assert!(pending(&dir).is_empty());
}

// spec: OWN-016
#[test]
fn own_016_both_deleted_texts_are_gone_when_two_answers_were_queued_before_the_purge() {
    let env = Env::new("purge-blocks-two-answers");
    let vault = env.folder("vault");
    let repo = history::locate(&env.git, &vault, &env.folder("data/history")).unwrap();
    history::ensure(&repo).unwrap();
    let snap = || history::snapshot(&repo, &env.opts("laptop"), &Request::new(Reason::Save, vec![PathBuf::from(NOTE)]), &TreeLock::default(), Duration::from_secs(5)).unwrap();
    const SECOND: &str = "a second remark that was deleted";
    for blocks in [&[][..], &[SECRET][..], &[SECRET, SECOND][..]] {
        write(&vault, NOTE, &with_blocks(blocks));
        snap();
    }
    write(&vault, NOTE, &with_blocks(&[]));
    let dir = env.folder("data/purge/id");
    queue_blocks(&dir, NOTE, TWO, &[value(SECRET)], ANSWERED).unwrap();
    queue_blocks(&dir, NOTE, TWO, &[value(SECOND)], ANSWERED).unwrap();
    let reds = pending(&dir);
    assert_eq!(reds.len(), 1);
    let Outcome::Purged { .. } = run(&repo, &env.opts("laptop"), &TreeLock::default(), &reds, &Consent::No).unwrap() else { panic!("purged") };
    let all = all_objects(&repo);
    assert!(!all.contains(SECRET) && !all.contains(SECOND), "both texts are gone");
}

// spec: OWN-016
#[test]
fn own_016_when_only_a_draft_is_pushed_the_consent_is_asked_once_and_one_yes_is_enough() {
    // (at 9615a675a the consent was worked out from the list as queued: the answer's own values were in no commit, 0 commits, no tip, and the person was asked after every yes)
    let env = Env::new("purge-blocks-only-a-draft");
    let remote = env.bare();
    let a = env.vault("a", &remote);
    write(&a, NOTE, &with_blocks(&[DRAFT]));
    env.sync(&a);
    write(&a, NOTE, &with_blocks(&[]));
    env.sync(&a);
    let repo = history::locate(&env.git, &a, &env.folder("data/history")).unwrap();
    // the deleted text was never captured by any commit: its value is in no version
    let reds = [Redaction { blocks: vec![value("the text that was deleted before anything captured it")], ..red() }];
    let found = assess(&repo, &reds).unwrap();
    assert!(found.commits >= 1 && found.pushed && found.tip.is_some(), "{found:?}");
    let Outcome::Purged { pushed, .. } = run(&repo, &env.opts("laptop"), &TreeLock::default(), &reds, &Consent::Given { tip: found.tip.unwrap() }).unwrap() else { panic!("one yes is enough") };
    assert!(pushed);
}

// spec: OWN-016
#[test]
fn own_016_a_remark_written_after_the_answer_and_edited_since_stays_in_the_history_on_both_devices_and_in_a_copy_while_the_older_draft_goes() {
    // (at 9615a675a every value of any version that was not on disk now was a draft: the remark N was cut from the history, and from a copy on another device)
    const N: &str = "the remark N, written after the answer";
    const N2: &str = "the remark N, edited afterwards";
    let wait = || std::thread::sleep(Duration::from_millis(1100));
    let env = Env::new("purge-blocks-n-then-n2");
    let remote = env.bare();
    let (a, b) = (env.vault("a", &remote), env.vault("b", &remote));
    write(&a, NOTE, &with_blocks(&[DRAFT]));
    env.sync(&a);
    write(&a, NOTE, &with_blocks(&[SECRET]));
    env.sync(&a);
    env.sync(&b);
    wait();
    // the answer: the deleted block, and the time
    let answered = crate::time::now();
    wait();
    write(&a, NOTE, &with_blocks(&[N]));
    env.sync(&a);
    write(&a, NOTE, &with_blocks(&[N2]));
    env.sync(&a);
    // a copy on b still holds N
    let copy = "addons/Chat/ada-x/Dev/2026/11/Dev 2026-11-27 (conflict 2026-12-01 1015).md";
    let mine = with_blocks(&[N]);
    write(&b, copy, &mine);
    let repo = history::locate(&env.git, &a, &env.folder("data/history-a")).unwrap();
    let reds = [Redaction { blocks: vec![value(SECRET)], answered, ..red() }];
    let Outcome::NeedsConsent(ask) = run(&repo, &env.opts("laptop"), &TreeLock::default(), &reds, &Consent::No).unwrap() else { panic!("asks") };
    let Outcome::Purged { .. } = run(&repo, &env.opts("laptop"), &TreeLock::default(), &reds, &Consent::Given { tip: ask.tip.unwrap() }).unwrap() else { panic!("purged") };
    gc(&env, &remote);
    env.sync(&b);
    for (who, objects) in [("the server", objects_of(&env, &remote)), ("a", objects_of(&env, &a)), ("b", objects_of(&env, &b))] {
        assert!(!objects.contains(SECRET) && !objects.contains(DRAFT), "{who}: the deleted block and its older draft are gone");
        assert!(objects.contains(N), "{who}: the remark N is still in the history");
    }
    assert_eq!(read(&b, copy), mine, "the copy on b is as it was");
}
