//! The one-time new search of the history for chat messages that were deleted earlier (#1483, CHAT-576), against real `git`: the search finds a message by what the notes on the disk
//! hold (never by the marker of the remote), writes nothing, asks about a set, and a yes cleans exactly that set; a set that is another one changes nothing. One vault with its own
//! `.git` and no remote (`Lab`), and two devices over a bare remote for the synced history.

use super::purge_names_tests::{anchor, head, join, later_note, note, path, secret_note, Lab, DIR, EVENT, SECRET};
use super::purge_sync_tests::{a_repo, devices, objects, NOTE as SYNCED_NOTE, PIC};
use crate::busy::Cancel;
use crate::git::history;
use crate::git::purge::earlier::{Asking, Expect, Found};
use crate::git::purge::*;
use crate::git::tests::{read, write};
use crate::git::TreeLock;
use crate::own::canon::value;
use crate::own::line::{attach, Entry};
use std::cell::{Cell, RefCell};
use std::ffi::OsString;
use std::fs;
use std::rc::Rc;

/// The block of a deleted message, as Shale writes it.
const DELETED: &str = "*Message deleted*";

fn now_name() -> Vec<u8> {
    join(DIR, b"Dev 2026-11-27.md")
}

/// The note as it is when nothing in the queue names the deletion (the mark came from a sync or another program): the block of `EVENT` is "Message deleted", and no entry of a check line vouches
/// for it.
fn gone() -> String {
    note(DELETED)
}

/// Run git in `repo`; panics on failure.
fn g(repo: &history::Repo, args: &[&str]) -> String {
    let a: Vec<OsString> = args.iter().map(OsString::from).collect();
    repo.ok(&a).unwrap_or_else(|e| panic!("git {args:?}: {e}")).text()
}

fn commit_all(repo: &history::Repo, msg: &str) {
    g(repo, &["add", "-A"]);
    g(repo, &["-c", "user.name=a", "-c", "user.email=a@x", "-c", "commit.gpgsign=false", "commit", "-q", "--no-verify", "-m", msg]);
}

/// Three versions of the note (nothing, the secret, the secret and a later message), and the note as the disk holds it now: deleted, not committed.
fn history3(lab: &Lab) {
    let name = now_name();
    lab.put(&name, head());
    lab.commit("one");
    lab.put(&name, &secret_note());
    lab.commit("two");
    lab.put(&name, &later_note());
    lab.commit("three");
    lab.put(&name, &gone());
}

/// A new version with the text, committed; the disk keeps the deleted note.
fn commit_version(lab: &Lab, text: &str) {
    lab.put(&now_name(), text);
    lab.commit("a version");
    lab.put(&now_name(), &gone());
}

fn cands(lab: &Lab) -> earlier::Candidates {
    earlier_disk::on_disk(&lab.vault, &Cancel::default()).unwrap()
}

/// The search: no question, nothing written.
fn look(lab: &Lab) -> Found {
    earlier::look(&lab.repo, &cands(lab), &Cancel::default()).unwrap()
}

/// The yes to a question about `found`, for a history that no remote has.
fn yes(lab: &Lab, found: &Found) -> Asking {
    ask(lab, found, &Consent::No)
}

fn ask(lab: &Lab, found: &Found, consent: &Consent) -> Asking {
    let vault = lab.vault.clone();
    let fresh = move || -> Result<_, String> { Ok(earlier_disk::on_disk(&vault, &Cancel::default())?.pairs()) };
    let expect = Expect { asked: found.asked.clone(), fresh: &fresh };
    run_asked(&lab.repo, &lab.env.opts("laptop"), &TreeLock::default(), &cands(lab).redactions(), consent, &Cancel::default(), &expect).unwrap()
}

fn ran(a: Asking) -> Outcome {
    match a {
        Asking::Ran(out) => out,
        Asking::Different => panic!("the set was another one"),
    }
}

/// Everything a search must not touch: the refs, the list of every object, the index, the note on the disk and the queue.
fn state(lab: &Lab, queue: &std::path::Path) -> (String, String, Vec<u8>, Vec<u8>, Vec<Redaction>) {
    let objects = lab.git_bytes(&["cat-file".into(), "--batch-all-objects".into(), "--batch-check".into()]).unwrap();
    (lab.refs(), String::from_utf8(objects).unwrap(), fs::read(lab.vault.join(".git").join("index")).unwrap(), fs::read(lab.vault.join(path(&now_name()))).unwrap(), pending_checked(queue).unwrap())
}

fn shown(name: &[u8]) -> String {
    String::from_utf8(name.to_vec()).unwrap()
}

// spec: CHAT-576
#[test]
fn chat_576_a_message_deleted_earlier_whose_text_is_in_an_older_version_under_another_name_is_found_asked_and_cleaned_after_the_yes() {
    let lab = Lab::new("pe-found");
    let (old, name) = (join(DIR, b"Old Dev.md"), now_name());
    lab.put(&old, &secret_note());
    lab.commit("one");
    fs::remove_file(lab.vault.join(path(&old))).unwrap();
    lab.put(&name, &secret_note());
    lab.commit("two");
    lab.put(&name, &later_note());
    lab.commit("three");
    lab.put(&name, &gone());
    lab.commit("four");
    assert!(lab.all().contains("hunter2"));
    let found = look(&lab);
    // the break: in `reach::deleted` (or `earlier_disk::on_disk`) leave out the notes whose block has no entry (nothing is found), or in `search::Run::applies` leave out the branch of the identity (the note under its old name is not found)
    assert!(found.something(), "{found:?}");
    assert_eq!(found.messages, vec![(shown(&name), "2026-11-27 09:13".to_string())], "the note as a person reads it, and the time of the message, no text");
    assert_eq!((found.notes, found.commits, found.versions), (1, 3, 3), "three versions in three commits, one of them under the old name: {found:?}");
    assert!(found.remains.is_empty() && found.typed == 0, "{found:?}");
    assert!(lab.all().contains("hunter2"), "the search changed nothing");
    let out = ran(yes(&lab, &found));
    assert!(matches!(out, Outcome::Purged { pushed: false, .. }), "{out:?}");
    assert!(!lab.all().contains("hunter2"), "no object holds the text");
    let commits = lab.commits();
    assert_eq!(commits.len(), 4, "every version stays");
    for (c, at) in commits.iter().zip([&old, &name, &name, &name]) {
        let text = lab.content(&lab.blob_at(c, at).unwrap_or_else(|| panic!("{} is in {c}", shown(at))));
        assert!(!text.contains("hunter2") && text.contains("hello"), "{text}");
    }
    assert!(lab.content(&lab.blob_at(&commits[0], &old).unwrap()).contains(DELETED), "under the name it had then");
    // nothing more to do
    let again = look(&lab);
    assert!(!again.something(), "{again:?}");
}

// spec: CHAT-576
#[test]
fn chat_576_the_search_and_the_question_write_nothing_no_queue_no_object_no_ref_no_note_changed() {
    let lab = Lab::new("pe-nothing-written");
    history3(&lab);
    let queue = store_dir(&lab.vault).unwrap();
    let before = state(&lab, &queue);
    // the break: call `scan_with` with its store on in `earlier::look` (the cleaned texts are written as objects), or queue the deletions
    let (one, two) = (look(&lab), look(&lab));
    assert!(one.something());
    assert_eq!(one, two, "the same disk and the same history make the same set");
    assert_eq!(state(&lab, &queue), before, "refs, objects, index, the note and the queue are as they were");
    assert!(!lab.refs().contains("refs/shale"), "no temporary ref");
    assert!(!queue.join("pending.json").exists() && !queue.join("earlier.json").exists(), "no queue entry, and the state is the caller's");
}

// spec: CHAT-576
#[test]
fn chat_576_a_message_whose_entry_is_still_in_a_readable_check_line_was_typed_and_is_left_out_and_counted_and_a_missing_line_cannot_tell() {
    let lab = Lab::new("pe-typed");
    let (name, typed_event) = (now_name(), "$typed:x");
    let both = |a: &str, b: &str| format!("{}\n*09:13*\n\n{a} ^{}\n\n*09:14*\n\n{b} ^{}\n", head(), anchor(EVENT), anchor(typed_event));
    let entry = |event: &str| Entry { id: anchor(event), value: value(event) };
    lab.put(&name, head());
    lab.commit("one");
    lab.put(&name, &attach(&both(SECRET, "typed words"), &[entry(EVENT), entry(typed_event)]));
    lab.commit("two");
    // Shale's deletion takes the entry of the message out of the line; the entry of the other is still there: a person typed "Message deleted"
    lab.put(&name, &attach(&both(DELETED, DELETED), &[entry(typed_event)]));
    let c = cands(&lab);
    // the break: in `reach::deleted` count a message whose entry is in the line as deleted (or leave out the check of the entry)
    assert_eq!((c.marks(), c.typed), (1, 1), "{c:?}");
    let found = look(&lab);
    assert_eq!((found.messages.clone(), found.typed), (vec![(shown(&name), "2026-11-27 09:13".to_string())], 1));
    let out = ran(yes(&lab, &found));
    assert!(matches!(out, Outcome::Purged { .. }), "{out:?}");
    let text = lab.content(&lab.blob_at(&lab.commits()[1], &name).unwrap());
    assert!(!text.contains(SECRET) && text.contains("typed words") && text.contains(&format!("{}=", anchor(typed_event))), "the typed one and its entry keep their bytes: {text}");
    // the line is gone (a person took it away, another program, a damaged file): nothing can tell, so it is in the question
    lab.put(&name, &both(DELETED, DELETED));
    let c = cands(&lab);
    assert_eq!((c.marks(), c.typed), (2, 0), "{c:?}");
    let found = look(&lab);
    assert_eq!(found.messages, vec![(shown(&name), "2026-11-27 09:14".to_string())], "the text of the second is still in the older version");
    assert!(found.something());
}

// spec: CHAT-576
#[test]
fn chat_576_a_block_in_the_marker_of_the_remote_adds_nothing_to_the_set() {
    let lab = Lab::new("pe-marker");
    let name = now_name();
    let id = anchor("$live:x");
    let live = |text: &str| format!("{}\n*09:13*\n\n{text} ^{id}\n", head());
    lab.put(&name, &live("an old live text"));
    lab.commit("one");
    lab.put(&name, &live("a live text"));
    let marker = format!(r#"{{"rewrites":[{{"id":"abc","time":1,"redactions":[{{"note":"{}","block_ids":["{id}"]}}]}}]}}"#, shown(&name));
    lab.put(b".shale/rewrites.json", &marker);
    lab.commit("two");
    let refs = lab.refs();
    // the break: in `earlier_disk::on_disk` read `.shale/rewrites.json` (or in the app take the marker's `block_ids`): the live message would be searched for and cleaned
    let c = cands(&lab);
    assert_eq!(c.marks(), 0, "{c:?}");
    let found = look(&lab);
    assert!(!found.something() && found.messages.is_empty() && found.versions == 0, "{found:?}");
    assert_eq!(lab.refs(), refs);
    // a marker of a newer Shale: this Shale's own `Redaction` reads the field, and the struct of before reads the entry as one without an event id and without a block id
    #[derive(serde::Deserialize)]
    struct Before {
        note: String,
        event_id: String,
        #[serde(default)]
        blocks_of: Option<String>,
    }
    let entry = serde_json::to_string(&Redaction { note: "a.md".into(), block_ids: vec![id.clone()], ..Default::default() }).unwrap();
    let old: Before = serde_json::from_str(&entry).unwrap();
    assert_eq!((old.note.as_str(), old.event_id.as_str(), old.blocks_of), ("a.md", "", None), "an older Shale has nothing to look for in it");
    let kept: Redaction = serde_json::from_str(&entry.replace(&format!(",\"block_ids\":[\"{id}\"]"), "")).unwrap_or_default();
    assert!(kept.block_ids.is_empty(), "an entry without the field is one without ids");
    let new: Redaction = serde_json::from_str(&entry).unwrap();
    assert_eq!(new.block_ids, vec![id]);
}

// spec: CHAT-576
#[test]
fn chat_576_a_note_of_another_room_with_the_same_id_and_a_note_of_a_person_that_mentions_it_keep_every_byte_in_every_version() {
    let lab = Lab::new("pe-others");
    let (name, other, mine) = (now_name(), b"Chat/other-room.md".to_vec(), b"Mine.md".to_vec());
    let other_text = note("other room words").replace("room-id: \"!r:x\"", "room-id: \"!other:x\"");
    let mine_text = format!("my words, see [[Dev 2026-11-27#^{id}]] and Dev#^{id} too\n", id = anchor(EVENT));
    lab.put(&name, head());
    lab.put(&other, &other_text);
    lab.put(&mine, &mine_text);
    lab.commit("one");
    lab.put(&name, &secret_note());
    lab.commit("two");
    lab.put(&name, &later_note());
    lab.put(&mine, &format!("{mine_text}and one more line\n"));
    lab.commit("three");
    lab.put(&name, &gone());
    let of = |lab: &Lab| -> Vec<(Option<String>, Option<String>)> { lab.commits().iter().map(|c| (lab.blob_at(c, &other).map(|b| lab.content(&b)), lab.blob_at(c, &mine).map(|b| lab.content(&b)))).collect() };
    let before = of(&lab);
    let found = look(&lab);
    assert!(found.something());
    let other_remain = Remain { note: shown(&other), versions: 1, reason: Reason::OtherIdentity };
    assert!(found.remains.contains(&other_remain), "counted, not changed: {:?}", found.remains);
    assert!(!found.remains.iter().any(|r| r.note == "Mine.md"), "a link and a mention are no copy: {:?}", found.remains);
    let out = ran(yes(&lab, &found));
    // the break: in `search::Run::applies` take a note of another identity for the same note, or in `reach::forget` change a text that is no chat note
    let Outcome::Left { remains, rest, .. } = out else { panic!("left: {out:?}") };
    assert!(matches!(*rest, Outcome::Purged { .. }) && remains.contains(&other_remain), "{remains:?}");
    assert!(!lab.all().contains("hunter2"));
    assert_eq!(of(&lab), before, "byte for byte the same in every version");
}

// spec: CHAT-576
#[test]
fn chat_576_between_the_question_and_the_yes_a_new_version_another_deleted_message_and_a_version_taken_away_ask_again_and_change_nothing_and_an_unrelated_commit_or_an_autosave_does_not() {
    let id2 = anchor("$second:x");
    let two_messages = |first: &str, second: &str| format!("{}\n*09:13*\n\n{first} ^{}\n\n*09:15*\n\n{second} ^{id2}\n", head(), anchor(EVENT));
    // (a) a new version with the text
    let lab = Lab::new("pe-again-version");
    history3(&lab);
    let found = look(&lab);
    commit_version(&lab, &format!("{}\n*09:30*\n\nand again\n", secret_note().trim_end()));
    let (refs, all) = (lab.refs(), lab.all());
    // the break: in `purge::decide` leave out `e.agrees(&a.digest)` and in `local::prepare` the check after `make`: the new version is rewritten without a question
    assert!(matches!(yes(&lab, &found), Asking::Different), "a new version holds the text");
    assert_eq!((lab.refs(), lab.all()), (refs, all), "nothing changed, no temporary ref");
    let again = look(&lab);
    assert_ne!(again.asked, found.asked);
    assert!(matches!(ran(yes(&lab, &again)), Outcome::Purged { .. }), "and the new question is answered by the new set");
    assert!(!lab.all().contains("hunter2"));
    // (b) another deleted message: its text is in the history, and it was live on the disk when the question was shown
    let lab = Lab::new("pe-again-message");
    let name = now_name();
    lab.put(&name, head());
    lab.commit("one");
    lab.put(&name, &two_messages(SECRET, "second secret"));
    lab.commit("two");
    lab.put(&name, &two_messages(DELETED, "second secret"));
    let found = look(&lab);
    assert_eq!(found.messages.len(), 1);
    lab.put(&name, &two_messages(DELETED, DELETED));
    let (refs, all) = (lab.refs(), lab.all());
    assert!(matches!(yes(&lab, &found), Asking::Different), "another deleted message is in the notes now");
    assert_eq!((lab.refs(), lab.all()), (refs, all));
    assert_eq!(look(&lab).messages.len(), 2);
    // (c) a version is taken away
    let lab = Lab::new("pe-again-away");
    history3(&lab);
    let found = look(&lab);
    let second = lab.commits()[1].clone();
    g(&lab.repo, &["update-ref", "refs/heads/main", &second]);
    let (refs, all) = (lab.refs(), lab.all());
    assert!(matches!(yes(&lab, &found), Asking::Different), "the latest version with the text is gone from the history");
    assert_eq!((lab.refs(), lab.all()), (refs, all));
    // (d) a commit that has nothing to do with it, and (e) an autosave: it holds the same versions again and changes nothing of the set
    let lab = Lab::new("pe-again-unrelated");
    history3(&lab);
    let found = look(&lab);
    lab.put(b"Plain.md", "a note\n");
    lab.put(&now_name(), &later_note());
    lab.commit("autosave: the same version of the note and a new file");
    lab.put(&now_name(), &gone());
    let before = lab.commits().len();
    // the break: in `earlier::digest` put every commit that holds a version in the digest, not only the first ones: the autosave asks again
    let out = ran(yes(&lab, &found));
    assert!(matches!(out, Outcome::Purged { .. }), "{out:?}");
    assert_eq!(lab.commits().len(), before);
    assert!(!lab.all().contains("hunter2"), "the autosave that held the version is cleaned too");
}

/// A run that stops at `Built` after `act` ran there (the lock is not taken yet).
fn between(lab: &Lab, found: &Found, act: impl FnOnce() + 'static) -> Asking {
    let act = RefCell::new(Some(act));
    let _hook = on_point(move |p| {
        if p == Point::Built {
            if let Some(f) = act.borrow_mut().take() {
                f();
            }
        }
        Ok(())
    });
    yes(lab, found)
}

// spec: CHAT-576
#[test]
fn chat_576_a_change_between_the_second_check_and_the_lock_asks_again_and_changes_nothing() {
    // (a) a commit with the text, made once the new objects are built
    let lab = Lab::new("pe-race-commit");
    history3(&lab);
    let found = look(&lab);
    let (repo, done) = (lab.repo.clone(), Rc::new(Cell::new(0)));
    let d = done.clone();
    // the break: in `local::prepare` leave out the digest check of the try that goes on after a moved ref (`e.agrees(d)`): the commit that came meanwhile is rewritten as if it had been asked about
    let out = between(&lab, &found, move || {
        write(&repo.vault, std::str::from_utf8(&now_name()).unwrap(), &format!("{}\n*09:31*\n\nsecret again\n", secret_note().trim_end()));
        commit_all(&repo, "a commit with the text");
        write(&repo.vault, std::str::from_utf8(&now_name()).unwrap(), &gone());
        d.set(d.get() + 1);
    });
    assert!(matches!(out, Asking::Different) && done.get() == 1);
    assert!(lab.all().contains("hunter2") && !lab.refs().contains("refs/shale"), "nothing was changed and no temporary ref is left");
    assert!(!lab.vault.join(".git").join("shale-purge-recovery.json").exists(), "no note of a run");
    // (b) the note on the disk: a person types the entry back while the lock is not taken yet, so the message is typed now
    let lab = Lab::new("pe-race-typed");
    history3(&lab);
    let found = look(&lab);
    let (vault, refs) = (lab.vault.clone(), lab.refs());
    let out = between(&lab, &found, move || {
        let text = attach(&note(DELETED), &[Entry { id: anchor(EVENT), value: value("typed") }]);
        write(&vault, std::str::from_utf8(&now_name()).unwrap(), &text);
    });
    // the break: in `local::check` leave out `e.still()` (the message that nothing vouches for any more is cleaned all the same)
    assert!(matches!(out, Asking::Different));
    assert_eq!(lab.refs(), refs, "no ref moved");
    assert!(lab.all().contains("hunter2") && !lab.refs().contains("refs/shale"));
}

// spec: CHAT-576
#[test]
fn chat_576_the_synced_history_is_not_rewritten_by_the_first_yes_and_with_both_questions_answered_it_is_and_another_device_takes_it_in() {
    let d = devices("pe-synced");
    let repo = a_repo(&d);
    let cands = earlier_disk::on_disk(&d.a, &Cancel::default()).unwrap();
    assert_eq!((cands.marks(), cands.typed), (1, 0), "{cands:?}");
    let found = earlier::look(&repo, &cands, &Cancel::default()).unwrap();
    assert!(found.something() && found.commits == 1, "{found:?}");
    let opts = d.env.opts("a");
    let run = |consent: &Consent| {
        let vault = d.a.clone();
        let fresh = move || -> Result<_, String> { Ok(earlier_disk::on_disk(&vault, &Cancel::default())?.pairs()) };
        let expect = Expect { asked: found.asked.clone(), fresh: &fresh };
        run_asked(&repo, &opts, &TreeLock::default(), &cands.redactions(), consent, &Cancel::default(), &expect).unwrap()
    };
    let (remote_before, local_before) = (d.env.git(&d.remote, &["rev-parse", "main"]), d.env.git(&d.a, &["rev-parse", "HEAD"]));
    // the first yes: nothing of the synced history is changed or pushed
    // the break: in `purge::decide` let the first yes (`Consent::No`) rewrite what a remote has
    let Asking::Ran(Outcome::NeedsConsent(a)) = run(&Consent::No) else { panic!("asks the second question") };
    assert!(a.pushed && a.commits == 1 && a.tip.as_deref() == Some(remote_before.as_str()), "{a:?}");
    assert_eq!((d.env.git(&d.remote, &["rev-parse", "main"]), d.env.git(&d.a, &["rev-parse", "HEAD"])), (remote_before.clone(), local_before));
    assert!(objects(&d.env, &d.a).contains("hunter2"));
    // both answered: rewritten and pushed
    let Asking::Ran(Outcome::Purged { pushed, .. }) = run(&Consent::Given { tip: a.tip.unwrap() }) else { panic!("purged") };
    assert!(pushed);
    let marker = d.env.git(&d.remote, &["show", "main:.shale/rewrites.json"]);
    assert!(marker.contains("block_ids") && marker.contains(&anchor(EVENT)) && !marker.contains(EVENT) && !marker.contains("hunter2"), "the marker names block ids, no event id and no text: {marker}");
    d.env.git(&d.remote, &["reflog", "expire", "--expire=now", "--all"]);
    d.env.git(&d.remote, &["gc", "--prune=now", "--quiet"]);
    assert!(!objects(&d.env, &d.remote).contains("hunter2") && !objects(&d.env, &d.a).contains("hunter2"));
    assert!(objects(&d.env, &d.a).contains("picture of a password"), "the files of these messages are not known any more: none is removed");
    assert!(!d.env.git(&d.a, &["log", "--all", "--format=%H", "--", PIC]).is_empty(), "and the file is still in the history");
    // the other device takes it in, and the text is gone from it too
    d.env.sync(&d.b);
    assert!(!objects(&d.env, &d.b).contains("hunter2"), "b's old objects are gone");
    assert!(read(&d.b, SYNCED_NOTE).contains(DELETED) && !read(&d.b, SYNCED_NOTE).contains(SECRET));
    assert_eq!(d.env.git(&d.remote, &["rev-parse", "main"]), d.env.git(&d.b, &["rev-parse", "HEAD"]));
}

// spec: CHAT-576
#[test]
fn chat_576_a_message_with_the_person_s_own_text_below_it_keeps_those_bytes_in_every_version_and_a_version_that_cannot_be_told_apart_is_counted() {
    let lab = Lab::new("pe-below");
    let (name, newer) = (now_name(), b"Newer.md".to_vec());
    let own = crate::own::blocks::wrap("my own words below the message");
    let live = format!("{}\n*09:13*\n\n{SECRET} ^{}\n\n{own}\n", head(), anchor(EVENT));
    let line = |text: &str| attach(text, &[Entry { id: anchor(EVENT), value: value("a") }]);
    lab.put(&name, head());
    lab.commit("one");
    lab.put(&name, &line(&live));
    lab.commit("two");
    // the same note under another name, with a check line of a newer Shale: what is the person's cannot be told apart
    lab.put(&newer, &format!("{live}\n<!-- shale: check 2 other x=1 -->\n"));
    lab.commit("three");
    lab.put(&name, &format!("{}\n*09:13*\n\n{DELETED} ^{}\n\n{own}\n", head(), anchor(EVENT)));
    let found = look(&lab);
    assert!(found.something());
    assert!(found.remains.contains(&Remain { note: "Newer.md".into(), versions: 1, reason: Reason::Unclear }), "{:?}", found.remains);
    let out = ran(yes(&lab, &found));
    // the break: in `reach::unclear` (or `reach::forget`) clean a version whose line is foreign, or in `follow::redact_by_block` cut the blocks of the person's
    let Outcome::Left { remains, rest, .. } = out else { panic!("left: {out:?}") };
    assert!(matches!(*rest, Outcome::Purged { .. }));
    assert!(remains.iter().any(|r| r.note == "Newer.md" && r.reason == Reason::Unclear));
    let commits = lab.commits();
    let cleaned = lab.content(&lab.blob_at(&commits[1], &name).unwrap());
    assert!(!cleaned.contains(SECRET) && cleaned.contains(DELETED) && cleaned.contains(&own), "{cleaned}");
    let counted = lab.content(&lab.blob_at(&commits[2], &newer).unwrap());
    assert!(counted.contains(SECRET), "a version that cannot be told apart is counted and left as it is");
    assert!(lab.all().contains("hunter2"), "and it is said that the history is not clean of it");
}

fn note_of(event: &str, body: &str) -> String {
    format!("{}\n*09:13*\n\n{body} ^{}\n", head(), anchor(event))
}

fn monthly(event: &str, body: &str) -> String {
    format!("---\ntype: chat-archive\naccount: \"@ada:x\"\nroom-id: \"!r:x\"\nmonth: 2026-11\n---\n\n# Dev – 2026-11\n\n**Ada** · 2026-11-27 09:13 · @ada:x ^{}\n\n{body}\n", anchor(event))
}

fn latin1(text: &str) -> Vec<u8> {
    text.replace("# Dev", "# Développement").chars().map(|c| c as u8).collect()
}

// spec: CHAT-576, DATA-026
#[test]
fn chat_576_a_note_with_a_byte_order_mark_a_note_in_a_single_byte_encoding_and_a_monthly_note_are_cleaned_and_keep_their_form() {
    let lab = Lab::new("pe-forms");
    let (bom, lat, mon) = (join(DIR, b"Bom 2026-11-27.md"), join(DIR, b"Latin 2026-11-27.md"), b"Chat/Month 2026-11.md".to_vec());
    let put_bytes = |name: &[u8], bytes: &[u8]| {
        let p = lab.vault.join(path(name));
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, bytes).unwrap();
    };
    let versions = |body: &str| {
        put_bytes(&bom, format!("\u{feff}{}", note_of("$bom:x", body)).as_bytes());
        put_bytes(&lat, &latin1(&note_of("$lat:x", body)));
        put_bytes(&mon, monthly("$mon:x", body).as_bytes());
    };
    versions(SECRET);
    lab.commit("one");
    versions(DELETED);
    let found = look(&lab);
    assert_eq!((found.messages.len(), found.notes), (3, 3), "{found:?}");
    let out = ran(yes(&lab, &found));
    assert!(matches!(out, Outcome::Purged { .. }), "{out:?}");
    assert!(!lab.all().contains("hunter2"));
    let first = lab.commits()[0].clone();
    let at = |name: &[u8]| lab.git_bytes(&["cat-file".into(), "blob".into(), lab.blob_at(&first, name).unwrap().into()]).unwrap();
    // the break: in `search::Run::judge` decode with `String::from_utf8` or write the text back without `encode_note`, or in `redact_by_block` write a monthly note in the form of today
    let marked = at(&bom);
    assert!(marked.starts_with(&[0xEF, 0xBB, 0xBF]) && !marked[3..].starts_with(&[0xEF, 0xBB, 0xBF]), "one mark");
    assert!(String::from_utf8(marked[3..].to_vec()).unwrap().contains(DELETED));
    let single = at(&lat);
    assert!(String::from_utf8(single.clone()).is_err() && single.contains(&0xE9), "still a single-byte file with its letter");
    assert!(String::from_utf8_lossy(&single).contains("Message deleted"));
    let monthly_text = String::from_utf8(at(&mon)).unwrap();
    assert!(monthly_text.contains("month: 2026-11") && monthly_text.contains(&format!("**Ada** · 2026-11-27 09:13 · @ada:x ^{}", anchor("$mon:x"))) && monthly_text.contains(DELETED), "{monthly_text}");
}

/// The number of git programs a search of a note with `n` deleted messages starts (a history of two commits and one note).
fn runs_of_a_search(n: usize) -> usize {
    let lab = Lab::new(&format!("pe-work-{n}"));
    let name = now_name();
    let many = |text: &dyn Fn(usize) -> String| {
        let body: String = (0..n).map(|i| format!("\n*09:{:02}*\n\n{} ^{}\n", 10 + i, text(i), anchor(&format!("$m{i}:x")))).collect();
        format!("{}{body}", head())
    };
    lab.put(&name, head());
    lab.commit("one");
    lab.put(&name, &many(&|i| format!("secret number {i}")));
    lab.commit("two");
    lab.put(&name, &many(&|_| DELETED.to_string()));
    let before = history::GIT_RUNS.with(Cell::get);
    let found = look(&lab);
    let runs = history::GIT_RUNS.with(Cell::get) - before;
    assert_eq!(found.messages.len(), n, "{found:?}");
    runs
}

// spec: CHAT-576
#[test]
fn chat_576_the_git_programs_of_a_search_do_not_grow_with_the_number_of_deleted_messages() {
    let (few, many) = (runs_of_a_search(3), runs_of_a_search(24));
    // the break: in `search::Run::mentions` look at the blob once for each message (or start a program for each message): the count of 24 is then more than that of 3
    assert!(few > 0, "{few}");
    assert_eq!(few, many, "3 messages: {few} programs, 24 messages: {many}");
}

/// The notes of the disk without the messages of the queue, as the window reads them.
fn cands_without_queue(lab: &Lab) -> earlier::Candidates {
    earlier_disk::on_disk_except(&lab.vault, &Cancel::default(), &earlier_disk::queued_in(&lab.vault).unwrap()).unwrap()
}

// spec: CHAT-576, CHAT-447
#[test]
fn chat_576_a_message_that_is_in_the_queue_is_not_asked_about_twice_and_one_queued_between_the_question_and_the_yes_asks_again() {
    let lab = Lab::new("pe-queued");
    let (name, second) = (now_name(), "$second:x");
    let id2 = anchor(second);
    let two = |first: &str, other: &str| format!("{}\n*09:13*\n\n{first} ^{}\n\n*09:15*\n\n{other} ^{id2}\n", head(), anchor(EVENT));
    lab.put(&name, head());
    lab.commit("one");
    lab.put(&name, &two(SECRET, "second secret"));
    lab.commit("two");
    lab.put(&name, &two(DELETED, DELETED));
    let dir = store_dir(&lab.vault).unwrap();
    let entry = Redaction { note: shown(&name), event_id: second.into(), ..Default::default() };
    // the question is asked about both
    let both = earlier::look(&lab.repo, &cands_without_queue(&lab), &Cancel::default()).unwrap();
    assert_eq!(both.messages.len(), 2);
    // the second one is queued meanwhile (an entry that waits for a consent, for example): the set is another one, and nothing is changed
    queue(&dir, entry).unwrap();
    let vault = lab.vault.clone();
    let fresh = move || -> Result<_, String> { Ok(earlier_disk::on_disk_except(&vault, &Cancel::default(), &earlier_disk::queued_in(&vault)?)?.pairs()) };
    let expect = Expect { asked: both.asked.clone(), fresh: &fresh };
    let reds = cands_without_queue(&lab).only(&both.asked.touched).redactions();
    let refs = lab.refs();
    // the break: in `earlier_disk::on_disk_except` do not leave out the messages of the queue, or in `queued_in` read no `also`
    let out = run_asked(&lab.repo, &lab.env.opts("laptop"), &TreeLock::default(), &reds, &Consent::No, &Cancel::default(), &expect).unwrap();
    assert!(matches!(out, Asking::Different), "{out:?}");
    assert_eq!((lab.refs(), lab.all().contains("second secret")), (refs, true));
    // asked again: only the message that is not in the queue, and it is cleaned; the other one is left to its queue entry
    let one = earlier::look(&lab.repo, &cands_without_queue(&lab), &Cancel::default()).unwrap();
    assert_eq!(one.messages.len(), 1);
    let vault = lab.vault.clone();
    let fresh = move || -> Result<_, String> { Ok(earlier_disk::on_disk_except(&vault, &Cancel::default(), &earlier_disk::queued_in(&vault)?)?.pairs()) };
    let expect = Expect { asked: one.asked.clone(), fresh: &fresh };
    let reds = cands_without_queue(&lab).only(&one.asked.touched).redactions();
    let out = run_asked(&lab.repo, &lab.env.opts("laptop"), &TreeLock::default(), &reds, &Consent::No, &Cancel::default(), &expect).unwrap();
    assert!(matches!(out, Asking::Ran(Outcome::Purged { .. })), "{out:?}");
    assert!(!lab.all().contains("hunter2") && lab.all().contains("second secret"), "the queue's own run does the other one");
    assert_eq!(pending(&dir).len(), 1, "the entry of the queue was not touched");
}

// spec: CHAT-576, CHAT-448
#[test]
fn chat_576_the_yes_runs_only_the_messages_that_were_shown_and_the_marker_names_no_other_mark() {
    let d = devices("pe-only-shown");
    let repo = a_repo(&d);
    let id2 = anchor("$second:x");
    // a second mark that no version here holds the text of
    write(&d.a, SYNCED_NOTE, &format!("{}\n*09:15*\n\n{DELETED} ^{id2}\n", read(&d.a, SYNCED_NOTE)));
    // another device has an unsynced version that shows the text of that message
    write(&d.b, SYNCED_NOTE, &format!("{}\n*09:15*\n\nsecond secret ^{id2}\n", read(&d.b, SYNCED_NOTE)));
    d.env.git(&d.b, &["add", "-A"]);
    d.env.git(&d.b, &["-c", "user.name=b", "-c", "user.email=b@x", "commit", "-q", "-m", "b's own version"]);
    let cands = earlier_disk::on_disk(&d.a, &Cancel::default()).unwrap();
    assert_eq!(cands.marks(), 2);
    let found = earlier::look(&repo, &cands, &Cancel::default()).unwrap();
    assert_eq!(found.messages.len(), 1, "only the message with a text in a version is in the list: {found:?}");
    let opts = d.env.opts("a");
    let run = |consent: &Consent| {
        let vault = d.a.clone();
        let fresh = move || -> Result<_, String> { Ok(earlier_disk::on_disk(&vault, &Cancel::default())?.pairs()) };
        let expect = Expect { asked: found.asked.clone(), fresh: &fresh };
        let reds = cands.only(&found.asked.touched).redactions();
        run_asked(&repo, &opts, &TreeLock::default(), &reds, consent, &Cancel::default(), &expect).unwrap()
    };
    let Asking::Ran(Outcome::NeedsConsent(a)) = run(&Consent::No) else { panic!("asks the second question") };
    // the break: in `clean_job` (or here) hand all the marks of the disk to the run: the marker then names the second one too
    let Asking::Ran(Outcome::Purged { pushed, .. }) = run(&Consent::Given { tip: a.tip.unwrap() }) else { panic!("purged") };
    assert!(pushed);
    let marker = d.env.git(&d.remote, &["show", "main:.shale/rewrites.json"]);
    assert!(marker.contains(&anchor(EVENT)) && !marker.contains(&id2), "the marker names the message that was shown and no other mark: {marker}");
    d.env.sync(&d.b);
    assert!(objects(&d.env, &d.b).contains("second secret"), "the unsynced version of the other device keeps the text of a message that was never in the list");
}
