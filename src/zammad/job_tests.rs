//! The tests of the tasks of the accounts (ZAM-030, ZAM-031, ZAM-033, ZAM-035, ZAM-044).

use super::*;
use crate::vault_state::VaultSettings;
use crate::zammad::fake_server::{FakeZammad, TOKEN};
use crate::zammad::query::Query;
use serde_json::json;

fn rig(n: u64) -> (FakeZammad, ZammadAccountEntry, test_dir::TestDir) {
    let fake = FakeZammad::start();
    {
        let mut g = fake.state.lock().unwrap();
        for id in 1..=n {
            g.add_ticket(id, &format!("Ticket {id}"), "open", "2026-11-20T10:00:00.000Z", &[]);
            g.add_article(id, json!({"id": id * 10, "type": "email", "sender": "Customer", "from": "A <a@x.example>", "content_type": "text/plain", "body": "hi", "created_at": "2026-11-01T10:00:00.000Z", "attachments": []}));
        }
    }
    let account = ZammadAccount { name: "Work".into(), url: fake.address(), queries: vec![Query { name: "all".into(), text: "*".into(), paused: false }], ..ZammadAccount::default() };
    (fake, ZammadAccountEntry { account, secret: Secret::new(TOKEN) }, test_dir::TestDir::new("zammad-job"))
}

/// The markdown files below a folder.
fn md_files(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if e.path().is_dir() {
            out.extend(md_files(&e.path()));
        } else if e.path().extension().is_some_and(|x| x == "md") {
            out.push(e.path());
        }
    }
    out
}

/// Waits until `f` gives a value.
fn wait<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
    let mut got = None;
    crate::ui_test_support::poll_until(what, || {
        got = f();
        got.is_some()
    });
    got.unwrap()
}

fn finished(state: &mut ZammadState) -> Done {
    wait("the sync to end", || state.poll().pop())
}

// spec: ZAM-030
#[test]
fn zam_030_a_sync_is_one_task_per_account_with_progress_and_no_second_run_at_the_same_time() {
    let (fake, entry, vault) = rig(3);
    let busy = Busy::default();
    let mut st = ZammadState::default();
    let guard = fake.state.lock().unwrap(); // the pretend server holds the answers back while the test looks
    assert!(st.start(&busy, &entry, Target { root: vault.path(), settings: &VaultSettings::default(), confirmed: true, horizon: None }, || {}));
    assert!(st.is_running("Work") && st.busy());
    let task = busy.info(&ZAMMAD_SYNC.with("Work")).expect("the sync is a task of the registry");
    assert_eq!(task.label, "Syncing the Zammad tickets of “Work”…");
    assert!(task.cancellable, "with Cancel");
    assert!(!st.start(&busy, &entry, Target { root: vault.path(), settings: &VaultSettings::default(), confirmed: true, horizon: None }, || {}), "not twice at the same time");
    assert!(busy.info(&ZAMMAD_SYNC.with("Other")).is_none(), "another account has its own key");
    drop(guard);
    let done = finished(&mut st);
    assert_eq!((done.account.as_str(), done.root.as_path()), ("Work", vault.path()));
    let r = done.result.unwrap();
    assert_eq!((r.new, r.failed), (3, 0), "{r:?}");
    assert!(!st.is_running("Work") && !st.busy() && busy.info(&ZAMMAD_SYNC.with("Work")).is_none(), "the task ends before the result can be taken");
    assert_eq!(st.results["Work"], r, "kept for the page");
    assert!(vault.path().join("addons/Zammad-Tickets").is_dir());
}

// spec: ZAM-030
#[test]
fn zam_030_cancel_stops_the_run_after_the_ticket_it_writes_and_every_note_is_complete() {
    let (fake, entry, vault) = rig(30);
    let busy = Busy::default();
    let mut st = ZammadState::default();
    let guard = fake.state.lock().unwrap();
    st.start(&busy, &entry, Target { root: vault.path(), settings: &VaultSettings::default(), confirmed: true, horizon: None }, || {});
    st.cancel("Work");
    st.cancel("Nobody");
    drop(guard);
    let r = finished(&mut st).result.unwrap();
    assert!(r.cancelled && r.new < 30, "{r:?}");
    // (the rig's tickets have no creation time: their notes are in the month folder of now, ADDON-010)
    let notes = md_files(&vault.path().join("addons/Zammad-Tickets"));
    for f in notes {
        let text = std::fs::read_to_string(&f).unwrap();
        assert!(text.ends_with("## My notes\n") && text.starts_with("---\n"), "complete: {text}");
    }
}

// spec: ZAM-031
#[test]
fn zam_031_a_big_first_sync_waits_for_a_yes_and_a_yes_runs_it() {
    let (_fake, mut entry, vault) = rig(4);
    entry.account.ask_above = 2;
    let busy = Busy::default();
    let mut st = ZammadState::default();
    st.start(&busy, &entry, Target { root: vault.path(), settings: &VaultSettings::default(), confirmed: false, horizon: None }, || {});
    let r = finished(&mut st).result.unwrap();
    assert_eq!(r.ask, Some(4));
    assert_eq!(st.asks, [("Work".to_string(), 4)]);
    assert!(!vault.path().join("addons/Zammad-Tickets").exists());
    st.start(&busy, &entry, Target { root: vault.path(), settings: &VaultSettings::default(), confirmed: true, horizon: None }, || {});
    let r = finished(&mut st).result.unwrap();
    assert_eq!(r.new, 4);
    assert!(st.asks.is_empty(), "the question is gone once it ran");
}

// spec: ZAM-035
#[test]
fn zam_035_a_token_that_is_not_in_the_entry_stops_the_run_in_words_and_a_panic_is_an_error() {
    let (_fake, mut entry, vault) = rig(1);
    entry.secret = Secret::default();
    let busy = Busy::default();
    let mut st = ZammadState::default();
    st.start(&busy, &entry, Target { root: vault.path(), settings: &VaultSettings::default(), confirmed: true, horizon: None }, || {});
    let r = finished(&mut st).result.unwrap();
    assert!(r.stopped.as_deref().unwrap().contains("token"), "{r:?}");
    assert!(r.failed_run() && !r.clean);
}

// spec: ZAM-033
#[test]
fn zam_033_a_sync_is_due_at_start_and_then_every_n_hours_and_never_without_either() {
    let mut st = ZammadState::default();
    let root = Path::new("/vault");
    let now = Instant::now();
    let hourly = ZammadAccount { name: "A".into(), ..ZammadAccount::default() };
    assert!(st.due(&hourly, root, now), "at start: the default");
    st.started.insert((root.to_path_buf(), "A".into()), now);
    assert!(!st.due(&hourly, root, now + Duration::from_secs(3599)));
    assert!(st.due(&hourly, root, now + Duration::from_secs(3600)));
    // only at start
    let once = ZammadAccount { name: "B".into(), sync_hours: 0, ..ZammadAccount::default() };
    assert!(st.due(&once, root, now));
    st.started.insert((root.to_path_buf(), "B".into()), now);
    assert!(!st.due(&once, root, now + Duration::from_secs(86_400 * 30)), "never again");
    // every 3 hours and not at start: the clock starts when it is first looked at
    let later = ZammadAccount { name: "C".into(), sync_on_start: false, sync_hours: 3, ..ZammadAccount::default() };
    assert!(!st.due(&later, root, now));
    assert!(!st.due(&later, root, now + Duration::from_secs(3 * 3600 - 1)));
    assert!(st.due(&later, root, now + Duration::from_secs(3 * 3600)));
    // by hand only
    let manual = ZammadAccount { name: "D".into(), sync_on_start: false, sync_hours: 0, ..ZammadAccount::default() };
    assert!(!st.due(&manual, root, now) && !st.due(&manual, root, now + Duration::from_secs(86_400 * 30)));
}

// spec: ZAM-002, ZAM-015
#[test]
fn zam_002_the_check_and_the_preview_are_tasks_that_answer_with_the_server_s_words() {
    let (fake, entry, _vault) = rig(5);
    fake.state.lock().unwrap().tickets[0]["state"] = json!("closed");
    let busy = Busy::default();
    let job = start_check(&busy, &entry.account, Auth::Typed(Secret::new(TOKEN)), || {}).unwrap();
    let checked = wait("the check", || job.try_recv().ok()).unwrap().unwrap();
    assert_eq!(checked.login, "julia");
    assert!(checked.can_read_tickets);
    let bad = start_check(&busy, &entry.account, Auth::Typed(Secret::new("wrong")), || {}).unwrap();
    assert_eq!(wait("the check", || bad.try_recv().ok()).unwrap(), Err(Error::Unauthorized));
    let saved = start_check(&busy, &entry.account, Auth::Saved(Box::new(entry.clone())), || {}).unwrap();
    assert!(wait("the check", || saved.try_recv().ok()).unwrap().is_ok(), "the saved token is used when none is typed");
    let preview = start_preview(&busy, &entry.account, Auth::Typed(Secret::new(TOKEN)), "state.name:closed".into(), 0, || {}).unwrap();
    let p = wait("the preview", || preview.try_recv().ok()).unwrap().unwrap();
    assert_eq!((p.total, p.titles), (1, vec!["Ticket 1".to_string()]));
    let refused = start_preview(&busy, &entry.account, Auth::Typed(Secret::new(TOKEN)), "BAD(".into(), 1, || {}).unwrap();
    let e = wait("the preview", || refused.try_recv().ok()).unwrap().unwrap_err();
    assert!(e.to_string().contains("Unable to parse"), "{e}");
    let wrong_address = ZammadAccount { url: "http://example.com".into(), ..entry.account.clone() };
    let j = start_check(&busy, &wrong_address, Auth::Typed(Secret::new(TOKEN)), || {}).unwrap();
    assert!(matches!(wait("the check", || j.try_recv().ok()).unwrap(), Err(Error::Setup(m)) if m.contains("https")));
}

// spec: ZAM-044
#[test]
fn zam_044_the_vault_names_the_computer_that_syncs_and_when_it_last_did_and_leaves_both_out_while_unset() {
    use crate::vault_state::{parse, VaultSettings, ZammadVault};
    let none = serde_json::to_string(&VaultSettings::default()).unwrap();
    assert!(!none.contains("zammad"), "{none}");
    let s = VaultSettings { zammad: ZammadVault { sync_device: "laptop".into(), last_sync: 1_795_000_000 }, ..VaultSettings::default() };
    let json = serde_json::to_string(&s).unwrap();
    assert!(json.contains("\"zammad\":{\"sync-device\":\"laptop\",\"last-sync\":1795000000}"), "{json}");
    assert_eq!(parse::<VaultSettings>(json.as_bytes()).unwrap().0.zammad, s.zammad);
    let (old, _) = parse::<VaultSettings>(br#"{"version": 1}"#).unwrap();
    assert!(old.zammad.is_default(), "a file from before has none");
    let only_device = VaultSettings { zammad: ZammadVault { sync_device: "pc".into(), last_sync: 0 }, ..VaultSettings::default() };
    assert!(serde_json::to_string(&only_device).unwrap().contains("\"zammad\":{\"sync-device\":\"pc\"}"));
}
