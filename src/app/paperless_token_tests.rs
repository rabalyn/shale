//! The token of a vault's Paperless server goes only after the vault's settings file holds the settings without the server, and only when no other vault uses it (DMS-064, #1549).
//! Every test drives the real functions of the window against a vault of its own and the pretend keyring (with server addresses of its own: it is shared by the tests of the process).
//!
//! The deletion is a job. That none was started is told without waiting (`deletions_started`, `Leaving::has_vault_notes`); what one did is waited for by polling the condition.
//! A save of the vault settings is made to fail by another program's version of the file that cannot be read.

use super::{Options, ShaleApp};
use crate::config::testing::TestConfig;
use crate::dms::form::Form;
use crate::http_curl::Origin;
use crate::secret::Secret;
use crate::secrets::{self, NO_CLEAR_ACCOUNT, NO_KEYRING_ACCOUNT};
use crate::settings_file::deletions_started;
use crate::ui_test_support::poll_until;
use crate::vault_state::VaultData;
use test_dir::TestDir;

/// A window with a vault and a settings file of its own, whose only known vault is that one. The fields drop in this order: the window, the settings file, the folders.
struct W {
    app: ShaleApp,
    _cfg: TestConfig,
    dir: TestDir,
    _device: TestDir,
}

impl W {
    /// `server` is in the vault's settings file, its token in the keyring.
    fn new(tag: &str, server: &str) -> W {
        let cfg = TestConfig::new(tag);
        let dir = TestDir::new(&format!("paperless-token-{tag}"));
        let device = TestDir::new(&format!("paperless-token-device-{tag}"));
        std::fs::write(dir.join("Welcome.md"), "# Welcome\n").unwrap();
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        app.persist_config = true;
        app.recovery.root = device.join("recovery");
        app.cfg.vaults = Default::default();
        app.vdata.settings.paperless.url = server.to_string();
        app.vdata.save_settings().unwrap();
        assert!(secrets::paperless_store(server, "token-of-the-test"));
        W { app, _cfg: cfg, dir, _device: device }
    }

    fn file(&self) -> std::path::PathBuf {
        VaultData::settings_path(&self.app.vdata.root)
    }

    fn form(&self) -> Form {
        Form::from_saved(&self.app.vdata.root, &self.app.vdata.settings.paperless)
    }

    fn remove(&mut self) {
        let (root, mut form) = (self.app.vdata.root.clone(), self.form());
        self.app.paperless_remove(&root, &mut form);
    }

    fn change_address(&mut self, new: &str, typed_token: &str) {
        let mut form = self.form();
        form.url = new.to_string();
        form.token = Secret::new(typed_token);
        assert!(self.app.paperless_save(&mut form), "{:?}", form.problem);
    }

    /// Another program leaves a file that cannot be read: a save here fails and the change stays in memory. Returns what the file held.
    fn break_file(&mut self) -> Vec<u8> {
        let before = std::fs::read(self.file()).unwrap();
        std::fs::write(self.file(), "not the settings").unwrap();
        before
    }

    fn save_and_settle(&mut self) {
        self.app.vdata.save_settings().unwrap();
        self.app.settle_paperless_tokens();
    }
}

fn there(server: &str) -> bool {
    secrets::paperless_secret(server).is_some()
}

fn told(words: &[&str]) -> bool {
    secrets::notices_seen().iter().any(|n| words.iter().all(|w| n.contains(w)))
}

/// The three places that give a server up (#1549): none touches the keyring before the file holds the change.
fn keeps_the_token_until_the_file_holds_the_change(tag: &str, old: &str, give_up: impl FnOnce(&mut W)) {
    let mut w = W::new(tag, old);
    let started = deletions_started();
    let before = w.break_file();
    give_up(&mut w);
    assert!(w.app.vdata.save_settings().is_err(), "the save fails");
    w.app.settle_paperless_tokens();
    assert!(there(old), "the token stays while the file has the server");
    assert!(w.app.leaving.has_vault_notes(), "the note waits");
    assert_eq!(deletions_started(), started);
    // the file is readable again: the save goes through, and then the token goes
    std::fs::write(w.file(), before).unwrap();
    w.save_and_settle();
    assert_eq!((w.app.leaving.has_vault_notes(), deletions_started()), (false, started + 1));
    poll_until("the token is deleted", || !there(old));
}

// spec: DMS-064, DMS-030
#[test]
fn dms_064_removing_the_server_keeps_the_token_when_the_save_fails_and_deletes_it_after_the_save_that_goes_through() {
    keeps_the_token_until_the_file_holds_the_change("remove", "https://remove.dms064.example", W::remove);
}

// spec: DMS-064, DMS-011
#[test]
fn dms_064_another_address_keeps_the_old_token_when_the_save_fails_and_deletes_it_after_the_save_that_goes_through() {
    let new = "https://new.address.dms064.example";
    keeps_the_token_until_the_file_holds_the_change("address", "https://old.address.dms064.example", |w| w.change_address(new, "typed"));
    assert!(there(new));
    secrets::paperless_clear(new);
}

// spec: DMS-064, SEC-066
#[test]
fn dms_064_a_moved_server_keeps_the_old_token_when_the_save_fails_and_deletes_it_after_the_save_that_goes_through() {
    let (old, new) = ("https://old.move.dms064.example", "https://new.move.dms064.example");
    let (from, to) = (Origin::parse(&format!("{old}/")).unwrap(), Origin::parse(&format!("{new}/")).unwrap());
    keeps_the_token_until_the_file_holds_the_change("move", old, |w| assert_eq!(w.app.move_paperless(&from, &to), 1));
    assert!(there(new), "the token is under the new address");
    secrets::paperless_clear(new);
}

// spec: DMS-064, DMS-011
#[test]
fn dms_064_an_old_token_stays_when_the_keyring_refuses_the_new_one() {
    let old = "https://old.refused.dms064.example";
    // a move: the token cannot be put under the new address, so the only lasting copy is the old entry
    let moved = format!("https://{NO_KEYRING_ACCOUNT}.move.dms064.example");
    let mut w = W::new("refused-move", old);
    let started = deletions_started();
    let (from, to) = (Origin::parse(&format!("{old}/")).unwrap(), Origin::parse(&format!("{moved}/")).unwrap());
    assert_eq!(w.app.move_paperless(&from, &to), 1);
    w.app.settle_paperless_tokens();
    assert!(!w.app.leaving.has_vault_notes() && there(old));
    assert_eq!(deletions_started(), started);
    // a typed token for another address that the keyring refuses
    w.app.vdata.settings.paperless.url = old.to_string();
    w.change_address(&format!("https://{NO_KEYRING_ACCOUNT}.typed.dms064.example"), "typed");
    w.save_and_settle();
    assert!(!w.app.leaving.has_vault_notes() && there(old));
    assert_eq!(deletions_started(), started);
    secrets::paperless_clear(old);
}

// spec: DMS-064
#[test]
fn dms_064_a_server_that_is_set_again_before_the_save_keeps_its_token() {
    let server = "https://again.dms064.example";
    let mut w = W::new("again", server);
    let started = deletions_started();
    w.remove();
    w.app.vdata.settings.paperless.url = server.to_string();
    w.save_and_settle();
    assert_eq!((w.app.leaving.has_vault_notes(), deletions_started()), (false, started));
    assert!(there(server));
    secrets::paperless_clear(server);
}

// spec: DMS-064, CFG-094
#[test]
fn dms_064_a_server_that_another_program_brought_back_into_the_file_keeps_its_token() {
    let server = "https://back.dms064.example";
    let mut w = W::new("back", server);
    let with_server = std::fs::read(w.file()).unwrap();
    w.remove();
    w.app.vdata.save_settings().unwrap();
    // a sync brings the server back before the window has read the file again
    std::fs::write(w.file(), with_server).unwrap();
    w.app.settle_paperless_tokens();
    let name = w.dir.path().file_name().unwrap().to_string_lossy().into_owned();
    poll_until("the person is told", || told(&[&name, "uses the same server"]));
    assert!(there(server), "the file names the server: the token stays");
    secrets::paperless_clear(server);
}

// spec: DMS-064
#[test]
fn dms_064_another_known_vault_that_uses_the_server_or_cannot_be_looked_at_keeps_the_token_and_the_person_is_told() {
    let server = "https://shared.dms064.example";
    let mut w = W::new("shared", server);
    let other = TestDir::new("paperless-token-other-vault");
    std::fs::create_dir_all(other.join(".shale")).unwrap();
    std::fs::write(VaultData::settings_path(other.path()), format!("{{\"version\":1,\"paperless\":{{\"url\":\"{server}/\"}}}}")).unwrap();
    w.app.cfg.vaults.add(other.path());
    w.remove();
    w.save_and_settle();
    let name = other.path().file_name().unwrap().to_string_lossy().into_owned();
    poll_until("the person is told", || told(&[&name, "uses the same server"]));
    assert!(there(server));
    // the other vault's folder is not there
    let gone = other.join("not-there-dms064");
    w.app.cfg.vaults = Default::default();
    w.app.cfg.vaults.add(&gone);
    w.app.vdata.settings.paperless.url = server.to_string();
    w.remove();
    w.save_and_settle();
    poll_until("the person is told", || told(&["not-there-dms064", "could not be looked at"]));
    assert!(there(server));
    secrets::paperless_clear(server);
}

// spec: DMS-064
#[test]
fn dms_064_a_token_that_cannot_be_removed_is_told_and_the_settings_stay_as_saved() {
    let server = format!("https://{NO_CLEAR_ACCOUNT}.dms064.example");
    let mut w = W::new("no-clear", &server);
    w.app.vdata.settings.paperless.prefix = "pl".into();
    w.remove();
    w.save_and_settle();
    poll_until("the person is told", || told(&[&server, "could not be removed"]));
    assert!(there(&server));
    assert!(w.app.vdata.settings.paperless.is_default() && !w.app.vdata.settings_dirty(), "the settings are as saved");
}

// spec: DMS-064
#[test]
fn dms_064_leaving_the_vault_deletes_the_token_when_the_file_holds_the_change_and_keeps_it_when_the_save_fails() {
    let server = "https://leave-good.dms064.example";
    let mut w = W::new("leave-good", server);
    let started = deletions_started();
    w.remove();
    w.app.save_vault_data_final();
    assert_eq!(deletions_started(), started + 1);
    poll_until("the token is deleted", || !there(server));

    let server = "https://leave-bad.dms064.example";
    let mut w = W::new("leave-bad", server);
    let before = w.break_file();
    w.remove();
    w.app.save_vault_data_final();
    assert!(!w.app.leaving.has_vault_notes(), "the settings wait in pending-settings: the note is dropped");
    assert_eq!(deletions_started(), started + 1);
    // not even after the file is readable and the change saved later in the same run
    std::fs::write(w.file(), before).unwrap();
    w.save_and_settle();
    assert_eq!(deletions_started(), started + 1);
    assert!(there(server));
    secrets::paperless_clear(server);
}

// spec: DMS-064
#[test]
fn dms_064_the_windows_tick_settles_the_note_of_a_removed_server() {
    let server = "https://tick.dms064.example";
    let mut w = W::new("tick", server);
    let started = deletions_started();
    w.remove();
    // the look of the tick is due
    w.app.state_tick.0 = crate::scheduler::now().checked_sub(super::STATE_EVERY).unwrap();
    w.app.state_tick(&eframe::egui::Context::default());
    assert_eq!(deletions_started(), started + 1);
    poll_until("the token is deleted", || !there(server));
}
