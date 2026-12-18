//! The accounts in the add-on state (EXT-104, EXT-105): a started add-on is told its accounts and how a request for each is
//! answered, the scheduler starts the due syncs only on the computer that syncs the vault, an account that is removed takes its
//! secrets and tells the add-on, and the question of a big first sync is answered through the state. The helpers are the
//! in-process source of `testkit`; the add-ons are `zammad` (shipped, no manifest) and `paper` (downloaded, with accounts).

use super::scheduler::Outcome;
use super::testkit::{plain, wait_for, waker, with_settings, PAPER_ACCOUNTS};
use super::RunEnv;
use crate::extension::accounts::{model, Account};
use serde_json::{json, Map, Value};
use shale_source_protocol::methods::{self, ACCOUNT_REMOVED};
use shale_source_protocol::AccountSchema;
use std::path::Path;
use std::time::{Duration, Instant};
use test_dir::TestDir;

fn account(id: &str) -> Account {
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

// spec: EXT-104, EXT-094
#[test]
fn ext_104_removing_an_account_clears_its_secrets_tells_the_add_on_and_keeps_the_rest() {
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
    wait_for("the keyring entries to go", || crate::secrets::addon_secret("paper", "r1", "token").is_none());
    assert!(crate::secrets::addon_secret("paper", "r2", "token").is_some(), "another account keeps its secret");
    assert!(!f.app.remove_account(&mut addons, "paper", "r1", &enabled, &waker()), "an account that is not there changes nothing");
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

// spec: FRG-010, EXT-021, EXT-314
#[test]
fn frg_010_removing_an_account_takes_its_rows_and_its_token_out_of_the_index_file_when_the_add_on_is_not_wired_and_leaves_the_others() {
    use crate::extension::services::index::Index;
    use shale_source_protocol::{Changes, Family, Item};
    let mut f = with_settings("remove-index", PAPER_ACCOUNTS);
    let enabled = vec!["paper".to_string()];
    let file = crate::extension::launch::work_dir(&f.data, "paper").join("index.json");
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
