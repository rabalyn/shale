//! New mail for the notification center (NOTIF-091 to NOTIF-097) against a real index in a
//! temporary folder: what counts as new, which folders are looked at, and what a notice may hold.

use super::notice::{key, Fresh};
use crate::config::MailAccount;
use crate::mail::db::{FolderRow, Op};
use crate::mail::store::MailStore;

struct Fixture {
    _dir: test_dir::TestDir,
    store: MailStore,
    account: MailAccount,
}

fn mail(subject: &str, from: &str, id: &str) -> Vec<u8> {
    format!("From: {from}\r\nTo: me@example.com\r\nSubject: {subject}\r\nDate: Thu, 13 Nov 2026 10:22:33 +0100\r\nMessage-ID: <{id}>\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nSECRET BODY\r\n").into_bytes()
}

fn fixture(tag: &str) -> Fixture {
    let dir = test_dir::TestDir::new(&format!("mailnotice-{tag}"));
    let store = MailStore::open(&dir).unwrap();
    let account = MailAccount { id: "a".into(), name: "Work".into(), ..MailAccount::default() };
    Fixture { _dir: dir, store, account }
}

impl Fixture {
    /// A folder whose first sync finished (`synced`) or not.
    fn folder(&self, name: &str, synced: bool) -> FolderRow {
        let f = self.store.ensure_folder("a", "Work", name, Some("/"), None, true).unwrap();
        if synced {
            self.store.commit(vec![Op::FolderState { folder: f.id, uidvalidity: Some(1), uidnext: Some(1000), highestmodseq: None, last_sync: 1 }]).unwrap();
        }
        f
    }

    fn put(&self, f: &FolderRow, uid: u32, raw: &[u8], flags: &str) {
        let m = self.store.save_message(f, 1, uid, raw, flags, None).unwrap();
        self.store.commit(vec![Op::message(m)]).unwrap();
    }

    fn finish(&self, f: &FolderRow) {
        self.store.commit(vec![Op::FolderState { folder: f.id, uidvalidity: Some(1), uidnext: Some(1000), highestmodseq: None, last_sync: 2 }]).unwrap();
    }

    fn look(&self, fresh: &mut Fresh, account: &MailAccount) {
        fresh.look(&self.store, &self.store.reader().unwrap(), std::slice::from_ref(account));
    }

    fn snapshot(&self, fresh: &mut Fresh) {
        fresh.snapshot(&self.store.reader().unwrap());
    }
}

// spec: NOTIF-091, NOTIF-092, NOTIF-093, NOTIF-094, NOTIF-097
#[test]
fn notif_091_only_unseen_mail_stored_after_the_start_in_the_inbox_is_new_and_only_once() {
    let fx = fixture("inbox");
    let inbox = fx.folder("INBOX", true);
    let other = fx.folder("Other", true);
    fx.put(&inbox, 1, &mail("Old news", "Old <old@x.de>", "old@x"), "");
    let mut fresh = Fresh::default();
    fx.snapshot(&mut fresh);
    fx.look(&mut fresh, &fx.account);
    assert!(fresh.found.is_empty(), "NOTIF-097: what was stored at the start is old");
    // after the start: one unseen and one seen mail in the Inbox, one unseen mail in a folder not chosen
    fx.put(&inbox, 2, &mail("Lunch?", "\"Meier, Anna\" <anna@x.de>", "lunch@x"), "");
    fx.put(&inbox, 3, &mail("Read elsewhere", "Bob <bob@x.de>", "read@x"), "\\Seen");
    fx.put(&other, 1, &mail("In Other", "Cy <cy@x.de>", "other@x"), "");
    fx.look(&mut fresh, &fx.account);
    assert_eq!(fresh.found.len(), 1, "NOTIF-094: not the seen one, not the other folder: {:?}", fresh.found);
    let n = &fresh.found[0];
    assert_eq!((n.account.as_str(), n.account_name.as_str(), n.label.as_str(), n.folder.as_str()), ("a", "Work", "INBOX", "INBOX"));
    assert_eq!((n.who.as_deref(), n.subject.as_deref()), (Some("Meier, Anna"), Some("Lunch?")), "NOTIF-093");
    assert_eq!(n.key, "mail:a:<lunch@x>", "NOTIF-092: the account and the Message-ID");
    assert!(!format!("{n:?}").contains("SECRET"), "never the body");
    fresh.found.clear();
    fx.look(&mut fresh, &fx.account);
    assert!(fresh.found.is_empty(), "a message is looked at once");
}

// spec: NOTIF-092
#[test]
fn notif_092_a_mail_without_a_message_id_is_keyed_by_its_folder_and_uid() {
    let fx = fixture("key");
    let inbox = fx.folder("INBOX", true);
    fx.put(&inbox, 7, b"From: a@x.de\r\nSubject: No id\r\n\r\nx\r\n", "");
    let m = fx.store.reader().unwrap().message(inbox.id, 7).unwrap().unwrap();
    assert_eq!(key(&m), format!("mail:a:{}:1:7", inbox.id));
}

// spec: NOTIF-091, NOTIF-096
#[test]
fn notif_091_the_chosen_folders_of_an_account_replace_the_inbox() {
    let fx = fixture("chosen");
    let inbox = fx.folder("INBOX", true);
    let work = fx.folder("INBOX/Projects", true);
    let other = fx.folder("Other", true);
    let account = MailAccount { notify_folders: vec!["inbox/projects".into(), "Other".into()], ..fx.account.clone() };
    let mut fresh = Fresh::default();
    fx.snapshot(&mut fresh);
    fx.put(&inbox, 1, &mail("In the Inbox", "A <a@x.de>", "1@x"), "");
    fx.put(&work, 1, &mail("In Projects", "B <b@x.de>", "2@x"), "");
    fx.put(&other, 1, &mail("In Other", "C <c@x.de>", "3@x"), "");
    fx.look(&mut fresh, &account);
    let mut got: Vec<(String, String)> = fresh.found.iter().map(|n| (n.label.clone(), n.subject.clone().unwrap())).collect();
    got.sort();
    assert_eq!(got, [("Other".to_string(), "In Other".to_string()), ("Projects".to_string(), "In Projects".to_string())], "the Inbox is not chosen here");
}

// spec: NOTIF-097
#[test]
fn notif_097_the_first_sync_of_a_folder_is_old_mail_and_the_next_mail_is_new() {
    let fx = fixture("first-sync");
    let inbox = fx.folder("INBOX", false);
    let mut fresh = Fresh::default();
    fx.snapshot(&mut fresh);
    // the first sync brings the whole old inbox, over several looks
    for uid in 1..=3 {
        fx.put(&inbox, uid, &mail(&format!("Old {uid}"), "O <o@x.de>", &format!("old{uid}@x")), "");
        fx.look(&mut fresh, &fx.account);
    }
    fx.finish(&inbox);
    fx.look(&mut fresh, &fx.account);
    assert!(fresh.found.is_empty(), "{:?}", fresh.found);
    fx.put(&inbox, 4, &mail("Fresh", "N <n@x.de>", "fresh@x"), "");
    fx.look(&mut fresh, &fx.account);
    assert_eq!(fresh.found.iter().map(|n| n.subject.clone().unwrap()).collect::<Vec<_>>(), ["Fresh"]);
    // a rebuilt index numbers its messages again: the snapshot takes them as old
    fx.snapshot(&mut fresh);
    fx.look(&mut fresh, &fx.account);
    assert!(fresh.found.is_empty());
}

// spec: NOTIF-093
#[test]
fn notif_093_an_encrypted_mail_has_no_subject_and_neither_has_one_whose_file_is_missing() {
    let fx = fixture("encrypted");
    let inbox = fx.folder("INBOX", true);
    let mut fresh = Fresh::default();
    fx.snapshot(&mut fresh);
    let pgp = "From: S <s@x.de>\r\nSubject: Secret plans\r\nMessage-ID: <pgp@x>\r\nContent-Type: multipart/encrypted; protocol=\"application/pgp-encrypted\"; boundary=\"EB\"\r\n\r\n--EB\r\nContent-Type: application/pgp-encrypted\r\n\r\nVersion: 1\r\n\r\n--EB\r\nContent-Type: application/octet-stream\r\n\r\n-----BEGIN PGP MESSAGE-----\r\n\r\nAAAA\r\n-----END PGP MESSAGE-----\r\n--EB--\r\n";
    let smime = "From: S <s@x.de>\r\nSubject: Secret contract\r\nMessage-ID: <smime@x>\r\nContent-Type: application/pkcs7-mime; smime-type=enveloped-data; name=smime.p7m\r\nContent-Transfer-Encoding: base64\r\n\r\nAAAA\r\n";
    fx.put(&inbox, 1, pgp.as_bytes(), "");
    fx.put(&inbox, 2, smime.as_bytes(), "");
    fx.put(&inbox, 3, &mail("Plain subject", "P <p@x.de>", "plain@x"), "");
    fx.look(&mut fresh, &fx.account);
    let got: Vec<(Option<String>, Option<String>)> = fresh.found.iter().map(|n| (n.who.clone(), n.subject.clone())).collect();
    assert_eq!(got, [(Some("S".into()), None), (Some("S".into()), None), (Some("P".into()), Some("Plain subject".into()))]);
}

// spec: NOTIF-096, NOTIF-098
#[test]
fn notif_098_ticking_folders_writes_the_list_and_the_default_stays_the_inbox() {
    use super::notice::{chosen, set_chosen};
    let fx = fixture("tick");
    let inbox = fx.folder("INBOX", true);
    let sent = fx.folder("Sent", true);
    let mut a = fx.account.clone();
    assert!(chosen(&a, &inbox) && !chosen(&a, &sent), "an empty list is the Inbox");
    set_chosen(&mut a, &sent, true);
    assert_eq!(a.notify_folders, ["INBOX", "Sent"]);
    set_chosen(&mut a, &inbox, false);
    assert_eq!(a.notify_folders, ["Sent"]);
    assert!(!chosen(&a, &inbox) && chosen(&a, &sent));
    set_chosen(&mut a, &sent, false);
    assert_eq!(a.notify_folders, [""], "no folder at all");
    assert!(!chosen(&a, &inbox) && !chosen(&a, &sent), "one empty name matches nothing");
    set_chosen(&mut a, &inbox, true);
    assert!(a.notify_folders.is_empty(), "the Inbox alone is stored as the default");
}

// spec: NOTIF-091
#[test]
fn notif_091_a_look_before_the_snapshot_finds_nothing() {
    let fx = fixture("no-snapshot");
    let inbox = fx.folder("INBOX", true);
    fx.put(&inbox, 1, &mail("Hi", "A <a@x.de>", "1@x"), "");
    let mut fresh = Fresh::default();
    fx.look(&mut fresh, &fx.account);
    assert!(fresh.found.is_empty(), "without marks nothing is old or new yet");
}
