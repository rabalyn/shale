//! The automatic move of an install of the built-in Zammad (EXT-108): the accounts, the keyring entry, the data files, the vault's state, the
//! retention settings, the marker and the second run. Every test has account names of its own (the pretend keyring is one per process,
//! DEV-052) and folders of `TestDir`.

use super::migrate_zammad::{is_done, run_config, run_vault, Report, ID, TICKETS_CACHE};
use crate::config::{Config, RetentionAction};
use crate::extension::accounts::model;
use crate::secrets::{addon_secret, raw_lookup_for_test, raw_store_for_test};
use crate::vault_state::VaultData;
use serde_json::{json, Value};
use test_dir::TestDir;

const OLD_APP: &str = "shale-zammad";

fn old_account(name: &str, url: &str) -> Value {
    json!({
        "name": name, "url": url, "folder": "Support/Tickets",
        "queries": [{"name": "vpn", "text": "tags:vpn", "paused": true}, {"name": "all", "text": "*", "paused": false}],
        "sync_on_start": false, "sync_hours": 6, "margin_days": 3, "ask_above": 500, "max_file_mb": 10, "extra_fields": ["room", "floor"]
    })
}

fn config_with(accounts: Vec<Value>) -> Config {
    let mut cfg = Config::default();
    cfg.other.insert("zammad_accounts".into(), Value::Array(accounts));
    cfg
}

fn token(account: &str) -> Option<String> {
    addon_secret(ID, account, "token").map(|s| s.expose().to_string())
}

// spec: EXT-108, EXT-104
#[test]
fn ext_108_the_accounts_become_accounts_of_the_add_on_with_the_old_name_as_their_id_and_keep_their_folder() {
    let mut cfg = config_with(vec![old_account("mig-acct-a", "https://help.example"), json!({"name": "mig-acct-b", "url": "https://b.example"}), json!({"url": "https://nameless.example"})]);
    let report = run_config(&mut cfg, None);
    assert!(report.changed && report.problems.is_empty(), "{report:?}");
    let accounts = model::read(&cfg.addons, ID);
    assert_eq!(accounts.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), ["mig-acct-a", "mig-acct-b"], "the id is the old name; an entry without a name is dropped");
    let a = &accounts[0];
    assert_eq!((a.name.as_str(), a.url.as_str(), a.folder.as_str(), a.sync_on_start, a.sync_hours), ("mig-acct-a", "https://help.example", "Support/Tickets", false, 6), "the folder is the account's own, so its notes stay");
    assert_eq!(a.values["queries"], json!([{"name": "vpn", "text": "tags:vpn", "paused": true}, {"name": "all", "text": "*", "paused": false}]));
    assert_eq!((&a.values["ask_above"], &a.values["max_file_mb"], &a.values["extra_fields"]), (&json!(500), &json!(10), &json!("room, floor")));
    assert!(!a.values.contains_key("margin_days"), "the look-back days of the old entry are not carried: the overlap is fixed (ZAM-032)");
    let b = &accounts[1];
    assert_eq!((b.folder.as_str(), b.sync_on_start, b.sync_hours, &b.values["ask_above"], &b.values["max_file_mb"]), ("Zammad-Tickets", true, 1, &json!(2000), &json!(25)), "an account that named no folder keeps the old default");
    assert!(cfg.enabled_addons.contains(&ID.to_string()), "the add-on is switched on");
    assert!(!cfg.other.contains_key("zammad_accounts") && is_done(&cfg), "the old list is gone and the marker is set");
}

// spec: EXT-108, EXT-049
#[test]
fn ext_108_the_token_moves_to_the_new_keyring_entry_and_the_old_one_is_cleared_after_it_is_read_back() {
    assert!(raw_store_for_test(OLD_APP, "https://tok.example", "mig-tok", "secret-token"));
    let mut cfg = config_with(vec![old_account("mig-tok", "https://tok.example/")]);
    let report = run_config(&mut cfg, None);
    assert!(report.problems.is_empty(), "{report:?}");
    assert_eq!(token("mig-tok").as_deref(), Some("secret-token"));
    assert_eq!(raw_lookup_for_test("shale-addon/zammad", "mig-tok", "token").map(|s| s.expose().to_string()).as_deref(), Some("secret-token"), "under shale-addon/zammad/<account>/token");
    assert!(raw_lookup_for_test(OLD_APP, "https://tok.example", "mig-tok").is_none(), "the old entry is cleared");
}

// spec: EXT-108
#[test]
fn ext_108_a_token_the_settings_file_held_goes_into_the_keyring_and_a_keyring_that_refuses_it_keeps_the_account_for_the_next_start() {
    let mut ok = config_with(vec![json!({"name": "mig-file-tok", "url": "https://f.example", "secret": "from-the-file"})]);
    assert!(run_config(&mut ok, None).problems.is_empty());
    assert_eq!(token("mig-file-tok").as_deref(), Some("from-the-file"));
    assert!(!ok.other.contains_key("zammad_accounts"));
    // the pretend keyring refuses an account whose name contains `no-keyring`
    let mut refused = config_with(vec![json!({"name": "mig-no-keyring", "url": "https://r.example", "secret": "kept-in-the-file"})]);
    let report = run_config(&mut refused, None);
    assert_eq!(report.problems.len(), 1, "{report:?}");
    assert!(report.problems[0].contains("mig-no-keyring") && report.problems[0].contains("next start"), "{report:?}");
    assert!(!is_done(&refused), "no marker while a part is undone");
    assert_eq!(model::read(&refused.addons, ID).len(), 1, "the account is there, without its token");
    let old = refused.other["zammad_accounts"].as_array().unwrap();
    assert_eq!((old.len(), old[0]["secret"].as_str()), (1, Some("kept-in-the-file")), "the old entry, with its token, stays");
    // a second start tries again, and does not make the account twice
    let again = run_config(&mut refused, None);
    assert_eq!(again.problems.len(), 1);
    assert_eq!(model::read(&refused.addons, ID).len(), 1);
}

// spec: EXT-108
#[test]
fn ext_108_a_second_start_does_nothing_and_a_start_after_a_half_done_move_finishes_the_rest() {
    let dir = TestDir::new("mig-zammad-twice");
    let mut cfg = config_with(vec![old_account("mig-twice", "https://t.example")]);
    cfg.caches.legacy_zammad_months = Some(18);
    assert!(run_config(&mut cfg, Some(&dir)).changed);
    let after_first = cfg.clone();
    let again = run_config(&mut cfg, Some(&dir));
    assert_eq!(again, Report::default(), "nothing to do");
    assert_eq!(cfg.addons, after_first.addons);
    assert_eq!(cfg.caches, after_first.caches);
    // a half-done move: the accounts are in, the old list is still there (the process ended before the marker), the marker is not set
    let mut half = config_with(vec![old_account("mig-half-a", "https://h.example"), old_account("mig-half-b", "https://h2.example")]);
    run_config(&mut half, None);
    let mut crashed = half.clone();
    crashed.addons.get_mut(ID).unwrap().as_object_mut().unwrap().remove("migrated");
    crashed.other.insert("zammad_accounts".into(), json!([old_account("mig-half-a", "https://h.example"), old_account("mig-half-b", "https://h2.example")]));
    let done = run_config(&mut crashed, None);
    assert!(done.problems.is_empty() && is_done(&crashed), "{done:?}");
    assert_eq!(model::read(&crashed.addons, ID).len(), 2, "no account twice");
}

// spec: EXT-108
#[test]
fn ext_108_the_data_files_move_to_the_add_ons_folder_and_a_file_the_add_on_made_differently_stays_where_it_is() {
    let dir = TestDir::new("mig-zammad-files");
    let old = dir.join("shale").join("zammad");
    std::fs::create_dir_all(&old).unwrap();
    for (name, text) in [("Work-1a2b3c4d-0123456789.json", "{\"state\":1}"), ("Work-1a2b3c4d-0123456789.retired.json", "{\"ids\":[7]}"), ("notes.txt", "not state")] {
        std::fs::write(old.join(name), text).unwrap();
    }
    let new = dir.join("shale").join("addons").join("zammad");
    std::fs::create_dir_all(&new).unwrap();
    std::fs::write(new.join("Work-1a2b3c4d-0123456789.retired.json"), "{\"ids\":[9]}").unwrap();
    let mut cfg = config_with(vec![old_account("mig-files", "https://x.example")]);
    let report = run_config(&mut cfg, Some(&dir));
    assert_eq!(std::fs::read_to_string(new.join("Work-1a2b3c4d-0123456789.json")).unwrap(), "{\"state\":1}", "the state keeps its name");
    assert!(!old.join("Work-1a2b3c4d-0123456789.json").exists(), "the old file goes after the copy read back");
    assert_eq!(std::fs::read_to_string(new.join("Work-1a2b3c4d-0123456789.retired.json")).unwrap(), "{\"ids\":[9]}", "the add-on's own file wins");
    assert!(old.join("Work-1a2b3c4d-0123456789.retired.json").exists(), "and the old one is kept");
    assert!(old.join("notes.txt").exists(), "only state files move");
    assert!(report.problems.iter().any(|p| p.contains("different file")) && !is_done(&cfg), "{report:?}");
    // once the add-on's file is the same, the next start finishes the move
    std::fs::write(new.join("Work-1a2b3c4d-0123456789.retired.json"), "{\"ids\":[7]}").unwrap();
    std::fs::remove_file(old.join("notes.txt")).unwrap();
    let fin = run_config(&mut cfg, Some(&dir));
    assert!(fin.problems.is_empty() && is_done(&cfg), "{fin:?}");
    assert!(!old.exists(), "the old folder is gone when it is empty");
}

// spec: EXT-108, USE-029
#[test]
fn ext_108_the_retention_settings_become_the_table_of_the_tickets_cache() {
    let mut cfg = config_with(vec![]);
    cfg.caches.legacy_zammad_months = Some(12);
    cfg.caches.legacy_zammad_action = Some(RetentionAction::Anonymize);
    cfg.caches.legacy_zammad_confirmed = Some(true);
    cfg.caches.legacy_zammad_fetch_months = Some(24);
    run_config(&mut cfg, None);
    let r = &cfg.caches.addons[TICKETS_CACHE];
    assert_eq!((r.months, r.action, r.confirmed, r.fetch_months), (Some(12), RetentionAction::Anonymize, true, Some(24)));
    assert_eq!(r.horizon(), Some(12));
    assert!(cfg.caches.legacy_zammad_months.is_none() && cfg.caches.legacy_zammad_action.is_none() && cfg.caches.legacy_zammad_confirmed.is_none() && cfg.caches.legacy_zammad_fetch_months.is_none());
    // an install without accounts has no add-on to switch on
    assert!(!cfg.enabled_addons.contains(&ID.to_string()));
}

// spec: EXT-108, EXT-103, EXT-033
#[test]
fn ext_108_the_vault_keys_the_salt_and_the_grant_move_and_a_second_open_does_nothing() {
    let dir = TestDir::new("mig-zammad-vault");
    std::fs::create_dir_all(dir.join(".shale")).unwrap();
    std::fs::write(dir.join(".shale").join("zammad-salt"), "00ff00ff00ff\n").unwrap();
    std::fs::write(dir.join(".shale").join("settings.json"), "{\"version\": 1, \"zammad\": {\"sync-device\": \"laptop\", \"last-sync\": 1795000000}}").unwrap();
    let (mut data, _) = VaultData::load(&dir);
    let report = run_vault(&dir, &mut data);
    assert!(report.changed && report.problems.is_empty(), "{report:?}");
    let (back, _) = VaultData::load(&dir);
    let mine = &back.settings.other["addons"][ID];
    assert_eq!((&mine["sync-device"], &mine["last-sync"], &mine["salt"]), (&json!("laptop"), &json!(1_795_000_000), &json!("00ff00ff00ff")));
    assert!(back.settings.legacy_zammad == Default::default() && !back.settings.other.contains_key("zammad"), "the old keys are gone");
    assert!(back.settings.addon_grants.contains_key(ID) && back.settings.addon_grants[ID].folders.is_empty(), "the vault write grant is given, for the whole vault, as the person allowed the sync before");
    assert!(!dir.join(".shale").join("zammad-salt").exists(), "the salt file goes after it read back");
    let (mut again, _) = VaultData::load(&dir);
    assert_eq!(run_vault(&dir, &mut again), Report::default(), "nothing is left to move");
    // a vault that never held Zammad state gets no grant
    let clean = TestDir::new("mig-zammad-vault-clean");
    let (mut data, _) = VaultData::load(&clean);
    assert_eq!(run_vault(&clean, &mut data), Report::default());
    assert!(!data.settings.addon_grants.contains_key(ID));
}

// spec: EXT-108
#[test]
fn ext_108_what_the_add_on_already_keeps_in_the_vault_wins_over_the_old_keys() {
    let dir = TestDir::new("mig-zammad-vault-wins");
    std::fs::create_dir_all(dir.join(".shale")).unwrap();
    std::fs::write(dir.join(".shale").join("settings.json"), "{\"version\": 1, \"zammad\": {\"sync-device\": \"old-box\"}, \"addons\": {\"zammad\": {\"sync-device\": \"new-box\"}}}").unwrap();
    let (mut data, _) = VaultData::load(&dir);
    run_vault(&dir, &mut data);
    let (back, _) = VaultData::load(&dir);
    assert_eq!(back.settings.other["addons"][ID]["sync-device"], json!("new-box"));
}

// spec: EXT-108, EXT-114, EXT-111, ZAM-060, ZAM-067
#[test]
fn ext_108_existing_contact_notes_and_their_matching_keys_are_found_by_identity_and_kept_and_a_renamed_book_stays_the_folder_of_the_family() {
    use crate::addons::layout_note::zammad_fixture::contact_item;
    use crate::addons::layout_note::{contact_layout, zammad_layout};
    use crate::extension::app::matching::family_folders;
    use crate::extension::services::folders::AccountFolders;
    use crate::extension::services::propose::{Grant, Outcome, Propose};
    use crate::vault::Vault;
    use crate::vault_state::{AddressBook, BookKind, VaultSettings};
    let dir = TestDir::new("mig-zammad-contacts");
    // the built-in's note of Max, in the book that the person renamed to `Support-Kontakte`, matched with an own note and with a text of the person
    let old = "---\ntype: person\nsource: zammad\nzammad-account: Work\nzammad-user-id: 5\nname: Max Mustermann\nemails: [max@kunde.example]\nzammad-updated-at: 2026-10-01T00:00:00Z\nown-contact: \"[[Adressbuch/Max M|Max M]]\"\nown-contact-match: email\nmy-key: mine\n---\n\n# Max Mustermann\n\n## My notes\nPrivate text.\n";
    let book = dir.join("addons/Support-Kontakte/2026/10");
    std::fs::create_dir_all(&book).unwrap();
    std::fs::write(book.join("Max Mustermann.md"), old).unwrap();
    let mut settings = VaultSettings {
        address_books: vec![
            AddressBook { name: "Mine".into(), folder: "Adressbuch".into(), kind: BookKind::Own, ..Default::default() },
            AddressBook { name: "Support".into(), folder: "Support-Kontakte".into(), kind: BookKind::Zammad, ..Default::default() },
        ],
        ..Default::default()
    };
    // the book is the authority for the folder of the family, and the host adds no second book
    let families = [zammad_layout(), contact_layout()];
    let folders = family_folders(&serde_json::Map::new(), ID, &families, &settings);
    assert_eq!(folders.get("contact").map(String::as_str), Some("Support-Kontakte"));
    assert!(!settings.add_book(BookKind::Zammad, "Zammad contacts", "Zammad-Kontakte") && settings.address_books.len() == 2);
    // the first proposal of the contact (by identity: the account and the Zammad user id) finds the note and writes it in place
    let account_folders = AccountFolders::new("Zammad");
    account_folders.set_families(folders);
    let propose = Propose::with_families(ID, account_folders, families.to_vec(), None, 1_000_000).unwrap();
    propose.set_grant(Grant { folders: vec!["addons".into()] });
    let mut item = contact_item(5, "Max Mustermann", &["max@kunde.example", "m.mustermann@kunde.example"]);
    item.month = "2026-12".into();
    propose.propose(&json!({"account": "Work", "id": "5", "family": "contact", "layout": item})).unwrap();
    let mut vault = Vault::open(&dir).unwrap();
    vault.rescan();
    let out = propose.apply(&mut vault, "addons");
    let [Outcome::Layout { path, family, .. }] = &out[..] else { panic!("one contact note: {out:?}") };
    assert_eq!((family.as_str(), crate::vault::rel_to_string(path).as_str()), ("contact", "addons/Support-Kontakte/2026/10/Max Mustermann.md"), "found by its identity, not moved and not made twice");
    let new = std::fs::read_to_string(dir.join(path)).unwrap();
    for kept in ["own-contact: \"[[Adressbuch/Max M|Max M]]\"\nown-contact-match: email\n", "my-key: mine\n", "source: zammad\n"] {
        assert!(new.contains(kept), "{kept:?} stays byte for byte:\n{new}");
    }
    assert!(crate::own::line::without_line(&new).ends_with("# Max Mustermann\n\n## My notes\nPrivate text.\n") && !new.contains("zammad-hash"), "{new}");
    assert!(new.contains("m.mustermann@kunde.example"), "the new address is added:\n{new}");
    let files = crate::contacts::engine::family_notes(&dir, std::path::Path::new("addons"), &["zammad-account".to_string()]);
    assert_eq!(files.len(), 1, "no second note, no second folder: {files:?}");
}

// spec: SYNC-163
#[test]
fn sync_163_the_zammad_salt_file_stays_while_the_files_are_busy_and_goes_at_a_later_opening() {
    let dir = TestDir::new("mig-zammad-busy");
    std::fs::create_dir_all(dir.join(".shale")).unwrap();
    let salt = dir.join(".shale").join("zammad-salt");
    std::fs::write(&salt, "00ff00ff00ff\n").unwrap();
    let held = crate::git::TreeLock::for_vault(&dir).try_hold().unwrap();
    let (mut data, _) = VaultData::load(&dir);
    // the settings are saved under a lock of their own here, so that only the removal meets the held one
    data.tree = crate::vault_state::TreeHandle(Some(crate::git::TreeLock::default()));
    run_vault(&dir, &mut data);
    assert!(salt.is_file(), "not removed");
    drop(held);
    let (mut data, _) = VaultData::load(&dir);
    run_vault(&dir, &mut data);
    assert!(!salt.exists());
}
