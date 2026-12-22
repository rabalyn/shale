//! The notes of removed accounts (CFG-096, #1547) against the pretend keyring: what a deletion takes, what a secret that was stored again after the note survives,
//! and which notes a settled save drops. Every test uses ids of its own: the pretend keyring is shared by the tests of the process.

use super::*;
use crate::secrets::{self, MailSecret};

const KINDS: [MailSecret; 3] = [MailSecret::Password, MailSecret::RefreshToken, MailSecret::ClientSecret];

fn mail_there(id: &str) -> Vec<bool> {
    KINDS.iter().map(|k| secrets::mail_secret(id, *k).is_some()).collect()
}

fn put_mail(id: &str) {
    for k in KINDS {
        assert!(secrets::set_mail_secret(id, k, "mail-secret"));
    }
}

// spec: CFG-096
#[test]
fn cfg_096_a_deletion_takes_every_entry_of_a_noted_account_and_no_other() {
    put_mail("leaving-mail-a");
    put_mail("leaving-mail-b");
    assert!(secrets::social_store("https://leaving.example", "ada", "social-secret"));
    assert!(secrets::social_store("https://leaving.example", "bob", "social-secret"));
    assert!(secrets::set_login_secret("leaving-login-a", "login-secret") && secrets::set_login_secret("leaving-login-b", "login-secret"));
    assert!(secrets::set_addon_secret("leaving-addon", "acct-a", "token", "t") && secrets::set_addon_secret("leaving-addon", "acct-a", "extra", "t"));
    assert!(secrets::set_addon_secret("leaving-addon", "acct-b", "token", "t"));
    let mut l = Leaving::default();
    l.note_mail("leaving-mail-a");
    l.note_social("https://leaving.example", "ada");
    l.note_login("leaving-login-a");
    l.note_addon_account("leaving-addon", "acct-a", vec!["token".into(), "extra".into()]);
    assert_eq!(l.waiting(), 4);
    // the break: in `Leaving::settle` keep the notes that are not in use (delete the `take`), or in `Note::delete` skip one of the kinds
    l.settle(|_| false).expect("every note is to be deleted").run();
    assert_eq!(l.waiting(), 0, "the notes are taken");
    assert_eq!((mail_there("leaving-mail-a"), mail_there("leaving-mail-b")), (vec![false; 3], vec![true; 3]));
    assert_eq!((secrets::social_lookup("https://leaving.example", "ada"), secrets::social_lookup("https://leaving.example", "bob").is_some()), (None, true));
    assert_eq!((secrets::login_secret("leaving-login-a"), secrets::login_secret("leaving-login-b").is_some()), (None, true));
    assert!(secrets::addon_secret("leaving-addon", "acct-a", "token").is_none() && secrets::addon_secret("leaving-addon", "acct-a", "extra").is_none());
    assert!(secrets::addon_secret("leaving-addon", "acct-b", "token").is_some());
    KINDS.iter().for_each(|k| secrets::clear_mail_secret("leaving-mail-b", *k));
    secrets::social_clear("https://leaving.example", "bob");
    secrets::clear_login_secret("leaving-login-b");
    secrets::clear_addon_secret("leaving-addon", "acct-b", "token");
}

// spec: CFG-096
#[test]
fn cfg_096_an_account_that_the_settings_use_again_drops_its_note_and_keeps_its_secrets() {
    put_mail("leaving-back-mail");
    assert!(secrets::set_login_secret("leaving-back-login", "pw"));
    let mut l = Leaving::default();
    l.note_mail("leaving-back-mail");
    l.note_login("leaving-back-login");
    // the break: in `Leaving::settle` do not call `in_use` (every note is deleted)
    let deletion = l.settle(|k| matches!(k, Kind::Mail { .. }));
    assert_eq!(deletion.as_ref().map(Deletion::kinds), Some(vec![Kind::Login { id: "leaving-back-login".into() }]), "only the login is left to delete");
    assert_eq!(l.waiting(), 0, "the note of the account that is back is gone, not kept for later");
    deletion.unwrap().run();
    assert_eq!(mail_there("leaving-back-mail"), vec![true; 3]);
    assert_eq!(secrets::login_secret("leaving-back-login"), None);
    assert!(Leaving::default().settle(|_| false).is_none(), "no note, no job");
    KINDS.iter().for_each(|k| secrets::clear_mail_secret("leaving-back-mail", *k));
}

// spec: CFG-096
#[test]
fn cfg_096_a_second_note_of_one_account_replaces_the_first_and_an_account_without_secret_fields_is_not_noted() {
    let mut l = Leaving::default();
    l.note_mail("leaving-twice");
    l.note_mail("leaving-twice");
    l.note_social("https://leaving.example", "twice");
    l.note_addon_account("leaving-addon", "no-fields", vec![]);
    assert_eq!(l.kinds(), vec![Kind::Mail { id: "leaving-twice".into() }, Kind::Social { server: "https://leaving.example".into(), handle: "twice".into() }]);
}

// spec: CFG-096
#[test]
fn cfg_096_a_secret_that_is_stored_again_after_the_note_is_made_is_not_deleted_by_it_for_every_kind() {
    put_mail("leaving-again-mail");
    assert!(secrets::social_store("https://leaving.example", "again", "old"));
    assert!(secrets::set_login_secret("leaving-again-login", "old"));
    assert!(secrets::set_addon_secret("leaving-again", "acct", "token", "old"));
    let mut l = Leaving::default();
    l.note_mail("leaving-again-mail");
    l.note_social("https://leaving.example", "again");
    l.note_login("leaving-again-login");
    l.note_addon_account("leaving-again", "acct", vec!["token".into()]);
    // remove @ada, sign in as @ada again: the sign-in stores its secret on a job before the entry is in the settings. Of the mail account only the password is stored again.
    assert!(secrets::set_mail_secret("leaving-again-mail", MailSecret::Password, "new"));
    assert!(secrets::social_store("https://leaving.example", "again", "new"));
    assert!(secrets::set_login_secret("leaving-again-login", "new"));
    assert!(secrets::set_addon_secret("leaving-again", "acct", "token", "new"));
    // the break: in `Note::delete` call `addon::remove` (or `clear_login_secret` for the login) instead of the `unless_put_since` ones
    l.settle(|_| false).unwrap().run();
    assert_eq!(secrets::mail_secret("leaving-again-mail", MailSecret::Password).as_ref().map(|s| s.expose()), Some("new"));
    assert_eq!(secrets::mail_secret("leaving-again-mail", MailSecret::RefreshToken), None, "an entry that was not stored again goes");
    assert_eq!(secrets::mail_secret("leaving-again-mail", MailSecret::ClientSecret), None);
    assert_eq!(secrets::social_lookup("https://leaving.example", "again").as_ref().map(|s| s.expose()), Some("new"));
    assert_eq!(secrets::login_secret("leaving-again-login").as_ref().map(|s| s.expose()), Some("new"));
    assert_eq!(secrets::addon_secret("leaving-again", "acct", "token").as_ref().map(|s| s.expose()), Some("new"));
    // a note made after the new secret was stored does delete it: the account was removed again
    let mut l = Leaving::default();
    l.note_social("https://leaving.example", "again");
    l.note_login("leaving-again-login");
    l.settle(|_| false).unwrap().run();
    assert_eq!(secrets::social_lookup("https://leaving.example", "again"), None);
    assert_eq!(secrets::login_secret("leaving-again-login"), None);
    secrets::clear_mail_secret("leaving-again-mail", MailSecret::Password);
    secrets::clear_addon_secret("leaving-again", "acct", "token");
}

// spec: CFG-096
#[test]
fn cfg_096_a_login_id_that_is_used_again_keeps_its_new_password_and_a_deletion_that_runs_waits_for_a_put() {
    // the guard of the puts: a put holds it while it stores, a deletion holds it while it deletes, so they never interleave
    assert!(secrets::set_login_secret("leaving-slug", "first"));
    let mut l = Leaving::default();
    l.note_login("leaving-slug");
    let (stored, release) = (std::sync::mpsc::channel::<()>(), std::sync::mpsc::channel::<()>());
    let slot = addon::slot("shale/login", "leaving-slug", "password");
    let put = std::thread::spawn({
        let (stored, release) = (stored.0, release.1);
        move || {
            // a put that is in the middle of its store when the deletion starts
            addon::stored(&slot, || {
                stored.send(()).unwrap();
                release.recv_timeout(std::time::Duration::from_secs(30)).unwrap();
                secrets::raw_store_for_test("shale/login", "leaving-slug", "password", "second")
            })
        }
    });
    stored.1.recv_timeout(std::time::Duration::from_secs(30)).unwrap();
    let deletion = l.settle(|_| false).unwrap();
    let delete = std::thread::spawn(move || deletion.run());
    // the deletion waits for the put: it cannot have run, so the entry is still the first one
    release.0.send(()).unwrap();
    assert!(put.join().unwrap());
    delete.join().unwrap();
    // the put was numbered after the note: the deletion saw it and left the entry alone
    assert_eq!(secrets::login_secret("leaving-slug").as_ref().map(|s| s.expose()), Some("second"));
    secrets::clear_login_secret("leaving-slug");
}

// spec: DMS-064
#[test]
fn dms_064_the_note_of_a_paperless_token_waits_for_the_save_of_its_own_vault() {
    let (server, again) = ("https://own.leaving.dms064.example", "https://again.leaving.dms064.example");
    assert!(secrets::paperless_store(server, "t") && secrets::paperless_store(again, "t"));
    let (mine, theirs) = (Path::new("mine"), Path::new("theirs"));
    let mut l = Leaving::default();
    l.note_paperless(mine, server);
    l.note_paperless(mine, again);
    l.note_paperless(mine, "");
    assert_eq!(l.waiting(), 2, "no server, no note");
    assert!(l.settle(|_| false).is_none() && l.has_vault_notes(), "the save of config.toml does not settle them");
    let judge: Judge = Arc::new(|_, _| Verdict::Unused);
    assert!(l.settle_vault(theirs, |_| false, Vec::new, |_| String::new(), judge.clone()).is_none(), "nor the save of another vault");
    l.drop_vault(theirs);
    assert_eq!(l.waiting(), 2);
    let deletion = l.settle_vault(mine, |_| false, Vec::new, |_| String::new(), judge).expect("both are to be deleted");
    assert!(!l.has_vault_notes());
    // a token that is stored again after the note was made is not deleted by it
    assert!(secrets::paperless_save(again, &crate::secret::Secret::new("new")));
    deletion.run();
    assert!(secrets::paperless_secret(server).is_none());
    assert_eq!(secrets::paperless_secret(again).as_ref().map(|s| s.expose()), Some("new"));
    secrets::paperless_clear(again);
}
