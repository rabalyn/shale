//! The keyring entries of a removed account go only after the settings file holds the settings without the account (CFG-096, #1547): mail, social, login, the move of a server
//! and the cases in which nothing is deleted; and the unsent texts of a removed forge account, which go at the same moment (FRG-010, #1551). Every test drives the real functions of the window against its own settings file (`TestConfig`) and the pretend keyring.
//!
//! The deletion is a job. That one was **not** started is told without waiting: `deletions_started` counts the jobs that saves of this thread started, and `Leaving::waiting`
//! the notes that wait for a save. That one ran is waited for by polling the condition, with a long deadline.

use super::{Options, ShaleApp};
use crate::config::testing::TestConfig;
use crate::config::{Config, MailAccount, SaveOutcome};
use crate::forge::drafts::{key_of, Draft, Store};
use crate::forge::{Act, ItemKind, ADDON};
use crate::logins::Login;
use crate::mail::dialog::{MailDialog, MailDialogAction};
use crate::secret::Secret;
use crate::secrets::{self, MailSecret};
use crate::settings::addon_accounts::Action as AccountAction;
use crate::settings_file::{deletions_started, has_addon_account};
use crate::social::accounts_ui::DialogAction;
use crate::social::{Account, Network, SocialAccountEntry};
use crate::ui_test_support::poll_until;
use shale_fsio::fault::{self, Fault, Step};

const MAIL_KINDS: [MailSecret; 3] = [MailSecret::Password, MailSecret::RefreshToken, MailSecret::ClientSecret];

/// A window with a settings file of its own and no vault, whose saves go to that file. The fields drop in this order: the window, the settings file, the folder.
struct W {
    app: ShaleApp,
    t: TestConfig,
    _dir: test_dir::TestDir,
}

impl W {
    fn new(tag: &str) -> W {
        let t = TestConfig::new(tag);
        let dir = test_dir::TestDir::new(&format!("account-secrets-{tag}"));
        let mut app = ShaleApp::build(Options { screenshot: None, vault: None, view: None, keys: None }, false);
        app.config_kept = true;
        app.mail.root = dir.join("mail");
        app.save_config();
        app.settings_file_baseline();
        W { app, t, _dir: dir }
    }

    fn disk(&self) -> String {
        std::fs::read_to_string(self.t.file()).unwrap()
    }

    /// What another program does: replace the file.
    fn write_outside(&self, text: &str) {
        crate::config::write_private(&self.t.file(), text.as_bytes()).unwrap();
    }

    /// Another program changed the name `from` in the file to `to` (the entry that has it is then changed there).
    fn rename_outside(&self, from: &str, to: &str) {
        let text = self.disk();
        assert!(text.contains(from), "the file has {from}: {text}");
        self.write_outside(&text.replace(from, to));
    }

    /// The replace of the settings file can be made to fail on this file system (a test that cannot say so leaves at once, as the CFG-095 ones do).
    fn can_fail_a_save(&self) -> bool {
        shale_fsio::exchange_supported(self.t.file().parent().unwrap())
    }

    /// Runs `f`, whose save of the settings fails at the replace: the person is told (`cfg_error`) and the file is as it was.
    fn with_failing_save(&mut self, f: impl FnOnce(&mut ShaleApp)) {
        let before = self.disk();
        self.app.cfg_error = None;
        let armed = fault::arm(Step::Exchange, 0, Fault::Error);
        f(&mut self.app);
        drop(armed);
        assert!(self.app.cfg_error.is_some(), "the save failed");
        assert_eq!(self.disk(), before, "the file is as it was");
    }
}

fn mail_account(id: &str) -> MailAccount {
    MailAccount { id: id.into(), name: format!("Name of {id}"), host: "mail.cfg096.example".into(), port: 993, user: "ada".into(), ..MailAccount::default() }
}

fn store_mail(id: &str) {
    for kind in MAIL_KINDS {
        assert!(secrets::set_mail_secret(id, kind, "mail-secret"));
    }
}

fn mail_there(id: &str) -> [bool; 3] {
    MAIL_KINDS.map(|kind| secrets::mail_secret(id, kind).is_some())
}

/// The person removes the only account in the dialog and says Done.
fn remove_mail_in_the_dialog(app: &mut ShaleApp, account: &MailAccount) {
    let mut d = MailDialog::new(vec![account.clone()], 0, false);
    d.remove(0);
    assert!(app.mail_dialog_action(&mut d, MailDialogAction::Done), "{:?}", d.error);
}

fn social_entry(server: &str, handle: &str, name: &str) -> SocialAccountEntry {
    SocialAccountEntry::new(Account::new(Network::Bluesky, server, handle, name), &Secret::new("social-secret"))
}

fn social_there(e: &SocialAccountEntry) -> bool {
    secrets::social_lookup(&e.account.server, &e.account.handle).is_some()
}

fn login(id: &str, name: &str) -> Login {
    Login { id: id.into(), name: name.into(), url: "https://dav.cfg096.example".into(), user: "ada".into() }
}

// spec: CFG-096, MAIL-043, SEC-011
#[test]
fn cfg_096_a_removed_mail_account_keeps_its_three_secrets_when_the_save_fails_and_loses_them_after_the_save_that_goes_through() {
    let mut w = W::new("mail-fails");
    let account = mail_account("cfg096-mail-fails");
    w.app.cfg.mail_accounts = vec![account.clone()];
    store_mail(&account.id);
    w.app.save_config();
    if !w.can_fail_a_save() {
        return;
    }
    let started = deletions_started();
    // the break: in `forget_removed` clear the secrets at once again (a job before `save_config`, as `forget_account` did)
    w.with_failing_save(|app| remove_mail_in_the_dialog(app, &account));
    assert!(w.app.cfg.mail_accounts.is_empty() && w.disk().contains(&account.id), "memory has no account, the file still lists it");
    assert_eq!(mail_there(&account.id), [true; 3], "password, refresh token and client secret are still in the keyring");
    assert_eq!((w.app.leaving.waiting(), deletions_started()), (1, started), "the note waits and no deletion was started");
    // the next save that goes through
    // the break: in `save_settings` start the deletion without the `in_file` test
    w.app.save_config();
    assert!(!w.disk().contains(&account.id));
    assert_eq!((w.app.leaving.waiting(), deletions_started()), (0, started + 1));
    poll_until("the three secrets are deleted", || mail_there(&account.id) == [false; 3]);
}

// spec: CFG-096, MAIL-043, CFG-095
#[test]
fn cfg_096_a_mail_account_that_comes_back_from_the_file_keeps_all_three_secrets_and_a_later_save_deletes_nothing() {
    let mut w = W::new("mail-back");
    let account = mail_account("cfg096-mail-back");
    w.app.cfg.mail_accounts = vec![account.clone()];
    store_mail(&account.id);
    w.app.save_config();
    let started = deletions_started();
    // another program changes the account in the file; the account is removed in the window
    w.rename_outside(&account.name, "Edited elsewhere");
    // the break: in `uses_secret` answer false for `Kind::Mail`
    remove_mail_in_the_dialog(&mut w.app, &account);
    assert_eq!(w.app.cfg.mail_accounts.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["Edited elsewhere"], "the file's entry is back");
    assert_eq!((w.app.leaving.waiting(), deletions_started()), (0, started), "its note is dropped and no deletion was started");
    assert_eq!(mail_there(&account.id), [true; 3]);
    w.app.save_config();
    assert_eq!((w.app.leaving.waiting(), deletions_started()), (0, started), "a later save deletes nothing either");
    assert_eq!(mail_there(&account.id), [true; 3]);
    MAIL_KINDS.iter().for_each(|k| secrets::clear_mail_secret(&account.id, *k));
}

// spec: CFG-096, SOC-005, SEC-011
#[test]
fn cfg_096_a_removed_social_account_keeps_its_secret_when_the_save_fails_and_loses_it_after_the_save_that_goes_through() {
    let mut w = W::new("social-fails");
    let entry = social_entry("https://cfg096-social-fails.example", "ada.fails", "Ada");
    w.app.cfg.social_accounts = vec![entry.clone()];
    w.app.save_config();
    if !w.can_fail_a_save() {
        return;
    }
    let started = deletions_started();
    // the break: in `social_dialog_action` (Remove) clear the secret at once again
    w.with_failing_save(|app| {
        app.social_dialog_action(DialogAction::Remove(entry.account.id.clone()));
    });
    assert!(w.app.cfg.social_accounts.is_empty() && w.disk().contains("ada.fails"));
    assert!(social_there(&entry), "the secret is still in the keyring");
    assert_eq!((w.app.leaving.waiting(), deletions_started()), (1, started));
    w.app.save_config();
    assert_eq!((w.app.leaving.waiting(), deletions_started()), (0, started + 1));
    poll_until("the secret is deleted", || !social_there(&entry));
}

// spec: CFG-096, SOC-005, CFG-095
#[test]
fn cfg_096_a_social_account_that_comes_back_from_the_file_keeps_its_secret_and_a_later_save_deletes_nothing() {
    let mut w = W::new("social-back");
    let entry = social_entry("https://cfg096-social-back.example", "ada.back", "Ada096back");
    w.app.cfg.social_accounts = vec![entry.clone()];
    w.app.save_config();
    let started = deletions_started();
    w.rename_outside("Ada096back", "Ada edited elsewhere");
    // the break: in `uses_secret` answer false for `Kind::Social`
    w.app.social_dialog_action(DialogAction::Remove(entry.account.id.clone()));
    assert_eq!(w.app.cfg.social_accounts.iter().map(|e| e.account.display_name.as_str()).collect::<Vec<_>>(), ["Ada edited elsewhere"], "the file's entry is back");
    assert_eq!((w.app.leaving.waiting(), deletions_started()), (0, started));
    assert!(social_there(&entry));
    w.app.save_config();
    assert_eq!(deletions_started(), started, "a later save deletes nothing either");
    assert!(social_there(&entry));
    secrets::social_clear(&entry.account.server, &entry.account.handle);
}

// spec: CFG-096, SOC-043
#[test]
fn cfg_096_a_sign_in_that_ended_after_the_account_was_removed_leaves_its_secret_to_the_save_that_follows() {
    let mut w = W::new("social-late");
    let entry = social_entry("https://cfg096-social-late.example", "ada.late", "Ada");
    w.app.cfg.social_accounts = vec![entry.clone()];
    w.app.save_config();
    w.app.social_dialog_action(DialogAction::Remove(entry.account.id.clone()));
    poll_until("the secret of the removed account is deleted", || !social_there(&entry));
    let started = deletions_started();
    // the form's job stored a secret for the account that is not there any more
    let late = social_entry("https://cfg096-social-late.example", "ada.late", "Ada");
    assert!(social_there(&late));
    // the break: in `social_dialog_action` (Updated, the `None` arm) note nothing, or do not save (the secret stays for ever)
    w.app.social_dialog_action(DialogAction::Updated(late.clone()));
    assert!(w.app.cfg.social_accounts.is_empty(), "not added again");
    assert_eq!((w.app.leaving.waiting(), deletions_started()), (0, started + 1), "the file holds the list without the account already: the save lets the note go at once");
    poll_until("the late secret is deleted", || !social_there(&late));
}

// spec: CFG-096, EXT-194
#[test]
fn cfg_096_a_removed_login_keeps_its_password_when_the_save_fails_and_loses_it_after_the_save_that_goes_through() {
    let mut w = W::new("login-fails");
    let id = "cfg096-login-fails";
    w.app.cfg.logins = vec![login(id, "Work")];
    assert!(secrets::set_login_secret(id, "login-secret"));
    w.app.save_config();
    if !w.can_fail_a_save() {
        return;
    }
    let started = deletions_started();
    // the break: in `remove_login_action` (or `remove_login`) clear the password at once again
    w.with_failing_save(|app| {
        assert!(app.remove_login_action(id));
        app.save_config();
    });
    assert!(w.app.cfg.logins.is_empty() && w.disk().contains(id));
    assert!(secrets::login_secret(id).is_some(), "the password is still in the keyring");
    assert_eq!((w.app.leaving.waiting(), deletions_started()), (1, started));
    w.app.save_config();
    assert_eq!((w.app.leaving.waiting(), deletions_started()), (0, started + 1));
    poll_until("the password is deleted", || secrets::login_secret(id).is_none());
}

// spec: CFG-096, EXT-194, CFG-095
#[test]
fn cfg_096_a_login_that_comes_back_from_the_file_keeps_its_password_and_a_later_save_deletes_nothing() {
    let mut w = W::new("login-back");
    let id = "cfg096-login-back";
    w.app.cfg.logins = vec![login(id, "Login096back")];
    assert!(secrets::set_login_secret(id, "login-secret"));
    w.app.save_config();
    let started = deletions_started();
    w.rename_outside("Login096back", "Edited elsewhere");
    assert!(w.app.remove_login_action(id));
    // the break: in `uses_secret` answer false for `Kind::Login`
    w.app.save_config();
    assert_eq!(w.app.cfg.logins.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["Edited elsewhere"], "the file's entry is back");
    assert_eq!((w.app.leaving.waiting(), deletions_started()), (0, started));
    w.app.save_config();
    assert_eq!(deletions_started(), started);
    assert!(secrets::login_secret(id).is_some());
    secrets::clear_login_secret(id);
}

// spec: CFG-096, SEC-066, SOC-005
#[test]
fn cfg_096_the_move_of_a_server_keeps_the_old_secret_when_the_save_fails_and_deletes_it_after_the_save_that_goes_through() {
    use crate::http_curl::Origin;
    let mut w = W::new("move-server");
    let (old, new) = ("https://old.cfg096-move.example", "https://new.cfg096-move.example");
    let entry = social_entry(old, "ada.move", "Ada");
    w.app.cfg.social_accounts = vec![entry.clone()];
    w.app.save_config();
    if !w.can_fail_a_save() {
        return;
    }
    let started = deletions_started();
    let (from, to) = (Origin::parse(&format!("{old}/")).unwrap(), Origin::parse(&format!("{new}/")).unwrap());
    // the break: in `move_server` clear the old secret at once again (`social_clear`)
    w.with_failing_save(|app| assert_eq!(app.move_server("cfg096-move.example", &from, &to), 1));
    let moved = w.app.cfg.social_accounts[0].account.server.clone();
    assert!(moved.starts_with(new), "memory has the new address: {moved}");
    assert!(secrets::social_lookup(old, "ada.move").is_some() && secrets::social_lookup(&moved, "ada.move").is_some(), "the secret is under both addresses while the file has the old one");
    assert_eq!((w.app.leaving.waiting(), deletions_started()), (1, started));
    w.app.save_config();
    assert_eq!(deletions_started(), started + 1);
    poll_until("the secret under the old address is deleted", || secrets::social_lookup(old, "ada.move").is_none());
    assert!(secrets::social_lookup(&moved, "ada.move").is_some(), "the secret under the new address stays");
    secrets::social_clear(&moved, "ada.move");
}

// spec: CFG-096, CFG-095, CFG-014
#[test]
fn cfg_096_a_file_that_does_not_parse_read_only_settings_and_a_window_without_a_settings_file_delete_nothing() {
    let mut w = W::new("nothing-goes");
    let entry = social_entry("https://cfg096-broken.example", "ada.broken", "Ada");
    w.app.cfg.social_accounts = vec![entry.clone()];
    w.app.save_config();
    let started = deletions_started();
    // a window that keeps no settings file at all (built now: a start sets a file that does not parse aside)
    let mut bare = ShaleApp::build(Options { screenshot: None, vault: None, view: None, keys: None }, false);
    assert!(!bare.keeps_config_file());
    w.write_outside("toolbar_size = [\n");
    // the break: in `save_settings` start the deletion whenever the save returned `Ok` (without `in_file`)
    w.app.social_dialog_action(DialogAction::Remove(entry.account.id.clone()));
    assert!(w.app.cfg.read_only, "the file does not parse: the settings are read-only until it does");
    assert_eq!((w.app.leaving.waiting(), deletions_started()), (1, started));
    assert!(social_there(&entry));
    w.app.save_config();
    assert_eq!((w.app.leaving.waiting(), deletions_started()), (1, started), "read-only settings save nothing and delete nothing");
    assert!(social_there(&entry));
    // the window without a settings file: the note waits for ever
    let other = social_entry("https://cfg096-bare.example", "ada.bare", "Ada");
    bare.cfg.social_accounts = vec![other.clone()];
    bare.social_dialog_action(DialogAction::Remove(other.account.id.clone()));
    bare.save_config();
    assert_eq!((bare.leaving.waiting(), deletions_started()), (1, started), "no settings file: nothing was in the file, nothing is deleted");
    assert!(social_there(&other));
    secrets::social_clear(&entry.account.server, &entry.account.handle);
    secrets::social_clear(&other.account.server, &other.account.handle);
}

// spec: CFG-096, CFG-095
#[test]
fn cfg_096_a_file_that_another_program_changed_to_the_same_settings_settles_the_notes() {
    let mut w = W::new("same-file");
    let entry = social_entry("https://cfg096-same.example", "ada.same", "Ada");
    w.app.cfg.social_accounts = vec![entry.clone()];
    w.app.save_config();
    let started = deletions_started();
    // another program removed the account from the file too
    let mut theirs = Config::load().0;
    theirs.social_accounts.clear();
    theirs.save(&mut SaveOutcome::default()).unwrap();
    // (that the file is not written then, and that the outcome says it holds the settings, is `config.rs::cfg_096_the_outcome_says_...`)
    w.app.social_dialog_action(DialogAction::Remove(entry.account.id.clone()));
    assert_eq!((w.app.leaving.waiting(), deletions_started()), (0, started + 1));
    poll_until("the secret is deleted", || !social_there(&entry));
}

/// The forge accounts `ids` in the settings, saved, each with one unsent text in a file of drafts below `dir`.
fn forge_accounts_with_texts(w: &mut W, dir: &test_dir::TestDir, ids: &[&str]) -> Store {
    let store = Store::at(dir.join("forge-drafts").join("drafts.json"));
    w.app.forge.composer.store = Store::at(dir.join("forge-drafts").join("drafts.json"));
    let accounts: Vec<_> = ids.iter().map(|id| serde_json::json!({"id": id, "name": format!("Name of {id}"), "url": "https://git.frg010.example", "kind": "forgejo"})).collect();
    w.app.cfg.addons.insert(ADDON.into(), serde_json::json!({ "accounts": accounts }));
    for id in ids {
        let act = Act::Comment { repo: "ada/shale".into(), kind: ItemKind::Issue, number: 7, body: format!("typed for {id}") };
        store.put(Draft { key: key_of(id, &act), account: (*id).into(), act, sending_since: None, first_press: None, updated: 1 }).unwrap();
    }
    w.app.save_config();
    store
}

/// The person presses Remove of a forge account twice (the first press tells about its unsent text) and the settings page saves.
fn remove_forge_account(app: &mut ShaleApp, id: &str) {
    let ctx = eframe::egui::Context::default();
    let press = |app: &mut ShaleApp| app.addon_accounts_apply(&ctx, AccountAction::Remove(ADDON.into(), id.into()));
    assert!(!press(app), "the first press only tells");
    assert!(press(app), "the second removes the account from the settings in memory");
    app.save_config();
}

// spec: FRG-010, FRG-187, CFG-096, #1551
#[test]
fn frg_010_the_unsent_texts_of_a_removed_forge_account_stay_when_the_save_fails_and_go_after_the_save_that_goes_through() {
    let mut w = W::new("forge-fails");
    let dir = test_dir::TestDir::new("account-secrets-forge-fails");
    let store = forge_accounts_with_texts(&mut w, &dir, &["frg010-a", "frg010-b"]);
    if !w.can_fail_a_save() {
        return;
    }
    // the break: in `ForgeState::account_removed` drop the drafts at once, or in `save_settings_merged` leave out the `in_file` test
    w.with_failing_save(|app| remove_forge_account(app, "frg010-a"));
    assert!(w.disk().contains("frg010-a"), "the file still lists the account");
    assert_eq!(store.of_account("frg010-a").unwrap().len(), 1, "its unsent text is still there");
    assert!(w.app.forge.composer.is_leaving("frg010-a"));
    w.app.save_config();
    assert!(!w.disk().contains("frg010-a"));
    assert!(store.of_account("frg010-a").unwrap().is_empty(), "the text went with the account");
    assert_eq!(store.of_account("frg010-b").unwrap().len(), 1, "another account keeps its text");
    assert!(!w.app.forge.composer.is_leaving("frg010-a"));
}

// spec: FRG-010, FRG-187, CFG-095, #1551
#[test]
fn frg_010_a_forge_account_that_comes_back_from_the_file_keeps_its_unsent_texts() {
    let mut w = W::new("forge-back");
    let dir = test_dir::TestDir::new("account-secrets-forge-back");
    let store = forge_accounts_with_texts(&mut w, &dir, &["frg010-back"]);
    w.rename_outside("Name of frg010-back", "Other name");
    // the break: in `forge_settings_saved` say that no account is in the settings
    remove_forge_account(&mut w.app, "frg010-back");
    assert!(w.disk().contains("frg010-back") && has_addon_account(&w.app.cfg, ADDON, "frg010-back"), "the file's account is back");
    assert_eq!(store.of_account("frg010-back").unwrap().len(), 1, "and so is its text");
    assert!(!w.app.forge.composer.is_leaving("frg010-back"), "its boxes work again");
    w.app.save_config();
    assert_eq!(store.of_account("frg010-back").unwrap().len(), 1, "a later save deletes nothing either");
}

// spec: FRG-010, FRG-187, CFG-014, #1551
#[test]
fn frg_010_a_settings_file_that_does_not_parse_and_read_only_settings_delete_no_unsent_text() {
    let mut w = W::new("forge-broken");
    let dir = test_dir::TestDir::new("account-secrets-forge-broken");
    let store = forge_accounts_with_texts(&mut w, &dir, &["frg010-broken"]);
    w.write_outside("toolbar_size = [\n");
    // the break: in `save_settings_merged` settle whenever the save returned `Ok`
    remove_forge_account(&mut w.app, "frg010-broken");
    assert!(w.app.cfg.read_only);
    assert_eq!(store.of_account("frg010-broken").unwrap().len(), 1);
    w.app.save_config();
    assert_eq!(store.of_account("frg010-broken").unwrap().len(), 1, "read-only settings save nothing and delete nothing");
    assert!(w.app.forge.composer.is_leaving("frg010-broken"), "the note waits");
}
