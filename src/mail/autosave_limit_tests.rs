//! The limit of the autosave of a mail draft (MAIL-130, #1458): saved 1.5 s after the last change, or at the latest 5 s after the first
//! change that is not saved. Every test holds the clock of the due times (`HeldClock`) and moves it with `scheduler::advance`, so no real time
//! passes (DEV-130). Held, the limit is an hour long (`app::autosave_limit`); the tests are written in terms of it. The saves are counted by
//! the outbox (`Outbox::draft_saves`), failed or not.

use crate::config::{Config, MailAccount};
use crate::mail::compose;
use crate::mail::compose_ui::{Ask, Compose, ComposeOut};
use crate::mail::outbox::{tests::temp, Outbox};
use crate::mail::ui::MailView;
use crate::scheduler;
use crate::ui_test_support::HeldClock;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

const SEC: Duration = Duration::from_secs(1);

fn account(id: &str) -> MailAccount {
    MailAccount { id: id.into(), smtp_host: "smtp.example.com".into(), from_name: id.into(), from_address: format!("{id}@example.com"), ..MailAccount::default() }
}

/// A mail view with an open outbox and a compose window of a draft with a recipient, in the accounts `a` and `b`.
fn view(tag: &str) -> (MailView, Config, Arc<Outbox>, test_dir::TestDir) {
    let root = temp(tag);
    let mut v = MailView::new(root.to_path_buf());
    let ob = Arc::new(Outbox::new(&root));
    v.outbox = Some(ob.clone());
    let mut d = compose::new_draft("a", "a", "a@example.com", "");
    d.to = "bob@example.com".into();
    v.compose = Some(Compose::new(d));
    let cfg = Config { mail_accounts: vec![account("a"), account("b")], ..Config::default() };
    (v, cfg, ob, root)
}

/// The person types one letter: what the compose window does for a key.
fn type_letter(v: &mut MailView) {
    let c = v.compose.as_mut().unwrap();
    c.draft.body.push('x');
    c.touch();
}

/// A frame later: the clock goes on by `by` and the tick runs.
fn frame(v: &mut MailView, cfg: &Config, by: Duration) {
    scheduler::advance(by);
    v.tick_local(cfg);
}

/// Types a letter and lets one second pass, `secs` times; the saves counted after each second.
fn type_for(v: &mut MailView, cfg: &Config, ob: &Outbox, secs: u64) -> Vec<usize> {
    (0..secs)
        .map(|_| {
            type_letter(v);
            frame(v, cfg, SEC);
            ob.draft_saves()
        })
        .collect()
}

fn limit_secs() -> u64 {
    crate::app::autosave_limit().as_secs()
}

fn on_disk(ob: &Outbox, account: &str, v: &MailView) -> compose::Draft {
    ob.load_draft(account, &v.compose.as_ref().unwrap().draft.id).unwrap().0
}

// spec: MAIL-130
#[test]
fn typing_without_a_pause_is_saved_at_the_limit_and_the_next_limit_counts_from_the_next_change() {
    let _held = HeldClock::new();
    let (mut v, cfg, ob, _root) = view("limit-steady");
    let limit = limit_secs();
    let saves = type_for(&mut v, &cfg, &ob, limit);
    assert!(saves[..limit as usize - 1].iter().all(|n| *n == 0), "a key every second moves the rest on for ever: nothing is saved before the limit");
    assert_eq!(saves[limit as usize - 1], 1, "saved at the limit, with the person still typing");
    assert_eq!(on_disk(&ob, "a", &v).body.len() as u64, limit, "everything typed until then");
    assert!(!v.compose.as_ref().unwrap().unsaved());
    // the next change is the first one that is not saved: the limit counts from it, not from the save
    let saves = type_for(&mut v, &cfg, &ob, limit);
    assert!(saves[..limit as usize - 1].iter().all(|n| *n == 1), "{saves:?}");
    assert_eq!(saves[limit as usize - 1], 2);
    assert_eq!(on_disk(&ob, "a", &v).body.len() as u64, 2 * limit);
}

// spec: MAIL-130
#[test]
fn a_pause_saves_once_and_there_is_no_second_save_without_a_change() {
    let _held = HeldClock::new();
    let (mut v, cfg, ob, _root) = view("limit-pause");
    type_letter(&mut v);
    frame(&mut v, &cfg, Duration::from_millis(1400));
    assert_eq!(ob.draft_saves(), 0, "1.4 s after the last change is too early");
    frame(&mut v, &cfg, Duration::from_millis(100));
    assert_eq!(ob.draft_saves(), 1, "1.5 s after the last change");
    for _ in 0..50 {
        frame(&mut v, &cfg, Duration::from_secs(100));
    }
    assert_eq!(ob.draft_saves(), 1, "nothing changed: nothing is saved again");
    type_letter(&mut v);
    frame(&mut v, &cfg, Duration::from_millis(1500));
    assert_eq!(ob.draft_saves(), 2, "a new change is saved after its own pause");
}

/// One kind of change the person makes in the compose window.
type Change = Box<dyn Fn(&mut MailView)>;

// spec: MAIL-130
#[test]
fn every_kind_of_change_counts_for_the_limit_and_not_only_keys() {
    let _held = HeldClock::new();
    let (mut v, cfg, ob, _root) = view("limit-kinds");
    let att = |n: &str| compose::Att { name: n.into(), mime: "text/plain".into(), data: Arc::new(n.as_bytes().to_vec()), file: String::new(), choice: None };
    let changes: Vec<Change> = vec![
        Box::new(|v| {
            let c = v.compose.as_mut().unwrap();
            c.draft.cc = "carol@example.com".into();
            c.touch();
        }),
        Box::new(|v| {
            let c = v.compose.as_mut().unwrap();
            c.draft.subject = "Plans".into();
            c.touch();
        }),
        Box::new({
            let (one, two) = (att("one.txt"), att("two.txt"));
            move |v| {
                let c = v.compose.as_mut().unwrap();
                c.add_attachment(one.clone()).unwrap();
                c.add_attachment(two.clone()).unwrap();
            }
        }),
        Box::new(|v| {
            let c = v.compose.as_mut().unwrap();
            c.draft.sign = true;
            c.touch();
        }),
    ];
    let limit = limit_secs();
    // one change of another kind each second, none of them a key; the second-last is an attachment taken away, the last the sender
    for i in 0..limit {
        match changes.get(i as usize) {
            Some(change) => change(&mut v),
            None if i + 2 == limit => v.apply_compose_out(&cfg, ComposeOut { remove_att: Some(0), ..Default::default() }),
            None if i + 1 == limit => v.apply_compose_out(&cfg, ComposeOut { account: Some("b".into()), ..Default::default() }),
            None => v.compose.as_mut().unwrap().touch(),
        }
        frame(&mut v, &cfg, SEC);
        assert_eq!(ob.draft_saves(), usize::from(i + 1 == limit), "second {i}");
    }
    let d = on_disk(&ob, "b", &v);
    assert_eq!((d.cc.as_str(), d.subject.as_str(), d.sign, d.account.as_str()), ("carol@example.com", "Plans", true, "b"));
    assert_eq!(d.attachments.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["two.txt"]);
}

// spec: MAIL-130, PERF-025
#[test]
fn a_save_that_fails_while_the_person_goes_on_typing_is_tried_after_longer_and_longer_waits_and_a_success_starts_everything_again() {
    let _held = HeldClock::new();
    let (mut v, cfg, ob, _root) = view("limit-failing");
    ob.crash_at_step(0);
    let limit = limit_secs();
    let saves = type_for(&mut v, &cfg, &ob, limit);
    assert_eq!((saves[limit as usize - 2], saves[limit as usize - 1]), (0, 1), "the first try is at the limit");
    let message = v.compose.as_ref().unwrap().error.clone().expect("the person is told");
    assert!(message.starts_with("The draft could not be saved"), "{message}");
    // typing goes on: the tries are 1, 2, 4, 8, 16, 30 and 30 s apart, not one at every key or frame
    let mut tries = vec![0];
    let mut seen = 1;
    for s in 1..=95u64 {
        type_letter(&mut v);
        frame(&mut v, &cfg, SEC);
        if ob.draft_saves() > seen {
            seen = ob.draft_saves();
            tries.push(s);
        }
    }
    assert_eq!(tries, [0, 1, 3, 7, 15, 31, 61, 91]);
    assert!(v.compose.as_ref().unwrap().unsaved(), "nothing of it is on disk");
    // the person stops: a pause is a new try, which fails again; the disk is well after that and the next try succeeds and takes the message away
    type_letter(&mut v);
    let before = ob.draft_saves();
    frame(&mut v, &cfg, Duration::from_millis(1500));
    assert_eq!(ob.draft_saves(), before + 1, "the pause after the last change is a try");
    assert!(v.compose.as_ref().unwrap().error.is_some());
    ob.no_crash();
    frame(&mut v, &cfg, SEC);
    assert_eq!(ob.draft_saves(), before + 2, "a second after the failure of this change");
    let c = v.compose.as_ref().unwrap();
    assert!(!c.unsaved() && c.error.is_none(), "saved, and the message of the failure is gone: {:?}", c.error);
    // as at the start: a change is saved after its pause, whatever failed before
    type_letter(&mut v);
    frame(&mut v, &cfg, Duration::from_millis(1500));
    assert_eq!(ob.draft_saves(), before + 3);
    assert_eq!(on_disk(&ob, "a", &v).body.len() as u64, limit + 97);
}

// spec: MAIL-130
#[test]
fn nothing_is_saved_while_a_question_is_open_or_a_send_has_begun_and_the_change_is_saved_when_they_end() {
    let _held = HeldClock::new();
    let (mut v, cfg, ob, _root) = view("limit-guards");
    let limit = limit_secs();
    v.compose.as_mut().unwrap().ask = Some(Ask::Close);
    type_letter(&mut v);
    frame(&mut v, &cfg, Duration::from_secs(limit + 10));
    assert_eq!(ob.draft_saves(), 0, "a question is open over the compose view");
    v.compose.as_mut().unwrap().ask = None;
    frame(&mut v, &cfg, Duration::from_millis(1));
    assert_eq!(ob.draft_saves(), 1, "the question is over and the change is long due");
    // signing or encrypting is going on in a job: the mail is on its way to the outbox, a draft saved now would come back stale
    type_letter(&mut v);
    v.compose.as_mut().unwrap().crypting = Some(Arc::new(AtomicBool::new(false)));
    frame(&mut v, &cfg, Duration::from_secs(limit + 10));
    assert_eq!(ob.draft_saves(), 1, "a send has begun");
    v.compose.as_mut().unwrap().crypting = None;
    frame(&mut v, &cfg, Duration::from_millis(1));
    assert_eq!(ob.draft_saves(), 2);
}

// spec: MAIL-130
#[test]
fn what_is_unsaved_is_saved_before_a_send_waits_for_gnupg() {
    let _held = HeldClock::new();
    let (mut v, mut cfg, ob, _root) = view("limit-crypt-send");
    cfg.mail_accounts[0].pgp_key = "0123456789ABCDEF0123456789ABCDEF01234567".into();
    {
        let c = v.compose.as_mut().unwrap();
        c.draft.subject = "Hello".into();
        c.draft.body = "typed just before Send".into();
        c.draft.sign = true;
        c.touch();
    }
    assert_eq!(ob.draft_saves(), 0);
    v.apply_compose_out(&cfg, ComposeOut { send: true, ..Default::default() });
    // the answer of the job is taken in by a later tick, so the send is still going on here, however fast the job was
    assert!(v.compose.as_ref().unwrap().crypting.is_some(), "{:?}", v.compose.as_ref().unwrap().error);
    assert_eq!(ob.draft_saves(), 1, "a passphrase dialog may stay open for long: the text is on disk before it");
    assert_eq!(on_disk(&ob, "a", &v).body, "typed just before Send");
}

// spec: MAIL-130
#[test]
fn a_draft_that_was_discarded_or_sent_is_not_saved_again() {
    let _held = HeldClock::new();
    let limit = limit_secs();
    // discarded: it is put in the trash folder once, then no frame brings it back
    let (mut v, cfg, ob, _root) = view("limit-discard");
    type_for(&mut v, &cfg, &ob, 3);
    v.apply_compose_out(&cfg, ComposeOut { discard_and_close: true, ..Default::default() });
    assert!(v.compose.is_none() && ob.list_drafts(None).is_empty());
    let saves = ob.draft_saves();
    for _ in 0..3 {
        frame(&mut v, &cfg, Duration::from_secs(limit + 10));
    }
    assert_eq!((ob.draft_saves(), ob.list_drafts(None).len()), (saves, 0), "a discarded draft stays discarded");
    // sent: the mail is in the outbox and no draft of it is written after that
    let (mut v, cfg, ob, _root) = view("limit-sent");
    {
        let c = v.compose.as_mut().unwrap();
        c.draft.subject = "Hello".into();
        c.draft.body = "some words".into();
        c.touch();
    }
    v.apply_compose_out(&cfg, ComposeOut { send: true, ..Default::default() });
    assert!(v.compose.is_none(), "{:?}", v.compose.as_ref().map(|c| &c.error));
    assert_eq!(ob.list(None).len(), 1);
    let saves = ob.draft_saves();
    for _ in 0..3 {
        frame(&mut v, &cfg, Duration::from_secs(limit + 10));
    }
    assert_eq!((ob.draft_saves(), ob.list_drafts(None).len()), (saves, 0), "a sent mail is not a draft again");
}

/// A file where the folder of today's trash for drafts has to be, so that putting a draft away fails (nothing is moved); removing it heals it.
fn block_trash(root: &Path) -> PathBuf {
    let dir = root.join(".trash").join(crate::today::today_string());
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("drafts"), b"in the way").unwrap();
    dir.join("drafts")
}

// spec: MAIL-130, MAIL-256
// Take out `c.retry.clear();` in the `Ok(())` arm of `MailView::compose_save`: the first unsaved change stays the start of the limit, every frame after the first save is due and the counts are not one per limit.
// Take out `c.saved_rev = Some(c.rev);` there: the draft stays unsaved and is saved at every frame.
// Take out the `c.settle_old_copies(…)` call there: the old copy is not put away at the save after the trash is free again and the last assertions fail.
#[test]
fn a_waiting_old_copy_after_a_change_of_from_does_not_stop_or_delay_the_saves_at_the_limit() {
    let _held = HeldClock::new();
    // the day of the trash folder does not change while the test runs
    let _day = crate::time::pin_now(crate::time::now());
    let (mut v, cfg, ob, root) = view("limit-old-copy");
    let limit = limit_secs();
    type_letter(&mut v);
    frame(&mut v, &cfg, Duration::from_millis(1500));
    assert_eq!(ob.draft_saves(), 1, "saved under a after the pause");
    let id = v.compose.as_ref().unwrap().draft.id.clone();
    let old = root.join("drafts").join("a").join(format!("{id}.json"));
    assert!(old.is_file());
    // the sender is changed to b while the old copy under a cannot be put away
    let block = block_trash(&root);
    {
        let c = v.compose.as_mut().unwrap();
        c.draft.account = "b".into();
        c.touch();
    }
    for round in 1..=3usize {
        let saves = type_for(&mut v, &cfg, &ob, limit);
        assert!(saves[..limit as usize - 1].iter().all(|n| *n == round), "round {round}: nothing before the limit: {saves:?}");
        assert_eq!(saves[limit as usize - 1], round + 1, "round {round}: one save at the limit, though the old copy waits");
        assert_eq!(on_disk(&ob, "b", &v).body.len() as u64, 1 + round as u64 * limit, "round {round}: everything typed is on disk under b");
        let c = v.compose.as_ref().unwrap();
        assert!(!c.unsaved() && c.old_copies.len() == 1 && c.notes.len() == 1, "round {round}: {:?}", c.notes);
        assert!(old.is_file(), "round {round}: the old copy is as it was");
    }
    // the trash is free again: the next save puts the old copy away
    std::fs::remove_file(block).unwrap();
    let saves = type_for(&mut v, &cfg, &ob, limit);
    assert_eq!((saves[limit as usize - 2], saves[limit as usize - 1]), (4, 5), "{saves:?}");
    assert!(!old.exists(), "the old copy went at that save");
    assert!(ob.list_drafts(Some("a")).is_empty());
    let c = v.compose.as_ref().unwrap();
    assert!(c.old_copies.is_empty() && c.notes.is_empty(), "{:?}", c.notes);
    assert_eq!(on_disk(&ob, "b", &v).body.len() as u64, 1 + 4 * limit);
}

// spec: MAIL-130, MAIL-255
// Take out the `self.compose_save();` in the autosave `if` of `MailView::tick_local`: nothing is saved at the limit and the assertions on the saves fail.
// Make `autosave_due` return false while `self.is_away(..)` is true (a guard on the account): the same.
#[test]
fn the_limit_holds_when_the_account_of_the_draft_is_not_in_the_settings_any_more() {
    let _held = HeldClock::new();
    let (mut v, _cfg, ob, _root) = view("limit-away");
    let gone = Config::default();
    let limit = limit_secs();
    let mut saves = vec![];
    for _ in 0..limit {
        type_letter(&mut v);
        scheduler::advance(SEC);
        v.tick(&gone, false);
        saves.push(ob.draft_saves());
    }
    assert!(v.is_away("a"), "the account is not in the settings");
    assert!(saves[..limit as usize - 1].iter().all(|n| *n == 0), "{saves:?}");
    assert_eq!(saves[limit as usize - 1], 1, "saved at the limit, with the account away");
    assert_eq!(on_disk(&ob, "a", &v).body.len() as u64, limit, "under its own account id");
    let drafts = ob.list_drafts(None);
    assert_eq!(drafts.iter().map(|d| d.account.as_str()).collect::<Vec<_>>(), ["a"], "it is in the list of drafts");
    // and again a limit later
    for _ in 0..limit {
        type_letter(&mut v);
        scheduler::advance(SEC);
        v.tick(&gone, false);
    }
    assert_eq!(ob.draft_saves(), 2);
    assert_eq!(on_disk(&ob, "a", &v).body.len() as u64, 2 * limit);
}

// spec: MAIL-130, MAIL-201
// Add `&& c.autosave_due(scheduler::now())` to the guard `Some(c) if c.unsaved() && c.has_content()` of `MailView::flush_draft`: closing waits for the rest or the limit and the draft is not saved.
// Make `flush_draft` return `Ok(())` while `c.ask.is_some()` or `c.crypting.is_some()`: those two cases fail.
#[test]
fn closing_saves_what_is_unsaved_at_once_whatever_wait_is_running() {
    for case in ["plain", "retry wait", "crypting", "question"] {
        let _held = HeldClock::new();
        let (mut v, cfg, ob, _root) = view(&format!("limit-flush-{}", case.len()));
        match case {
            "retry wait" => {
                // a save fails, the person types again at once: the wait of the failure is still running
                ob.crash_at_step(0);
                type_letter(&mut v);
                frame(&mut v, &cfg, Duration::from_millis(1500));
                assert_eq!(ob.draft_saves(), 1, "{case}: the try failed");
                assert!(v.compose.as_ref().unwrap().error.is_some());
                ob.no_crash();
                type_letter(&mut v);
                frame(&mut v, &cfg, Duration::ZERO);
                assert_eq!(ob.draft_saves(), 1, "{case}: the wait is running: no frame saves");
            }
            "crypting" => v.compose.as_mut().unwrap().crypting = Some(Arc::new(AtomicBool::new(false))),
            "question" => v.compose.as_mut().unwrap().ask = Some(Ask::Close),
            _ => {}
        }
        type_letter(&mut v);
        // neither 1.5 s nor the limit have passed
        scheduler::advance(Duration::from_millis(300));
        let before = ob.draft_saves();
        assert!(v.compose.as_ref().unwrap().unsaved(), "{case}");
        assert_eq!(v.flush_draft(), Ok(()), "{case}");
        assert_eq!(ob.draft_saves(), before + 1, "{case}: one save, at once");
        assert!(!v.compose.as_ref().unwrap().unsaved(), "{case}");
        let typed = if case == "retry wait" { 3 } else { 1 };
        assert_eq!(on_disk(&ob, "a", &v).body.len(), typed, "{case}: everything typed is on disk");
    }
}
