//! A mail that is queued is said to be queued (MAIL-257, #1538): `Outbox::queue` answers `Ok` once the entry is on disk as `Queued`, whatever happens to the draft's
//! files afterwards, and the window closes and says what stayed. Every failure of the outbox is made with its fault hooks (`crash_at_step`, `fail_after_next_item_write`).

use crate::config::{Config, MailAccount};
use crate::mail::compose::{self, Att, Built, Draft};
use crate::mail::compose_ui::Compose;
use crate::mail::outbox::tests::{draft, temp, DATE, NOW};
use crate::mail::outbox::{Item, Outbox, Outcome, State};
use crate::mail::ui::MailView;
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn two_atts() -> Vec<Att> {
    vec![Att { name: "a.txt".into(), mime: "text/plain".into(), data: Arc::new(b"one".to_vec()), ..Att::default() }, Att { name: "b.bin".into(), mime: "application/octet-stream".into(), data: Arc::new(vec![7, 8, 9]), ..Att::default() }]
}

fn built(d: &Draft) -> Built {
    compose::build(d, &compose::BuildOptions { now: NOW, ..compose::BuildOptions::default() }).unwrap()
}

/// The files of the draft `id` that are in the drafts folder of the account.
fn stayed(root: &Path, account: &str, id: &str) -> Vec<String> {
    let dir = root.join("drafts").join(account);
    let Ok(rd) = std::fs::read_dir(dir) else { return vec![] };
    rd.flatten().filter_map(|e| e.file_name().to_str().map(String::from)).filter(|n| n.starts_with(id)).collect()
}

fn is_queued(ob: &Outbox, account: &str, id: &str) -> bool {
    ob.get(account, id).is_some_and(|i| i.state == State::Queued)
}

/// What every run of `queue` must hold, whatever step failed. `whole_draft`: an answer that is an error leaves the whole draft (not so after an `Undone` entry).
fn check_run(root: &Path, ob: &Outbox, d: &Draft, r: &Result<Item, String>, whole_draft: bool, what: &str) {
    let left = stayed(root, &d.account, &d.id);
    let queued = is_queued(ob, &d.account, &d.id);
    match r {
        Ok(item) => {
            assert!(queued, "{what}: an Ok answer and no Queued entry");
            assert_eq!(item.draft_left.is_some(), !left.is_empty(), "{what}: draft_left is set exactly when something of the draft stayed: {left:?} {:?}", item.draft_left);
        }
        Err(e) if e.contains("not known") => {}
        Err(e) => {
            assert!(!queued, "{what}: the answer says nothing is queued ({e}), but the entry is Queued");
            if whole_draft {
                let (back, problems) = ob.load_draft(&d.account, &d.id).unwrap_or_else(|e| panic!("{what}: the draft is not whole: {e}"));
                assert!(problems.is_empty() && back.attachments.len() == 2, "{what}: {problems:?}");
            } else {
                let whole = ob.load_draft(&d.account, &d.id).is_ok_and(|(b, p)| p.is_empty() && b.attachments.len() == 2);
                assert!(whole || ob.get(&d.account, &d.id).is_some_and(|i| i.state == State::Undone), "{what}: neither a whole draft nor the Undone entry");
            }
        }
    }
    // a draft whose JSON stayed is listed: its attachments stay with it
    if left.contains(&format!("{}.json", d.id)) {
        let atts = root.join("drafts").join(&d.account).join(format!("{}.att", d.id));
        assert_eq!(std::fs::read_dir(&atts).map(|r| r.count()).unwrap_or(0), 2, "{what}: a listed draft lost an attachment");
    }
}

// spec: MAIL-257, MAIL-132, #1538
// Put `?` back on the `put_away_draft_after_queue` call of `Outbox::queue` (a failed put-away answers Err again): an Err with a Queued entry, and the assertion fails.
// Make `put_away_draft_after_queue` go on after a failed JSON (drop the `break`): a draft that is still listed loses its attachments.
#[test]
fn mail_257_a_failure_at_every_step_of_queueing_is_never_told_wrongly() {
    let mut done = false;
    for n in 0..40 {
        let root = temp(&format!("q257-{n}"));
        let ob = Outbox::new(&root);
        let mut d = draft("acct1", "S", "UNIQUE-257");
        d.attachments = two_atts();
        ob.save_draft(&d, NOW).unwrap();
        ob.crash_at_step(n);
        let r = ob.queue(&d, &built(&d), NOW, NOW + 10, DATE);
        ob.no_crash();
        check_run(&root, &ob, &d, &r, true, &format!("step {n}"));
        if r.as_ref().is_ok_and(|i| i.draft_left.is_none()) {
            done = true;
            break;
        }
    }
    assert!(done, "a run without a failure was reached");
}

// spec: MAIL-257, MAIL-134, #1538
// The same two lines as above, with an `Undone` entry there before (the queue saves the draft, puts the entry away, writes the new entry).
#[test]
fn mail_257_a_failure_at_every_step_of_queueing_after_an_undone_entry_is_never_told_wrongly() {
    let mut done = false;
    for n in 0..40 {
        let root = temp(&format!("q257-undone-{n}"));
        let ob = Outbox::new(&root);
        let mut d = draft("acct1", "Subject", "UNIQUE-257-undone");
        d.attachments = two_atts();
        let item = ob.queue(&d, &built(&d), NOW, NOW + 10, DATE).unwrap();
        std::fs::remove_file(root.join("outbox").join("acct1").join(format!("{}.att", d.id)).join(&item.draft.attachments[0].file)).unwrap();
        assert!(ob.undo("acct1", &d.id, NOW + 1, DATE).is_err());
        assert_eq!(ob.get("acct1", &d.id).unwrap().state, State::Undone);
        ob.crash_at_step(n);
        let r = ob.queue(&d, &built(&d), NOW + 5, NOW + 5, DATE);
        ob.no_crash();
        check_run(&root, &ob, &d, &r, false, &format!("undone, step {n}"));
        if r.as_ref().is_ok_and(|i| i.draft_left.is_none()) {
            done = true;
            break;
        }
    }
    assert!(done);
}

// spec: MAIL-257, #1538
// Make `put_away_draft_after_queue` stop at the first failure whatever it is (always `break`): the attachments of a draft whose JSON is away stay behind although only the message file could not go.
#[test]
fn mail_257_a_draft_whose_json_is_away_loses_its_other_files_even_when_one_of_them_cannot_go() {
    let root = temp("q257-eml");
    let ob = Outbox::new(&root);
    let mut d = draft("acct1", "S", "text");
    d.attachments = two_atts();
    ob.save_draft(&d, NOW).unwrap();
    // steps: 0 and 1 the attachments, 2 the message, 3 the entry (the commit); 4 the draft's JSON, 5 its message file, 6 its attachments go to the trash: only step 5 fails
    ob.fail_only_step(5);
    let item = ob.queue(&d, &built(&d), NOW, NOW + 10, DATE).unwrap();
    ob.no_crash();
    assert!(item.draft_left.is_some());
    assert_eq!(stayed(&root, "acct1", &d.id), [format!("{}.eml", d.id)], "only the file that could not go stays");
    assert!(ob.list_drafts(None).is_empty(), "no JSON: nothing is listed");
}

/// A mail window with the draft saved (two attachments) in the account `a`.
fn world(tag: &str) -> (MailView, Config, Arc<Outbox>, test_dir::TestDir) {
    let root = temp(tag);
    let mut v = MailView::new(root.to_path_buf());
    let ob = Arc::new(Outbox::new(&root));
    v.outbox = Some(ob.clone());
    let mut d = compose::new_draft("a", "a", "a@example.com", "");
    d.to = "bob@example.com".into();
    d.subject = "S".into();
    d.body = "Hello Bob".into();
    d.attachments = two_atts();
    ob.save_draft(&d, NOW).unwrap();
    v.compose = Some(Compose::new(d));
    let account = MailAccount { id: "a".into(), smtp_host: "smtp.example.com".into(), from_name: "a".into(), from_address: "a@example.com".into(), ..MailAccount::default() };
    (v, Config { mail_accounts: vec![account], ..Config::default() }, ob, root)
}

fn drafts_folder(root: &Path) -> PathBuf {
    root.join("drafts").join("a")
}

/// What the window must show after a run, whichever step failed (`plain`: the way of a plain mail, else the way of `Event::Queued`).
fn check_window(v: &MailView, ob: &Outbox, root: &Path, id: &str, plain: bool, what: &str) {
    let left = stayed(root, "a", id);
    let lines: Vec<&String> = v.problems.iter().filter(|p| p.contains("The mail is queued")).collect();
    if is_queued(ob, "a", id) {
        assert!(v.compose.is_none(), "{what}: the window of a queued mail closes");
        assert_eq!(lines.len(), usize::from(!left.is_empty()), "{what}: one line when something of the draft stayed: {:?}", v.problems);
        if let Some(l) = lines.first() {
            assert!(l.contains(&drafts_folder(root).display().to_string()) && l.contains("do not send it again"), "{what}: {l}");
        }
        assert!(v.problems.iter().all(|p| !p.contains("could not be put in the outbox")), "{what}: {:?}", v.problems);
        assert_eq!(ob.list(None).len(), 1, "{what}: queued once");
        assert!(ob.begin_send("a", id, i64::MAX / 2).is_ok(), "{what}: it is sent");
        assert!(ob.begin_send("a", id, i64::MAX / 2).is_err(), "{what}: and only once");
    } else {
        let c = v.compose.as_ref().unwrap_or_else(|| panic!("{what}: nothing is queued, so the window stays"));
        let error = c.error.clone().unwrap_or_default();
        assert!(!error.is_empty() && (!plain || error.contains("could not be put in the outbox")), "{what}: {error}");
        assert!(lines.is_empty(), "{what}: no line about a queued mail: {:?}", v.problems);
        assert!(ob.list(None).iter().all(|i| i.state != State::Queued), "{what}");
    }
}

// spec: MAIL-257, MAIL-132, #1538
// Take out the `if let Some(why) = &item.draft_left` block of `MailView::finish_queued`: the window closes and says nothing. Put `?` back in `Outbox::queue` (see the first test): the window says "could not be put in the outbox".
#[test]
fn mail_257_the_window_of_a_mail_that_is_queued_closes_whichever_step_failed_after_the_entry() {
    for plain in [true, false] {
        let mut done = false;
        for n in 0..20 {
            let (mut v, cfg, ob, root) = world(&format!("w257-{plain}-{n}"));
            let id = v.compose.as_ref().unwrap().draft.id.clone();
            ob.crash_at_step(n);
            if plain {
                v.compose_send(&cfg);
            } else {
                let draft = v.compose.as_ref().unwrap().draft.clone();
                match crate::mail::send::queue_draft(&ob, &cfg.mail_accounts[0], &draft, 10, crate::time::now(), &crate::today::today_string()) {
                    Ok(item) => v.queued_ok(item),
                    Err(e) => v.queue_failed(e),
                }
            }
            ob.no_crash();
            check_window(&v, &ob, &root, &id, plain, &format!("plain {plain}, step {n}"));
            if v.compose.is_none() && v.problems.is_empty() {
                done = true;
                break;
            }
        }
        assert!(done, "plain {plain}");
    }
}

// spec: MAIL-257, MAIL-253, #1538
// Make `queued_ok` call `finish_queued` before it takes the mail back: the window closes and the line says the mail is queued, though it was taken back.
#[test]
fn mail_257_a_mail_that_is_taken_back_for_files_added_late_says_nothing_about_a_queued_mail() {
    for n in 0..20 {
        let (mut v, cfg, ob, root) = world(&format!("w257-late-{n}"));
        let id = v.compose.as_ref().unwrap().draft.id.clone();
        ob.crash_at_step(n);
        let r = crate::mail::send::queue_draft(&ob, &cfg.mail_accounts[0], &v.compose.as_ref().unwrap().draft.clone(), 10, crate::time::now(), &crate::today::today_string());
        ob.no_crash();
        let Ok(item) = r else { continue };
        let was_left = item.draft_left.is_some();
        v.compose.as_mut().unwrap().stopped_by_files = true;
        v.queued_ok(item);
        assert!(v.compose.is_some(), "step {n}: the window stays");
        assert!(v.problems.iter().all(|p| !p.contains("The mail is queued")), "step {n}: {:?}", v.problems);
        assert!(!is_queued(&ob, "a", &id), "step {n}: taken back");
        let (back, problems) = ob.load_draft("a", &id).unwrap();
        assert!(problems.is_empty() && back.attachments.len() == 2, "step {n} (draft left: {was_left})");
        assert!(stayed(&root, "a", &id).contains(&format!("{id}.json")));
    }
}

/// A draft queued with a fault after the commit, so that its files stay in `drafts/`.
fn left_over(tag: &str) -> (test_dir::TestDir, Outbox, Draft) {
    let root = temp(tag);
    let ob = Outbox::new(&root);
    let d = draft("acct1", "S", "UNIQUE-left");
    ob.save_draft(&d, NOW).unwrap();
    // steps of the queue: 0 .eml, 1 entry JSON (the commit), 2 the draft's JSON goes to the trash
    ob.crash_at_step(2);
    let item = ob.queue(&d, &built(&d), NOW, NOW, DATE).unwrap();
    ob.no_crash();
    assert!(item.draft_left.is_some() && ob.list_drafts(None).len() == 1);
    (root, ob, d)
}

// spec: MAIL-257, MAIL-132, #1538
// Take out the `if item.state != State::Undone && …` block of `Outbox::discard`: the entry goes and the draft is still there, to be opened and sent a second time.
#[test]
fn mail_257_a_draft_that_stayed_cannot_send_the_mail_again_neither_beside_its_entry_nor_after_it_was_dismissed() {
    let (root, ob, d) = left_over("d257");
    // opened from Drafts: saving and sending are refused while the entry is there
    let (loaded, _) = ob.load_draft("acct1", &d.id).unwrap();
    assert!(ob.save_draft(&loaded, NOW + 1).is_err_and(|e| e.contains("already")));
    assert!(ob.queue(&loaded, &built(&loaded), NOW + 1, NOW + 1, DATE).is_err_and(|e| e.contains("already")));
    ob.begin_send("acct1", &d.id, NOW + 99).unwrap();
    ob.finish("acct1", &d.id, Outcome::Sent, NOW + 100).unwrap();
    // dismissed, but the draft cannot be put away: the entry stays and the reason is told
    ob.crash_at_step(0);
    let e = ob.discard("acct1", &d.id, DATE).unwrap_err();
    ob.no_crash();
    assert!(e.contains("old draft"), "{e}");
    assert!(ob.get("acct1", &d.id).is_some() && ob.list_drafts(None).len() == 1);
    // dismissed: the stale draft goes with it, so nothing is left to send a second time
    ob.discard("acct1", &d.id, DATE).unwrap();
    assert!(ob.get("acct1", &d.id).is_none() && ob.list_drafts(None).is_empty());
    assert!(ob.load_draft("acct1", &d.id).is_err());
    assert!(std::fs::read_dir(root.join(".trash")).is_ok(), "put in the local trash, not deleted");
}

// spec: MAIL-257, MAIL-134, #1538
// Take out the `item.state != State::Undone` test in `Outbox::discard`: the draft of an `Undone` mail (the mail itself) goes to the trash.
#[test]
fn mail_257_the_draft_of_an_undone_mail_is_never_put_away_by_a_dismissal() {
    let root = temp("d257-undone");
    let ob = Outbox::new(&root);
    let mut d = draft("acct1", "S", "UNIQUE-undone-keep");
    d.attachments = two_atts();
    let item = ob.queue(&d, &built(&d), NOW, NOW + 10, DATE).unwrap();
    std::fs::remove_file(root.join("outbox").join("acct1").join(format!("{}.att", d.id)).join(&item.draft.attachments[0].file)).unwrap();
    assert!(ob.undo("acct1", &d.id, NOW + 1, DATE).is_err());
    ob.save_draft(&d, NOW + 2).unwrap();
    ob.discard("acct1", &d.id, DATE).unwrap();
    assert!(ob.get("acct1", &d.id).is_none());
    assert!(ob.load_draft("acct1", &d.id).is_ok_and(|(b, p)| p.is_empty() && b.attachments.len() == 2));
}

// spec: MAIL-257, MAIL-130, #1538
// Take out the second loop of `Outbox::recover` (the drafts that have the id of a mail in the outbox): the left-over draft stays for ever.
#[test]
fn mail_257_the_start_up_check_puts_the_left_over_draft_away_and_reports_it_when_it_cannot() {
    let (root, _ob, d) = left_over("r257");
    let ob = Outbox::new(&root);
    ob.crash_at_step(0);
    let r = ob.recover(NOW + 1, DATE).unwrap();
    ob.no_crash();
    assert_eq!((r.drafts_superseded, r.failed.len()), (0, 1), "{r:?}");
    assert_eq!(ob.list_drafts(None).len(), 1, "it stays when it cannot go");
    let r = ob.recover(NOW + 2, DATE).unwrap();
    assert_eq!((r.drafts_superseded, r.failed.len()), (1, 0), "{r:?}");
    assert!(ob.list_drafts(None).is_empty());
    assert!(is_queued(&ob, "acct1", &d.id) && ob.begin_send("acct1", &d.id, NOW + 99).is_ok());
}

// spec: MAIL-257, MAIL-132, #1538
// Take out the `#[serde(skip)]` of `Item::draft_left`: the field is in the JSON of the entry and the key list changes.
#[test]
fn mail_257_the_entry_on_disk_does_not_hold_the_new_field_and_an_old_entry_reads() {
    let (root, ob, d) = left_over("e257");
    let path = root.join("outbox").join("acct1").join(format!("{}.json", d.id));
    let bytes = std::fs::read(&path).unwrap();
    let v: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let mut keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
    keys.sort_unstable();
    let mut old = vec!["version", "id", "account", "state", "error", "created", "send_after", "sent_at", "message_id", "from", "recipients", "subject", "copy_done", "draft"];
    old.sort_unstable();
    assert_eq!(keys, old, "the same keys as before");
    // an entry written by the old version has no such key and reads, with no reason set
    let read = ob.get("acct1", &d.id).unwrap();
    assert_eq!(read.draft_left, None);
    // the field set in memory is not written either: the bytes are the same
    let mut with = read.clone();
    with.draft_left = Some("why".into());
    assert_eq!(serde_json::to_vec_pretty(&with).unwrap(), serde_json::to_vec_pretty(&read).unwrap());
    // a key of that name on disk is not read
    let mut forged = v.clone();
    forged["draft_left"] = "x".into();
    assert_eq!(serde_json::from_value::<Item>(forged).unwrap().draft_left, None);
}

// spec: MAIL-257, MAIL-132, #1538
// Take out the `match self.find_item(…)` look in `Outbox::queue` after a failed `write_item` (return the error at once): an entry that is in place is said not to be queued.
// Return `Err(e)` for `Found::Unreadable` there: the damaged entry is said to be "not queued" although it may be a mail.
#[test]
fn mail_257_a_write_of_the_entry_that_fails_after_the_file_is_in_place_is_judged_by_the_disk() {
    // in place and whole: queued, as after a success
    let root = temp("f257-whole");
    let ob = Outbox::new(&root);
    let d = draft("acct1", "S", "text");
    ob.save_draft(&d, NOW).unwrap();
    ob.fail_after_next_item_write(b"");
    let item = ob.queue(&d, &built(&d), NOW, NOW, DATE).unwrap();
    assert_eq!(item.draft_left, None);
    assert!(is_queued(&ob, "acct1", &d.id) && ob.list_drafts(None).is_empty(), "the draft is put away as after a success");
    assert!(ob.begin_send("acct1", &d.id, NOW + 1).is_ok());
    // in place and damaged: not known, and nothing is touched
    let root = temp("f257-damaged");
    let ob = Outbox::new(&root);
    let d = draft("acct1", "S", "text");
    ob.save_draft(&d, NOW).unwrap();
    ob.fail_after_next_item_write(b"{broken");
    let e = ob.queue(&d, &built(&d), NOW, NOW, DATE).unwrap_err();
    assert!(e.contains("not known") && e.contains("Sent"), "{e}");
    assert_eq!(ob.list_drafts(None).len(), 1, "the draft stays");
    assert_eq!(std::fs::read(root.join("outbox").join("acct1").join(format!("{}.json", d.id))).unwrap(), b"{broken");
}
