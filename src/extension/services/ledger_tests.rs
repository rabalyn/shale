//! The ledger of the proposals the host accepted and has not written (EXT-289, #1390): every rule has a test that fails without it. Nothing waits for a
//! clock: the writer is waited for with its condition variable, and the files are looked at as they are.

use super::*;
use crate::addons::layout_note::zammad_fixture::item;
use crate::addons::layout_note::zammad_layout;
use crate::extension::services::folders::AccountFolders;
use crate::extension::services::propose::{Grant, Outcome, Propose};
use crate::vault::Vault;
use serde_json::{json, Value};
use shale_source_protocol::framing::INTERNAL_ERROR;
use std::sync::Arc;
use test_dir::TestDir;

fn key(account: &str, id: &str) -> Key {
    Key { account: account.into(), family: String::new(), id: id.into() }
}

fn ledger_path(dir: &TestDir) -> PathBuf {
    dir.join("local").join("addon-ledger").join("zammad.jsonl")
}

fn grant() -> Grant {
    Grant { folders: vec!["addons".into()] }
}

fn layout_params(id: u64) -> Value {
    json!({"account": "Work", "id": id.to_string(), "layout": item(id, &format!("Ticket {id}"))})
}

fn whole_params(id: &str) -> Value {
    json!({"account": "Work", "id": id, "title": "A secret title", "text": "A secret text of the person's ticket"})
}

/// An add-on's proposals with a ledger at `path`.
fn propose_with(path: &Path) -> (Arc<Propose>, Arc<Ledger>) {
    let propose = Propose::with_layout("zammad", "Zammad", zammad_layout(), None, 1_000_000).unwrap();
    let ledger = Arc::new(Ledger::open(path));
    propose.set_ledger(Arc::clone(&ledger));
    propose.set_grant(grant());
    (propose, ledger)
}

fn names(list: &[PendingProposal]) -> Vec<String> {
    list.iter().map(|p| format!("{}/{}", p.family.as_deref().unwrap_or(""), p.id)).collect()
}

/// What the file holds, a line each.
fn lines_of(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path).unwrap_or_default().lines().map(str::to_string).collect()
}

// spec: EXT-289
#[test]
fn ext_289_a_proposal_is_in_the_file_before_it_is_answered_and_the_file_holds_no_text() {
    let dir = TestDir::new("ledger-before");
    let path = ledger_path(&dir);
    let (propose, _ledger) = propose_with(&path);
    propose.propose(&layout_params(1)).unwrap();
    propose.propose(&whole_params("w1")).unwrap();
    // nothing was pumped, so nothing was written: the file is what holds the two proposals
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(lines_of(&path).len(), 2, "{text}");
    assert!(text.contains("\"i\":\"1\"") && text.contains("\"i\":\"w1\"") && text.contains("\"a\":\"Work\""), "{text}");
    assert!(!text.contains("Ticket") && !text.contains("secret"), "no title and no text of a proposal: {text}");
    // the same id again (the next part of a note) is the same entry: one line, not a rewrite
    propose.propose(&layout_params(1)).unwrap();
    assert_eq!(lines_of(&path).len(), 2);
}

// spec: EXT-289
#[test]
fn ext_289_the_app_stops_between_accept_and_write_and_the_next_run_is_told_to_ask_again() {
    let dir = TestDir::new("ledger-stop");
    let path = ledger_path(&dir);
    {
        let (propose, _ledger) = propose_with(&path);
        propose.propose(&layout_params(1)).unwrap();
        propose.propose(&whole_params("w1")).unwrap();
        assert!(propose.propose(&json!({"account": "Work", "id": "bad", "layout": item(5, "x")})).is_err(), "a proposal that fails the checks is refused and is not recorded");
        propose.propose(&json!({"account": "Other", "id": "o1", "title": "T", "text": "x"})).unwrap();
        // the app ends here: the queue is gone with the process, nothing was written
    }
    let after = Ledger::open(&path);
    assert_eq!(names(&after.begin_run("Work")), ["/1", "/w1"], "the next run of the account names both");
    assert_eq!(names(&after.begin_run("Other")), ["/o1"], "and another account only its own");
    assert!(after.begin_run("Nobody").is_empty());
}

// spec: EXT-289
#[test]
fn ext_289_a_note_that_was_written_leaves_the_ledger_and_the_file_says_so_after_a_restart() {
    let dir = TestDir::new("ledger-written");
    let path = ledger_path(&dir);
    let (mut v, _d) = {
        let d = TestDir::new("ledger-written-vault");
        (Vault::open(&d).unwrap(), d)
    };
    let (propose, ledger) = propose_with(&path);
    propose.propose(&layout_params(1)).unwrap();
    // two parts of one note are two proposals of one key: the entry stays until both are written
    propose.propose(&layout_params(1)).unwrap();
    propose.propose(&whole_params("w1")).unwrap();
    assert_eq!(ledger.entries().len(), 2);
    let out = propose.apply(&mut v, "addons");
    assert_eq!(out.len(), 3, "{out:?}");
    assert!(out.iter().all(|o| !matches!(o, Outcome::Refused { .. })), "{out:?}");
    assert!(ledger.entries().is_empty(), "written: gone");
    assert!(Ledger::open(&path).entries().is_empty(), "and gone after a restart too");
    assert!(Ledger::open(&path).begin_run("Work").is_empty());
}

// spec: EXT-289
#[test]
fn ext_289_the_entry_of_a_note_in_several_parts_stays_until_the_last_part_is_written_and_the_last_proposal_decides() {
    let dir = TestDir::new("ledger-parts");
    let ledger = Ledger::open(&ledger_path(&dir));
    let k = key("Work", "1");
    ledger.accept(&k).unwrap();
    ledger.accept(&k).unwrap();
    ledger.settle(&k, true);
    assert_eq!(ledger.entries(), std::slice::from_ref(&k), "one part is written, one waits");
    ledger.settle(&k, true);
    assert!(ledger.entries().is_empty());
    // the first is refused, the later one written: a proposal of an id replaces its note, so the note is as the add-on said and the entry goes
    ledger.accept(&k).unwrap();
    ledger.accept(&k).unwrap();
    ledger.settle(&k, false);
    assert_eq!(ledger.entries(), std::slice::from_ref(&k), "a later proposal still waits");
    ledger.settle(&k, true);
    assert!(ledger.entries().is_empty(), "the note was written after the refusal");
    // the first is written, the later one refused: the note is not as the add-on said last, the entry stays
    ledger.accept(&k).unwrap();
    ledger.accept(&k).unwrap();
    ledger.settle(&k, true);
    ledger.settle(&k, false);
    assert_eq!(ledger.entries(), std::slice::from_ref(&k), "a refusal after the last write keeps the entry");
    // refused and settled before the next proposal of the key is even made (the same run): its write drops the entry
    let ledger = Ledger::open(&ledger_path(&dir));
    assert_eq!(ledger.entries(), std::slice::from_ref(&k), "the kept entry is in the file");
    ledger.accept(&k).unwrap();
    ledger.settle(&k, false);
    assert_eq!(ledger.entries(), std::slice::from_ref(&k));
    ledger.accept(&k).unwrap();
    ledger.settle(&k, true);
    assert!(ledger.entries().is_empty(), "written after the refusal of the same run: gone");
    // a key refused outside a run is still settled by the next run: here the item is gone, and a clean run drops it
    ledger.accept(&k).unwrap();
    ledger.settle(&k, false);
    assert_eq!(names(&ledger.begin_run("Work")), ["/1"]);
    assert_eq!(ledger.end_run("Work", true), 1);
    assert!(ledger.entries().is_empty());
}

// spec: EXT-289
#[test]
fn ext_289_a_refused_proposal_stays_in_the_ledger_and_is_named_at_the_next_run() {
    let dir = TestDir::new("ledger-refused");
    let path = ledger_path(&dir);
    let (mut v, _d) = {
        let d = TestDir::new("ledger-refused-vault");
        (Vault::open(&d).unwrap(), d)
    };
    // the account's folder is one that escapes the addons folder: every write of it is refused (ADDON-006)
    let folders = AccountFolders::new("Zammad");
    folders.set(std::collections::HashMap::from([("Work".to_string(), "../escape".to_string())]));
    let propose = Propose::with_families("zammad", folders, vec![zammad_layout()], None, 1_000_000).unwrap();
    let ledger = Arc::new(Ledger::open(&path));
    propose.set_ledger(Arc::clone(&ledger));
    propose.set_grant(grant());
    propose.propose(&layout_params(1)).unwrap();
    propose.propose(&whole_params("w1")).unwrap();
    let out = propose.apply(&mut v, "addons");
    assert_eq!(out.len(), 2, "{out:?}");
    assert!(out.iter().all(|o| matches!(o, Outcome::Refused { .. })), "both are refused: {out:?}");
    assert_eq!(ledger.entries().len(), 2, "a refusal keeps the entry");
    assert_eq!(names(&Ledger::open(&path).begin_run("Work")), ["/1", "/w1"], "also after a restart: the next run proposes them again");
}

// spec: EXT-289
#[test]
fn ext_289_a_proposal_that_cannot_be_recorded_is_refused_with_words_and_nothing_is_queued() {
    let dir = TestDir::new("ledger-cannot");
    let path = dir.join("led").join("zammad.jsonl");
    let (propose, ledger) = propose_with(&path);
    // the folder of the ledger cannot be made: a file is where it should be
    std::fs::write(dir.join("led"), b"a file").unwrap();
    let why = propose.propose(&layout_params(1)).unwrap_err();
    assert_eq!(why.code, INTERNAL_ERROR);
    assert!(why.message.contains("ledger of accepted notes") && why.message.contains("not taken"), "{}", why.message);
    assert_eq!((propose.waiting(), ledger.entries().len()), (0, 0), "nothing is queued and nothing is recorded");
    let whole = propose.propose(&whole_params("w1")).unwrap_err();
    assert_eq!(whole.code, INTERNAL_ERROR);
    assert_eq!(propose.waiting(), 0);
    // once it can be written again, the same proposal is taken
    std::fs::remove_file(dir.join("led")).unwrap();
    propose.propose(&layout_params(1)).unwrap();
    assert_eq!(propose.waiting(), 1);
    assert_eq!(lines_of(&path).len(), 1);
}

// spec: EXT-289
#[test]
fn ext_289_a_damaged_ledger_is_kept_beside_itself_and_said_and_a_new_one_is_begun() {
    let dir = TestDir::new("ledger-damaged");
    let path = ledger_path(&dir);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let damaged = b"{\"add\":true,\"a\":\"Work\",\"i\":\"1\"}\nthis is not a line of the ledger\n{\"add\":true,\"a\":\"Work\",\"i\":\"2\"}\n".to_vec();
    std::fs::write(&path, &damaged).unwrap();
    let ledger = Ledger::open(&path);
    let broken: Vec<_> = std::fs::read_dir(path.parent().unwrap()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.contains(".broken-")).collect();
    assert_eq!(broken.len(), 1, "{broken:?}");
    assert_eq!(std::fs::read(path.with_file_name(&broken[0])).unwrap(), damaged, "the damaged file is kept as it was");
    assert!(!path.exists(), "the ledger is begun anew, and made at the first entry");
    let said = ledger.take_notices();
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].contains("damaged") && said[0].contains(&broken[0]), "{said:?}");
    assert!(ledger.take_notices().is_empty(), "said once");
    // it works as a new ledger
    ledger.accept(&key("Work", "3")).unwrap();
    assert_eq!(names(&Ledger::open(&path).begin_run("Work")), ["/3"]);
    // a ledger that is no text is damaged too
    let other = TestDir::new("ledger-damaged-bytes");
    let path = ledger_path(&other);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, [0xff, 0xfe, b'\n']).unwrap();
    let ledger = Ledger::open(&path);
    assert_eq!(ledger.take_notices().len(), 1);
    assert!(ledger.entries().is_empty() && ledger.accept(&key("Work", "1")).is_ok());
}

// spec: EXT-289
#[test]
fn ext_289_a_line_torn_by_a_stop_is_left_out_and_the_file_goes_on_from_a_clean_line() {
    let dir = TestDir::new("ledger-torn");
    let path = ledger_path(&dir);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, b"{\"add\":true,\"a\":\"Work\",\"i\":\"1\"}\n{\"add\":true,\"a\":\"Wo").unwrap();
    let ledger = Ledger::open(&path);
    assert!(ledger.take_notices().is_empty(), "a torn last line is no damage: that proposal was never answered");
    assert_eq!(ledger.entries(), [key("Work", "1")]);
    ledger.accept(&key("Work", "2")).unwrap();
    assert_eq!(names(&Ledger::open(&path).begin_run("Work")), ["/1", "/2"], "the new line did not grow onto the torn one");
    assert!(lines_of(&path).iter().all(|l| serde_json::from_str::<Value>(l).is_ok()), "{:?}", lines_of(&path));
}

// spec: EXT-289
#[test]
fn ext_289_a_ledger_that_cannot_be_read_is_left_alone_and_every_proposal_is_refused_with_words() {
    let dir = TestDir::new("ledger-unreadable");
    let path = ledger_path(&dir);
    // a folder where the file should be: reading it fails and it is not a missing file
    std::fs::create_dir_all(&path).unwrap();
    let (propose, ledger) = propose_with(&path);
    let why = propose.propose(&layout_params(1)).unwrap_err();
    assert!(why.message.contains("cannot be read") && why.message.contains("left as it is"), "{}", why.message);
    assert!(propose.propose(&whole_params("w1")).is_err());
    assert_eq!(propose.waiting(), 0);
    assert!(path.is_dir(), "never overwritten or renamed");
    assert!(std::fs::read_dir(path.parent().unwrap()).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().contains(".broken-")));
    assert_eq!(ledger.take_notices().len(), 1, "the person is told");
    assert!(ledger.begin_run("Work").is_empty());
    // a ledger that could not be checked for links is unusable in the same way
    let unusable = Ledger::unusable(&path, "a link");
    assert!(unusable.accept(&key("Work", "1")).unwrap_err().contains("a link"));
}

// spec: EXT-289
#[test]
fn ext_289_only_a_clean_run_drops_what_it_named_and_did_not_propose_again_and_any_other_run_drops_nothing() {
    let dir = TestDir::new("ledger-clean");
    let path = ledger_path(&dir);
    {
        let ledger = Ledger::open(&path);
        for id in ["1", "2", "3"] {
            ledger.accept(&key("Work", id)).unwrap();
        }
        ledger.accept(&key("Other", "9")).unwrap();
    }
    // the app was restarted: the entries come from the file
    let ledger = Ledger::open(&path);
    assert_eq!(names(&ledger.begin_run("Work")), ["/1", "/2", "/3"]);
    // the add-on proposes 2 again; a run that was not clean (cancelled, failed, one more page to come) drops nothing
    ledger.accept(&key("Work", "2")).unwrap();
    assert_eq!(ledger.end_run("Work", false), 0);
    assert_eq!(ledger.entries().len(), 4, "nothing dropped, nothing of the other account either");
    // the next run is clean: 1 and 3 were not proposed again (the items are gone) and are dropped; 2 waits to be written; the other account is not touched
    assert_eq!(names(&ledger.begin_run("Work")), ["/1", "/3"], "what a proposal of this session waits for is not named");
    assert_eq!(ledger.end_run("Work", true), 2);
    assert_eq!(ledger.entries(), [key("Other", "9"), key("Work", "2")]);
    let again = Ledger::open(&path);
    assert_eq!(again.entries(), [key("Other", "9"), key("Work", "2")], "the drops are in the file");
    // an entry that is proposed again and refused is kept by the clean run
    assert_eq!(names(&again.begin_run("Work")), ["/2"]);
    again.accept(&key("Work", "2")).unwrap();
    again.settle(&key("Work", "2"), false);
    assert_eq!(again.end_run("Work", true), 0);
    assert_eq!(again.entries().len(), 2);
    // an entry that is proposed again and written is gone by itself, and the end of the run does not count it twice
    assert_eq!(names(&again.begin_run("Work")), ["/2"]);
    again.accept(&key("Work", "2")).unwrap();
    again.settle(&key("Work", "2"), true);
    assert_eq!(again.end_run("Work", true), 0);
    assert_eq!(again.entries(), [key("Other", "9")]);
    // a run that was never begun drops nothing
    assert_eq!(again.end_run("Work", true), 0);
}

// spec: EXT-289
#[test]
fn ext_289_a_family_is_part_of_the_key_and_is_named_to_the_add_on_as_it_proposed() {
    let dir = TestDir::new("ledger-family");
    let ledger = Ledger::open(&ledger_path(&dir));
    let contact = Key { account: "Work".into(), family: "contact".into(), id: "7".into() };
    ledger.accept(&contact).unwrap();
    ledger.accept(&key("Work", "7")).unwrap();
    assert!(ledger.begin_run("Work").is_empty(), "both wait to be written in this session: they are not named");
    drop(ledger);
    // Shale ended before it wrote them
    let ledger = Ledger::open(&ledger_path(&dir));
    let named = ledger.begin_run("Work");
    assert_eq!(named, [PendingProposal { family: None, id: "7".into() }, PendingProposal { family: Some("contact".into()), id: "7".into() }]);
    ledger.settle(&contact, true);
    assert_eq!(ledger.entries(), [key("Work", "7")], "the contact is written, the ticket of the same number is not");
}

// spec: EXT-289
#[test]
fn ext_289_a_thousand_proposals_are_a_thousand_short_appends_and_the_file_is_compacted_when_it_is_mostly_dead_lines() {
    let dir = TestDir::new("ledger-compact");
    let path = ledger_path(&dir);
    let ledger = Ledger::open(&path);
    for n in 0..1000 {
        ledger.accept(&key("Work", &n.to_string())).unwrap();
    }
    assert_eq!(lines_of(&path).len(), 1000, "one line each, the file was not written again");
    ledger.compact();
    assert_eq!(lines_of(&path).len(), 1000, "nothing dead: nothing is rewritten");
    for n in 0..990 {
        ledger.settle(&key("Work", &n.to_string()), true);
    }
    assert_eq!(ledger.lines(), 1990, "a drop is a line too");
    ledger.compact();
    assert_eq!((ledger.lines(), lines_of(&path).len()), (10, 10), "rewritten from the ten that are left");
    assert_eq!(Ledger::open(&path).entries().len(), 10);
    // and appending goes on after the rewrite
    ledger.accept(&key("Work", "x")).unwrap();
    assert_eq!(Ledger::open(&path).entries().len(), 11);
}

// spec: EXT-289
#[test]
fn ext_289_a_run_is_told_at_most_the_most_entries_a_request_may_hold() {
    let dir = TestDir::new("ledger-cap");
    let path = ledger_path(&dir);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let text: String = (0..MAX_ENTRIES + 5).map(|n| format!("{{\"add\":true,\"a\":\"Work\",\"i\":\"{n:06}\"}}\n")).collect();
    std::fs::write(&path, text).unwrap();
    let ledger = Ledger::open(&path);
    assert_eq!(ledger.entries().len(), MAX_ENTRIES + 5);
    assert_eq!(ledger.begin_run("Work").len(), MAX_ENTRIES);
    // what was not named stays when the run is clean
    assert_eq!(ledger.end_run("Work", true), MAX_ENTRIES);
    assert_eq!(ledger.entries().len(), 5);
}

// spec: EXT-410
#[test]
fn ext_410_a_closed_ledger_accepts_nothing_and_never_writes_the_file_that_another_ledger_of_it_goes_on_with() {
    let dir = TestDir::new("ledger-closed");
    let path = ledger_path(&dir);
    let first = Ledger::open(&path);
    // many accepted and written proposals: the file is mostly dead lines, which the idle writer would compact
    for n in 0..40 {
        let k = key("Work", &n.to_string());
        first.accept(&k).unwrap();
        first.settle(&k, true);
    }
    let held = key("Work", "held");
    first.accept(&held).unwrap();
    assert!(first.lines() > first.entries().len() * 2 + SLACK_LINES, "the file would be compacted");
    // the services of its vault are bound to another addons folder: a new ledger of the same file is opened and takes a note
    first.close();
    let second = Ledger::open(&path);
    second.accept(&key("Work", "new")).unwrap();
    // (a newer proposal of the item whose older note the old writer is still writing: its entry is in the file already)
    second.accept(&held).unwrap();
    let before = lines_of(&path);
    first.compact();
    assert_eq!(lines_of(&path), before, "a rewrite from the closed ledger would lose the note of the new one");
    let refused = first.accept(&key("Work", "late")).unwrap_err();
    assert!(refused.contains("given up"), "{refused}");
    assert_eq!(lines_of(&path), before, "nothing was appended for it");
    // the old writer has written its older note, and a run of its time ends clean: the entry the newer proposal counts on stays in the file
    first.settle(&held, true);
    first.end_run("Work", true);
    assert_eq!(lines_of(&path), before, "a closed ledger drops nothing");
    assert_eq!(Ledger::open(&path).entries(), vec![held, key("Work", "new")]);
}
