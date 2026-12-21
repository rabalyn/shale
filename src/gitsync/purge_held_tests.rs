//! What the person wrote after the answer is held from every file a block can be cut from, whatever its encoding, and no older draft goes when it is not known what the person holds
//! (CHAT-577, #1457, #1483): against real `git`, local bare repositories and the history of a vault.

use super::purge_blocks_tests::{red, with_blocks, NOTE, SECRET, TWO};
use super::purge_sync_tests::{gc, objects};
use crate::git::history::{self, Reason, Request};
use crate::git::purge::*;
use crate::git::tests::{write, Env};
use crate::git::TreeLock;
use crate::own::canon::value;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// A block with umlauts, written again after the answer; an older draft of the deleted text had the same words.
const RETYPED: &str = "für schön, größer: RETYPED äöü";

/// The bytes of a text in Latin-1 (every character is below 256).
fn latin1(s: &str) -> Vec<u8> {
    s.chars().map(|c| u8::try_from(u32::from(c)).expect("a Latin-1 character")).collect()
}

/// The bytes of a text in UTF-16 with a byte order mark.
fn utf16(s: &str, le: bool) -> Vec<u8> {
    let mut out = if le { vec![0xff, 0xfe] } else { vec![0xfe, 0xff] };
    for u in s.encode_utf16() {
        out.extend(if le { u.to_le_bytes() } else { u.to_be_bytes() });
    }
    out
}

/// A file of the vault in Latin-1.
fn put(dir: &Path, rel: &str, text: &str) {
    let p = dir.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(&p, latin1(text)).unwrap();
}

fn snap(env: &Env, repo: &history::Repo) {
    history::snapshot(repo, &env.opts("laptop"), &Request::new(Reason::Save, vec![PathBuf::from(NOTE)]), &TreeLock::default(), Duration::from_secs(5)).unwrap();
}

/// A vault with a local history, and the versions of the note, one snapshot each.
fn vault_with(env: &Env, versions: &[String]) -> (PathBuf, history::Repo) {
    let vault = env.folder("vault");
    let repo = history::locate(&env.git, &vault, &env.folder("data/history")).unwrap();
    history::ensure(&repo).unwrap();
    for v in versions {
        write(&vault, NOTE, v);
        snap(env, &repo);
    }
    (vault, repo)
}

/// `note_rules::held_values` with the paths as text, as the tests write them.
fn held(root: &Path, rel: &str, also: &[String], anchor: &str) -> Result<Option<BTreeSet<String>>, String> {
    let also: Vec<PathBuf> = also.iter().map(PathBuf::from).collect();
    crate::note_rules::held_values(root, Path::new(rel), &also, anchor)
}

// spec: CHAT-577, OWN-016, DATA-026
#[test]
fn chat_577_a_latin1_block_written_again_after_the_answer_stays_in_complete_and_on_a_second_device() {
    // The scene: the history reads UTF-8 only here (`gather`, `scan`). Version 1 of the note (UTF-8) holds the block RETYPED (an older draft), version 2 (UTF-8) the deleted block, and
    // then the live note is saved in Latin-1 with RETYPED written again. A copy on device b (UTF-8, named by the deletion) holds RETYPED too.
    // Step by step with the old code (`String::from_utf8_lossy` in `held_values`): `complete` collects the drafts {value(RETYPED), value(SECRET)} from versions 1 and 2 (the Latin-1
    // version is no UTF-8 and is skipped); the live note read lossily has the block "f\u{fffd}r sch\u{fffd}n ..." whose value is not value(RETYPED), so RETYPED is not held and stays in the list;
    // the rewrite cuts it from version 1, and device b's `scrub_tree` cuts it from its copy.
    // the break: in `owned::values_in` decode with `String::from_utf8_lossy(&bytes)` instead of `vault::decode_note`: the first assert on `done[0].blocks` (RETYPED is not in the list) fails
    let env = Env::new("held-latin1");
    let remote = env.bare();
    let (a, b) = (env.vault("a", &remote), env.vault("b", &remote));
    write(&a, NOTE, &with_blocks(&[RETYPED]));
    env.sync(&a);
    write(&a, NOTE, &with_blocks(&[SECRET]));
    env.sync(&a);
    env.sync(&b);
    let after = with_blocks(&[RETYPED]);
    put(&a, NOTE, &after);
    env.sync(&a);
    // device b: a copy of the note in UTF-8, as the person has it there, not synced
    let copy = "addons/Chat/ada-x/Dev/2026/11/Dev 2026-11-27 (conflict 2026-12-01 1015).md";
    write(&b, copy, &after);
    let repo = history::locate(&env.git, &a, &env.folder("data/history-a")).unwrap();
    let reds = [Redaction { blocks: vec![value(SECRET)], also: vec![copy.to_string()], ..red() }];
    let done = complete(&repo, &reds).unwrap();
    assert!(!done[0].blocks.contains(&value(RETYPED)), "the block that the note holds now is no older draft");
    assert_eq!(done[0].blocks, vec![value(SECRET)], "only the block of the answer goes");
    let Outcome::NeedsConsent(ask) = run(&repo, &env.opts("laptop"), &TreeLock::default(), &reds, &Consent::No).unwrap() else { panic!("asks") };
    let Outcome::Purged { pushed, .. } = run(&repo, &env.opts("laptop"), &TreeLock::default(), &reds, &Consent::Given { tip: ask.tip.unwrap() }).unwrap() else { panic!("purged") };
    assert!(pushed);
    gc(&env, &remote);
    let all = objects(&env, &remote);
    assert!(!all.contains(SECRET), "the deleted block is gone from the server");
    assert!(all.contains(RETYPED), "the UTF-8 version with the block that was written again is still in the history");
    assert_eq!(fs::read(a.join(NOTE)).unwrap(), latin1(&after), "the note of the device of the answer is byte for byte what it was");
    // the second device takes the marker in and scrubs its copy with the list of the marker
    env.sync(&b);
    assert_eq!(fs::read(b.join(copy)).unwrap(), after.as_bytes(), "the block in the UTF-8 copy of device b stays");
    let all_b = objects(&env, &b);
    assert!(!all_b.contains(SECRET) && all_b.contains(RETYPED));
}

// spec: CHAT-577, OWN-016
#[test]
fn chat_577_a_note_that_was_moved_and_an_older_copy_in_the_trash_protect_what_the_person_wrote_in_the_real_note() {
    // the break: in `owned::held_values` stop at the first note that holds the message (as the walk did before): of two files outside the trash that hold the message at most one is read,
    // whatever order the folder lists them in, so a block of the other goes with the drafts (the first assert on the list fails); or let `md_files` walk `.trash/` and count it: D3 is held
    // and the second assert (trash alone) fails
    const D1: &str = "kept in the moved note D1TOKEN";
    const D2: &str = "kept in a second copy D2TOKEN";
    const D3: &str = "only in the trash D3TOKEN";
    let env = Env::new("held-moved");
    let (vault, repo) = vault_with(&env, &[with_blocks(&[D1, D2, D3]), with_blocks(&[SECRET, D1, D2, D3])]);
    // the person moved the note and made a copy of it; the trash has an older copy with another block
    fs::remove_file(vault.join(NOTE)).unwrap();
    write(&vault, "Moved/Dev moved.md", &with_blocks(&[D1]));
    write(&vault, "Elsewhere/Copy of Dev.md", &with_blocks(&[D2]));
    write(&vault, &format!(".trash/2026-11-20/{NOTE}"), &with_blocks(&[D3]));
    let reds = [red()];
    let done = complete(&repo, &reds).unwrap();
    let got: BTreeSet<String> = done[0].blocks.iter().cloned().collect();
    assert_eq!(got, BTreeSet::from([value(SECRET), value(D3)]), "the blocks of the notes outside the trash are held, the one that only the trash holds goes");
    // a copy in the trash alone is not the real note: it is not known what the person holds, so no draft goes
    fs::rename(vault.join("Moved/Dev moved.md"), vault.join("moved.keep")).unwrap();
    fs::rename(vault.join("Elsewhere/Copy of Dev.md"), vault.join("copy.keep")).unwrap();
    assert_eq!(held(&vault, NOTE, &[], TWO).unwrap(), None);
    assert_eq!(complete(&repo, &reds).unwrap()[0].blocks, vec![value(SECRET)], "only the value of the answer: D3 stays too");
    fs::rename(vault.join("moved.keep"), vault.join("Moved/Dev moved.md")).unwrap();
    fs::rename(vault.join("copy.keep"), vault.join("Elsewhere/Copy of Dev.md")).unwrap();
    let Outcome::Purged { .. } = run(&repo, &env.opts("laptop"), &TreeLock::default(), &reds, &Consent::No).unwrap() else { panic!("purged") };
    let all = repo.run_for_test(&["cat-file", "--batch-all-objects", "--batch"]);
    assert!(all.contains("D1TOKEN") && all.contains("D2TOKEN"), "what the person holds stays in the history");
    assert!(!all.contains("D3TOKEN") && !all.contains(SECRET), "the deleted block and the draft that nothing holds go");
}

// spec: CHAT-577
#[test]
fn chat_577_a_copy_in_the_trash_is_not_the_real_note_and_a_named_one_is_held_and_one_that_is_not_named_is_not_read() {
    // the break: in `owned::held_values` leave out `&& !in_trash(&named)` (a named copy in the trash alone is `Some`), or skip the named copy in the trash (D4 is not held), or let
    // `md_files` walk `.trash/` (the unnamed undecodable copy stops the purge)
    const D1: &str = "in the real note D1TOKEN";
    const D4: &str = "only in a copy in the trash D4TOKEN";
    let env = Env::new("held-trash-copy");
    let vault = env.folder("vault");
    let in_trash = format!(".trash/2026-11-20/{NOTE}");
    write(&vault, &in_trash, &with_blocks(&[D4]));
    let named = std::slice::from_ref(&in_trash);
    assert_eq!(held(&vault, NOTE, named, TWO).unwrap(), None, "a copy in the trash alone is no real note, named or not");
    assert_eq!(held(&vault, &in_trash, &[], TWO).unwrap(), None);
    write(&vault, "Real/Dev.md", &with_blocks(&[D1]));
    assert_eq!(held(&vault, NOTE, named, TWO).unwrap(), Some(BTreeSet::from([value(D1), value(D4)])), "the copy that the deletion names is held too");
    assert_eq!(held(&vault, NOTE, &[], TWO).unwrap(), Some(BTreeSet::from([value(D1)])), "one that is not named is not read");
    // an undecodable file in the trash that nothing names stops nothing
    let wide = vault.join(".trash/2026-11-20/Wide.md");
    fs::write(&wide, utf16(&format!("hello ^{TWO}\n"), true)).unwrap();
    assert_eq!(held(&vault, NOTE, &[], TWO).unwrap(), Some(BTreeSet::from([value(D1)])));
}

// spec: CHAT-577, DATA-026
#[test]
fn chat_577_a_utf16_note_with_the_block_id_stops_the_purge_by_name_and_one_without_it_does_not() {
    // the break: in `owned::values_in` return `Ok(false)` where `decode_note` fails, or leave out the UTF-16 forms in `vault::bytes_may_hold`: the purge then runs although a note that may
    // hold the person's blocks was not read (`complete(..).unwrap_err()` panics)
    for le in [true, false] {
        let env = Env::new(&format!("held-utf16-{le}"));
        let (vault, repo) = vault_with(&env, &[with_blocks(&[SECRET])]);
        let log = repo.run_for_test(&["log", "--format=%H"]);
        let wide = vault.join("Other/Wide.md");
        fs::create_dir_all(wide.parent().unwrap()).unwrap();
        let holding = utf16(&format!("a copy\n\nhello ^{TWO}\n"), le);
        fs::write(&wide, &holding).unwrap();
        let err = complete(&repo, &[red()]).unwrap_err();
        assert!(err.contains("Wide.md"), "{err}");
        let err = run(&repo, &env.opts("laptop"), &TreeLock::default(), &[red()], &Consent::No).unwrap_err();
        assert!(err.contains("Wide.md"), "{err}");
        assert_eq!(repo.run_for_test(&["log", "--format=%H"]), log, "nothing was rewritten");
        assert!(repo.run_for_test(&["cat-file", "--batch-all-objects", "--batch"]).contains(SECRET));
        assert_eq!(fs::read(&wide).unwrap(), holding, "the note is as it was");
        // the same without a byte order mark: `decode_note` refuses it too, and it is not passed over
        fs::write(&wide, &holding[2..]).unwrap();
        let err = complete(&repo, &[red()]).unwrap_err();
        assert!(err.contains("Wide.md"), "{err}");
        // a UTF-16 note that does not hold the id is no reason to stop
        fs::write(&wide, utf16("an unrelated note\n", le)).unwrap();
        let Outcome::Purged { .. } = run(&repo, &env.opts("laptop"), &TreeLock::default(), &[red()], &Consent::No).unwrap() else { panic!("purged") };
        assert!(!repo.run_for_test(&["cat-file", "--batch-all-objects", "--batch"]).contains(SECRET));
    }
}

// spec: CHAT-577
#[test]
fn chat_577_a_file_may_hold_a_text_as_utf8_or_as_utf16_with_a_mark() {
    // the break: in `bytes_may_hold` look for the UTF-16 forms only behind a mark (the unmarked and wrong-mark asserts fail), or for one byte order only (the other `le` fails)
    let id = "m-0000000000000002";
    assert!(crate::vault::bytes_may_hold(format!("x ^{id}\n").as_bytes(), id));
    assert!(crate::vault::bytes_may_hold(&latin1(&format!("für ^{id}")), id), "a single-byte note holds the id in ASCII");
    assert!(!crate::vault::bytes_may_hold(b"nothing here", id));
    assert!(!crate::vault::bytes_may_hold(b"anything", ""), "no text is held by every file");
    for le in [true, false] {
        assert!(crate::vault::bytes_may_hold(&utf16(&format!("x ^{id}"), le), id));
        assert!(!crate::vault::bytes_may_hold(&utf16("x ^m-0000000000000003", le), id));
    }
    // whatever the start of the file says: no mark, or a mark of the other order, is still a hit (`decode_note` refuses such a file)
    let mut unmarked = utf16(&format!("x ^{id}"), true);
    unmarked.drain(..2);
    assert!(crate::vault::bytes_may_hold(&unmarked, id));
    let mut wrong = utf16(&format!("x ^{id}"), true);
    wrong[..2].copy_from_slice(&[0xfe, 0xff]);
    assert!(crate::vault::bytes_may_hold(&wrong, id));
}

// spec: CHAT-577, OWN-016
#[test]
fn chat_577_with_no_note_that_holds_the_message_no_older_draft_goes_and_it_is_said() {
    // The scene: version 1 holds the block DRAFT, version 2 the deleted block; then the note is gone from the vault (no note anywhere).
    // With the old code the held list is empty, so DRAFT (a value of an older version) goes with the answer's value: the person's text is cut although it is not known what they hold.
    // the break: in `purge::complete_with` take `drafts` for the `None` of `held_values` too (a `Some(BTreeSet::new())` for it): the first assert fails, the draft is in the list
    const DRAFT: &str = "an older draft D5TOKEN";
    let env = Env::new("held-none");
    let (vault, repo) = vault_with(&env, &[with_blocks(&[DRAFT]), with_blocks(&[SECRET])]);
    fs::remove_file(vault.join(NOTE)).unwrap();
    assert_eq!(held(&vault, NOTE, &[], TWO).unwrap(), None, "no note holds the message");
    let reds = [red()];
    let done = complete(&repo, &reds).unwrap();
    assert_eq!(done[0].blocks, vec![value(SECRET)], "only the value of the answer goes");
    // the version that keeps the draft is said, the one that only had the answer is not
    assert_eq!(assess(&repo, &reds).unwrap().unclear, vec![(NOTE.to_string(), 1)]);
    // (it is a remain of the lasting report as well, with its own reason: CHAT-571)
    let kept = Remain { note: NOTE.to_string(), versions: 1, reason: crate::git::purge::Reason::NoNoteFound };
    let Outcome::Left { remains, rest, .. } = run(&repo, &env.opts("laptop"), &TreeLock::default(), &reds, &Consent::No).unwrap() else { panic!("left") };
    let Outcome::Purged { commits, unclear, .. } = *rest else { panic!("purged") };
    assert_eq!((commits, unclear, remains), (1, vec![(NOTE.to_string(), 1)], vec![kept.clone()]));
    let all = repo.run_for_test(&["cat-file", "--batch-all-objects", "--batch"]);
    assert!(!all.contains(SECRET), "the deleted block is gone");
    assert!(all.contains("D5TOKEN"), "the draft stays in the history");
    // nothing is left to cut, and it is still said: the next run does not call it clean
    let Outcome::Left { rest, .. } = run(&repo, &env.opts("laptop"), &TreeLock::default(), &reds, &Consent::No).unwrap() else { panic!("left") };
    assert_eq!(*rest, Outcome::Unclear(vec![(NOTE.to_string(), 1)]));
    // when a note that holds the message is there again, the draft goes with the next purge
    write(&vault, NOTE, &with_blocks(&[]));
    assert_eq!(held(&vault, NOTE, &[], TWO).unwrap(), Some(BTreeSet::new()));
    let Outcome::Purged { .. } = run(&repo, &env.opts("laptop"), &TreeLock::default(), &reds, &Consent::No).unwrap() else { panic!("purged") };
    assert!(!repo.run_for_test(&["cat-file", "--batch-all-objects", "--batch"]).contains("D5TOKEN"));
}

// spec: CHAT-577, OWN-016
#[test]
fn chat_577_a_note_that_holds_the_message_without_a_block_lets_every_older_draft_go() {
    // the break: in `owned::held_values` return `None` where `any` is true but `held` is empty (`any.then_some(held)` as `(!held.is_empty()).then_some(held)`): the draft stays and the assert fails
    const DRAFT: &str = "an older draft D6TOKEN";
    let env = Env::new("held-empty");
    let (vault, repo) = vault_with(&env, &[with_blocks(&[DRAFT]), with_blocks(&[SECRET])]);
    write(&vault, NOTE, &with_blocks(&[]));
    assert_eq!(held(&vault, NOTE, &[], TWO).unwrap(), Some(BTreeSet::new()), "a note holds the message and no block");
    let reds = [red()];
    let done = complete(&repo, &reds).unwrap();
    let got: BTreeSet<String> = done[0].blocks.iter().cloned().collect();
    assert_eq!(got, BTreeSet::from([value(DRAFT), value(SECRET)]), "the person holds nothing: the draft goes with the answer");
    let Outcome::Purged { commits, unclear, .. } = run(&repo, &env.opts("laptop"), &TreeLock::default(), &reds, &Consent::No).unwrap() else { panic!("purged") };
    assert_eq!((commits, unclear), (2, vec![]));
    let all = repo.run_for_test(&["cat-file", "--batch-all-objects", "--batch"]);
    assert!(!all.contains("D6TOKEN") && !all.contains(SECRET));
}

// spec: CHAT-577, SEC-032
#[test]
fn chat_577_a_copy_in_shale_or_git_and_a_link_are_no_note_and_a_folder_that_cannot_be_listed_is_an_error() {
    // the break: in `owned::md_files` do not skip `.git` and `.shale`, or in `held_values` read `rel` and `also` without `note_path` and `confined`, or do not skip a link in `md_files`: the
    // copies below count as the real note and `held_values` is `Some`
    const D1: &str = "a copy that is no note D1TOKEN";
    let env = Env::new("held-not-notes");
    let vault = env.folder("vault");
    let in_shale = format!(".shale/{NOTE}");
    write(&vault, &in_shale, &with_blocks(&[D1]));
    write(&vault, &format!(".git/{NOTE}"), &with_blocks(&[D1]));
    write(&vault, &format!("Sub/.shale/{NOTE}"), &with_blocks(&[D1]));
    assert_eq!(held(&vault, NOTE, std::slice::from_ref(&in_shale), TWO).unwrap(), None, "a copy of `.shale/` or `.git/` is no note, named or found");
    assert_eq!(held(&vault, &in_shale, &[], TWO).unwrap(), None, "the note of a deletion that is in `.shale/` is not read");
    // a real note is, and stays the only one that counts
    write(&vault, "Real/Dev.md", &with_blocks(&[SECRET]));
    assert_eq!(held(&vault, NOTE, &[in_shale], TWO).unwrap(), Some(BTreeSet::from([value(SECRET)])));
    // a link is not followed: neither a note that is a link, nor a folder that is one
    #[cfg(unix)]
    {
        let outside = env.folder("outside");
        write(&outside, NOTE, &with_blocks(&[D1]));
        write(&outside, "Plain.md", &with_blocks(&[D1]));
        let linked = env.folder("linked");
        std::os::unix::fs::symlink(outside.join("Plain.md"), linked.join("Link.md")).unwrap();
        std::os::unix::fs::symlink(outside.join("addons"), linked.join("addons")).unwrap();
        assert_eq!(held(&linked, NOTE, &["Link.md".to_string()], TWO).unwrap(), None, "a link to a note and a link to a folder are not read");
    }
    // a folder that cannot be listed is an error, never an empty answer
    let file = vault.join("not a folder");
    fs::write(&file, b"x").unwrap();
    assert!(held(&file, NOTE, &[], TWO).is_err());
}

// spec: CHAT-577, DATA-034
#[test]
fn chat_577_a_panic_of_the_parsing_of_a_note_that_holds_the_message_is_an_error_that_names_it_and_nothing_is_cut() {
    // the break: in `owned::values_in` leave out `vault::guarded` (the panic ends the run) or take the panic for "no block here" (`Ok(false)`: the drafts of the blocks it holds go)
    let env = Env::new("held-panic");
    let (vault, repo) = vault_with(&env, &[with_blocks(&[SECRET])]);
    write(&vault, "Other/Marked.md", &format!("{}\n^{TWO}\n", crate::vault::PANIC_MARKER));
    let err = held(&vault, NOTE, &[], TWO).unwrap_err();
    assert!(err.contains("Marked.md"), "{err}");
    assert!(complete(&repo, &[red()]).unwrap_err().contains("Marked.md"), "the run stops and names it");
}
