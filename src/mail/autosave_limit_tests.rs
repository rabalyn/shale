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

// spec: MAIL-130
#[test]
fn every_kind_of_change_counts_for_the_limit_and_not_only_keys() {
    let _held = HeldClock::new();
    let (mut v, cfg, ob, _root) = view("limit-kinds");
    let att = |n: &str| compose::Att { name: n.into(), mime: "text/plain".into(), data: Arc::new(n.as_bytes().to_vec()), file: String::new() };
    let changes: Vec<Box<dyn Fn(&mut MailView)>> = vec![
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
