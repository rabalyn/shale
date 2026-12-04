//! The Zammad accounts in the window: only the computer the vault names syncs, a finished run is told,
//! an account is saved with its token in the keyring and removed with everything but its notes.

use super::*;
use crate::app::tests::test_app;
use crate::secret::Secret;
use crate::ui_test_support::{poll_until, Headless};
use crate::zammad::account::{ZammadAccount, ZammadAccountEntry};
use crate::zammad::account_ui::Action;
use crate::zammad::fake_server::{FakeZammad, TOKEN};
use crate::zammad::query::Query;
use eframe::egui::Context;
use serde_json::json;

fn fake(n: u64) -> FakeZammad {
    let fake = FakeZammad::start();
    let mut g = fake.state.lock().unwrap();
    for id in 1..=n {
        g.add_ticket(id, &format!("Ticket {id}"), "open", "2026-11-20T10:00:00.000Z", &[]);
        g.add_article(id, json!({"id": id * 10, "type": "email", "sender": "Customer", "from": "A <a@x.example>", "content_type": "text/plain", "body": "hi", "created_at": "2026-11-01T10:00:00.000Z", "attachments": []}));
    }
    drop(g);
    fake
}

fn entry(fake: &FakeZammad, name: &str) -> ZammadAccountEntry {
    let account = ZammadAccount { name: name.into(), url: fake.address(), queries: vec![Query { name: "all".into(), text: "*".into(), paused: false }], ..ZammadAccount::default() };
    ZammadAccountEntry { account, secret: Secret::new(TOKEN) }
}

/// The ticket notes below the account folder in the addons folder (in their month folders).
fn notes(app: &ShaleApp) -> usize {
    fn count(dir: &std::path::Path) -> usize {
        std::fs::read_dir(dir).map(|d| d.flatten().map(|e| if e.path().is_dir() { count(&e.path()) } else { usize::from(e.path().extension().is_some_and(|x| x == "md")) }).sum()).unwrap_or(0)
    }
    count(&app.vault.as_ref().unwrap().root.join("addons/Zammad-Tickets"))
}

// spec: ZAM-044, ZAM-033
#[test]
fn zam_044_only_the_computer_that_the_vault_names_syncs_and_the_others_never_contact_the_server() {
    let f = fake(3);
    let (mut app, _d) = test_app("zammad-device");
    app.cfg.zammad_accounts = vec![entry(&f, "Work")];
    let mut hl = Headless::new();
    // no computer chosen: nothing runs
    hl.settle(&mut app);
    assert!(f.requests().is_empty() && !app.zammad_here());
    // another computer is named: the same
    app.vdata.settings.zammad.sync_device = "some-other-computer".into();
    hl.settle(&mut app);
    assert!(f.requests().is_empty() && notes(&app) == 0, "{:?}", f.requests());
    // this one is named: it syncs at once ("at start"), the busy list names it, and the time of the run goes into the vault's settings
    app.vdata.settings.zammad.sync_device = crate::gitsync::host_name();
    hl.frame(&mut app, vec![]);
    assert!(app.busy_jobs().contains(&"the Zammad accounts") || notes(&app) == 3, "the window waits for the sync");
    hl.settle(&mut app);
    assert_eq!(notes(&app), 3);
    assert!(app.vdata.settings.zammad.last_sync > 0, "ZAM-044: the vault says when the sync last ran");
    assert_eq!(app.zammad.results["Work"].new, 3);
    // and not again before the interval: a window that keeps running asks the server for nothing
    let asked = f.requests().len();
    for _ in 0..5 {
        hl.frame(&mut app, vec![]);
    }
    hl.settle(&mut app);
    assert_eq!(f.requests().len(), asked);
}

// spec: ZAM-060, ZAM-061
#[test]
fn zam_060_the_sync_adds_the_zammad_contacts_book_to_the_vault_once() {
    let f = fake(2);
    {
        let mut g = f.state.lock().unwrap();
        g.users.insert(5, json!({"id": 5, "firstname": "Max", "lastname": "Mustermann", "login": "max", "email": "max@kunde.example", "created_at": "2026-10-05T09:00:00.000Z"}));
        for t in g.tickets.iter_mut() {
            t["customer_id"] = json!(5);
        }
    }
    let (mut app, _d) = test_app("zammad-book");
    app.cfg.zammad_accounts = vec![entry(&f, "Work")];
    app.vdata.settings.zammad.sync_device = crate::gitsync::host_name();
    let own = app.vdata.settings.books();
    assert!(own.iter().all(|b| b.kind == crate::vault_state::BookKind::Own));
    let mut hl = Headless::new();
    hl.settle(&mut app);
    let books = app.vdata.settings.books();
    assert_eq!(books.len(), own.len() + 1, "{books:?}");
    assert_eq!(books.iter().filter(|b| b.kind == crate::vault_state::BookKind::Zammad).map(|b| b.folder.as_str()).collect::<Vec<_>>(), ["Zammad-Kontakte"]);
    assert_eq!(books[..own.len()], own[..], "the person's own books stay as they were, first");
    assert!(app.vault.as_ref().unwrap().root.join("addons/Zammad-Kontakte/2026/10/Max Mustermann.md").exists());
}

// spec: ZAM-030, ZAM-035
#[test]
fn zam_035_a_failed_run_is_told_once_in_a_message_and_a_run_without_a_query_does_not_start() {
    let f = fake(2);
    let (mut app, _d) = test_app("zammad-fail");
    let mut e = entry(&f, "Work");
    e.secret = Secret::new("wrong token");
    app.cfg.zammad_accounts = vec![e];
    app.vdata.settings.zammad.sync_device = crate::gitsync::host_name();
    let mut hl = Headless::new();
    hl.settle(&mut app);
    assert!(app.toasts.iter().any(|(m, _)| m.starts_with("Zammad “Work”: ") && m.contains("refused the token")), "{:?}", app.toasts);
    assert_eq!(app.vdata.settings.zammad.last_sync, 0, "a failed run is no good run");
    assert_eq!(app.toasts.iter().filter(|(m, _)| m.starts_with("Zammad “Work”")).count(), 1);
    // no query: nothing is asked for and nothing is said
    app.cfg.zammad_accounts[0].account.queries.clear();
    app.zammad = Default::default();
    let before = f.requests().len();
    hl.settle(&mut app);
    assert_eq!(f.requests().len(), before);
}

// spec: ZAM-031
#[test]
fn zam_031_a_big_first_sync_waits_in_the_settings_until_the_person_says_yes() {
    let f = fake(5);
    let (mut app, _d) = test_app("zammad-ask");
    let ctx = Context::default();
    let mut e = entry(&f, "Work");
    e.account.ask_above = 3;
    app.cfg.zammad_accounts = vec![e];
    app.vdata.settings.zammad.sync_device = crate::gitsync::host_name();
    let mut hl = Headless::new();
    hl.settle(&mut app);
    assert_eq!(app.zammad.asks, [("Work".to_string(), 5)]);
    assert!(app.toasts.iter().any(|(m, _)| m.contains("waits for your yes")), "{:?}", app.toasts);
    assert_eq!(notes(&app), 0);
    // while it waits the window does not start it again
    let asked = f.requests().len();
    hl.settle(&mut app);
    assert_eq!(f.requests().len(), asked);
    app.zammad_apply(&ctx, vec![Action::Answer("Work".into(), true)]);
    hl.settle(&mut app);
    assert_eq!(notes(&app), 5);
    assert!(app.zammad.asks.is_empty());
    // "not now" forgets the question
    app.zammad.asks.push(("Work".into(), 9));
    app.zammad_apply(&ctx, vec![Action::Answer("Work".into(), false)]);
    assert!(app.zammad.asks.is_empty());
}

// spec: ZAM-001, ZAM-003, ZAM-044
#[test]
fn zam_001_an_account_is_saved_with_its_token_in_the_keyring_and_the_first_one_makes_this_computer_the_syncing_one() {
    let (mut app, _d) = test_app("zammad-save");
    let ctx = Context::default();
    app.zammad_apply(&ctx, vec![Action::Add]);
    // refused in words: no name, no token, a bad address, a folder that leaves the vault
    app.zammad_apply(&ctx, vec![Action::Save]);
    assert!(app.zammad.form.as_ref().unwrap().problem.as_deref().unwrap().contains("name"));
    let form = app.zammad.form.as_mut().unwrap();
    form.account.name = "Work".into();
    form.account.url = "http://zammad.example".into();
    app.zammad_apply(&ctx, vec![Action::Save]);
    assert!(app.zammad.form.as_ref().unwrap().problem.as_deref().unwrap().contains("https"));
    let form = app.zammad.form.as_mut().unwrap();
    form.account.url = "https://zammad-save.example/".into();
    app.zammad_apply(&ctx, vec![Action::Save]);
    assert!(app.zammad.form.as_ref().unwrap().problem.as_deref().unwrap().contains("token"));
    let form = app.zammad.form.as_mut().unwrap();
    form.token = Secret::new("tok-save");
    form.extra_text = "room, , vip_level".into();
    (form.account.user_id_field, form.account.own_id_property) = (" employee_id ".into(), "personalnummer ".into());
    form.account.queries.push(Query { name: "vpn".into(), text: "tags:vpn".into(), paused: false });
    app.zammad_apply(&ctx, vec![Action::Save]);
    poll_until("the account is saved", || {
        app.zammad_tick(&ctx);
        !app.cfg.zammad_accounts.is_empty()
    });
    assert!(app.zammad.form.is_none());
    let e = &app.cfg.zammad_accounts[0];
    assert_eq!((e.account.name.as_str(), e.account.url.as_str()), ("Work", "https://zammad-save.example"));
    assert_eq!(e.account.extra_fields, ["room", "vip_level"]);
    // spec: ZAM-063 (the two settings of the first step of the matching are kept trimmed)
    assert_eq!((e.account.user_id_field.as_str(), e.account.own_id_property.as_str()), ("employee_id", "personalnummer"));
    assert!(e.secret.is_empty(), "the keyring has the token, the entry has none");
    assert_eq!(crate::secrets::zammad_lookup("https://zammad-save.example", "Work").as_ref().map(|s| s.expose()), Some("tok-save"));
    assert_eq!(app.vdata.settings.zammad.sync_device, crate::gitsync::host_name(), "the first account: this computer syncs");
    // the same name twice is refused
    app.zammad_apply(&ctx, vec![Action::Add]);
    let form = app.zammad.form.as_mut().unwrap();
    form.account.name = "work".into();
    form.account.url = "https://other.example".into();
    form.token = Secret::new("x");
    app.zammad_apply(&ctx, vec![Action::Save]);
    assert!(app.zammad.form.as_ref().unwrap().problem.as_deref().unwrap().contains("Another"));
    // an edit keeps the token when none is typed; a new address asks for it again
    app.zammad_apply(&ctx, vec![Action::Edit("Work".into())]);
    assert_eq!(app.zammad.form.as_ref().unwrap().extra_text, "room, vip_level");
    let form = app.zammad.form.as_mut().unwrap();
    form.account.max_file_mb = 50;
    form.account.url = "https://moved.example".into();
    app.zammad_apply(&ctx, vec![Action::Save]);
    assert!(app.zammad.form.as_ref().unwrap().problem.as_deref().unwrap().contains("type the token again"));
    app.zammad.form.as_mut().unwrap().account.url = "https://zammad-save.example".into();
    app.zammad_apply(&ctx, vec![Action::Save]);
    poll_until("the edit is saved", || {
        app.zammad_tick(&ctx);
        app.cfg.zammad_accounts.first().is_some_and(|e| e.account.max_file_mb == 50)
    });
    assert_eq!(app.cfg.zammad_accounts.len(), 1);
    assert_eq!(crate::secrets::zammad_lookup("https://zammad-save.example", "Work").as_ref().map(|s| s.expose()), Some("tok-save"), "the token stayed");
}

// spec: ZAM-010
#[test]
fn zam_010_removing_an_account_keeps_its_notes_and_clears_its_token_and_its_state_and_says_so() {
    let f = fake(2);
    let (mut app, _d) = test_app("zammad-remove");
    let ctx = Context::default();
    let mut e = entry(&f, "Gone");
    e.secret = Secret::default();
    crate::secrets::zammad_store(&e.account.base(), "Gone", TOKEN);
    app.cfg.zammad_accounts = vec![e.clone()];
    app.vdata.settings.zammad.sync_device = crate::gitsync::host_name();
    let mut hl = Headless::new();
    hl.settle(&mut app);
    assert_eq!(notes(&app), 2);
    let root = app.vault.as_ref().unwrap().root.clone();
    let state_file = crate::zammad::state::path_of(&crate::zammad::state::dir(), "Gone", &root);
    assert!(state_file.exists(), "the device-local state of the sync");
    assert!(app.zammad_apply(&ctx, vec![Action::Remove("Gone".into())]), "the settings changed");
    assert!(app.cfg.zammad_accounts.is_empty());
    assert_eq!(notes(&app), 2, "the notes stay");
    assert!(!state_file.exists());
    poll_until("the keyring entry is cleared", || crate::secrets::zammad_lookup(&e.account.base(), "Gone").is_none());
    assert!(app.toasts.iter().any(|(m, _)| m.contains("Removed the Zammad account “Gone”") && m.contains("stay in the vault")), "{:?}", app.toasts);
    assert!(!app.zammad_apply(&ctx, vec![Action::Remove("Nobody".into())]));
}

// spec: ZAM-044
#[test]
fn zam_044_sync_on_this_computer_needs_the_token_of_every_account() {
    let (mut app, _d) = test_app("zammad-here");
    let ctx = Context::default();
    let mut e = entry(&fake(0), "NoToken");
    e.secret = Secret::default();
    app.cfg.zammad_accounts = vec![e];
    assert!(!app.zammad_apply(&ctx, vec![Action::SyncHere]));
    assert!(app.vdata.settings.zammad.sync_device.is_empty());
    assert!(app.toasts.iter().any(|(m, _)| m.contains("no token for NoToken")), "{:?}", app.toasts);
    app.cfg.zammad_accounts[0].secret = Secret::new("t");
    assert!(app.zammad_apply(&ctx, vec![Action::SyncHere]));
    assert_eq!(app.vdata.settings.zammad.sync_device, crate::gitsync::host_name());
    assert!(app.zammad_here());
}

// spec: ZAM-002, ZAM-015
#[test]
fn zam_002_the_form_checks_the_account_and_previews_a_query_with_the_typed_token_or_the_saved_one() {
    let f = fake(3);
    let (mut app, _d) = test_app("zammad-check");
    let ctx = Context::default();
    app.zammad_apply(&ctx, vec![Action::Add]);
    // no token typed yet
    app.zammad_apply(&ctx, vec![Action::Check]);
    assert_eq!(app.zammad.form.as_ref().unwrap().checked, Some(Err("Type the token first.".into())));
    let form = app.zammad.form.as_mut().unwrap();
    form.account.name = "Work".into();
    form.account.url = f.address();
    form.token = Secret::new(TOKEN);
    form.account.queries.push(Query { name: "all".into(), text: "*".into(), paused: false });
    app.zammad_apply(&ctx, vec![Action::Check, Action::Preview(0)]);
    poll_until("the check and the preview", || {
        app.zammad_tick(&ctx);
        let f = app.zammad.form.as_ref().unwrap();
        !f.busy()
    });
    let form = app.zammad.form.as_ref().unwrap();
    let lines = form.checked.clone().unwrap().unwrap();
    assert_eq!(lines[0], "Signed in as Julia Agent (julia), roles: Agent.");
    assert_eq!(form.login, "julia", "for the example query of the own tickets");
    let p = form.preview_out[&0].as_ref().unwrap();
    assert_eq!((p.total, p.titles.len()), (3, 3));
    // an edit without a typed token uses the saved one; a changed address does not
    let mut e = entry(&f, "Saved");
    e.account.queries = vec![Query { name: "q".into(), text: "*".into(), paused: false }];
    app.cfg.zammad_accounts = vec![e];
    app.zammad_apply(&ctx, vec![Action::Edit("Saved".into())]);
    app.zammad_apply(&ctx, vec![Action::Check]);
    poll_until("the check", || {
        app.zammad_tick(&ctx);
        !app.zammad.form.as_ref().unwrap().busy()
    });
    assert!(app.zammad.form.as_ref().unwrap().checked.as_ref().unwrap().is_ok());
    app.zammad.form.as_mut().unwrap().account.url = "https://moved.example".into();
    app.zammad_apply(&ctx, vec![Action::Check]);
    assert_eq!(app.zammad.form.as_ref().unwrap().checked, Some(Err("The address changed: type the token again.".into())));
    app.zammad_apply(&ctx, vec![Action::CancelForm]);
    assert!(app.zammad.form.is_none());
}

// spec: ZAM-010
#[test]
fn zam_010_removing_an_account_removes_only_its_own_state_files() {
    let dir = test_dir::TestDir::new("zammad-state-remove");
    let (v1, v2) = (std::path::Path::new("/vaults/one"), std::path::Path::new("/vaults/two"));
    for account in ["a", "a-b", "a b", "a/b"] {
        for v in [v1, v2] {
            crate::zammad::state::AccountState::default().save(&crate::zammad::state::path_of(dir.path(), account, v)).unwrap();
        }
    }
    let there = |account: &str, v: &std::path::Path| crate::zammad::state::path_of(dir.path(), account, v).exists();
    super::zammad::remove_state_files(dir.path(), "a");
    assert!(!there("a", v1) && !there("a", v2), "the account's state goes, in every vault");
    for other in ["a-b", "a b", "a/b"] {
        assert!(there(other, v1) && there(other, v2), "the state of {other:?} stays");
    }
    // names that portable_name maps alike are two files, and each is removed alone
    assert_eq!(crate::fsutil::portable_name("a-b", 60), crate::fsutil::portable_name("a/b", 60), "a pair that collides");
    super::zammad::remove_state_files(dir.path(), "a-b");
    assert!(!there("a-b", v1) && there("a/b", v1));
}

// spec: ZAM-049
#[test]
fn zam_049_a_sync_does_not_start_while_the_retention_of_the_tickets_runs_and_the_scheduled_tick_skips() {
    let f = fake(2);
    let (mut app, _d) = test_app("zammad-excl-a");
    app.cfg.zammad_accounts = vec![entry(&f, "Work")];
    app.vdata.settings.zammad.sync_device = crate::gitsync::host_name();
    let ctx = Context::default();
    // the retention job of the tickets runs (it is listed until its result is taken in)
    app.usage_start(crate::data_usage::CacheId::ZAMMAD_TICKETS, crate::data_usage::Kind::Prune);
    assert!(app.usage.running(crate::data_usage::CacheId::ZAMMAD_TICKETS));
    // by hand: no sync, and a message says why
    app.zammad_start(&ctx, "Work", false);
    assert!(!app.zammad.any_running());
    assert!(app.toasts.iter().any(|(m, _)| m.contains("retention of the Zammad tickets is running")), "{:?}", app.toasts);
    // on schedule: the tick starts nothing
    app.zammad_tick(&ctx);
    assert!(!app.zammad.any_running() && f.requests().is_empty(), "{:?}", f.requests());
}

// spec: ZAM-049
#[test]
fn zam_049_the_retention_of_the_tickets_does_not_start_while_a_sync_runs_a_clear_says_so_and_a_scheduled_prune_is_silent() {
    use crate::data_usage::{CacheId, Kind};
    let f = fake(2);
    let (mut app, _d) = test_app("zammad-excl-b");
    app.cfg.zammad_accounts = vec![entry(&f, "Work")];
    app.vdata.settings.zammad.sync_device = crate::gitsync::host_name();
    let ctx = Context::default();
    app.zammad_start(&ctx, "Work", false);
    assert!(app.zammad.any_running(), "the sync runs until its result is taken in");
    let now = crate::time::now();
    // the scheduled prune: nothing recorded, nothing said
    let toasts = app.toasts.len();
    app.usage_start(CacheId::ZAMMAD_TICKETS, Kind::Prune);
    assert!(!app.usage.running(CacheId::ZAMMAD_TICKETS));
    assert_eq!(app.usage.record.text(CacheId::ZAMMAD_TICKETS, now), "never cleaned");
    assert_eq!(app.toasts.len(), toasts);
    // the button: recorded as "not now" and told
    app.usage_start(CacheId::ZAMMAD_TICKETS, Kind::Clear);
    assert!(!app.usage.running(CacheId::ZAMMAD_TICKETS));
    assert!(app.usage.record.text(CacheId::ZAMMAD_TICKETS, now).contains("not now: a Zammad sync is running"));
    assert!(app.toasts.iter().any(|(m, _)| m.contains("not now: a Zammad sync is running")), "{:?}", app.toasts);
}

// spec: ZAM-065, ZAM-044
#[test]
fn zam_065_a_change_of_an_own_contact_note_matches_again_on_the_computer_that_syncs_and_nowhere_else() {
    let f = fake(2);
    {
        let mut g = f.state.lock().unwrap();
        g.users.insert(5, json!({"id": 5, "firstname": "Max", "lastname": "Mustermann", "login": "max", "email": "max@kunde.example", "created_at": "2026-10-05T09:00:00.000Z"}));
        for t in g.tickets.iter_mut() {
            t["customer_id"] = json!(5);
        }
    }
    let (mut app, d) = test_app("zammad-rematch");
    app.cfg.zammad_accounts = vec![entry(&f, "Work")];
    app.vdata.settings.zammad.sync_device = crate::gitsync::host_name();
    let mut hl = Headless::new();
    hl.settle(&mut app);
    let contact = d.join("addons/Zammad-Kontakte/2026/10/Max Mustermann.md");
    let read = || std::fs::read_to_string(&contact).unwrap();
    assert!(contact.is_file() && !read().contains("own-contact"), "the sync wrote the contact, and no own note fits it");
    // the person writes an own contact note with the address: the window matches again, without another sync
    std::fs::create_dir_all(d.join("People")).unwrap();
    std::fs::write(d.join("People/Max M.md"), "---\ntype: person\nemail: max@kunde.example\n---\n\n# Max\n").unwrap();
    app.vault.as_mut().unwrap().rescan();
    let asked = f.requests().len();
    // (the change must stay for a second before the window matches, REMATCH_AFTER)
    hl.settle_until(&mut app, "the contact is matched with the new own note", |_, _| read().contains("own-contact:"));
    assert!(read().contains("own-contact: \"[[People/Max M|Max M]]\"\nown-contact-match: email\n"), "{}", read());
    assert_eq!(f.requests().len(), asked, "nothing was asked of Zammad");
    assert_eq!(std::fs::read_to_string(d.join("People/Max M.md")).unwrap(), "---\ntype: person\nemail: max@kunde.example\n---\n\n# Max\n", "the own note is not written");
    // another computer syncs this vault: this one never writes the Zammad notes
    app.vdata.settings.zammad.sync_device = "some-other-computer".into();
    let before = read();
    std::fs::write(d.join("People/Max Privat.md"), "max@kunde.example\n").unwrap();
    app.vault.as_mut().unwrap().rescan();
    hl.settle(&mut app);
    for _ in 0..3 {
        std::thread::sleep(std::time::Duration::from_millis(400));
        hl.frame(&mut app, vec![]);
    }
    assert_eq!(read(), before);
}
