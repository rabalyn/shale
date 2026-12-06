//! The Mail source of the notification center (NOTIF-043, NOTIF-091 to NOTIF-097) in a window
//! whose mail view works on a store of its own in a temporary folder.

use super::tests::{titles, window};
use super::*;
use crate::mail::db::{FolderRow, Op};
use crate::mail::store::MailStore;
use crate::ui_test_support::Headless;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;

struct Mailbox {
    app: ShaleApp,
    hl: Headless,
    clock: Arc<AtomicI64>,
    store: Arc<MailStore>,
    inbox: FolderRow,
    _dirs: (test_dir::TestDir, test_dir::TestDir),
}

/// A window with account `a` ("Work"): its INBOX (synced) with one old unseen message, as the
/// mail view's store.
fn mailbox(tag: &str) -> Mailbox {
    let (mut app, mut hl, d, clock) = window(tag, &[]);
    let root = test_dir::TestDir::new(&format!("notify-mail-{tag}"));
    let store = Arc::new(MailStore::open(&root).unwrap());
    let inbox = store.ensure_folder("a", "Work", "INBOX", Some("/"), None, true).unwrap();
    store.commit(vec![Op::FolderState { folder: inbox.id, uidvalidity: Some(1), uidnext: Some(100), highestmodseq: None, last_sync: 1 }]).unwrap();
    put(&store, &inbox, 1, "Old news", "old@x");
    app.cfg.mail_accounts = vec![crate::config::MailAccount { id: "a".into(), name: "Work".into(), ..Default::default() }];
    app.cfg.mail_sync_minutes = 0;
    app.mail.use_store(store.clone());
    hl.frames(&mut app, 2);
    Mailbox { app, hl, clock, store, inbox, _dirs: (d, root) }
}

fn put(store: &MailStore, folder: &FolderRow, uid: u32, subject: &str, id: &str) {
    let raw = format!("From: \"Meier, Anna\" <anna@x.de>\r\nSubject: {subject}\r\nDate: Thu, 13 Nov 2026 10:22:33 +0100\r\nMessage-ID: <{id}>\r\n\r\nSECRET BODY\r\n");
    let m = store.save_message(folder, 1, uid, raw.as_bytes(), "", None).unwrap();
    store.commit(vec![Op::message(m)]).unwrap();
}

impl Mailbox {
    /// A mail is stored, and the mail view reads the index again, as after a sync.
    fn arrives(&mut self, uid: u32, subject: &str) {
        put(&self.store, &self.inbox, uid, subject, &format!("{subject}@x"));
        self.app.mail.refresh();
        self.hl.frames(&mut self.app, 3);
    }
}

// spec: NOTIF-091, NOTIF-093, NOTIF-095, NOTIF-097
#[test]
fn notif_095_new_mail_posts_without_the_mail_tab_and_the_old_inbox_posts_nothing() {
    let mut m = mailbox("post");
    assert!(m.app.tabbar.tabs.iter().all(|t| t.view != crate::app::View::mail()), "the Mail tab was never open");
    assert_eq!(m.app.notify.entries().count(), 0, "NOTIF-097: the old unseen mail of the start is not announced");
    m.arrives(2, "Lunch");
    let got: Vec<&Notification> = m.app.notify.entries().collect();
    assert_eq!(got.len(), 1, "{got:?}");
    let n = got[0];
    assert_eq!(n.source, Source::MAIL);
    assert_eq!((n.place.account.as_deref(), n.place.name.as_str()), (Some("Work"), "INBOX"), "NOTIF-093");
    assert_eq!((n.who.as_deref(), n.title.as_deref()), (Some("Meier, Anna"), Some("Lunch")));
    assert!(matches!(&n.target, Target::Mail { account, folder, .. } if account == "a" && folder == "INBOX"));
    assert!(!format!("{n:?}").contains("SECRET"), "never the body");
    // the same mail never pings twice, also when the view looks again
    m.app.mail.refresh();
    m.hl.frames(&mut m.app, 3);
    assert_eq!(m.app.notify.entries().count(), 1);
}

// spec: NOTIF-091, NOTIF-097
#[test]
fn notif_091_with_the_source_off_mail_that_arrives_is_not_held_back_for_later() {
    let mut m = mailbox("off");
    m.app.cfg.notifications.mail.enabled = false;
    m.hl.frames(&mut m.app, 1);
    m.arrives(2, "WhileOff");
    m.app.cfg.notifications.mail.enabled = true;
    m.hl.frames(&mut m.app, 2);
    assert_eq!(m.app.notify.entries().count(), 0, "switching it on announces no backlog");
    m.arrives(3, "WhileOn");
    assert_eq!(titles(&m.app.notify), ["WhileOn"]);
}

// spec: NOTIF-004, NOTIF-006, NOTIF-043, NOTIF-062
#[test]
fn notif_043_mail_in_the_quiet_time_becomes_one_bundle_of_the_folder_and_a_click_opens_the_folder() {
    let mut m = mailbox("bundle");
    assert_eq!(m.app.cfg.notifications.mail, SourcePolicy::on(15), "NOTIF-062: mail 15 minutes");
    for (uid, s) in [(2, "First"), (3, "Second"), (4, "Third")] {
        m.arrives(uid, s);
    }
    assert_eq!(titles(&m.app.notify), ["First"], "the first is at once, the others are held");
    m.clock.fetch_add(15 * 60 + 1, Ordering::SeqCst);
    m.hl.frames(&mut m.app, 2);
    let newest = m.app.notify.entries().next().unwrap().clone();
    assert_eq!(newest.title.as_deref(), Some("2 new mails in INBOX (Work)"));
    assert_eq!(newest.target, Target::MailFolder { account: "a".into(), folder: "INBOX".into() });
    // a click opens the Mail view at that folder, in a new tab as none shows it
    let tabs = m.app.tabbar.tabs.len();
    m.app.notify_open(newest.id);
    m.hl.frames(&mut m.app, 3);
    assert_eq!(m.app.tabbar.tabs[m.app.tabbar.active].view, crate::app::View::mail());
    assert_eq!(m.app.tabbar.tabs.len(), tabs + 1);
    assert!(m.app.mail.shows_folder("a", "INBOX"));
}

// spec: NOTIF-041, NOTIF-042, NOTIF-043
#[test]
fn notif_043_a_mail_notification_opens_that_message_and_falls_back_to_its_folder() {
    let mut m = mailbox("open");
    m.arrives(2, "OpenMe");
    let n = m.app.notify.entries().next().unwrap().clone();
    let Target::Mail { message, .. } = n.target.clone() else { panic!("{:?}", n.target) };
    let none_open = m.app.notify_open_actions(&n.target);
    assert!(matches!(none_open.as_slice(), [crate::app::Action::ShowViewInNewTab(v), open] if v.is_mail() && open.as_open_mail().is_some_and(|x| x.id == message && x.subject == "OpenMe")), "{} actions", none_open.len());
    m.app.notify_open(n.id);
    m.hl.frames(&mut m.app, 3);
    assert_eq!(m.app.tabbar.tabs[m.app.tabbar.active].view, crate::app::View::mail());
    assert_eq!(m.app.mail.open.as_ref().map(|o| o.msg.subject.as_str()), Some("OpenMe"));
    // the Mail tab is open now: reused
    assert!(matches!(m.app.notify_open_actions(&n.target).as_slice(), [a] if a.as_open_mail().is_some()));
    // a message the index does not have any more: its folder
    let gone = Target::Mail { account: "a".into(), folder: "INBOX".into(), message: 99_999 };
    assert!(matches!(m.app.notify_open_actions(&gone).as_slice(), [a] if a.as_open_mail_folder().is_some_and(|f| f.folder == "INBOX")));
}

// spec: NOTIF-008, NOTIF-095
#[test]
fn notif_008_mail_of_the_folder_that_is_open_in_the_active_mail_tab_gets_no_ping() {
    let mut m = mailbox("focus");
    m.store.ensure_folder("a", "Work", "Other", Some("/"), None, true).unwrap();
    m.app.show_view(crate::app::View::mail(), true);
    m.app.mail.refresh();
    let cfg = m.app.cfg.clone();
    m.app.mail.show_folder_named(&cfg, "a", "INBOX");
    m.hl.frames(&mut m.app, 2);
    assert!(m.app.mail.shows_folder("a", "INBOX") && !m.app.mail.shows_folder("a", "Other"));
    m.arrives(2, "OnScreen");
    assert_eq!(m.app.notify.entries().count(), 0, "the folder is open in the focused window");
    // another folder open: delivered
    m.app.mail.show_folder_named(&cfg, "a", "Other");
    m.hl.frames(&mut m.app, 2);
    m.arrives(3, "OffScreen");
    assert_eq!(titles(&m.app.notify), ["OffScreen"]);
}
