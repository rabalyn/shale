//! The accounts in the add-on state (EXT-104, EXT-105): a started add-on is told its accounts and how a request for each is
//! answered, the scheduler starts the due syncs only on the computer that syncs the vault, an account that is removed takes its
//! secrets and tells the add-on, and the question of a big first sync is answered through the state. The helpers are the
//! in-process source of `testkit`; the add-ons are `zammad` (shipped, no manifest) and `paper` (downloaded, with accounts).

use super::scheduler::Outcome;
use super::testkit::{plain, strings, wait_for, waker, with_settings, Fixture, PAPER_ACCOUNTS};
use super::RunEnv;
use crate::extension::accounts::form::RowState;
use crate::extension::accounts::{model, Account};
use crate::http_curl::tests::{has_curl, mock_http};
use serde_json::{json, Map, Value};
use shale_source_protocol::methods::{self, ACCOUNT_REMOVED};
use shale_source_protocol::AccountSchema;
use std::path::Path;
use std::time::{Duration, Instant};
use test_dir::TestDir;

pub(super) fn account(id: &str) -> Account {
    let mut a = Account::new(&AccountSchema::default());
    a.id = id.to_string();
    a.name = format!("Account {id}");
    a.url = "https://helpdesk.example.com".to_string();
    a
}

fn addons_with(addon: &str, id: &str) -> Map<String, Value> {
    let mut addons = Map::new();
    model::upsert(&mut addons, addon, account(id));
    addons
}

// spec: EXT-410
#[test]
fn ext_410_a_question_of_a_big_first_sync_is_withdrawn_when_its_vault_is_left_and_stays_while_it_is_open() {
    let mut f = plain("askgoes");
    let (a, b) = (TestDir::new("askgoes-a"), TestDir::new("askgoes-b"));
    let ask = || shale_source_protocol::NeedsConfirm { count: 3, what: Some("tickets".into()) };
    f.app.bind_vault(Some(a.path()), "addons");
    f.app.scheduler.asks.insert(("zammad".into(), "a1".into()), ask());
    // the same vault every frame, and another addons folder of it: the question is the person's still
    f.app.bind_vault(Some(a.path()), "addons");
    f.app.bind_vault(Some(a.path()), "notes-from-addons");
    assert!(f.app.scheduler.ask("zammad", "a1").is_some());
    // another vault: it goes
    f.app.bind_vault(Some(b.path()), "addons");
    assert!(f.app.scheduler.ask("zammad", "a1").is_none(), "a yes in the other vault would run the sync there");
    // no vault open: the same
    f.app.bind_vault(Some(a.path()), "addons");
    f.app.scheduler.asks.insert(("zammad".into(), "a1".into()), ask());
    f.app.bind_vault(None, "addons");
    assert!(f.app.scheduler.ask("zammad", "a1").is_none());
}

// spec: EXT-105, ZAM-033, ZAM-030, ZAM-044, EXT-099
#[test]
fn ext_105_only_the_computer_that_syncs_the_vault_starts_the_due_syncs_and_one_at_a_time() {
    let mut f = plain("sched");
    let (vault, enabled, addons) = (TestDir::new("sched-vault"), vec!["zammad".to_string()], addons_with("zammad", "a1"));
    let root = vault.to_path_buf();
    let w = waker();
    // no computer is named: nothing starts, not even the add-on
    assert!(f.app.schedule(&addons, &enabled, Some(&root), "laptop", &w, Instant::now()).is_empty());
    assert_eq!(f.app.status("zammad"), None);
    // no vault: nothing either
    assert!(f.app.schedule(&addons, &enabled, None, "laptop", &w, Instant::now()).is_empty());
    // another computer is named
    f.app.claim(&root, "zammad", "desktop").unwrap();
    assert!(f.app.schedule(&addons, &enabled, Some(&root), "laptop", &w, Instant::now()).is_empty());
    assert_eq!(f.app.status("zammad"), None, "this is not the computer that syncs");
    // this computer: the add-on is started and a sync of the account is asked of it
    f.app.claim(&root, "zammad", "laptop").unwrap();
    assert!(f.app.syncs_here(&root, "zammad", "laptop") && !f.app.syncs_here(&root, "zammad", "desktop"));
    assert_eq!(f.app.schedule(&addons, &enabled, Some(&root), "laptop", &w, Instant::now()), ["zammad"]);
    wait_for("the sync request", || !f.script.seen(methods::SYNC).is_empty());
    let sent = f.script.seen(methods::SYNC)[0].clone();
    assert_eq!((sent["account"].as_str(), sent["collection"].as_str()), (Some("a1"), Some("*")));
    // the run says which vault and which zone it is for and carries the account's record, never its path or a secret (EXT-099, EXT-103, EXT-104)
    assert_eq!(sent["vault"], json!(crate::extension::app::target::vault_id(&root)));
    assert!(shale_tzrule::Rule::parse(sent["time_zone"].as_str().unwrap()).is_some(), "{sent}");
    assert_eq!(sent["record"], json!({"name": "Account a1", "url": "https://helpdesk.example.com", "folder": ""}));
    assert!(!sent.to_string().contains(root.to_str().unwrap()), "the vault is named by an opaque id: {sent}");
    // not again at once: it ran at the start, and the interval is an hour
    assert!(f.app.schedule(&addons, &enabled, Some(&root), "laptop", &w, Instant::now()).is_empty());
    let mut done = Vec::new();
    wait_for("the run to end", || {
        done.extend(f.app.poll_syncs());
        !done.is_empty()
    });
    assert_eq!(done[0].outcome, Outcome::Done);
    assert!(f.app.schedule(&addons, &enabled, Some(&root), "laptop", &w, Instant::now()).is_empty(), "a minute later is not an hour later");
    assert!(f.app.schedule(&addons, &enabled, Some(&root), "laptop", &w, Instant::now() + Duration::from_secs(3601)).contains(&"zammad".to_string()), "an hour later it is due again");
    // an add-on that is switched off, or an account that is not there, is never synced
    assert!(f.app.schedule(&addons, &[], Some(&root), "laptop", &w, Instant::now() + Duration::from_secs(9000)).is_empty());
    assert!(f.app.sync_now(&addons, "zammad", "ghost", &root, false, &RunEnv { enabled: &enabled, waker: &w }).unwrap_err().contains("no such account"));
    assert!(f.app.sync_by_hand(&addons, "zammad", "ghost", &root, &RunEnv { enabled: &enabled, waker: &w }).unwrap_err().contains("no such account"), "by hand is the same start, with the sign that the person asked");
}

// spec: EXT-310, FRG-201
#[test]
fn ext_310_a_start_that_fails_before_the_run_begins_is_tried_once_a_minute_when_the_scheduler_and_a_view_ask_every_second() {
    let mut f = plain("tryfail");
    let (vault, enabled, addons) = (TestDir::new("tryfail-vault"), vec!["zammad".to_string()], addons_with("zammad", "a1"));
    let (root, w, t0) = (vault.to_path_buf(), waker(), Instant::now());
    f.app.claim(&root, "zammad", "laptop").unwrap();
    // the source folders are being moved: every start is refused before a run begins
    f.app.set_paused(true);
    let at = (root.clone(), ("zammad".to_string(), "a1".to_string()));
    let mut last = Vec::new();
    for second in 0..300 {
        let now = t0 + Duration::from_secs(second);
        assert!(f.app.schedule(&addons, &enabled, Some(&root), "laptop", &w, now).is_empty());
        f.app.refresh_when_stale(&addons, &enabled, Some(&root), "laptop", &w, (now, "zammad"));
        let tried = f.app.scheduler.tried_at(&at).map(|t| t.duration_since(t0).as_secs());
        if last.last() != Some(&tried) {
            last.push(tried);
        }
    }
    assert_eq!(last, [Some(0), Some(60), Some(120), Some(180), Some(240)], "five tries in five minutes, not three hundred");
    assert!(!f.app.scheduler.is_running("zammad", "a1"), "no run began");
}

// spec: EXT-105
#[test]
fn ext_105_a_question_of_a_big_first_sync_is_answered_through_the_state() {
    let mut f = plain("answer");
    let (vault, enabled, addons) = (TestDir::new("answer-vault"), vec!["zammad".to_string()], addons_with("zammad", "a1"));
    let root = vault.to_path_buf();
    let w = waker();
    f.app.scheduler.asks.insert(("zammad".into(), "a1".into()), shale_source_protocol::NeedsConfirm { count: 3, what: Some("tickets".into()) });
    // a no: the question is gone and nothing is asked of the add-on
    f.app.answer_sync(&addons, "zammad", "a1", false, Some(&root), &RunEnv { enabled: &enabled, waker: &w }).unwrap();
    assert!(f.app.scheduler.ask("zammad", "a1").is_none() && f.script.seen(methods::SYNC).is_empty());
    // a yes: the sync runs again, with `confirmed`
    f.app.scheduler.asks.insert(("zammad".into(), "a1".into()), shale_source_protocol::NeedsConfirm { count: 3, what: None });
    f.app.answer_sync(&addons, "zammad", "a1", true, Some(&root), &RunEnv { enabled: &enabled, waker: &w }).unwrap();
    wait_for("the confirmed sync", || !f.script.seen(methods::SYNC).is_empty());
    assert_eq!(f.script.seen(methods::SYNC)[0]["confirmed"], json!(true));
    // an answer to no question does nothing
    assert!(f.app.answer_sync(&addons, "zammad", "a1", true, Some(&root), &RunEnv { enabled: &enabled, waker: &w }).is_ok());
    assert_eq!(f.script.seen(methods::SYNC).len(), 1);
}

// spec: EXT-104, EXT-094, EXT-062, EXT-005
#[test]
fn ext_104_a_started_add_on_is_told_its_accounts_and_the_connection_of_each_when_they_change() {
    let mut f = with_settings("tell", PAPER_ACCOUNTS);
    let enabled = vec!["paper".to_string()];
    let mut addons = addons_with("paper", "p1");
    f.app.sync_accounts(&addons, &[], &crate::vault_state::VaultSettings::default());
    assert!(f.app.hosts.is_empty(), "an add-on that is not started is told nothing");
    f.app.start("paper", &enabled, &waker()).unwrap();
    f.app.sync_accounts(&addons, &[], &crate::vault_state::VaultSettings::default());
    let net = std::sync::Arc::clone(&f.app.hosts["paper"].net);
    assert!(net.knows("p1") && !net.knows("p2"), "the manifest declares a credential: the account has a connection made by the host");
    // an account added in the settings, one removed
    model::upsert(&mut addons, "paper", account("p2"));
    model::remove(&mut addons, "paper", "p1");
    f.app.sync_accounts(&addons, &[], &crate::vault_state::VaultSettings::default());
    assert!(!net.knows("p1") && net.knows("p2"));
    // the same list is not told again
    let seen = f.app.hosts["paper"].registered.clone();
    f.app.sync_accounts(&addons, &[], &crate::vault_state::VaultSettings::default());
    assert_eq!(f.app.hosts["paper"].registered, seen);
}

// spec: EXT-104, EXT-094, CFG-096
#[test]
fn ext_104_removing_an_account_tells_the_add_on_keeps_the_rest_and_leaves_its_secrets_to_the_note() {
    let mut f = with_settings("remove", PAPER_ACCOUNTS);
    let enabled = vec!["paper".to_string()];
    let mut addons = addons_with("paper", "r1");
    model::upsert(&mut addons, "paper", account("r2"));
    addons.insert("other".into(), json!({"x": 1}));
    for id in ["r1", "r2"] {
        assert!(crate::secrets::set_addon_secret("paper", id, "token", "tok-remove"));
    }
    assert!(f.app.remove_account(&mut addons, "paper", "r1", &enabled, &waker()));
    assert_eq!(model::read(&addons, "paper").iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), ["r2"]);
    assert_eq!(addons["other"], json!({"x": 1}));
    wait_for("the add-on to be told", || !f.script.seen(methods::INVOKE).is_empty());
    let told = &f.script.seen(methods::INVOKE)[0];
    assert_eq!((told["account"].as_str(), told["action"].as_str()), (Some("r1"), Some(ACCOUNT_REMOVED)));
    // the break: in `remove_account` clear the secrets again (a job, as before CFG-096): they are gone before any settings file holds the accounts without r1
    assert!(crate::secrets::addon_secret("paper", "r1", "token").is_some(), "the removal alone deletes nothing: the secrets go when the settings are in the file (CFG-096)");
    // what the window does after a save that holds the settings in the file: the note, settled with nothing in use, is deleted
    let fields = f.app.account_secret_fields("paper");
    assert_eq!(fields, ["token"], "the secret fields of the manifest");
    let mut leaving = crate::secrets::leaving::Leaving::default();
    leaving.note_addon_account("paper", "r1", fields);
    leaving.settle(|_| false).expect("the note is to be deleted").run();
    assert!(crate::secrets::addon_secret("paper", "r1", "token").is_none(), "the entry of the removed account is gone");
    assert!(crate::secrets::addon_secret("paper", "r2", "token").is_some(), "another account keeps its secret");
    assert!(!f.app.remove_account(&mut addons, "paper", "r1", &enabled, &waker()), "an account that is not there changes nothing");
}

/// A save of `cfg` as the window makes it (`save_settings_merged` calls this one function); the outcome too.
fn save_as_the_window_does(cfg: &mut crate::config::Config, leaving: &mut crate::secrets::leaving::Leaving) -> (Result<(), String>, crate::config::SaveOutcome) {
    let mut out = crate::config::SaveOutcome::default();
    let saved = crate::settings_file::save_settings(cfg, leaving, &mut out);
    (saved, out)
}

// spec: CFG-096, EXT-104, SEC-011
#[test]
fn cfg_096_the_secrets_of_a_removed_add_on_account_go_after_the_save_that_holds_the_accounts_in_the_file_and_stay_when_it_fails_or_the_file_brings_the_account_back() {
    use crate::secrets::leaving::Leaving;
    use shale_fsio::fault::{self, Fault, Step};
    let settings = crate::config::testing::TestConfig::new("addon-account-secrets");
    let mut f = with_settings("cfg096", PAPER_ACCOUNTS);
    let enabled = strings(&["paper"]);
    let (mut cfg, mut leaving) = (crate::config::Config::default(), Leaving::default());
    for id in ["c1", "c2"] {
        model::upsert(&mut cfg.addons, "paper", account(id));
        assert!(crate::secrets::set_addon_secret("paper", id, "token", "tok-cfg096"));
    }
    save_as_the_window_does(&mut cfg, &mut leaving).0.unwrap();
    if !shale_fsio::exchange_supported(settings.file().parent().unwrap()) {
        return;
    }
    let started = crate::settings_file::deletions_started();
    // the person removes c1 (what `addon_accounts_apply` does), and the save fails
    let fields = f.app.account_secret_fields("paper");
    assert!(f.app.remove_account(&mut cfg.addons, "paper", "c1", &enabled, &waker()));
    leaving.note_addon_account("paper", "c1", fields);
    let armed = fault::arm(Step::Exchange, 0, Fault::Error);
    // the break: in `remove_account` clear the secrets at once (a job), or in `save_settings` start the deletion without the `in_file` test
    let (saved, out) = save_as_the_window_does(&mut cfg, &mut leaving);
    drop(armed);
    assert!(saved.is_err() && !out.in_file);
    assert!(crate::secrets::addon_secret("paper", "c1", "token").is_some(), "the secret is still in the keyring");
    assert_eq!((leaving.waiting(), crate::settings_file::deletions_started()), (1, started), "the note waits, no deletion was started");
    // the next save that goes through
    let (saved, out) = save_as_the_window_does(&mut cfg, &mut leaving);
    assert!(saved.is_ok() && out.written && out.in_file);
    assert_eq!((leaving.waiting(), crate::settings_file::deletions_started()), (0, started + 1));
    wait_for("the secret of c1 to be deleted", || crate::secrets::addon_secret("paper", "c1", "token").is_none());
    assert!(crate::secrets::addon_secret("paper", "c2", "token").is_some(), "another account keeps its secret");
    // c2 is removed, and another program changed its entry in the file: the file's accounts are back
    let text = std::fs::read_to_string(settings.file()).unwrap();
    assert!(text.contains("Account c2"));
    crate::config::write_private(&settings.file(), text.replace("Account c2", "Account c2 edited").as_bytes()).unwrap();
    let fields = f.app.account_secret_fields("paper");
    assert!(f.app.remove_account(&mut cfg.addons, "paper", "c2", &enabled, &waker()));
    leaving.note_addon_account("paper", "c2", fields);
    // the break: in `uses_secret` answer false for `Kind::Addon`
    let (saved, out) = save_as_the_window_does(&mut cfg, &mut leaving);
    assert!(saved.is_ok() && out.in_file && out.took_in);
    assert_eq!(model::read(&cfg.addons, "paper").iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["Account c2 edited"], "the file's account is back");
    assert_eq!((leaving.waiting(), crate::settings_file::deletions_started()), (0, started + 1), "its note is dropped and no deletion was started");
    assert!(crate::secrets::addon_secret("paper", "c2", "token").is_some());
    save_as_the_window_does(&mut cfg, &mut leaving).0.unwrap();
    assert_eq!(crate::settings_file::deletions_started(), started + 1, "a later save deletes nothing either");
    crate::secrets::clear_addon_secret("paper", "c2", "token");
}

/// The person allowed redirects of account `id` of `paper` to one host, and refused another; a question about a third waits.
fn redirect_answers(id: &str) -> String {
    use crate::connector_hosts::{allow_redirects, entry_of, pending, post, refuse};
    use crate::http_curl::Origin;
    let key = crate::extension::accounts::credential::redirect_key("paper", id);
    let at = |url: &str| Origin::parse(url).unwrap();
    let ask = |to: &str| post(Some(&key), &crate::http_redirect::HttpError::NeedsApproval { connector: "Work".into(), from: Box::new(at("https://helpdesk.example.com/")), to: Box::new(at(to)), with_body: false });
    allow_redirects(&key, &at("https://allowed1455.example/")).unwrap();
    ask("https://refused1455.example/");
    refuse(&pending().expect("the question"));
    ask("https://waiting1455.example/");
    assert!(pending().is_some_and(|q| q.key == key), "the question that waits is this account's");
    assert_eq!(crate::connector_hosts::approved(&key), ["allowed1455.example"]);
    assert!(crate::connector_hosts::refused().contains(&(key.clone(), entry_of(&at("https://refused1455.example/")))));
    key
}

/// Nothing of the answers for `key` is left.
fn no_answers(key: &str) -> bool {
    use crate::connector_hosts::{approved, pending, refused};
    approved(key).is_empty() && pending().is_none_or(|q| q.key != key) && !refused().iter().any(|(k, _)| k == key)
}

// spec: EXT-390, SEC-066, EXT-104
#[test]
fn sec_066_removing_an_account_forgets_what_was_allowed_for_its_redirects_and_keeps_another_accounts() {
    let mut f = with_settings("gone-removed", PAPER_ACCOUNTS);
    let enabled = strings(&["paper"]);
    let mut addons = addons_with("paper", "s1455a");
    model::upsert(&mut addons, "paper", account("s1455b"));
    let gone = redirect_answers("s1455a");
    let kept = crate::extension::accounts::credential::redirect_key("paper", "s1455b");
    crate::connector_hosts::allow_redirects(&kept, &crate::http_curl::Origin::parse("https://allowed1455.example/").unwrap()).unwrap();
    assert!(f.app.remove_account(&mut addons, "paper", "s1455a", &enabled, &waker()));
    assert!(no_answers(&gone));
    assert_eq!(crate::connector_hosts::approved(&kept), ["allowed1455.example"], "another account keeps its list");
    crate::connector_hosts::account_gone(&kept).unwrap();
}

// spec: SEC-066, EXT-390
#[test]
fn sec_066_cancelling_the_form_of_a_new_account_forgets_its_redirects_and_cancelling_an_edit_keeps_them() {
    let mut f = with_settings("gone-cancelled", PAPER_ACCOUNTS);
    assert!(f.app.add_account("paper"));
    let gone = redirect_answers(&f.app.form().unwrap().account.id.clone());
    f.app.close_form();
    assert!(f.app.form().is_none() && no_answers(&gone));
    // the account of an edit is still there, and so is its list
    let addons = addons_with("paper", "s1455c");
    let kept = redirect_answers("s1455c");
    f.app.edit_account(&addons, "paper", "s1455c");
    f.app.close_form();
    assert_eq!(crate::connector_hosts::approved(&kept), ["allowed1455.example"]);
    crate::connector_hosts::account_gone(&kept).unwrap();
}

// spec: EXT-104
#[test]
fn ext_104_the_page_lists_the_add_ons_that_describe_accounts_with_their_accounts() {
    let mut f = with_settings("view", PAPER_ACCOUNTS);
    let addons = addons_with("paper", "v1");
    let vault = TestDir::new("view-vault");
    let root_buf = vault.to_path_buf();
    let root: &Path = root_buf.as_path();
    let view = f.app.accounts_view(&addons, Some(root), "laptop");
    assert_eq!(view.len(), 1, "zammad ships with no manifest and paper has one that describes accounts");
    assert_eq!((view[0].id.as_str(), view[0].rows.len(), view[0].here), ("paper", 1, Some(false)));
    assert!(view[0].rows[0].result.is_none() && view[0].rows[0].ask.is_none() && !view[0].rows[0].syncing);
    f.app.claim(root, "paper", "laptop").unwrap();
    assert_eq!(f.app.accounts_view(&addons, Some(root), "laptop")[0].here, Some(true));
    assert_eq!(f.app.accounts_view(&addons, None, "laptop")[0].here, None, "no vault: no computer to name");
    assert!(plain("view-plain").app.accounts_view(&addons, None, "laptop").is_empty(), "no manifest with accounts: none to draw");
    // a form for a new account is made from the manifest, one for an add-on without accounts is not
    assert!(f.app.add_account("paper") && f.app.form().is_some_and(|f| !f.editing));
    assert!(!f.app.add_account("zammad"));
    f.app.edit_account(&addons, "paper", "v1");
    assert!(f.app.form().is_some_and(|f| f.editing && f.account.id == "v1"));
    f.app.close_form();
    assert!(f.app.form().is_none());
}

// spec: ZAM-049, EXT-104
#[test]
fn zam_049_the_horizon_of_the_fetch_travels_with_the_run_and_the_record_never_holds_a_secret() {
    let mut f = with_settings("horizon", PAPER_ACCOUNTS);
    let (vault, enabled, mut addons) = (TestDir::new("horizon-vault"), vec!["paper".to_string()], addons_with("paper", "h1"));
    let root = vault.to_path_buf();
    // a value of a secret field in the file (an old entry) never reaches the add-on, and the other values do
    let mut a = account("h1");
    a.values.insert("token".into(), json!("never-sent"));
    a.values.insert("note".into(), json!("hello"));
    model::upsert(&mut addons, "paper", a);
    f.app.set_horizon("paper", Some(6));
    f.app.sync_now(&addons, "paper", "h1", &root, true, &RunEnv { enabled: &enabled, waker: &waker() }).unwrap();
    wait_for("the sync request", || !f.script.seen(methods::SYNC).is_empty());
    let sent = f.script.seen(methods::SYNC)[0].clone();
    assert_eq!(sent["horizon_months"], json!(6));
    assert_eq!(sent["record"]["note"], json!("hello"));
    assert!(!sent.to_string().contains("never-sent"), "{sent}");
    wait_for("the run to end", || !f.app.poll_syncs().is_empty());
    // no limit: the field is left out
    f.app.set_horizon("paper", None);
    f.app.sync_now(&addons, "paper", "h1", &root, true, &RunEnv { enabled: &enabled, waker: &waker() }).unwrap();
    wait_for("the second sync request", || f.script.seen(methods::SYNC).len() == 2);
    assert!(f.script.seen(methods::SYNC)[1].get("horizon_months").is_none());
}

// spec: EXT-095
#[test]
fn ext_095_an_add_on_whose_note_layout_collides_with_another_installed_ones_is_not_started() {
    use super::testkit::{strings, with_manifest};
    const LAYOUT: &str = "\n[note_layout]\nowned_prefixes = [\"paper-\"]\nidentity_keys = [\"IDENTITY\"]\nhash_key = \"paper-hash\"\nblock_info = \"paper-block\"\n";
    let f = with_manifest("layout-collision", "paper", "", &LAYOUT.replace("IDENTITY", "zammad-id"));
    let mut app = f.app;
    // the shipped Zammad has its manifest next to its helper (EXT-106): its layout is known before it runs
    std::fs::write(f.dir.join("shipped").join("shale-source-zammad.toml"), shale_addon_zammad::MANIFEST).unwrap();
    app.installer_changed();
    let why = app.layout_collision("paper").expect("both name notes by zammad-id");
    assert!(why.contains("collides with the one of Zammad") && why.contains("zammad-id"), "{why}");
    assert!(app.layout_collision("zammad").unwrap().contains("collides with the one of Paper"), "{:?}", app.layout_collision("zammad"));
    let refused = app.start("paper", &strings(&["paper"]), &waker()).unwrap_err();
    assert!(refused.contains("is not started") && refused.contains("note layout collides"), "{refused}");
    assert_eq!(app.status("paper"), None, "it was not started");
    // an identity key of its own: no collision, and it starts
    let g = with_manifest("layout-no-collision", "paper", "", &LAYOUT.replace("IDENTITY", "paper-id"));
    let mut app = g.app;
    std::fs::write(g.dir.join("shipped").join("shale-source-zammad.toml"), shale_addon_zammad::MANIFEST).unwrap();
    app.installer_changed();
    assert_eq!(app.layout_collision("paper"), None);
    assert!(app.start("paper", &strings(&["paper"]), &waker()).is_ok());
    // an add-on with no layout collides with nothing
    assert_eq!(plain("layout-none").app.layout_collision("zammad"), None);
}

// spec: EXT-111
#[test]
fn ext_111_an_add_on_whose_second_family_collides_with_another_add_ons_is_not_started() {
    use super::testkit::{strings, with_manifest};
    // the main family has its own names; the second family of Paper names its notes by Zammad's `zammad-id`
    const LAYOUTS: &str = "\n[note_layout]\nowned_prefixes = [\"paper-\"]\nidentity_keys = [\"paper-id\"]\nhash_key = \"paper-hash\"\nblock_info = \"paper-block\"\n\n[[note_layouts]]\nfamily = \"people\"\nfolder = \"Paper-People\"\nowned_prefixes = [\"paper-p-\"]\nidentity_keys = [\"IDENTITY\"]\n";
    let f = with_manifest("family-collision", "paper", "", &LAYOUTS.replace("IDENTITY", "zammad-id"));
    let mut app = f.app;
    std::fs::write(f.dir.join("shipped").join("shale-source-zammad.toml"), shale_addon_zammad::MANIFEST).unwrap();
    app.installer_changed();
    let why = app.layout_collision("paper").expect("the second family of Paper collides with the tickets of Zammad");
    assert!(why.contains("collides with the one of Zammad") && why.contains("zammad-id"), "{why}");
    let refused = app.start("paper", &strings(&["paper"]), &waker()).unwrap_err();
    assert!(refused.contains("is not started") && refused.contains("note layout collides"), "{refused}");
    // names of its own for every family: it starts
    let g = with_manifest("family-no-collision", "paper", "", &LAYOUTS.replace("IDENTITY", "paper-p-id"));
    let mut app = g.app;
    std::fs::write(g.dir.join("shipped").join("shale-source-zammad.toml"), shale_addon_zammad::MANIFEST).unwrap();
    app.installer_changed();
    assert_eq!(app.layout_collision("paper"), None);
    assert!(app.start("paper", &strings(&["paper"]), &waker()).is_ok());
    // two families of one add-on that share their folder, or their identity keys, cannot live together either
    let same_folder = LAYOUTS.replace("IDENTITY", "paper-p-id").replace("folder = \"Paper-People\"\n", "");
    let h = with_manifest("family-same-folder", "paper", "", &same_folder);
    assert!(h.app.layout_collision("paper").unwrap().contains("share a folder"));
    let same_identity = LAYOUTS.replace("IDENTITY", "paper-id");
    let i = with_manifest("family-same-identity", "paper", "", &same_identity);
    assert!(i.app.layout_collision("paper").unwrap().contains("same identity keys"));
}

// spec: EXT-120, EXT-111
#[test]
fn ext_120_a_family_folder_inside_or_holding_another_add_ons_or_a_core_sources_folder_is_not_started_by_the_configured_values() {
    use super::testkit::{strings, with_manifest};
    use crate::source_folders::{Source, SourceFolder};
    const LAYOUTS: &str = "\n[note_layout]\nowned_prefixes = [\"paper-\"]\nidentity_keys = [\"paper-id\"]\nhash_key = \"paper-hash\"\nblock_info = \"paper-block\"\n\n[[note_layouts]]\nfamily = \"people\"\nfolder = \"FOLDER\"\nowned_prefixes = [\"paper-p-\"]\nidentity_keys = [\"paper-p-id\"]\n";
    let core = vec![
        SourceFolder { folder: "addons/Chat/Rooms".into(), source: Source::Chat },
        SourceFolder { folder: "addons/Zammad-Kontakte".into(), source: Source::ZammadContacts },
        SourceFolder { folder: "Social".into(), source: Source::SocialImport },
    ];
    let settings = crate::vault_state::VaultSettings::default();
    let none = Map::new();
    let try_folder = |tag: &str, folder: &str, addons: &Map<String, Value>| {
        let f = with_manifest(tag, "paper", "", &LAYOUTS.replace("FOLDER", folder));
        let mut app = f.app;
        std::fs::write(f.dir.join("shipped").join("shale-source-zammad.toml"), shale_addon_zammad::MANIFEST).unwrap();
        app.installer_changed();
        app.refresh_claims(addons, &settings, core.clone(), false);
        (app.layout_collision("paper"), app.layout_collision("zammad"), app.start("paper", &strings(&["paper"]), &waker()))
    };
    // a folder of its own: free, and the Zammad add-on is no collision with the core's Zammad folders (they are its own)
    let (paper, zammad, started) = try_folder("claims-free", "Paper-People", &none);
    assert_eq!((paper, zammad), (None, None));
    assert!(started.is_ok());
    // inside a core source's folder, holding one, and the folder of the Zammad add-on's contacts
    for (tag, folder, owner) in [("claims-inside", "Chat/Rooms/People", "Shale's chat archive"), ("claims-holds", "Chat", "Shale's chat archive"), ("claims-addon", "zammad-kontakte", "the add-on Zammad")] {
        let (paper, _, started) = try_folder(tag, folder, &none);
        let why = paper.unwrap_or_else(|| panic!("{folder} collides"));
        assert!(why.contains("Folder of the people notes") && why.contains(owner), "{why}");
        assert!(started.unwrap_err().contains("is not started"), "{tag}");
    }
    // the configured values decide, not fixed names: the person renamed the contacts' folder of Zammad away and Paper may have the old name
    let renamed: Map<String, Value> = serde_json::from_value(json!({"zammad": {"folders": {"contact": "Kontakte-neu"}}})).unwrap();
    let (paper, _, _) = try_folder("claims-renamed", "Zammad-Kontakte", &renamed);
    assert_eq!(paper, None);
    let (paper, _, _) = try_folder("claims-renamed-to", "Kontakte-neu", &renamed);
    assert!(paper.unwrap().contains("the add-on Zammad"));
}

// spec: EXT-114
#[test]
fn ext_114_an_address_book_family_that_owns_a_key_of_the_matching_is_not_started() {
    use super::testkit::{strings, with_manifest};
    const LAYOUTS: &str = "\n[note_layout]\nowned_prefixes = [\"paper-\"]\nidentity_keys = [\"paper-id\"]\nhash_key = \"paper-hash\"\nblock_info = \"paper-block\"\n\n[[note_layouts]]\nfamily = \"people\"\nfolder = \"Paper-People\"\nowned_keys = [\"OWNED\"]\nidentity_keys = [\"paper-p-id\"]\n[note_layouts.address_book]\nkind = \"zammad\"\nname = \"Paper people\"\n";
    let ok = with_manifest("book-ok", "paper", "", &LAYOUTS.replace("OWNED", "name"));
    assert_eq!(ok.app.layout_collision("paper"), None);
    for key in ["own-contact", "own-contact-match", "own-contact-possible"] {
        let f = with_manifest(&format!("book-{key}"), "paper", "", &LAYOUTS.replace("OWNED", key));
        let mut app = f.app;
        let why = app.layout_collision("paper").unwrap_or_else(|| panic!("{key} is the matching's"));
        assert!(why.contains(key) && why.contains("address book"), "{why}");
        let refused = app.start("paper", &strings(&["paper"]), &waker()).unwrap_err();
        assert!(refused.contains("is not started"), "{refused}");
    }
}

// spec: EXT-118, EXT-015
#[test]
fn ext_118_the_busy_list_says_writing_the_notes_of_name_n_of_m_and_drops_the_entry_when_the_queue_is_empty() {
    use crate::busy::Busy;
    use std::collections::BTreeMap;
    let busy = Busy::default();
    let mut writing = BTreeMap::new();
    let labels = |busy: &Busy| busy.list().into_iter().map(|t| t.label).collect::<Vec<_>>();
    super::accounts::sync_writing(&busy, &mut writing, &[("zammad".to_string(), Some((0, 134))), ("paper".to_string(), None)]);
    assert_eq!(labels(&busy), ["Writing the notes of Zammad: 0 of 134"], "one entry for the add-on that writes");
    super::accounts::sync_writing(&busy, &mut writing, &[("zammad".to_string(), Some((40, 134))), ("paper".to_string(), None)]);
    assert_eq!(labels(&busy), ["Writing the notes of Zammad: 40 of 134"], "the same entry, relabelled");
    super::accounts::sync_writing(&busy, &mut writing, &[("zammad".to_string(), None), ("paper".to_string(), None)]);
    assert!(labels(&busy).is_empty(), "the entry goes away when the queue is empty");
    // an add-on that is stopped takes its entry with it
    super::accounts::sync_writing(&busy, &mut writing, &[("zammad".to_string(), Some((1, 2)))]);
    super::accounts::sync_writing(&busy, &mut writing, &[]);
    assert!(labels(&busy).is_empty());
}

// spec: EXT-314, FRG-010, EXT-021
#[test]
fn frg_010_removing_an_account_takes_its_rows_and_its_token_out_of_the_index_file_when_the_add_on_is_not_wired_and_leaves_the_others() {
    use crate::extension::services::index::Index;
    use shale_source_protocol::{Changes, Family, Item};
    let mut f = with_settings("remove-index", PAPER_ACCOUNTS);
    let enabled = vec!["paper".to_string()];
    let file = crate::extension::launch::host_dir(&f.data, "paper").join("index.json");
    let item = |id: &str| Item { id: id.into(), collection: "o/n".into(), family: Family::Generic, envelope: Default::default(), body: None, attachments: vec![], payload: None };
    let mut index = Index::new();
    for account in ["r1", "r2"] {
        index.apply(&Changes { account: account.into(), collection: "o/n".into(), upserts: vec![item("issue/1"), item("issue/2")], ..Changes::default() });
        index.apply(&Changes { account: account.into(), collection: "*".into(), new_token: Some(format!("cursors of {account}")), ..Changes::default() });
    }
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    index.save(&file).unwrap();
    let mut addons = addons_with("paper", "r1");
    model::upsert(&mut addons, "paper", account("r2"));
    assert!(f.app.remove_account(&mut addons, "paper", "r1", &enabled, &waker()));
    let back = Index::load(&file).unwrap();
    assert_eq!((back.len(), back.token("r1", "*"), back.token("r2", "*")), (2, None, Some("cursors of r2")), "the removed account's items and token are gone, the other account's stay");
    assert!(back.get("r1", "o/n", "issue/1").is_none() && back.get("r2", "o/n", "issue/1").is_some());
}

// ---------------------------------------------------------------- the calls of the account form (EXT-390)

/// The tail of a manifest with a token and a button of the form.
const CALL_ACCOUNTS: &str = "
[credential]
field = \"token\"
scheme = \"token\"
[[actions]]
id = \"check\"
label = \"Check the account\"
account = true
[account_schema]
[[account_schema.fields]]
id = \"note\"
label = \"Note\"
kind = \"text\"
";

/// The folder in which each call keeps its big answers: empty again when every call has ended and dropped its helper.
fn runs_folder(f: &Fixture) -> std::path::PathBuf {
    f.data.join("shale").join("runs").join("paper")
}

fn nothing_runs(f: &Fixture) -> bool {
    std::fs::read_dir(runs_folder(f)).map_or(true, |mut d| d.next().is_none())
}

/// A fixture whose add-on `paper` is on and known to the runner, and the account `id` that is saved (address `url`, secret `stored` in the keyring; the id is the
/// test's own, the pretend keyring is shared).
fn call_fixture(tag: &str, id: &str, url: &str, stored: &str) -> (Fixture, Map<String, Value>) {
    let mut f = with_settings(tag, CALL_ACCOUNTS);
    let mut addons = addons_with("paper", id);
    let mut a = model::read(&addons, "paper").remove(0);
    a.url = url.to_string();
    model::upsert(&mut addons, "paper", a);
    assert!(crate::secrets::set_addon_secret("paper", id, "token", stored));
    f.app.tick(&strings(&["paper"]));
    (f, addons)
}

/// The answer of the button `check` of the open form, waited for.
fn answered(f: &mut Fixture) -> RowState {
    wait_for("the answer of the button", || {
        f.app.form_mut().unwrap().poll_calls();
        f.app.form().unwrap().action_state("check") != RowState::Running
    });
    f.app.form().unwrap().action_state("check")
}

/// `invoke` of `check` that makes the helper ask the host for `GET <base><path>` for the account `id`: the answer is what the host said.
fn get(call: &mut super::runs::RunCall, id: &str, base: &str, path: &str) -> Value {
    let send = json!({"send": {"method": "http/request", "params": {"account": id, "method": "GET", "url": format!("{base}{path}")}}});
    call.invoke("check", send).expect("the helper answers")
}

// spec: EXT-390, EXT-094, EXT-042
#[test]
fn ext_390_the_request_of_a_call_of_the_form_carries_the_typed_token_to_the_typed_address_or_the_stored_one() {
    if !has_curl() {
        return;
    }
    let (base, server) = mock_http(3, |_m, path, headers, _body| {
        let want = match path {
            "/typed" => "tok-typed",
            "/retyped" => "tok-retyped",
            "/stored" => "tok-stored",
            other => panic!("a request to {other}"),
        };
        assert!(headers.to_ascii_lowercase().contains(&format!("authorization: token token={want}")), "{path}: {headers}");
        (200, "{}".into())
    });
    // (the saved accounts are at an address nobody listens at: a request that goes there fails)
    let (mut f, mut addons) = call_fixture("form-http", "f390old", "https://old.example.invalid", "tok-stored-for-the-old-address");
    let mut other = model::read(&addons, "paper").remove(0);
    (other.id, other.name, other.url) = ("f390same".into(), "Same address".into(), base.clone());
    model::upsert(&mut addons, "paper", other);
    assert!(crate::secrets::set_addon_secret("paper", "f390same", "token", "tok-stored"));
    let before = addons.clone();
    // a new account with a typed token: the typed one goes to the typed address, the keyring is not asked and holds nothing for it
    assert!(f.app.add_account("paper"));
    let id = {
        let form = f.app.form_mut().unwrap();
        (form.account.name, form.account.url) = ("New".into(), base.clone());
        form.secrets.insert("token".into(), crate::secret::Secret::new("tok-typed"));
        form.account.id.clone()
    };
    let mut call = f.app.form_call().expect("a call");
    assert_eq!(get(&mut call, &id, &base, "/typed")["ok"]["status"], 200);
    drop(call);
    assert_eq!((crate::secrets::addon_secret_lookups("paper", &id, "token"), crate::secrets::addon_secret("paper", &id, "token")), (0, None));
    // a saved account at another address, with a newly typed token: the typed token, for the typed address
    f.app.edit_account(&addons, "paper", "f390old");
    {
        let form = f.app.form_mut().unwrap();
        form.account.url.clone_from(&base);
        form.secrets.insert("token".into(), crate::secret::Secret::new("tok-retyped"));
    }
    let mut call = f.app.form_call().expect("a call");
    assert_eq!(get(&mut call, "f390old", &base, "/retyped")["ok"]["status"], 200);
    drop(call);
    assert_eq!(crate::secrets::addon_secret_lookups("paper", "f390old", "token"), 0, "the stored token of the old address was not read");
    // a saved account at its own address and nothing typed: the stored token
    f.app.edit_account(&addons, "paper", "f390same");
    let mut call = f.app.form_call().expect("a call");
    assert_eq!(get(&mut call, "f390same", &base, "/stored")["ok"]["status"], 200);
    drop(call);
    assert_eq!(crate::secrets::addon_secret_lookups("paper", "f390same", "token"), 1);
    assert_eq!(server.join().unwrap().len(), 3);
    assert_eq!(addons, before, "the settings were not touched");
    assert!(!format!("{:?}", f.script.seen.lock().unwrap()).contains("tok-"), "the add-on never saw a token");
}

// spec: EXT-390, EXT-042
#[test]
fn ext_390_a_saved_account_whose_address_changed_and_a_new_account_without_a_token_start_nothing_and_say_why() {
    let (mut f, addons) = call_fixture("form-nothing", "f390nothing", "https://helpdesk.example.com", "tok-stored");
    let launched = |f: &Fixture| f.made.lock().unwrap().len();
    let start = launched(&f);
    // the address changed and no token typed
    f.app.edit_account(&addons, "paper", "f390nothing");
    f.app.form_mut().unwrap().account.url = "https://elsewhere.example.com".into();
    f.app.press_action("check", || {});
    assert_eq!(f.app.form().unwrap().action_state("check"), RowState::Said(Err("The address changed: type the token or password again.".to_string())));
    // a new account without a token: the missing field is named
    assert!(f.app.add_account("paper"));
    f.app.form_mut().unwrap().account.url = "https://helpdesk.example.com".into();
    f.app.press_action("check", || {});
    assert_eq!(f.app.form().unwrap().action_state("check"), RowState::Said(Err("Token or password is required.".to_string())));
    // a wrong address is told before anything starts
    f.app.form_mut().unwrap().account.url = "not an address".into();
    f.app.press_action("check", || {});
    assert!(matches!(f.app.form().unwrap().action_state("check"), RowState::Said(Err(why)) if why.starts_with("The address")));
    assert_eq!((launched(&f), f.script.seen(methods::INVOKE).len()), (start, 0), "no helper was launched and nothing was asked");
}

// spec: EXT-390, EXT-094
#[test]
fn ext_390_a_button_of_the_form_asks_a_helper_of_its_own_and_the_running_add_on_gets_nothing() {
    let (mut f, addons) = call_fixture("form-own", "f390own", "https://helpdesk.example.com", "tok-stored");
    assert!(f.app.add_account("paper"));
    let id = {
        let form = f.app.form_mut().unwrap();
        form.account.url = "https://helpdesk.example.com".into();
        form.secrets.insert("token".into(), crate::secret::Secret::new("tok-never-sent"));
        form.account.id.clone()
    };
    f.app.press_action("check", || {});
    assert!(matches!(answered(&mut f), RowState::Said(Ok(_))));
    // the helper of the call got the invoke, with the account as the form holds it; the add-on that runs all the time was never started
    let seen = f.script.seen(methods::INVOKE);
    assert_eq!((seen.len(), seen[0]["action"].as_str(), seen[0]["account"].as_str()), (1, Some("check"), Some(id.as_str())), "{seen:?}");
    assert!(f.app.hosts.is_empty() && f.app.status("paper").is_none(), "nothing went to the running add-on");
    assert_eq!(f.made.lock().unwrap().len(), 1, "one helper, for the call");
    // nothing about the account stays behind: not in the settings, not in the keyring, not in what the add-on got
    assert_eq!(model::read(&addons, "paper").len(), 1);
    assert!(crate::secrets::addon_secret("paper", &id, "token").is_none());
    assert!(!format!("{:?}", f.script.seen.lock().unwrap()).contains("tok-never-sent"));
    wait_for("the helper to end", || nothing_runs(&f));
}

// spec: EXT-390
#[test]
fn ext_390_a_button_pressed_twice_starts_no_second_call_and_a_closed_form_drops_the_answer() {
    let (mut f, addons) = call_fixture("form-twice", "f390twice", "https://helpdesk.example.com", "tok-stored");
    f.app.edit_account(&addons, "paper", "f390twice");
    // the helper holds the call until it is let go
    let (release, gate) = std::sync::mpsc::channel();
    *f.script.gate.lock().unwrap() = Some(gate);
    f.app.press_action("check", || {});
    wait_for("the helper to get the call", || !f.script.seen(methods::INVOKE).is_empty());
    let launched = f.made.lock().unwrap().len();
    assert_eq!(f.app.form().unwrap().action_state("check"), RowState::Running);
    f.app.press_action("check", || {});
    assert_eq!((f.made.lock().unwrap().len(), f.script.seen(methods::INVOKE).len()), (launched, 1), "a second press while one runs starts nothing");
    release.send(()).unwrap();
    assert!(matches!(answered(&mut f), RowState::Said(Ok(_))));
    wait_for("the helper to end", || nothing_runs(&f));
    // a call that is running when the form is closed: its answer is dropped, also for the form that is opened next
    let (release, gate) = std::sync::mpsc::channel();
    *f.script.gate.lock().unwrap() = Some(gate);
    f.app.press_action("check", || {});
    wait_for("the helper to get the second call", || f.script.seen(methods::INVOKE).len() == 2);
    f.app.close_form();
    release.send(()).unwrap();
    wait_for("the helper to end", || nothing_runs(&f));
    f.app.edit_account(&addons, "paper", "f390twice");
    assert!(!f.app.form_mut().unwrap().poll_calls());
    assert_eq!(f.app.form().unwrap().action_state("check"), RowState::Idle);
}

// spec: EXT-390
#[test]
fn ext_390_an_add_on_that_is_off_or_not_installed_says_so_in_words_and_a_calendar_add_on_announces_what_it_needs() {
    let (mut f, addons) = call_fixture("form-off", "f390off", "https://helpdesk.example.com", "tok-stored");
    f.app.edit_account(&addons, "paper", "f390off");
    f.app.tick(&[]);
    f.app.press_action("check", || {});
    assert_eq!(f.app.form().unwrap().action_state("check"), RowState::Said(Err("Paper is switched off: turn it on in Settings \u{2192} Add-ons".to_string())));
    assert!(f.made.lock().unwrap().is_empty());
    let calendar: shale_source_protocol::Manifest = serde_json::from_value(json!({"id": "caldav", "version": "0.1.0", "protocol": {"min": "1.0", "max": "1.1"}, "families": ["icalendar"]})).unwrap();
    assert_eq!(super::accounts::form_needs(&calendar), crate::extension::accounts::CALENDAR_NEEDS);
    assert!(!crate::extension::accounts::CALENDAR_NEEDS.is_empty());
    let other: shale_source_protocol::Manifest = serde_json::from_value(json!({"id": "zammad", "version": "0.1.0", "protocol": {"min": "1.0", "max": "1.1"}})).unwrap();
    assert!(super::accounts::form_needs(&other).is_empty());
}

/// The tail of the manifest of an add-on that only answers: it has accounts and nothing to sync.
const NEVER_SYNCS: &str = "
[credential]
field = \"token\"
scheme = \"token\"
[account_schema]
sync = false
";

// spec: EXT-456
#[test]
fn ext_456_no_sync_of_an_add_on_that_never_syncs_is_started_by_any_way() {
    for (tag, tail, syncs) in [("neversync", NEVER_SYNCS, false), ("syncsasbefore", PAPER_ACCOUNTS, true)] {
        let mut f = with_settings(tag, tail);
        let vault = TestDir::new(&format!("{tag}-vault"));
        let root = vault.to_path_buf();
        let (enabled, addons, w) = (vec!["paper".to_string()], addons_with("paper", "a1"), waker());
        // (claimed here, so that the device rule is not what holds a run back)
        f.app.claim(&root, "paper", "laptop").unwrap();
        let env = RunEnv { enabled: &enabled, waker: &w };
        let by_hand = f.app.sync_by_hand(&addons, "paper", "a1", &root, &env);
        assert_eq!(by_hand.is_ok(), syncs, "{by_hand:?}");
        if syncs {
            wait_for("the run of the control", || f.script.seen(methods::SYNC).len() == 1);
            continue;
        }
        assert!(by_hand.unwrap_err().contains("nothing to sync"));
        let now = Instant::now();
        for at in [now, now + Duration::from_secs(2 * 3600)] {
            assert!(f.app.schedule(&addons, &enabled, Some(&root), "laptop", &w, at).is_empty());
            // (passed over, not tried and refused)
            assert_eq!(f.app.scheduler.tried_at(&(root.clone(), ("paper".to_string(), "a1".to_string()))), None);
        }
        f.app.refresh_when_stale(&addons, &enabled, Some(&root), "laptop", &w, (now + Duration::from_secs(3 * 3600), "paper"));
        assert!(f.app.sync_now(&addons, "paper", "a1", &root, true, &env).is_err());
        f.app.queue.push(super::queue::Entry { addon: "paper".to_string(), account: "a1".to_string(), vault: root.clone(), work: super::queue::Work::Sync { confirmed: false, manual: true } });
        assert!(f.app.schedule(&addons, &enabled, Some(&root), "laptop", &w, now).is_empty());
        assert!(f.app.queue.is_empty(), "what waited is dropped");
        assert!(f.made.lock().unwrap().is_empty(), "the add-on is not even started for a sync");
        assert!(f.script.seen(methods::SYNC).is_empty());
    }
}

/// Old files that cannot be listed.
#[derive(Debug)]
struct Unlistable;

impl crate::extension::services::device_state::OldFiles for Unlistable {
    fn take_over(&self, _: &crate::extension::services::device_state::DeviceStore, _: &str, _: &str, _: &str) -> Result<(), String> {
        Ok(())
    }
    fn of_account(&self, _: &str) -> Result<Vec<std::path::PathBuf>, String> {
        Err("the folder cannot be listed".to_string())
    }
    fn caches(&self) -> Result<Vec<std::path::PathBuf>, String> {
        self.of_account("")
    }
    fn all(&self) -> Result<Vec<std::path::PathBuf>, String> {
        self.of_account("")
    }
}

// spec: EXT-489, EXT-104
#[test]
fn ext_489_the_person_is_told_when_old_files_of_a_removed_account_stayed() {
    use crate::extension::services::device_state::DeviceStore;
    for stayed in [true, false] {
        let mut f = with_settings("removal-notice", PAPER_ACCOUNTS);
        let enabled = vec!["paper".to_string()];
        let mut addons = addons_with("paper", "r1");
        // (the add-on runs already: with a note there, a start would take the thread's way, which `prepare_tests` covers)
        f.app.start("paper", &enabled, &waker()).unwrap();
        if stayed {
            let store = DeviceStore::new(&f.dir.join("data"), "paper", &[]).with_old_files(std::sync::Arc::new(Unlistable));
            store.handle(&json!({"op": "forget", "account": "r1"})).unwrap_err();
        }
        f.script.refuse(ACCOUNT_REMOVED, &["the folder cannot be listed"]);
        assert!(f.app.remove_account(&mut addons, "paper", "r1", &enabled, &waker()));
        let mut notices = Vec::new();
        wait_for("the answer to be read", || {
            notices.extend(f.app.tick(&enabled));
            f.app.removals.is_empty()
        });
        if stayed {
            assert!(notices.len() == 1 && notices[0].contains("removed account") && notices[0].contains("cannot be listed"), "{notices:?}");
        } else {
            assert_eq!(notices, Vec::<String>::new(), "an add-on that only does not know the action is not reported");
        }
    }
}
