//! The matching of the contacts as the add-on state wires it (EXT-114, EXT-115): the folder of an address-book family is the folder of the vault's
//! book, the families come from the manifest of a started add-on, a run that ended well makes the matching due, and while it runs a run and a
//! retention of the add-on wait for it. The timing of the matching is `contacts/service_tests.rs`; the window is `app/addons_tests.rs`.

use super::*;
use crate::addons::layout_note::contact_layout;
use crate::extension::accounts::{model, Account};
use crate::extension::app::scheduler::Outcome;
use crate::extension::app::testkit::{wait_for, waker, with_manifest, Fixture, CONTACT_FAMILIES, PAPER_ACCOUNTS};
use crate::extension::app::{Prune, RunEnv};
use crate::vault_state::AddressBook;
use shale_source_protocol::PruneAction;
use test_dir::TestDir;

const ID: &str = "matchsrc";
const CONTACT: &str = "---\ntype: person\nsource: zammad\nzammad-account: Work\nzammad-user-id: 77\nname: Max Mustermann\nemail: max@kunde.example\n---\n\n# Max Mustermann\n\n## My notes\nMeine Notiz.\n";

// spec: EXT-114, EXT-111
#[test]
fn ext_114_the_folder_of_an_address_book_family_is_the_folder_of_the_vaults_book_of_its_kind_and_the_persons_choice_is_the_fallback() {
    let families = [contact_layout()];
    let addons: Map<String, Value> = serde_json::from_value(serde_json::json!({"zammad": {"folders": {"contact": "Chosen", "other": "X"}}})).unwrap();
    let book = |kind: BookKind, folder: &str| AddressBook { name: "B".into(), folder: folder.into(), kind, ..Default::default() };
    let of = |settings: &VaultSettings| family_folders(&addons, "zammad", &families, settings);
    // no book of the kind yet: what the person chose for the family (`addons.zammad.folders.contact`) stays
    assert_eq!(of(&VaultSettings::default()).get("contact").map(String::as_str), Some("Chosen"));
    // the book of the kind wins, trimmed of spaces and slashes; a book of another kind and one without a folder do not
    let with = |books: Vec<AddressBook>| VaultSettings { address_books: books, ..VaultSettings::default() };
    assert_eq!(of(&with(vec![book(BookKind::Own, "Mine"), book(BookKind::Zammad, " /Kunden/Zammad/ ")])).get("contact").map(String::as_str), Some("Kunden/Zammad"));
    assert_eq!(of(&with(vec![book(BookKind::Own, "Mine"), book(BookKind::Zammad, "  ")])).get("contact").map(String::as_str), Some("Chosen"));
    assert_eq!(of(&with(vec![book(BookKind::Own, "Mine")])).get("contact").map(String::as_str), Some("Chosen"));
    // the other families' choices are not touched
    assert_eq!(of(&with(vec![book(BookKind::Zammad, "Z")])).get("other").map(String::as_str), Some("X"));
}

fn rig(tag: &str) -> (Fixture, Map<String, Value>, TestDir, Vec<String>) {
    let f = with_manifest(&format!("matching-{tag}"), ID, "", &format!("{PAPER_ACCOUNTS}{CONTACT_FAMILIES}"));
    let vault = TestDir::new(&format!("matching-{tag}-vault"));
    let book = vault.join("addons/Zammad-Kontakte/2026/12");
    std::fs::create_dir_all(&book).unwrap();
    std::fs::write(book.join("Max Mustermann.md"), CONTACT).unwrap();
    std::fs::create_dir_all(vault.join("Adressbuch")).unwrap();
    std::fs::write(vault.join("Adressbuch/Max M.md"), "---\ntype: person\nemail: max@kunde.example\n---\n\n# Max\n").unwrap();
    let mut addons = Map::new();
    let schema = f.app.manifest(ID).and_then(|m| m.account_schema).expect("the manifest has an account schema");
    let mut account = Account::new(&schema);
    account.id = "Work".to_string();
    account.name = "Work".to_string();
    model::upsert(&mut addons, ID, account);
    (f, addons, vault, vec![ID.to_string()])
}

// spec: EXT-115, EXT-105, EXT-102
#[test]
fn ext_115_a_run_that_ended_well_is_followed_by_the_matching_which_a_run_and_a_retention_of_the_add_on_wait_for() {
    let (Fixture { mut app, dir: _fixture_dir, .. }, addons, vault_dir, enabled) = rig("wiring");
    let w = waker();
    let (settings, run_env) = (VaultSettings::default(), RunEnv { enabled: &enabled, waker: &w });
    app.start(ID, &enabled, &w).unwrap();
    app.bind_vault(Some(vault_dir.path()), "addons");
    app.sync_accounts(&addons, &[], &settings);
    app.claim(vault_dir.path(), ID, "me").unwrap();
    let mut vault = Vault::open(&vault_dir).unwrap();
    vault.rescan();
    assert!(!app.matching.busy(), "nothing is due before a run");
    // a run of the account ends well: the matching is due
    app.sync_now(&addons, ID, "Work", vault_dir.path(), false, &run_env).unwrap();
    let mut done = None;
    wait_for("the run to end", || {
        done = app.poll_syncs().pop();
        done.is_some()
    });
    assert_eq!(done.unwrap().outcome, Outcome::Done);
    assert!(app.matching.busy(), "the contacts of the add-on are to be matched");
    // nothing of the add-on goes and its writes are in: the matching starts, for the family of the manifest
    app.match_contacts(&addons, Some(&vault), &settings, "me", &w);
    assert!(app.matching.running(ID));
    // a run and a retention of the add-on wait for it
    let why = app.sync_now(&addons, ID, "Work", vault_dir.path(), false, &run_env).unwrap_err();
    assert!(why.contains("matching"), "{why}");
    let prune = app.prune(&addons, &Prune { addon: ID, cache: "matchsrc/x", months: 3, action: PruneAction::Anonymize }, vault_dir.path(), &enabled, &w);
    assert!(!prune.is_empty() && prune.iter().all(|(_, r)| r.as_ref().is_err_and(|e| e.contains("matching"))), "{prune:?}");
    // it ends: the contact has the keys of the matching, and a run is possible again
    wait_for("the matching to end", || {
        app.match_contacts(&addons, Some(&vault), &settings, "me", &w);
        !app.matching.running(ID)
    });
    let text = std::fs::read_to_string(vault_dir.join("addons/Zammad-Kontakte/2026/12/Max Mustermann.md")).unwrap();
    assert!(text.contains("own-contact: \"[[Adressbuch/Max M|Max M]]\"\nown-contact-match: email\n"), "{text}");
    app.sync_now(&addons, ID, "Work", vault_dir.path(), false, &run_env).unwrap();
    wait_for("the run to end", || !app.poll_syncs().is_empty());
    // another computer syncs the vault: nothing is matched here
    app.claim(vault_dir.path(), ID, "other").unwrap();
    app.match_contacts(&addons, Some(&vault), &settings, "me", &w);
    assert!(!app.matching.running(ID));
}
