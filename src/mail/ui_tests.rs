//! UI tests of the mail view and the account settings (MAIL-040…MAIL-071): the real app is run
//! frame by frame with egui, real controls are clicked and real keys are pressed, and the mail
//! server is the pretend one of `mail/imap_fake_tests.rs` (real TCP and TLS). The keyring is the
//! pretend one of `secrets.rs`.

use crate::app::{Modal, Options, ShaleApp, View};
use crate::config::{MailAccount, MailSecurity};
use crate::mail::db::{MessageSummary, STATE_FULL, STATE_HEADER, STATE_TOO_LARGE};
use crate::mail::imap_client::{Client, ConnectSettings, ImapError, Limits, PlainAuth};
use crate::mail::imap_fake_tests::{server_cert, FakeServer};
use crate::mail::imap_sync::{Connector, ConnectorFactory, SyncOptions, NO_PASSWORD};
use crate::mail::ops;
use crate::mail::ui::{Body, ListingState, Pane, TestState};
use crate::secrets::{self, MailSecret};
use eframe::egui::{self, Color32, Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape, Vec2};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// 2026-11-14 12:00 UTC: the sync window is counted from here.
const NOW: i64 = 1_794_657_600;
const PASSWORD: &str = "secret1";

struct TestConnector {
    settings: ConnectSettings,
    user: String,
    password: String,
    /// While set, the server cannot be reached (the network is down).
    offline: Arc<std::sync::atomic::AtomicBool>,
}

impl Connector for TestConnector {
    fn connect(&self) -> Result<Client, ImapError> {
        if self.offline.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(ImapError::Connection("the network is down".into()));
        }
        let mut a = PlainAuth::new(&self.user, &self.password);
        Client::connect_test(&self.settings, server_cert(), &mut a)
    }
}

struct OAuthTestConnector {
    settings: ConnectSettings,
    auth: Arc<crate::mail::oauth::OAuthFactory>,
}

impl Connector for OAuthTestConnector {
    fn connect(&self) -> Result<Client, ImapError> {
        crate::mail::imap_sync::connect_with_retry(self.auth.as_ref(), |a| Client::connect_test(&self.settings, server_cert(), a))
    }
}

/// A connector factory like the real one (the password is the session's or the keyring's), but
/// for the pretend server's certificate.
fn factory(offline: Arc<std::sync::atomic::AtomicBool>) -> ConnectorFactory {
    Arc::new(move |acct: &MailAccount, session: Option<crate::secret::Secret>| {
        if acct.auth == crate::config::MailAuth::OAuth2 {
            // like `connector_for_account`, but trusting the pretend server's certificate
            let cfg = crate::mail::oauth::OAuthConfig::for_account(acct, session.or_else(|| secrets::mail_secret(&acct.id, MailSecret::ClientSecret))).map_err(|e| e.to_string())?;
            let source = crate::mail::oauth::shared_source(&acct.id, cfg);
            let auth = Arc::new(crate::mail::oauth::OAuthFactory { user: acct.user.clone(), host: acct.host.clone(), port: acct.port, source });
            let settings = ConnectSettings { host: acct.host.clone(), port: acct.port, security: acct.security, limits: Limits { io_timeout: Duration::from_secs(15), ..Limits::default() } };
            return Ok(Arc::new(OAuthTestConnector { settings, auth }) as Arc<dyn Connector>);
        }
        let password = session.or_else(|| secrets::mail_secret(&acct.id, MailSecret::Password)).ok_or_else(|| NO_PASSWORD.to_string())?;
        let settings = ConnectSettings { host: acct.host.clone(), port: acct.port, security: acct.security, limits: Limits { io_timeout: Duration::from_secs(15), max_message: 20_000, ..Limits::default() } };
        Ok(Arc::new(TestConnector { settings, user: acct.user.clone(), password: password.expose().to_string(), offline: offline.clone() }) as Arc<dyn Connector>)
    })
}

fn dated(subject: &str, from: &str, body: &str, day: u32) -> Vec<u8> {
    format!("From: {from}\r\nTo: ada@example.com\r\nSubject: {subject}\r\nDate: {day:02} Nov 2026 10:22:33 +0100\r\nMessage-ID: <{day}-{}@fake>\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{body}\r\n", subject.replace(' ', "-"))
        .into_bytes()
}

fn with_attachment(day: u32) -> Vec<u8> {
    format!("From: Carol <carol@x.de>\r\nTo: ada@example.com\r\nSubject: Report attached\r\nDate: {day:02} Nov 2026 09:00:00 +0100\r\nMessage-ID: <report@fake>\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"b1\"\r\n\r\n--b1\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nSee the attached report.\r\n--b1\r\nContent-Type: application/pdf; name=\"report.pdf\"\r\nContent-Disposition: attachment; filename=\"report.pdf\"\r\nContent-Transfer-Encoding: base64\r\n\r\nSGVsbG8gUERG\r\n--b1--\r\n").into_bytes()
}

fn seed(server: &FakeServer) {
    let mut s = server.state();
    s.password = PASSWORD.into();
    s.add_folder("INBOX", &[]);
    s.add_folder("Sent", &["\\Sent"]);
    s.add_folder("Trash", &["\\Trash"]);
    s.add_folder("[Gmail]/All Mail", &["\\All"]);
    s.add_message("INBOX", dated("Invoice 2026", "Bob <bob@x.de>", "Please pay the invoice for the lecture hall.", 10), NOW - 4 * 86_400);
    s.add_message("INBOX", dated("Lunch plans", "Dora <dora@x.de>", "Pizza at noon, projector later.", 11), NOW - 3 * 86_400);
    s.add_message("INBOX", with_attachment(12), NOW - 2 * 86_400);
    // the answer went to Bob: he is somebody the person wrote to
    let answer = String::from_utf8(dated("Re: Invoice 2026", "ada@example.com", "Paid, thanks.", 13)).unwrap().replace("To: ada@example.com", "To: Bob <bob@x.de>");
    s.add_message("Sent", answer.into_bytes(), NOW - 86_400);
    s.add_message("Trash", dated("Old newsletter", "News <n@x.de>", "Unsubscribe me.", 5), NOW - 9 * 86_400);
    s.add_message("Trash", dated("Spam offer", "Spam <s@x.de>", "Buy now, a lot of text to be loaded.", 6), NOW - 8 * 86_400);
    s.add_message("[Gmail]/All Mail", dated("Invoice 2026", "Bob <bob@x.de>", "copy", 10), NOW - 4 * 86_400);
}

struct W {
    app: ShaleApp,
    ctx: egui::Context,
    t: f64,
    server: FakeServer,
    dir: test_dir::TestDir,
    account: MailAccount,
    /// Set it and the pretend server cannot be reached.
    offline: Arc<std::sync::atomic::AtomicBool>,
    /// What the last frame painted: text and its colour.
    texts: Vec<(String, Color32)>,
    /// The key badges the last frame drew, and where (KEY-016).
    badges: Vec<(String, Pos2)>,
    /// Where the last frame painted each text.
    text_rects: Vec<(String, Rect)>,
    /// What was put on the clipboard last.
    copied: Option<String>,
    /// What the last frame filled: rectangles and their colour.
    fills: Vec<(Rect, Color32)>,
    /// The size of the window the frames are run in.
    size: Vec2,
}

impl W {
    /// An app on a small vault with the mail view open. `with_account`: the account of the
    /// pretend server is set up with its password in the keyring.
    fn new(tag: &str, with_account: bool) -> W {
        let dir = test_dir::TestDir::new(&format!("mailui-{tag}"));
        std::fs::write(dir.join("Welcome.md"), "# Welcome\n").unwrap();
        let server = FakeServer::start(MailSecurity::ImplicitTls);
        seed(&server);
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        // these tests drive the Linux/Windows defaults (Ctrl+H, the Alt keys of the buttons); macOS has other ones (KEY-019, MAIL-229)
        app.keymap = crate::keys::Keymap::from_overrides_for(&app.cfg.keybindings, false);
        // (the two actions that move the keyboard one place have no default key since KEY-075: the tests of the pane moves bind Ctrl+H / Ctrl+L, as a person can)
        app.keymap.set(crate::keys::Action::FocusSidebar, crate::keys::Binding::parse("Ctrl+H").unwrap()).unwrap();
        app.keymap.set(crate::keys::Action::FocusEditor, crate::keys::Binding::parse("Ctrl+L").unwrap()).unwrap();
        app.cfg.mail_sync_minutes = 0;
        // the watched folders have their own tests; here they would add connections that other tests count
        app.mail.watch.enabled = false;
        // marking read when a message is opened is tested on its own; elsewhere the timer must not write
        app.cfg.mail_mark_read = false;
        let offline = Arc::new(std::sync::atomic::AtomicBool::new(false));
        app.mail.factory = factory(offline.clone());
        // no test may reach a real SMTP server: the sending tests plug in the pretend one
        app.mail.smtp_factory = Arc::new(|_, _| Err("no SMTP server in this test".to_string()));
        app.mail.opts = SyncOptions { now: Some(NOW), batch_size: 2, ..SyncOptions::default() };
        let account = MailAccount { id: format!("t-{tag}"), name: "Test mail".into(), host: "localhost".into(), port: server.port, user: "ada".into(), ..MailAccount::default() };
        if with_account {
            app.cfg.mail_accounts = vec![account.clone()];
            assert!(secrets::set_mail_secret(&account.id, MailSecret::Password, PASSWORD));
        }
        app.show_view(View::mail(), false);
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        let mut w = W { app, ctx, t: 0.0, server, dir, account, offline, texts: vec![], badges: vec![], text_rects: vec![], copied: None, fills: vec![], size: Vec2::new(1500.0, 900.0) };
        w.until("the mail store opens", |a| a.mail.ready_store().is_some());
        w
    }

    fn frame(&mut self, events: Vec<Event>) {
        self.frame_held(events, Modifiers::NONE);
    }

    /// A frame while these modifier keys are held.
    fn frame_held(&mut self, events: Vec<Event>, modifiers: Modifiers) {
        self.t += 0.05;
        let mut events = events;
        events.insert(0, Event::ModifiersChanged(modifiers));
        let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)), time: Some(self.t), events, ..Default::default() };
        let app = &mut self.app;
        let mut out = self.ctx.run_ui(raw, |ui| app.run_frame(ui));
        out.textures_delta.clear();
        for c in &out.platform_output.commands {
            if let egui::OutputCommand::CopyText(t) = c {
                self.copied = Some(t.clone());
            }
        }
        let mut texts = vec![];
        let mut text_rects = vec![];
        let mut fills = vec![];
        let mut badges = vec![];
        fn walk(s: &Shape, out: &mut Vec<(String, Color32)>, at: &mut Vec<(String, Rect)>, fills: &mut Vec<(Rect, Color32)>, badges: &mut Vec<(String, Pos2)>) {
            match s {
                Shape::Vec(v) => v.iter().for_each(|s| walk(s, out, at, fills, badges)),
                Shape::Text(t) => {
                    // a badge is told by its size and strong colour, as in `format_bar_ui_tests`
                    if t.galley.job.sections.first().is_some_and(|sec| sec.format.font_id.size == crate::key_badges::FONT_SIZE && sec.format.color == crate::theme::palette().text_strong) {
                        badges.push((t.galley.job.text.clone(), t.pos));
                    }
                    out.push((t.galley.job.text.clone(), t.galley.job.sections.first().map(|s| s.format.color).unwrap_or(Color32::WHITE)));
                    at.push((t.galley.job.text.clone(), t.visual_bounding_rect()));
                }
                Shape::Rect(r) => fills.push((r.rect, r.fill)),
                _ => {}
            }
        }
        for c in &out.shapes {
            walk(&c.shape, &mut texts, &mut text_rects, &mut fills, &mut badges);
        }
        self.texts = texts;
        self.text_rects = text_rects;
        self.badges = badges;
        self.fills = fills;
    }

    fn until(&mut self, what: &str, f: impl Fn(&ShaleApp) -> bool) {
        let end = Instant::now() + test_dir::HANG_GUARD;
        loop {
            self.frame(vec![]);
            if f(&self.app) {
                return;
            }
            assert!(Instant::now() < end, "timed out waiting for: {what}");
            std::thread::sleep(Duration::from_millis(8));
        }
    }

    /// Let a dialog that just opened finish its first (invisible) sizing frames.
    fn settle(&mut self) {
        for _ in 0..4 {
            self.frame(vec![]);
        }
    }

    fn shows(&self, part: &str) -> bool {
        self.texts.iter().any(|(t, _)| t.contains(part))
    }

    fn rect(&self, key: &str) -> Rect {
        let found = match &self.app.modal {
            Some(modal_) if modal_.as_mail_accounts().is_some() => {
                let d = modal_.as_mail_accounts().unwrap();
                d.rects.iter().find(|r| r.0 == key).map(|r| r.1)
            }
            Some(Modal::Import(d)) => d.rects.iter().find(|r| r.0 == key).map(|r| r.1),
            _ => None,
        };
        found.or_else(|| self.app.mail.rects.iter().rev().find(|r| r.0 == key).map(|r| r.1)).unwrap_or_else(|| {
            let have: Vec<&String> = self.app.mail.rects.iter().map(|r| &r.0).collect();
            let dlg: Vec<String> = match &self.app.modal {
                Some(modal_) if modal_.as_mail_accounts().is_some() => {
                    let d = modal_.as_mail_accounts().unwrap();
                    d.rects.iter().map(|r| r.0.clone()).collect()
                }
                _ => vec![],
            };
            panic!("no control called {key:?} on screen; mail controls: {have:?}; dialog: {dlg:?}; modal open: {}", self.app.modal.is_some())
        })
    }

    fn has(&self, key: &str) -> bool {
        self.app.mail.rects.iter().any(|r| r.0 == key) || self.app.modal.as_ref().and_then(Modal::as_mail_accounts).is_some_and(|d| d.rects.iter().any(|r| r.0 == key))
    }

    fn click_at(&mut self, p: Pos2, modifiers: Modifiers) {
        let b = |pressed| Event::PointerButton { pos: p, button: PointerButton::Primary, pressed, modifiers };
        self.frame(vec![Event::PointerMoved(p)]);
        self.frame(vec![b(true)]);
        self.frame(vec![b(false)]);
        self.frame(vec![]);
    }

    fn click(&mut self, key: &str) {
        let mut r = self.rect(key);
        // (the questions of the compose window are dialogs of their own, also when no modal is open)
        let asking = self.app.mail.compose.as_ref().is_some_and(|c| c.ask.is_some() || !c.disk_asks.is_empty());
        if self.app.modal.is_some() || asking {
            // a dialog is centred and may still be changing its size: wait until the control
            // stays where it is
            let mut same = 0;
            for _ in 0..40 {
                self.frame(vec![]);
                let now = self.rect(key);
                same = if now == r { same + 1 } else { 0 };
                r = now;
                if same >= 3 {
                    break;
                }
            }
        }
        self.click_at(r.center(), Modifiers::NONE);
    }

    /// Click into a field, select what is in it and type.
    fn typ(&mut self, key: &str, text: &str) {
        self.click(key);
        self.frame(vec![Event::Key { key: Key::A, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::COMMAND }]);
        self.frame(vec![Event::Text(text.into())]);
    }

    fn press(&mut self, key: Key, modifiers: Modifiers) {
        let text = match key {
            Key::J => Some("j"),
            Key::K => Some("k"),
            Key::I => Some("i"),
            Key::Slash => Some("/"),
            Key::Space => Some(" "),
            Key::U => Some("u"),
            Key::S => Some("s"),
            Key::F => Some("f"),
            Key::D => Some("d"),
            Key::M => Some("m"),
            Key::T => Some("t"),
            Key::A => Some("a"),
            Key::X => Some("x"),
            _ => None,
        };
        let mut ev = vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }];
        if let (Some(t), false) = (text, modifiers.command) {
            ev.push(Event::Text(t.into()));
        }
        self.frame(ev);
        self.frame(vec![]);
    }

    fn type_text(&mut self, text: &str) {
        self.frame(vec![Event::Text(text.into())]);
    }

    fn sync_and_wait(&mut self) {
        let id = self.account.id.clone();
        self.until("the sync button", |a| a.mail.rects.iter().any(|r| r.0 == "mail:sync"));
        self.click("mail:sync");
        self.until("the sync ends", move |a| a.mail.syncs.get(&id).is_some_and(|r| r.finished.is_some()));
    }

    /// Wait until every action of the person has been sent (or given up).
    fn settle_ops(&mut self) {
        self.until("the actions were sent", |a| a.mail.pending_total == 0 && !a.mail.busy_with_ops());
    }

    fn pending_is_empty(&self) -> bool {
        self.app.mail.pending_total == 0
    }

    /// The flags of a mail on the server, sorted.
    fn server_flags(&self, folder: &str, uid: u32) -> Vec<String> {
        let mut v = self.server.state().messages(folder).into_iter().find(|m| m.0 == uid).map(|m| m.1).unwrap_or_default();
        v.sort();
        v
    }

    fn server_uids(&self, folder: &str) -> Vec<u32> {
        self.server.state().messages(folder).iter().map(|m| m.0).collect()
    }

    fn folder_id(&self, name: &str) -> i64 {
        self.app.mail.folders.iter().find(|f| f.name == name).unwrap_or_else(|| panic!("no folder {name}")).id
    }

    fn open_folder(&mut self, name: &str) {
        let id = self.folder_id(name);
        self.until("the folder is listed", move |a| a.mail.rects.iter().any(|r| r.0 == format!("mail:folder:{id}")));
        self.click(&format!("mail:folder:{id}"));
    }

    fn subjects(&mut self) -> Vec<String> {
        let n = self.app.mail.list_len();
        self.app.mail.ensure_rows(0..n);
        (0..n).filter_map(|i| self.app.mail.row(i).map(|m| m.subject.clone())).collect()
    }

    fn row_of(&mut self, subject: &str) -> usize {
        self.subjects().iter().position(|s| s == subject).unwrap_or_else(|| panic!("no mail {subject:?} in the list"))
    }

    fn open_row(&mut self, i: usize) {
        self.until("the row is on screen", move |a| a.mail.rects.iter().any(|r| r.0 == format!("mail:row:{i}")));
        self.click(&format!("mail:row:{i}"));
    }

    fn open_mail(&mut self, subject: &str) {
        let i = self.row_of(subject);
        self.open_row(i);
        self.until("the message is read", |a| matches!(a.mail.open.as_ref().map(|o| &o.body), Some(Body::Ready(_))));
    }

    fn vault_files(&self) -> Vec<String> {
        fn walk(d: &Path, root: &Path, out: &mut Vec<String>) {
            for e in std::fs::read_dir(d).unwrap().flatten() {
                let p = e.path();
                if p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.')) {
                    continue;
                }
                if p.is_dir() {
                    walk(&p, root, out);
                } else {
                    out.push(p.strip_prefix(root).unwrap().to_string_lossy().into_owned());
                }
            }
        }
        let mut v = vec![];
        walk(&self.dir, &self.dir, &mut v);
        v.sort();
        v
    }
}

impl Drop for W {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.app.mail.root);
        secrets::clear_mail_secret(&self.account.id, MailSecret::Password);
    }
}

impl W {
    /// Start the app again on the same vault, mail store and account (a restart), with the mail view as the saved tabs make it.
    /// `edit` changes the saved mail place first (a place that went stale).
    fn restart(&mut self, edit: impl Fn(&mut crate::vault_state::SavedMail)) {
        self.app.save_config();
        for t in &mut self.app.vdata.state.panes[0].tabs {
            edit(t.mail.as_mut().unwrap());
        }
        self.app.vdata.save().unwrap();
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(self.dir.to_path_buf()), view: None, keys: None }, false);
        app.mail.root = self.app.mail.root.clone();
        app.cfg.mail_sync_minutes = 0;
        app.mail.watch.enabled = false;
        app.cfg.mail_mark_read = false;
        app.mail.factory = factory(self.offline.clone());
        app.mail.opts = self.app.mail.opts.clone();
        app.cfg.mail_accounts = vec![self.account.clone()];
        app.open_vault(&self.dir);
        self.app = app;
    }
}

// spec: NAV-045
#[test]
fn the_folder_and_the_open_message_come_back_after_a_restart_and_a_gone_folder_falls_back_to_the_first() {
    let mut w = W::new("restore", true);
    w.sync_and_wait();
    w.open_folder("Sent");
    w.open_mail("Re: Invoice 2026");
    let (sent, uid) = (w.folder_id("Sent"), w.app.mail.open.as_ref().unwrap().msg.uid);
    w.restart(|_| {});
    assert_eq!(w.app.tabbar.tabs.iter().map(|t| t.view.clone()).collect::<Vec<_>>(), vec![View::mail()], "the mail tab is back");
    w.until("the place is found", |a| a.mail.open.is_some());
    assert_eq!(w.app.mail.folder, Some(sent));
    assert_eq!(w.app.mail.open.as_ref().map(|o| (o.msg.uid, o.msg.subject.clone())), Some((uid, "Re: Invoice 2026".to_string())));
    let row = w.row_of("Re: Invoice 2026");
    assert_eq!(w.app.mail.cursor, Some(row), "the cursor is on the message");
    assert!(w.app.mail.restore.is_none() && w.app.mail.prompt.is_none(), "nothing is asked");
    // a folder that is gone: the first folder, and no message
    w.restart(|m| m.folder = "Gone".into());
    w.until("the first folder is shown", |a| a.mail.folder.is_some());
    assert_eq!(w.app.mail.folder, Some(w.folder_id("INBOX")));
    assert!(w.app.mail.open.is_none() && w.app.mail.restore.is_none());
    // a message that is gone: the folder only
    w.open_folder("Sent");
    w.open_mail("Re: Invoice 2026");
    w.restart(|m| m.uid = Some(9_999));
    w.until("the folder is shown", move |a| a.mail.folder == Some(sent));
    w.frame(vec![]);
    assert!(w.app.mail.open.is_none());
}

// spec: MAIL-040, MAIL-041, MAIL-042, MAIL-043, NOTIF-098
#[test]
fn an_account_is_added_in_the_dialog_tested_and_saved_with_its_password_in_the_keyring() {
    let mut w = W::new("dialog", false);
    w.until("the empty view", |a| a.mail.rects.iter().any(|r| r.0 == "mail:add-account"));
    w.click("mail:add-account");
    assert!(w.app.modal.as_ref().is_some_and(Modal::is_mail_accounts), "the button opens the account settings");
    w.settle();
    w.click("md:add");
    w.typ("md:name", "Work mail");
    w.typ("md:host", "localhost");
    w.typ("md:user", "ada");
    w.typ("md:password", PASSWORD);
    // the port follows the security mode while it is still the usual one; the mode cannot be plain text
    let port = |w: &W| match &w.app.modal {
        Some(modal_) if modal_.as_mail_accounts().is_some() => {
            let d = modal_.as_mail_accounts().unwrap();
            d.ports[0].clone()
        }
        _ => panic!("no dialog"),
    };
    assert_eq!(port(&w), "993");
    w.click("md:sec:StartTls");
    assert_eq!(port(&w), "143");
    w.click("md:sec:ImplicitTls");
    assert_eq!(port(&w), "993");
    assert!(!w.shows("Plain"), "there is no plain-text choice");
    w.typ("md:port", &w.server.port.to_string());
    if let Some(d) = w.app.modal.as_ref().and_then(Modal::as_mail_accounts) {
        assert_eq!(d.accounts[0].auth, crate::config::MailAuth::Password, "a new account signs in with a password until OAuth2 is chosen");
    }
    w.frame(vec![]);
    assert!(w.shows("OAuth2 (in the browser)") && w.has("md:auth-oauth2"), "OAuth2 is offered");

    // "Test connection" runs as a job, says what it found and records the folders
    w.click("md:test");
    let id = match &w.app.modal {
        Some(modal_) if modal_.as_mail_accounts().is_some() => {
            let d = modal_.as_mail_accounts().unwrap();
            d.accounts[0].id.clone()
        }
        _ => unreachable!(),
    };
    let id2 = id.clone();
    w.until("the test ends", move |a| matches!(a.mail.tests.get(&id2), Some(TestState::Ok(_)) | Some(TestState::Failed(_))));
    let t = w.app.mail.tests.get(&id).unwrap();
    assert!(
        matches!(t, TestState::Ok(m) if m.contains("4 folders")),
        "{}",
        match t {
            TestState::Failed(e) => e.clone(),
            _ => "?".into(),
        }
    );
    w.frame(vec![]);
    assert!(w.shows("never synced automatically; loaded when you open it"), "Trash is explained");
    let by_name = |w: &W, n: &str| w.app.mail.folders.iter().find(|f| f.name == n).unwrap().clone();
    assert!(by_name(&w, "INBOX").sync_enabled && !by_name(&w, "Trash").sync_enabled && !by_name(&w, "[Gmail]/All Mail").sync_enabled, "Trash and All Mail start unticked");
    // untick Sent: saved in the index at once
    let sent = by_name(&w, "Sent").id;
    w.click(&format!("md:folder:{sent}"));
    assert!(!by_name(&w, "Sent").sync_enabled);
    assert!(!w.app.mail.reader_for_tests().unwrap().folders(None).unwrap().iter().find(|f| f.id == sent).unwrap().sync_enabled, "the index has it");
    w.click(&format!("md:folder:{sent}"));
    assert!(by_name(&w, "Sent").sync_enabled);

    // NOTIF-098: the Notify box of each folder; the Inbox is ticked while the list is empty
    let notify_list = |w: &W| match &w.app.modal {
        Some(modal_) if modal_.as_mail_accounts().is_some() => {
            let d = modal_.as_mail_accounts().unwrap();
            d.accounts[0].notify_folders.clone()
        }
        _ => panic!("no dialog"),
    };
    let inbox = by_name(&w, "INBOX").id;
    assert!(notify_list(&w).is_empty() && w.has(&format!("md:notify:{inbox}")), "the default is the Inbox, shown ticked");
    w.click(&format!("md:notify:{sent}"));
    assert_eq!(notify_list(&w), ["INBOX", "Sent"]);
    w.click(&format!("md:notify:{inbox}"));
    assert_eq!(notify_list(&w), ["Sent"]);
    w.click(&format!("md:notify:{sent}"));
    assert_eq!(notify_list(&w), [""], "no folder at all");
    w.click(&format!("md:notify:{inbox}"));
    assert!(notify_list(&w).is_empty(), "the Inbox alone is the default again");

    w.click("md:done");
    assert!(w.app.modal.is_none());
    assert_eq!(w.app.cfg.mail_accounts.len(), 1);
    let a = &w.app.cfg.mail_accounts[0];
    assert_eq!((a.name.as_str(), a.host.as_str(), a.user.as_str(), a.port), ("Work mail", "localhost", "ada", w.server.port));
    let id3 = id.clone();
    w.until("the keyring has the password", move |_| secrets::mail_secret(&id3, MailSecret::Password).is_some());
    assert_eq!(secrets::mail_secret(&id, MailSecret::Password).as_ref().map(|s| s.expose()), Some(PASSWORD));
    let json = serde_json::to_string(&w.app.cfg).unwrap();
    assert!(!json.contains(PASSWORD), "the password is never in the settings file");
    // the new account is synced right away
    let id4 = id.clone();
    w.until("the first sync ends", move |a| a.mail.syncs.get(&id4).is_some_and(|r| r.finished.is_some()));
    assert!(w.app.mail.syncs[&id].errors.is_empty(), "{:?}", w.app.mail.syncs[&id].errors);
    secrets::clear_mail_secret(&id, MailSecret::Password);
}

// spec: MAIL-041
#[test]
fn without_a_keyring_the_password_stays_in_memory_and_the_dialog_says_so() {
    let mut w = W::new("nokeyring", false);
    let mut acct = w.account.clone();
    acct.id = secrets::NO_KEYRING_ACCOUNT.into();
    w.app.modal = Some(Modal::mail_accounts(crate::mail::dialog::MailDialog::new(vec![acct.clone()], 0, false)));
    w.settle();
    assert!(w.shows("No system keyring was found"), "the dialog says there is no keyring");
    assert!(w.app.input_is_secret(), "the key recording writes nothing while the dialog is open");
    w.typ("md:password", PASSWORD);
    w.click("md:done");
    let id = acct.id.clone();
    w.until("the password is in memory", move |a| a.mail.session_pw.contains_key(&id));
    w.until("the person is told", |a| a.toasts.iter().any(|(t, _)| t.contains("No keyring")));
    assert_eq!(secrets::mail_secret(&acct.id, MailSecret::Password), None, "nothing in the keyring");
    assert!(!serde_json::to_string(&w.app.cfg).unwrap().contains(PASSWORD), "nothing in the settings file");
    // it works for this session
    let id = acct.id.clone();
    w.until("the sync ends", move |a| a.mail.syncs.get(&id).is_some_and(|r| r.finished.is_some()));
    assert!(w.app.mail.syncs[&acct.id].errors.is_empty(), "{:?}", w.app.mail.syncs[&acct.id].errors);
}

// spec: NAV-048
#[test]
fn nav_048_the_mail_accounts_dialog_sets_its_sections_apart() {
    let mut w = W::new("sections", true);
    w.size = Vec2::new(1500.0, 1400.0);
    w.app.open_mail_settings();
    w.settle();
    let gap = |w: &W, above: &str, below: &str| w.rect(below).top() - w.rect(above).bottom();
    let want = crate::theme::SECTION_GAP - 0.6;
    let (smtp, keys) = (gap(&w, "md:password", "md:smtp-header"), gap(&w, "md:test", "md:keys-header"));
    assert!(smtp >= want, "the Sending part is {smtp} below the account form, the section gap is {}", crate::theme::SECTION_GAP);
    assert!(keys >= want, "Signing and encrypting is {keys} below the test button, the section gap is {}", crate::theme::SECTION_GAP);
    let settings = w.rect("md:minutes").top() - w.rect("md:remove").bottom();
    assert!(settings >= want, "the settings under the account are {settings} below its list, the section gap is {}", crate::theme::SECTION_GAP);
    let encryption = w.rect("md:enc-header").top() - w.rect("md:undo-secs").bottom();
    assert!(encryption >= want, "Encryption is {encryption} below the last setting, the section gap is {}", crate::theme::SECTION_GAP);
}

// spec: MAIL-043
#[test]
fn removing_an_account_clears_its_password_and_keeps_its_mail() {
    let mut w = W::new("remove", true);
    // the password goes after a save that holds the list without the account in the settings file (CFG-096, #1547): this window keeps a settings file of its own
    let _settings = crate::config::testing::TestConfig::new("mail-remove");
    w.app.config_kept = true;
    w.sync_and_wait();
    let root = w.app.mail.root.clone();
    let emls = |root: &Path| -> usize {
        fn count(d: &Path) -> usize {
            std::fs::read_dir(d).map(|rd| rd.flatten().map(|e| if e.path().is_dir() { count(&e.path()) } else { (e.path().extension().is_some_and(|x| x == "eml")) as usize }).sum()).unwrap_or(0)
        }
        count(root)
    };
    let before = emls(&root);
    assert!(before >= 4, "{before} mails were copied");
    w.app.open_mail_settings();
    w.settle();
    w.click("md:remove");
    w.click("md:done");
    assert!(w.app.cfg.mail_accounts.is_empty());
    let id = w.account.id.clone();
    // (a background job, after the save)
    w.until("the secret is cleared", move |_| secrets::mail_secret(&id, MailSecret::Password).is_none());
    assert_eq!(emls(&root), before, "the local copy stays");
    assert!(w.app.toasts.iter().any(|(t, _)| t.contains("stays in")), "{:?}", w.app.toasts);
}

// spec: MAIL-050, MAIL-051, MAIL-052, MAIL-053, MAIL-054, MAIL-058, MAIL-100
#[test]
fn sync_fills_the_folders_the_list_and_the_reading_pane_and_attachments_are_saved_to_the_vault() {
    let mut w = W::new("read", true);
    w.sync_and_wait();
    assert!(w.app.mail.syncs[&w.account.id].errors.is_empty());
    // the folder tree shows the account and the unread count of the Inbox
    w.frame(vec![]);
    assert!(w.shows("INBOX  (3)"), "{:?}", w.texts.iter().map(|t| &t.0).collect::<Vec<_>>());
    assert!(w.shows("Test mail"));
    // the Inbox is open by itself; newest first
    assert_eq!(w.subjects(), vec!["Report attached", "Lunch plans", "Invoice 2026"]);
    // open a message: headers, plain text
    w.open_mail("Invoice 2026");
    w.frame(vec![]);
    assert!(w.shows("Please pay the invoice for the lecture hall."));
    assert!(w.shows("Bob <bob@x.de>") && w.shows("Invoice 2026"));
    // a message with an attachment: listed, saved into the vault on request
    w.open_mail("Report attached");
    w.frame(vec![]);
    assert!(w.shows("report.pdf") && w.shows("1 attachment"));
    let before = w.vault_files();
    w.click("mail:att-save:0");
    w.frame(vec![]);
    let saved: Vec<String> = w.vault_files().into_iter().filter(|f| !before.contains(f)).collect();
    assert_eq!(saved.len(), 1, "{saved:?}");
    assert!(saved[0].ends_with("report.pdf"), "{saved:?}");
    assert_eq!(std::fs::read(w.dir.join(&saved[0])).unwrap(), b"Hello PDF");
    // the sync only used read-only commands
    let verbs = w.server.state().verbs();
    assert!(verbs.iter().all(|v| !v.starts_with("SELECT") && !v.starts_with("STORE") && !v.starts_with("EXPUNGE") && !v.starts_with("COPY")), "{verbs:?}");
}

/// A mail with one attachment of `data` called `name`, written with the content type `mime`.
fn with_sound(subject: &str, name: &str, mime: &str, data: &[u8]) -> Vec<u8> {
    let b64 = crate::encoding::base64_encode(data);
    format!("From: Carol <carol@x.de>\r\nTo: ada@example.com\r\nSubject: {subject}\r\nDate: 12 Nov 2026 09:00:00 +0100\r\nMessage-ID: <{}@fake>\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"b1\"\r\n\r\n--b1\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nListen to this.\r\n--b1\r\nContent-Type: {mime}; name=\"{name}\"\r\nContent-Disposition: attachment; filename=\"{name}\"\r\nContent-Transfer-Encoding: base64\r\n\r\n{b64}\r\n--b1--\r\n", subject.replace(' ', "-")).into_bytes()
}

/// The first bytes of a sound of the test files (a mail of the pretend server may be 20,000 bytes).
fn sound_bytes(ext: &str) -> Vec<u8> {
    let mut v = std::fs::read(crate::media::testdata::fixture(&format!("tone.{ext}"))).unwrap();
    v.truncate(6000);
    v
}

// spec: MAIL-240, SEC-028
#[test]
fn mail_240_the_reading_pane_offers_the_player_for_every_audio_type_and_nothing_plays_by_itself() {
    let mut w = W::new("audio", true);
    let mut cases: Vec<(String, String, String, Vec<u8>, bool)> =
        crate::media::AUDIO_EXTS.iter().map(|ext| (format!("Sound {ext}"), format!("voice.{ext}"), crate::media::audio_mime_for_ext(ext).unwrap().to_string(), sound_bytes(ext), true)).collect();
    // a .wav the sender called application/octet-stream, a sound with no extension in its name, one that is no sound
    cases.push(("Octet wav".into(), "memo.WAV".into(), "application/octet-stream".into(), sound_bytes("wav"), true));
    cases.push(("Nameless sound".into(), "voice".into(), "audio/x-wav".into(), sound_bytes("wav"), true));
    cases.push(("Unknown sound".into(), "voice".into(), "audio/x-unknown".into(), vec![1, 2, 3], false));
    cases.push(("Plain text".into(), "notes.txt".into(), "text/plain".into(), b"hello".to_vec(), false));
    // SEC-028: what is called a sound but starts like a playlist gets no player
    cases.push(("Playlist".into(), "voice.mp3".into(), "audio/mpeg".into(), b"#EXTM3U\n#EXT-X-VERSION:3\n".to_vec(), false));
    {
        let mut s = w.server.state();
        for (subject, name, mime, data, _) in &cases {
            s.add_message("INBOX", with_sound(subject, name, mime, data), NOW - 86_400);
        }
    }
    w.app.media.use_silent_output();
    w.sync_and_wait();
    let mut last: Option<PathBuf> = None;
    for (subject, name, _, data, player) in &cases {
        w.open_mail(subject);
        w.frame(vec![]);
        w.frame(vec![]);
        assert!(w.shows(name) && w.shows("Open") && w.has("mail:att-open:0") && w.has("mail:att-save:0"), "{subject}: the row of the attachment stays");
        assert_eq!(w.has("mail:att-player:0"), *player, "{subject}: the player");
        // the earlier message's copy is gone
        if let Some(old) = last.take() {
            assert!(!old.exists(), "the temp copy of the message before is removed: {old:?}");
        }
        if *player {
            let file = w.app.mail.att_audio.as_ref().and_then(|a| a.files[0].clone()).unwrap_or_else(|| panic!("{subject}: no temp copy"));
            assert_eq!(std::fs::read(&file).unwrap(), *data, "{subject}: the copy is the attachment");
            assert!(crate::media::is_audio(&file), "{subject}: the player knows it by its extension: {file:?}");
            last = Some(file);
        } else {
            assert!(w.app.mail.att_audio.as_ref().is_none_or(|a| a.files.iter().all(Option::is_none)), "{subject}: nothing is copied");
        }
        assert!(w.app.media.current().is_none(), "{subject}: nothing plays by itself");
    }
    // the message with the PDF of the seed has no player either
    w.open_mail("Report attached");
    w.frame(vec![]);
    assert!(w.shows("report.pdf") && !w.has("mail:att-player:0"));
}

/// What the reading pane of a mail from a real server shows for its first attachment (MAIL-242).
pub(super) struct EnvReading {
    /// the attachment as the sync stored it
    pub mime: String,
    pub data: Vec<u8>,
    /// the reading pane offers the player, and nothing plays by itself
    pub player: bool,
    pub playing: bool,
    /// the private temp copy the player reads
    pub copy: Option<Vec<u8>>,
}

/// The app's mail view on an account of the container environment (`factory` connects to it): sync, open the mail
/// `subject` and look at its reading pane (MAIL-242).
pub(super) fn reading_pane_of_env_mail(factory: ConnectorFactory, account: MailAccount, password: &str, subject: &str) -> EnvReading {
    let mut w = W::new("env-audio", false);
    w.app.cfg.mail_accounts = vec![account.clone()];
    assert!(secrets::set_mail_secret(&account.id, MailSecret::Password, password));
    w.account = account;
    w.app.mail.factory = factory;
    w.app.mail.opts = SyncOptions::default();
    w.app.media.use_silent_output();
    w.sync_and_wait();
    assert!(w.app.mail.syncs[&w.account.id].errors.is_empty(), "{:?}", w.app.mail.syncs[&w.account.id].errors);
    w.open_mail(subject);
    w.frame(vec![]);
    w.frame(vec![]);
    let Some(Body::Ready(l)) = w.app.mail.open.as_ref().map(|o| &o.body) else { panic!("the mail is not read") };
    let att = l.mail.attachments[0].clone();
    EnvReading {
        mime: att.mime,
        data: att.data.to_vec(),
        player: w.has("mail:att-player:0"),
        playing: w.app.media.current().is_some(),
        copy: w.app.mail.att_audio.as_ref().and_then(|a| a.files[0].clone()).map(|f| std::fs::read(f).unwrap()),
    }
}

// spec: MAIL-240
#[test]
fn mail_240_the_player_plays_from_the_temp_copy_when_asked_and_leaving_the_message_stops_it_and_removes_the_copy() {
    let mut w = W::new("audio-play", true);
    w.server.state().add_message("INBOX", with_sound("Voice memo", "memo.wav", "audio/wav", &sound_bytes("wav")), NOW - 86_400);
    w.app.media.use_silent_output();
    w.sync_and_wait();
    w.open_mail("Voice memo");
    w.frame(vec![]);
    w.frame(vec![]);
    let file = w.app.mail.att_audio.as_ref().and_then(|a| a.files[0].clone()).expect("the temp copy");
    assert!(w.app.media.current().is_none());
    // the round button of the card starts it
    // a click on a file the disk was not asked about yet is dropped (the card is still "busy"), so the
    // look-up of the copy finishes first, however long a loaded machine takes for it (MEDIA-024)
    let ctx = w.ctx.clone();
    crate::media::look::Looks::of(&ctx).settle_with(|| w.frame(vec![]));
    let card = w.rect("mail:att-player:0");
    let art = crate::media::widget::geometry(&file, card.width()).art.center();
    w.click_at(card.min + art.to_vec2(), Modifiers::NONE);
    w.until("the sound is loaded", |a| a.media.current().is_some());
    assert_eq!(w.app.media.current(), Some(file.clone()));
    // another message: the sound stops and the copy is removed
    w.open_mail("Invoice 2026");
    w.frame(vec![]);
    assert!(w.app.media.current().is_none(), "the sound stopped");
    assert!(!file.exists(), "the copy is removed");
    assert!(w.app.mail.att_audio.is_none());
}

// spec: SEC-034
#[test]
fn sec_034_an_attachment_of_another_type_asks_first_with_no_as_the_default_and_a_program_never_opens() {
    let fake = crate::opener::FakeXdgOpen::install();
    let mut w = W::new("att-ask", true);
    {
        let mut s = w.server.state();
        s.add_message("INBOX", with_sound("Archive", "bundle.zip", "application/zip", b"PK\x03\x04 zip"), NOW - 86_400);
        s.add_message("INBOX", with_sound("Program", "setup.exe", "application/octet-stream", b"MZ\x90\x00"), NOW - 86_400);
        s.add_message("INBOX", with_sound("Document", "paper.pdf", "application/pdf", b"%PDF-1.4"), NOW - 86_400);
    }
    w.sync_and_wait();
    // a document opens at once
    w.open_mail("Document");
    w.frame(vec![]);
    w.click("mail:att-open:0");
    w.frame(vec![]);
    assert!(!w.has("mail:open-ask-confirm"));
    assert_eq!(fake.calls(1).len(), 1);
    // an archive asks; Cancel and Esc open nothing
    w.open_mail("Archive");
    w.frame(vec![]);
    w.click("mail:att-open:0");
    w.frame(vec![]);
    assert!(w.has("mail:open-ask-confirm") && w.has("mail:open-ask-cancel") && w.shows("Open this attachment?"));
    assert_eq!(fake.recorded().len(), 1, "nothing opened yet");
    w.click("mail:open-ask-cancel");
    w.frame(vec![]);
    assert!(!w.has("mail:open-ask-confirm") && fake.recorded().len() == 1);
    w.click("mail:att-open:0");
    w.frame(vec![]);
    w.press(Key::Escape, Modifiers::NONE);
    assert!(!w.has("mail:open-ask-confirm") && fake.recorded().len() == 1, "Esc is No");
    // "Open anyway" opens the copy
    w.click("mail:att-open:0");
    w.frame(vec![]);
    w.click("mail:open-ask-confirm");
    w.frame(vec![]);
    assert_eq!(fake.calls(2).len(), 2);
    // a program is refused without a question
    w.open_mail("Program");
    w.frame(vec![]);
    w.click("mail:att-open:0");
    w.frame(vec![]);
    assert!(!w.has("mail:open-ask-confirm") && fake.recorded().len() == 2, "a program never opens");
    for c in fake.recorded() {
        let _ = std::fs::remove_dir_all(PathBuf::from(&c[0]).parent().unwrap());
    }
}

// spec: MAIL-053
#[test]
fn html_mail_is_shown_as_plain_text_and_never_loads_anything() {
    let mut w = W::new("html", true);
    {
        let mut s = w.server.state();
        let html = "From: Eve <eve@x.de>\r\nTo: ada@example.com\r\nSubject: Offer\r\nDate: 14 Nov 2026 08:00:00 +0100\r\nMessage-ID: <html@fake>\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<p>Hello <b>there</b></p><img src=\"http://tracker.example/x.png\"><script>alert(1)</script>\r\n";
        s.add_message("INBOX", html.as_bytes().to_vec(), NOW);
    }
    w.sync_and_wait();
    w.open_mail("Offer");
    w.frame(vec![]);
    assert!(w.shows("Hello"));
    let shown = match &w.app.mail.open.as_ref().unwrap().body {
        Body::Ready(l) => l.shown.clone(),
        _ => unreachable!(),
    };
    assert!(!shown.contains('<') && !shown.contains("tracker") && !shown.contains("alert"), "{shown:?}");
    // …and nothing but the mail server was contacted (the pretend server saw only IMAP commands)
    assert!(w.server.state().verbs().iter().all(|v| !v.contains("http")));
}

// spec: MAIL-053
#[test]
fn a_very_long_text_is_cut_with_a_note() {
    let long = "x".repeat(crate::mail::ui::TEXT_CAP + 10);
    let (shown, cut) = crate::mail::ui::cut_text(&long);
    assert!(cut && shown.chars().count() == crate::mail::ui::TEXT_CAP);
    let (short, cut) = crate::mail::ui::cut_text("ä short");
    assert!(!cut && short == "ä short");
    // never in the middle of a character
    let umlauts = "ä".repeat(crate::mail::ui::TEXT_CAP + 5);
    let (shown, cut) = crate::mail::ui::cut_text(&umlauts);
    assert!(cut && shown.chars().count() == crate::mail::ui::TEXT_CAP);
}

// spec: MAIL-056, MAIL-055
#[test]
fn opening_trash_lists_it_on_demand_and_a_message_is_loaded_with_its_button() {
    let mut w = W::new("trash", true);
    w.sync_and_wait();
    let trash = w.folder_id("Trash");
    assert!(w.subjects().len() == 3, "the Inbox is open and Trash was not synced");
    assert_eq!(w.app.mail.counts.get(&trash), None, "Trash has no mail yet");
    let listed_before = w.server.state().verbs().iter().filter(|v| v.starts_with("EXAMINE \"Trash\"")).count();
    assert_eq!(listed_before, 0, "the sync did not look into Trash");
    w.open_folder("Trash");
    assert!(matches!(w.app.mail.paging.listings.get(&trash), Some(ListingState::Loading) | Some(ListingState::Done(_))), "opening Trash starts the listing");
    w.until("the listing arrives", move |a| matches!(a.mail.paging.listings.get(&trash), Some(ListingState::Done(_))) && a.mail.total == 2);
    assert_eq!(w.subjects(), vec!["Spam offer", "Old newsletter"]);
    w.frame(vec![]);
    assert!(w.shows("not downloaded"), "rows say so");
    // opening a row shows the button, not the text
    w.open_row(0);
    assert!(matches!(w.app.mail.open.as_ref().map(|o| &o.body), Some(Body::NeedsDownload)));
    w.frame(vec![]);
    assert!(!w.shows("Buy now"));
    w.click("mail:load");
    w.until("the message arrives", |a| matches!(a.mail.open.as_ref().map(|o| &o.body), Some(Body::Ready(_))));
    w.frame(vec![]);
    assert!(w.shows("Buy now, a lot of text to be loaded."));
    // the listing is not asked for again by opening the folder a second time (once per run)
    let examines = |w: &W| w.server.state().verbs().iter().filter(|v| v.starts_with("EXAMINE \"Trash\"")).count();
    let n = examines(&w);
    w.open_folder("INBOX");
    w.open_folder("Trash");
    w.frame(vec![]);
    assert_eq!(examines(&w), n);
    // and still nothing that changes a mailbox
    assert!(w.server.state().verbs().iter().all(|v| !v.starts_with("SELECT") && !v.starts_with("STORE")));
}

/// Trash with one mail more, the last to arrive there (the highest UID) and the oldest by date; a listing takes `limit` headers.
fn paged_trash(tag: &str, limit: usize) -> (W, i64) {
    let mut w = W::new(tag, true);
    w.server.state().add_message("Trash", dated("Moved late", "Bob <bob@x.de>", "An old mail, deleted last.", 1), NOW - 13 * 86_400);
    w.sync_and_wait();
    w.app.mail.paging.limit = limit;
    let trash = w.folder_id("Trash");
    w.open_folder("Trash");
    w.until("the listing arrives", move |a| matches!(a.mail.paging.listings.get(&trash), Some(ListingState::Done(_))) && a.mail.total == limit);
    (w, trash)
}

// spec: MAIL-258, EXT-464
#[test]
fn mail_258_the_end_of_a_listed_folder_brings_the_next_headers_until_there_are_none() {
    let (mut w, trash) = paged_trash("older", 1);
    assert_eq!(w.subjects(), vec!["Moved late"]);
    w.until("the line says that there is more", |a| a.mail.rects.iter().any(|r| r.0 == "mail:older"));
    w.click("mail:older");
    w.until("the second page", move |a| a.mail.total == 2 && !a.mail.paging.older.get(&trash).is_some_and(|o| o.loading));
    assert_eq!(w.subjects(), vec!["Spam offer", "Moved late"], "each mail takes its place by date");
    // a key on the last row asks too
    w.app.mail.move_cursor(1);
    w.app.mail.move_cursor(1);
    w.until("the last page", move |a| a.mail.total == 3 && !a.mail.paging.older.get(&trash).is_some_and(|o| o.loading));
    assert_eq!(w.subjects(), vec!["Spam offer", "Old newsletter", "Moved late"]);
    w.frame(vec![]);
    assert!(!w.app.mail.rects.iter().any(|r| r.0 == "mail:older"), "nothing is left: no line");
}

// spec: MAIL-261
#[test]
fn mail_261_the_list_reaches_past_a_message_without_headers_and_says_that_it_could_not_be_read() {
    let mut w = W::new("unreadable", true);
    let uid = w.server.state().add_message("Trash", dated("Moved late", "Bob <bob@x.de>", "An old mail, deleted last.", 1), NOW - 13 * 86_400);
    w.sync_and_wait();
    w.server.state().silent_uids = vec![uid];
    w.app.mail.paging.limit = 1;
    let trash = w.folder_id("Trash");
    w.open_folder("Trash");
    w.until("the listing arrives", move |a| matches!(a.mail.paging.listings.get(&trash), Some(ListingState::Done(_))));
    for wanted in 1..=2 {
        w.until("the line says that there is more", |a| a.mail.rects.iter().any(|r| r.0 == "mail:older"));
        w.click("mail:older");
        w.until("the next page", move |a| a.mail.total == wanted && !a.mail.paging.older.get(&trash).is_some_and(|o| o.loading));
    }
    w.frame(vec![]);
    assert_eq!(w.subjects(), vec!["Spam offer", "Old newsletter"]);
    assert!(!w.app.mail.rects.iter().any(|r| r.0 == "mail:older"), "nothing is left to ask for: the line ends");
    assert!(w.app.mail.rects.iter().any(|r| r.0 == "mail:unread"), "the list says that one could not be read");
}

// spec: MAIL-259
#[test]
fn mail_259_an_open_menu_stays_on_its_mail_when_a_page_comes_in_above_it() {
    let (mut w, trash) = paged_trash("oldermenu", 1);
    w.until("the row is on screen", |a| a.mail.rects.iter().any(|r| r.0 == "mail:row:0"));
    w.app.mail.cursor = Some(0);
    w.app.mail.open_menu_by_key();
    let cfg = w.app.cfg.clone();
    w.app.mail.load_older(&cfg, trash);
    w.until("the second page", |a| a.mail.total == 2);
    let target = w.app.mail.kbd.menu.as_ref().map(|m| m.target);
    assert_eq!(target, Some(crate::mail::keys::MenuTarget::Message(1)), "the menu moved with its mail");
    assert_eq!(w.subjects()[1], "Moved late");
}

// spec: MAIL-260, MAIL-259, EXT-464
#[test]
fn mail_260_the_end_of_the_hits_of_a_search_brings_the_next_ones_until_there_are_none() {
    let mut w = W::new("morehits", true);
    w.sync_and_wait();
    let search = |w: &mut W| {
        // (every address of the seed ends in x.de)
        w.app.mail.query = "x".into();
        w.app.mail.search_now();
        w.until("the hits", |a| !a.mail.searching && a.mail.results.is_some());
        w.app.mail.results.as_ref().unwrap().iter().map(|m| m.id).collect::<Vec<_>>()
    };
    let all = search(&mut w);
    assert!(all.len() >= 3, "{all:?}");
    w.app.mail.clear_search();
    w.app.mail.paging.hits.page = 1;
    assert_eq!(search(&mut w), all[..1]);
    w.until("the line says that there is more", |a| a.mail.rects.iter().any(|r| r.0 == "mail:older"));
    w.app.mail.cursor = Some(0);
    w.click("mail:older");
    w.until("the second page", |a| !a.mail.searching && a.mail.list_len() == 2);
    assert_eq!(w.app.mail.cursor, Some(0), "the cursor stays on its mail");
    w.app.mail.cursor = Some(1);
    w.app.mail.open_menu_by_key();
    let cfg = w.app.cfg.clone();
    w.app.mail.load_tail(&cfg);
    w.until("the third page", |a| !a.mail.searching && a.mail.list_len() == 3);
    let target = w.app.mail.kbd.menu.as_ref().map(|m| m.target);
    assert_eq!(target, Some(crate::mail::keys::MenuTarget::Message(1)), "the menu stays with its mail");
    w.app.mail.kbd.menu = None;
    for n in 4..=all.len() {
        // a key on the last row asks too
        w.app.mail.cursor = Some(n - 2);
        w.app.mail.move_cursor(1);
        w.until("the next page", move |a| !a.mail.searching && a.mail.list_len() == n);
    }
    assert_eq!(w.app.mail.results.as_ref().unwrap().iter().map(|m| m.id).collect::<Vec<_>>(), all, "the rows shown stay, every hit is reached");
    w.frame(vec![]);
    assert!(!w.app.mail.rects.iter().any(|r| r.0 == "mail:older"), "nothing is left: no line");
}

// spec: MAIL-055
#[test]
fn a_message_over_the_size_limit_has_a_load_button() {
    let mut w = W::new("big", true);
    {
        let mut s = w.server.state();
        s.add_message("INBOX", dated("Huge scan", "Bob <bob@x.de>", &"line of a very long mail\r\n".repeat(2_000), 14), NOW);
    }
    w.sync_and_wait();
    let i = w.row_of("(too large to download)");
    assert_eq!(w.app.mail.row(i).unwrap().state, STATE_TOO_LARGE);
    w.open_row(i);
    w.frame(vec![]);
    assert!(matches!(w.app.mail.open.as_ref().map(|o| &o.body), Some(Body::TooLarge)));
    assert!(w.shows("over the limit"), "the reason is given");
    // the person asks for it: with a bigger limit it comes
    w.app.mail.opts.limits.max_message = 10_000_000;
    // (the factory above sets its own limit, so make it the bigger one too)
    w.app.mail.factory = Arc::new(|acct: &MailAccount, session: Option<crate::secret::Secret>| {
        let password = session.or_else(|| secrets::mail_secret(&acct.id, MailSecret::Password)).ok_or_else(|| NO_PASSWORD.to_string())?;
        let settings = ConnectSettings { host: acct.host.clone(), port: acct.port, security: acct.security, limits: Limits { io_timeout: Duration::from_secs(15), max_message: 10_000_000, ..Limits::default() } };
        Ok(Arc::new(TestConnector { settings, user: acct.user.clone(), password: password.expose().to_string(), offline: Arc::new(std::sync::atomic::AtomicBool::new(false)) }) as Arc<dyn Connector>)
    });
    w.click("mail:load");
    w.until("the message arrives", |a| matches!(a.mail.open.as_ref().map(|o| &o.body), Some(Body::Ready(_))));
    w.frame(vec![]);
    assert!(w.shows("line of a very long mail"));
    let id = w.app.mail.open.as_ref().unwrap().msg.id;
    assert_eq!(w.app.mail.open.as_ref().unwrap().msg.id, id);
    let i = w.row_of("Huge scan");
    assert_eq!(w.app.mail.row(i).unwrap().state, STATE_FULL, "the row was updated");
}

// spec: MAIL-057
#[test]
fn a_mail_deleted_on_the_server_is_dimmed_and_says_so() {
    let mut w = W::new("gone", true);
    w.sync_and_wait();
    {
        let mut s = w.server.state();
        let uid = s.folder_mut("INBOX").msgs.iter().find(|m| String::from_utf8_lossy(&m.raw).contains("Lunch plans")).unwrap().uid;
        s.delete_message("INBOX", uid);
    }
    w.sync_and_wait();
    w.until("the list shows it", |a| a.mail.total == 3);
    w.frame(vec![]);
    let dim = |w: &W, text: &str| w.texts.iter().find(|(t, _)| t == text).map(|(_, c)| c.a());
    assert!(dim(&w, "Lunch plans").is_some_and(|a| a < 200), "the deleted mail is drawn dimmed: {:?}", dim(&w, "Lunch plans"));
    assert!(dim(&w, "Invoice 2026").is_some_and(|a| a == 255), "the others are not");
    w.open_mail("Lunch plans");
    w.frame(vec![]);
    assert!(w.shows("deleted on the server"));
    assert!(w.shows("Pizza at noon"), "its text is still readable");
    assert!(w.app.mail.open.as_ref().unwrap().msg.gone_on_server);
}

/// Delete the mails with these subjects on the pretend server, and sync.
fn delete_on_server(w: &mut W, subjects: &[&str]) {
    {
        let mut s = w.server.state();
        for subject in subjects {
            let uid = s.folder_mut("INBOX").msgs.iter().find(|m| String::from_utf8_lossy(&m.raw).contains(subject)).unwrap().uid;
            s.delete_message("INBOX", uid);
        }
    }
    w.sync_and_wait();
    w.until("the list shows them", |a| a.mail.total == 3);
    w.frame(vec![]);
}

fn shift_d(w: &mut W) {
    w.press(Key::D, Modifiers::SHIFT);
}

// spec: MAIL-238, MAIL-061
#[test]
fn mail_238_delete_local_copy_asks_first_works_on_several_marked_mails_and_touches_neither_server_nor_vault() {
    let mut w = W::new("localdel", true);
    w.sync_and_wait();
    w.until("the Inbox is open", |a| a.mail.total == 3);
    // import one mail to the vault, then it is deleted on the server: the note must stay
    w.open_mail("Invoice 2026");
    w.click("mail:import");
    w.until("the dialog opens", |a| matches!(a.modal, Some(Modal::Import(_))));
    w.settle();
    w.click("import");
    w.settle();
    w.app.show_view(View::mail(), false);
    w.settle();
    let vault_before = w.vault_files();
    assert!(vault_before.iter().any(|f| f.ends_with("Invoice 2026.md")), "{vault_before:?}");
    let store = w.app.mail.ready_store().unwrap();
    let paths: Vec<_> = ["Invoice 2026", "Lunch plans"]
        .iter()
        .map(|s| {
            let i = w.row_of(s);
            store.abs_path(&w.app.mail.row(i).unwrap().path)
        })
        .collect();
    delete_on_server(&mut w, &["Invoice 2026", "Lunch plans"]);
    let server_before = w.server_uids("INBOX");

    // a mail that is still on the server: no dialog, a note, nothing deleted
    let other = w.subjects().into_iter().find(|s| s != "Invoice 2026" && s != "Lunch plans").unwrap();
    w.open_mail(&other);
    w.frame(vec![]);
    assert!(!w.has("mail:delete-local"), "no button on a mail that is on the server");
    shift_d(&mut w);
    assert!(w.app.mail.local_delete.is_none());
    assert!(w.app.toasts.iter().any(|(n, _)| n.contains("deleted on the server can be deleted")), "{:?}", w.app.toasts);
    assert_eq!(w.app.mail.total, 3);

    // the mail that is gone: the button, the dialog with the count, Esc / Enter / Cancel do nothing
    w.open_mail("Lunch plans");
    w.frame(vec![]);
    assert!(w.has("mail:delete-local"));
    w.click("mail:delete-local");
    w.frame(vec![]);
    assert!(w.app.mail.local_delete.is_some());
    assert!(w.shows("Delete the local copy of 1 message?"), "the dialog names the count");
    w.press(Key::Enter, Modifiers::NONE);
    assert!(w.app.mail.local_delete.is_some() && w.app.mail.total == 3, "Enter does not confirm");
    w.press(Key::Escape, Modifiers::NONE);
    assert!(w.app.mail.local_delete.is_none() && w.app.mail.total == 3);
    shift_d(&mut w);
    assert!(w.app.mail.local_delete.is_some(), "the key asks the same question");
    w.click("mail:local-delete-cancel");
    assert!(w.app.mail.local_delete.is_none() && w.app.mail.total == 3);
    assert!(paths.iter().all(|p| p.is_file()));

    // three marked mails, one of them still on the server: only the two gone ones are offered
    w.press(Key::Escape, Modifiers::NONE);
    w.app.mail.pane = Pane::List;
    let others = w.subjects();
    for subject in others.iter().map(|s| s.as_str()) {
        let i = w.row_of(subject);
        w.app.mail.cursor = Some(i);
        w.press(Key::X, Modifiers::NONE);
    }
    w.frame(vec![]);
    assert!(w.has("mail:marked-delete-local"), "the marked bar offers it");
    w.click("mail:marked-delete-local");
    w.frame(vec![]);
    assert!(w.app.toasts.iter().any(|(n, _)| n.contains("1 selected mail is still on the server")), "{:?}", w.app.toasts);
    assert!(w.shows("Delete the local copy of 2 messages?"), "several at once, the count is named");
    w.click("mail:local-delete-confirm");
    w.settle();
    assert!(w.app.mail.local_delete.is_none());
    assert_eq!(w.app.mail.total, 1, "both rows are gone from the list, the one on the server stays");
    assert!(w.app.mail.marked.is_empty());
    assert!(paths.iter().all(|p| !p.exists()), "the files are no longer in the folder of the mail");
    let trash = store.abs_path(".trash");
    let mut trashed = vec![];
    for e in walk_files(&trash) {
        trashed.push(e);
    }
    assert_eq!(trashed.iter().filter(|p| p.extension().is_some_and(|x| x == "eml")).count(), 2, "the files went to the local trash: {trashed:?}");
    assert_eq!(w.vault_files(), vault_before, "the imported note and its original stay");
    assert_eq!(w.server_uids("INBOX"), server_before, "the server was not asked to change anything");
    // a later sync does not bring them back
    w.sync_and_wait();
    w.settle();
    assert_eq!(w.app.mail.total, 1);
}

fn walk_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = vec![];
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                out.extend(walk_files(&p));
            } else {
                out.push(p);
            }
        }
    }
    out
}

// spec: MAIL-238, MAIL-072
#[test]
fn mail_238_the_row_menu_offers_delete_local_copy_only_for_a_mail_that_is_gone_from_the_server() {
    let mut w = W::new("localdelmenu", true);
    w.sync_and_wait();
    w.until("the Inbox is open", |a| a.mail.total == 3);
    delete_on_server(&mut w, &["Lunch plans"]);
    let right_click = |w: &mut W, subject: &str| {
        let i = w.row_of(subject);
        let p = w.rect(&format!("mail:row:{i}")).center();
        let b = |pressed| Event::PointerButton { pos: p, button: PointerButton::Secondary, pressed, modifiers: Modifiers::NONE };
        w.frame(vec![Event::PointerMoved(p)]);
        w.frame(vec![b(true)]);
        w.frame(vec![b(false)]);
        w.frame(vec![]);
    };
    right_click(&mut w, "Invoice 2026");
    assert!(w.has("mail:ctx-delete"), "the menu is open");
    assert!(!w.has("mail:ctx-delete-local"), "not for a mail on the server");
    w.press(Key::Escape, Modifiers::NONE);
    assert!(!w.has("mail:ctx-delete"));
    right_click(&mut w, "Lunch plans");
    assert!(w.has("mail:ctx-delete-local"));
    w.click("mail:ctx-delete-local");
    w.frame(vec![]);
    assert!(w.shows("Delete the local copy of 1 message?"));
    w.click("mail:local-delete-confirm");
    w.settle();
    assert_eq!(w.app.mail.total, 2);
    assert!(!w.subjects().contains(&"Lunch plans".to_string()));
}

// spec: MAIL-238
#[test]
fn mail_238_the_store_refuses_a_mail_on_the_server_a_wrong_count_and_a_mail_with_a_waiting_action() {
    let mut w = W::new("localdelstore", true);
    w.sync_and_wait();
    w.until("the Inbox is open", |a| a.mail.total == 3);
    let store = w.app.mail.ready_store().unwrap();
    let i = w.row_of("Lunch plans");
    let live = w.app.mail.row(i).unwrap().clone();
    // still on the server: left out with a note, nothing removed
    let out = ops::delete_local_copies(&store, std::slice::from_ref(&live), ops::Confirmed::after_dialog(1), "2026-11-23").unwrap();
    assert_eq!(out.removed, 0);
    assert!(out.notes[0].contains("still on the server"), "{:?}", out.notes);
    assert!(store.abs_path(&live.path).is_file());
    // a count that is not the one asked about
    assert!(ops::delete_local_copies(&store, std::slice::from_ref(&live), ops::Confirmed::after_dialog(2), "2026-11-23").is_err());
    // gone from the server but with a change waiting: left out too
    delete_on_server(&mut w, &["Lunch plans"]);
    let i = w.row_of("Lunch plans");
    let mut gone = w.app.mail.row(i).unwrap().clone();
    assert!(ops::local_deletable(&gone));
    store
        .commit(vec![crate::mail::db::Op::PendingAdd(Box::new(crate::mail::db::PendingRow {
            id: 0,
            account: gone.account.clone(),
            kind: "flags".into(),
            folder: gone.folder_id,
            uidvalidity: gone.uidvalidity,
            uid: gone.uid,
            target: None,
            flags_add: "\\Seen".into(),
            flags_remove: String::new(),
            prev_flags: String::new(),
            created: NOW,
            attempts: 0,
            last_error: None,
        }))])
        .unwrap();
    gone = store.reader().unwrap().message_by_id(gone.id).unwrap().unwrap();
    assert!(!ops::local_deletable(&gone));
    let out = ops::delete_local_copies(&store, std::slice::from_ref(&gone), ops::Confirmed::after_dialog(1), "2026-11-23").unwrap();
    assert_eq!(out.removed, 0);
    assert!(out.notes[0].contains("waiting"), "{:?}", out.notes);
    // a mail that is not in the index any more: a note
    let ghost = MessageSummary { id: 9_999_999, ..gone };
    let out = ops::delete_local_copies(&store, &[ghost], ops::Confirmed::after_dialog(1), "2026-11-23").unwrap();
    assert!(out.notes[0].contains("not in the local copy"));
}

// spec: MAIL-058
#[test]
fn a_sync_always_ends_with_a_report_even_after_an_error_and_can_be_cancelled() {
    // wrong password: the run ends, the view says what went wrong
    let mut w = W::new("badpw", true);
    secrets::set_mail_secret(&w.account.id, MailSecret::Password, "not the password");
    w.sync_and_wait();
    let run = &w.app.mail.syncs[&w.account.id];
    let s = run.finished.as_ref().unwrap();
    assert!(!s.errors.is_empty() && !run.running(), "{s:?}");
    w.frame(vec![]);
    assert!(w.shows("Sync problem"), "the problem is on screen");
    assert!(w.app.mail.status(&w.app.cfg).is_none(), "nothing runs any more");

    // a slow server: progress in the status bar, Cancel works
    secrets::set_mail_secret(&w.account.id, MailSecret::Password, PASSWORD);
    w.server.state().fetch_delay = Duration::from_millis(300);
    w.click("mail:sync");
    w.until("progress shows", |a| a.mail.status(&a.cfg).is_some());
    w.frame(vec![]);
    assert!(w.shows("Mail Test mail"), "the status bar names the account");
    assert!(w.has("mail:cancel"));
    // two syncs of one account never run at once
    let cfg = w.app.cfg.clone();
    w.app.mail.start_sync(&cfg, &w.account.id);
    w.click("mail:cancel");
    let id = w.account.id.clone();
    w.until("the run ends", move |a| a.mail.syncs.get(&id).is_some_and(|r| r.finished.is_some()));
    assert!(w.app.mail.syncs[&w.account.id].finished.as_ref().unwrap().cancelled);
    assert!(w.server.state().max_open_connections <= 4);
}

// spec: MAIL-058
#[test]
fn the_sync_problem_line_is_drawn_whole_at_the_default_width_with_the_right_sidebar_open() {
    let mut w = W::new("badpw-wide", true);
    secrets::set_mail_secret(&w.account.id, MailSecret::Password, "not the password");
    w.sync_and_wait();
    w.size = Vec2::new(1360.0, 800.0);
    assert!(w.app.cfg.show_right, "the default layout has the right sidebar open");
    w.frame(vec![]);
    w.frame(vec![]);
    let (_, r) = w.text_rects.iter().find(|(t, _)| t.starts_with("Sync problem")).unwrap_or_else(|| panic!("the line is drawn: {:?}", w.texts));
    assert!(r.width() > 100.0 && r.max.x <= w.size.x, "the line fits the window: {r:?}");
    assert!(r.min.x >= 0.0 && r.height() > 5.0, "{r:?}");
}

// spec: MAIL-058
#[test]
fn mail_is_fetched_by_itself_on_the_timer_and_never_twice_at_once() {
    let mut w = W::new("timer", true);
    w.app.cfg.mail_sync_minutes = 10;
    let id = w.account.id.clone();
    w.until("the automatic sync ran", move |a| a.mail.syncs.get(&id).is_some_and(|r| r.finished.is_some()));
    let n = w.server.state().connections;
    assert!(n >= 1);
    for _ in 0..30 {
        w.frame(vec![]);
    }
    assert_eq!(w.server.state().connections, n, "the next one is ten minutes away");
    // switched off: nothing starts by itself
    let w2 = W::new("timer-off", true);
    let mut w2 = w2;
    for _ in 0..30 {
        w2.frame(vec![]);
    }
    assert_eq!(w2.server.state().connections, 0);
}

// spec: MAIL-233, MAIL-231
#[test]
fn a_flag_that_another_client_removes_shows_in_the_open_folder_within_seconds_and_leaving_the_view_ends_the_watching() {
    let mut w = W::new("watch", true);
    w.sync_and_wait();
    w.until("the Inbox is open", |a| a.mail.total == 3);
    w.app.mail.watch.enabled = true;
    // the Inbox is the open folder and the Inbox of the account: one connection, idling
    let st = w.server.state.clone();
    w.until("the folder is watched with IDLE", move |_| st.lock().unwrap().verbs().iter().any(|v| v == "IDLE"));
    assert_eq!(w.app.mail.watch.watching().len(), 1);
    // the person flags the newest mail here (the action is sent at once) ...
    let flagged = |a: &ShaleApp| a.mail.row(0).is_some_and(|m| m.flags.contains("\\Flagged"));
    w.until("the list is on screen", |a| a.mail.row(0).is_some());
    let msg = w.app.mail.row(0).unwrap().clone();
    let cfg = w.app.cfg.clone();
    w.app.mail.toggle_flag_on(&cfg, vec![msg.clone()]);
    w.settle_ops();
    w.until("the flag shows", flagged);
    assert!(w.server.state().messages("INBOX").iter().any(|(uid, f, _)| *uid == msg.uid && f.iter().any(|x| x == "\\Flagged")), "the server has it");
    // The watching connection saw that change too, checked the folder and idles again: a change made
    // between that check and the next IDLE is not announced (the server tells what changed during
    // an IDLE), so the test waits for the second IDLE (slow computers, Windows, hit that window).
    let st = w.server.state.clone();
    w.until("the folder is idled on again", move |_| st.lock().unwrap().verbs().iter().filter(|v| *v == "IDLE").count() >= 2);
    // ... and another program takes it off again: no sync, no key, only waiting
    let t0 = Instant::now();
    w.server.state().set_flags("INBOX", msg.uid, &[]);
    w.until("the flag is gone from the list", move |a| a.mail.row(0).is_some_and(|m| !m.flags.contains("\\Flagged")));
    assert!(t0.elapsed() < Duration::from_secs(10), "{:?}", t0.elapsed());
    assert!(!w.app.mail.any_sync_running(), "no full sync was needed");
    // another program flags another mail and reads it (once the watching idles again, as above)
    let st = w.server.state.clone();
    w.until("the folder is idled on a third time", move |_| st.lock().unwrap().verbs().iter().filter(|v| *v == "IDLE").count() >= 3);
    let other = w.app.mail.row(1).unwrap().uid;
    w.server.state().set_flags("INBOX", other, &["\\Seen", "\\Flagged"]);
    w.until("the second change shows", |a| a.mail.row(1).is_some_and(|m| m.flags.contains("\\Flagged") && m.flags.contains("\\Seen")));
    // leaving the mail view ends the connection
    w.app.show_view(View::Tasks, false);
    let st = w.server.state.clone();
    w.until("the connection ends", move |_| st.lock().unwrap().open_connections == 0);
    assert!(w.app.mail.watch.watching().is_empty());
}

// spec: MAIL-059
#[test]
fn an_account_without_a_password_asks_for_it_and_syncs_with_it() {
    let mut w = W::new("askpw", true);
    secrets::clear_mail_secret(&w.account.id, MailSecret::Password);
    w.sync_and_wait();
    w.until("the question appears", |a| a.mail.prompt.is_some());
    w.frame(vec![]);
    assert!(w.shows("Password for Test mail"));
    w.typ("mail:password", PASSWORD);
    w.click("mail:password-ok");
    assert!(w.app.mail.prompt.is_none());
    assert_eq!(w.app.mail.session_pw.get(&w.account.id).map(|s| s.expose()), Some(PASSWORD));
    let id = w.account.id.clone();
    w.until("the sync after it ends well", move |a| a.mail.syncs.get(&id).is_some_and(|r| r.finished.is_some() && r.errors.is_empty()));
    assert!(w.app.mail.total >= 3);
    assert_eq!(secrets::mail_secret(&w.account.id, MailSecret::Password), None, "it was not put into the keyring");
}

// spec: MAIL-060, MAIL-061, MAIL-066
#[test]
fn search_waits_for_a_pause_runs_in_a_job_and_the_keys_work_without_the_mouse() {
    let mut w = W::new("search", true);
    w.sync_and_wait();
    w.until("the Inbox is open", |a| a.mail.total == 3);
    w.frame(vec![]);
    assert!(w.shows("(from: to: cc: subject: body: \"phrase\" x*)"), "the hint names every field, the phrase and a wildcard (#490)");
    // `/` goes into the search field and the slash is not typed
    w.press(Key::Slash, Modifiers::NONE);
    assert!(w.ctx.memory(|m| m.has_focus(egui::Id::unique("mail-search"))), "/ focuses the search field");
    assert_eq!(w.app.mail.query, "");
    w.type_text("invoice");
    assert!(w.app.mail.results.is_none(), "not searched on every key: it waits for a pause");
    w.until("the results arrive", |a| a.mail.results.is_some());
    // all folders: Inbox, Sent and the All Mail copy of the invoice (newest first)
    let hits: Vec<String> = w.app.mail.results.as_ref().unwrap().iter().map(|m| format!("{}:{}", m.folder, m.subject)).collect();
    assert_eq!(hits.len(), 1 + 1, "{hits:?}"); // All Mail is not synced and Trash is not either
    assert!(hits.iter().any(|h| h.starts_with("INBOX:")) && hits.iter().any(|h| h.starts_with("Sent:")), "{hits:?}");
    // the syntax of the index: field prefixes and phrases
    w.press(Key::Escape, Modifiers::NONE);
    w.click("mail:search");
    w.frame(vec![Event::Key { key: Key::A, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::COMMAND }]);
    w.type_text("from:dora \"projector later\"");
    w.until("the phrase search arrives", |a| a.mail.results.as_ref().is_some_and(|r| r.len() == 1));
    assert_eq!(w.app.mail.results.as_ref().unwrap()[0].subject, "Lunch plans");
    // a word is a word start and `*` / `?` are wildcards, as in the search over everything (NAV-023, #490)
    w.frame(vec![Event::Key { key: Key::A, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::COMMAND }]);
    w.type_text("invo");
    w.until("the word-start search arrives", |a| a.mail.results.as_ref().is_some_and(|r| r.len() == 2));
    w.frame(vec![Event::Key { key: Key::A, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::COMMAND }]);
    w.type_text("from:do proj?ctor");
    w.until("the wildcard search arrives", |a| a.mail.results.as_ref().is_some_and(|r| r.len() == 1));
    assert_eq!(w.app.mail.results.as_ref().unwrap()[0].subject, "Lunch plans");
    // this folder only
    w.click("mail:scope-folder");
    w.until("the scoped search", |a| !a.mail.search_all && !a.mail.searching && a.mail.results.is_some());
    // ↓ goes into the results, Enter opens, Esc steps back out
    w.press(Key::ArrowDown, Modifiers::NONE);
    assert!(!w.ctx.memory(|m| m.focused().is_some()), "the field let go of the keyboard");
    assert_eq!(w.app.mail.cursor, Some(0));
    w.press(Key::Enter, Modifiers::NONE);
    w.until("the hit is read", |a| matches!(a.mail.open.as_ref().map(|o| &o.body), Some(Body::Ready(_))));
    assert_eq!(w.app.mail.open.as_ref().unwrap().msg.subject, "Lunch plans");
    w.press(Key::Escape, Modifiers::NONE);
    assert!(w.app.mail.open.is_none(), "Esc closes the message first");
    w.press(Key::Escape, Modifiers::NONE);
    assert!(w.app.mail.results.is_none() && w.app.mail.query.is_empty(), "then it clears the search");
    // j / k / Enter / Space in the list, Ctrl+J / Ctrl+K between folders
    w.press(Key::J, Modifiers::NONE);
    assert_eq!(w.app.mail.cursor, Some(0));
    w.press(Key::J, Modifiers::NONE);
    w.press(Key::J, Modifiers::NONE);
    assert_eq!(w.app.mail.cursor, Some(2));
    w.press(Key::J, Modifiers::NONE);
    assert_eq!(w.app.mail.cursor, Some(2), "the end of the list stops it");
    w.press(Key::K, Modifiers::NONE);
    assert_eq!(w.app.mail.cursor, Some(1));
    w.press(Key::ArrowUp, Modifiers::NONE);
    assert_eq!(w.app.mail.cursor, Some(0));
    w.press(Key::X, Modifiers::NONE);
    assert_eq!(w.app.mail.marked.len(), 1, "Space marks");
    w.press(Key::X, Modifiers::NONE);
    assert!(w.app.mail.marked.is_empty(), "and unmarks");
    let inbox = w.folder_id("INBOX");
    assert_eq!(w.app.mail.folder, Some(inbox));
    w.press(Key::J, Modifiers::COMMAND);
    assert_ne!(w.app.mail.folder, Some(inbox), "Ctrl+J: next folder");
    w.press(Key::K, Modifiers::COMMAND);
    assert_eq!(w.app.mail.folder, Some(inbox), "Ctrl+K: back");
    // while a text field has the keyboard, j and k are letters
    w.click("mail:search");
    let c = w.app.mail.cursor;
    w.type_text("j");
    w.frame(vec![Event::Key { key: Key::J, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
    assert_eq!(w.app.mail.cursor, c);
    assert_eq!(w.app.mail.query, "j");
}

// spec: MAIL-070, MAIL-071
#[test]
fn import_hands_the_stored_mail_to_the_import_dialog_and_writes_nothing_until_import_is_pressed() {
    let mut w = W::new("import", true);
    w.sync_and_wait();
    w.until("the Inbox is open", |a| a.mail.total == 3);
    let vault_before = w.vault_files();
    w.open_mail("Invoice 2026");
    let stored = {
        let store = w.app.mail.ready_store().unwrap();
        store.read_raw(&w.app.mail.open.as_ref().unwrap().msg).unwrap()
    };
    w.click("mail:import");
    w.until("the dialog opens", |a| matches!(a.modal, Some(Modal::Import(_))));
    w.settle();
    {
        let Some(Modal::Import(d)) = &w.app.modal else { unreachable!() };
        assert_eq!(d.items.len(), 1);
        let crate::import::Source::Email { mail, original } = &d.items[0].source else { panic!("not an e-mail item") };
        assert_eq!(original.1, stored, "the very bytes of the stored .eml");
        assert!(original.0.ends_with(".eml"));
        assert_eq!(mail.subject, "Invoice 2026");
        assert!(d.items[0].already.is_none());
    }
    assert_eq!(w.vault_files(), vault_before, "nothing is written before Import is pressed");
    // pressing Import makes the note, with the original kept next to it (like a dropped .eml)
    w.click("import");
    w.settle();
    let after = w.vault_files();
    assert!(after.iter().any(|f| f.ends_with("Invoice 2026.md")), "{after:?}");
    assert!(after.iter().any(|f| f.ends_with(".eml")), "{after:?}");
    // the same mail again is recognised as imported (IMP-005)
    // the import opened the new note; go back to the mail
    assert!(!w.app.tabbar.tabs[w.app.tabbar.active].view.is_mail(), "the new note is shown");
    w.app.show_view(View::mail(), false);
    w.settle();
    w.press(Key::I, Modifiers::NONE);
    w.until("the dialog opens again", |a| matches!(a.modal, Some(Modal::Import(_))));
    w.settle();
    {
        let Some(Modal::Import(d)) = &w.app.modal else { unreachable!() };
        assert!(d.items[0].already.is_some(), "a duplicate is marked");
    }
    w.click("cancel");
    w.settle();

    // several marked mails, one of them not downloaded: the others go, the dialog says why
    w.open_folder("Trash");
    let trash = w.folder_id("Trash");
    w.until("Trash is listed", move |a| matches!(a.mail.paging.listings.get(&trash), Some(ListingState::Done(_))) && a.mail.total == 2);
    w.open_folder("INBOX");
    w.frame(vec![]);
    w.press(Key::J, Modifiers::NONE);
    w.press(Key::X, Modifiers::NONE);
    w.press(Key::J, Modifiers::NONE);
    w.press(Key::X, Modifiers::NONE);
    assert_eq!(w.app.mail.marked.len(), 2);
    w.frame(vec![]);
    w.click("mail:import-marked");
    w.until("the dialog opens", |a| matches!(a.modal, Some(Modal::Import(_))));
    w.settle();
    {
        let Some(Modal::Import(d)) = &w.app.modal else { unreachable!() };
        assert_eq!(d.items.len(), 2);
        assert!(d.notes.is_empty(), "{:?}", d.notes);
    }
    w.click("cancel");
    w.settle();
    // a headers-only message in the selection is left out and said so
    w.app.mail.marked.clear();
    w.open_folder("Trash");
    w.until("Trash rows", |a| a.mail.total == 2);
    let n = w.app.mail.list_len();
    w.app.mail.ensure_rows(0..n);
    let hdr = w.app.mail.row(0).unwrap().clone();
    assert_eq!(hdr.state, STATE_HEADER);
    w.app.mail.marked.insert(hdr.id, hdr);
    w.press(Key::I, Modifiers::NONE);
    w.until("the dialog opens", |a| matches!(a.modal, Some(Modal::Import(_))));
    let Some(Modal::Import(d)) = &w.app.modal else { unreachable!() };
    assert!(d.items.is_empty() && d.notes.iter().any(|n| n.contains("not downloaded")), "{:?}", d.notes);
}

// spec: MAIL-052
#[test]
fn fifty_thousand_messages_lay_out_only_the_visible_rows_and_a_steady_frame_runs_no_query() {
    let root = test_dir::TestDir::new("mail-perf");
    {
        let store = crate::mail::store::MailStore::open(&root).unwrap();
        let folder = store.ensure_folder("perf", "Perf", "INBOX", Some("/"), None, true).unwrap();
        store.commit(vec![crate::mail::db::Op::FolderState { folder: folder.id, uidvalidity: Some(7), uidnext: Some(50_001), highestmodseq: None, last_sync: 1 }]).unwrap();
        let folder = crate::mail::db::FolderRow { uidvalidity: Some(7), ..folder };
        let start = Instant::now();
        for chunk in 0..10u32 {
            let ops: Vec<_> = (0..5000u32)
                .map(|i| {
                    let uid = chunk * 5000 + i + 1;
                    let headers = format!("From: Sender {} <s{}@x.de>\r\nSubject: Message number {uid}\r\n\r\n", uid % 97, uid % 97);
                    crate::mail::db::Op::message(store.header_only(
                        &folder,
                        7,
                        uid,
                        headers.as_bytes(),
                        crate::mail::store::ServerMeta { flags: if uid % 3 == 0 { "\\Seen" } else { "" }, internal_date: Some(1_700_000_000 + i64::from(uid) * 60), size: 1000 },
                    ))
                })
                .collect();
            store.commit(ops).unwrap();
        }
        eprintln!("seeded 50,000 rows in {:?}", start.elapsed());
    }
    let dir = test_dir::TestDir::new("mailui-perf");
    std::fs::write(dir.join("Welcome.md"), "# Welcome\n").unwrap();
    let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
    app.cfg.mail_sync_minutes = 0;
    app.cfg.mail_accounts = vec![MailAccount { id: "perf".into(), name: "Perf".into(), host: "localhost".into(), user: "u".into(), ..MailAccount::default() }];
    app.mail.root = root.to_path_buf();
    app.show_view(View::mail(), false);
    let server = FakeServer::start(MailSecurity::ImplicitTls);
    let mut w = W {
        app,
        ctx: egui::Context::default(),
        t: 0.0,
        server,
        dir,
        account: MailAccount { id: "perf".into(), ..MailAccount::default() },
        offline: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        texts: vec![],
        badges: vec![],
        text_rects: vec![],
        copied: None,
        fills: vec![],
        size: Vec2::new(1500.0, 900.0),
    };
    crate::theme::apply(&w.ctx);
    w.until("the store and the first page", |a| a.mail.total == 50_000);
    for _ in 0..3 {
        w.frame(vec![]);
    }
    assert!(w.shows("50000 messages"), "{:?}", w.texts.iter().map(|t| &t.0).take(30).collect::<Vec<_>>());
    // steady frames: no query at all, and only the rows on screen laid out. Work per frame is
    // counted (rows laid out), not timed: a wall-clock budget flakes when thousands of tests share
    // one process (#1081).
    let q = w.app.mail.queries;
    for _ in 0..40 {
        w.frame(vec![]);
        let rows = w.app.mail.visible.len();
        assert!(rows > 0, "the list draws rows");
        // 900 px of window at the row height, plus the rows egui lays out at the edges
        assert!(rows <= (900.0 / crate::mail::view::row_h()).ceil() as usize + 2, "a frame laid out {rows} of 50,000 rows");
    }
    assert_eq!(w.app.mail.queries, q, "a steady frame reads nothing from the index");
    // scrolling with the keys reads at most one page per page crossed
    for _ in 0..25 {
        w.press(Key::J, Modifiers::NONE);
    }
    assert_eq!(w.app.mail.cursor, Some(24));
    assert!(w.app.mail.queries - q <= 2, "{} queries for 25 steps", w.app.mail.queries - q);
    // a jump to the end of the list reads the last page only
    let q = w.app.mail.queries;
    w.app.mail.cursor = Some(49_990);
    w.app.mail.scroll_to_cursor = true;
    let start = Instant::now();
    for _ in 0..4 {
        w.frame(vec![]);
    }
    eprintln!("jump to the end: {:?}", start.elapsed());
    assert!(w.app.mail.visible.end > 49_900, "{:?}", w.app.mail.visible);
    assert!(w.app.mail.queries - q <= 3, "{}", w.app.mail.queries - q);
    let m = w.app.mail.cursor_message().unwrap();
    assert_eq!(m.subject, "Message number 10");
    // the newest first: row 0 is the highest date
    w.app.mail.cursor = Some(0);
    assert_eq!(w.app.mail.cursor_message().unwrap().subject, "Message number 50000");
}

// spec: MAIL-051
#[test]
fn folders_are_ordered_with_the_inbox_first_and_sub_folders_under_their_parent() {
    let mk = |name: &str, su: Option<&str>| crate::mail::db::FolderRow {
        id: 0,
        account: "a".into(),
        name: name.into(),
        delimiter: Some("/".into()),
        special_use: su.map(String::from),
        uidvalidity: None,
        uidnext: None,
        highestmodseq: None,
        sync_enabled: true,
        last_sync: None,
    };
    let mut v = crate::mail::ui::MailView::new(std::env::temp_dir().join("shale-mail-order-unused"));
    v.folders = vec![mk("Trash", Some("\\Trash")), mk("Work/Plans", None), mk("Work", None), mk("Sent", Some("\\Sent")), mk("INBOX", None), mk("Archive", None), mk("Spam", None)];
    let names: Vec<String> = v.account_folders("a").iter().map(|f| f.name.clone()).collect();
    assert_eq!(names, vec!["INBOX", "Sent", "Archive", "Work", "Work/Plans", "Spam", "Trash"]);
    assert_eq!(crate::mail::ui::folder_depth(&mk("Work/Plans/2026", None)), 2);
    assert_eq!(crate::mail::ui::folder_label(&mk("Work/Plans", None)), "Plans");
    assert_eq!(crate::mail::ui::folder_label(&mk("Gesendet &AOQ-", None)), "Gesendet ä");
    // a folder whose parent is not a folder shows its whole path; one with a parent shows its own name
    v.folders.push(mk("Projects/Hall B", None));
    let of = |v: &crate::mail::ui::MailView, n: &str| v.tree_entry(v.folders.iter().find(|f| f.name == n).unwrap());
    assert_eq!(of(&v, "Projects/Hall B"), (0, "Projects/Hall B".to_string()));
    assert_eq!(of(&v, "Work/Plans"), (1, "Plans".to_string()));
    assert_eq!(of(&v, "INBOX"), (0, "INBOX".to_string()));
}

// spec: MAIL-052
#[test]
fn dates_in_the_list_are_short() {
    let now = NOW;
    // times are local; stay away from midnight edges by using the same instant
    assert_eq!(crate::mail::ui::list_date(None, now), "");
    assert!(crate::mail::ui::list_date(Some(now), now).contains(':'), "today shows the time");
    assert!(crate::mail::ui::list_date(Some(now - 100 * 86_400), now).chars().any(|c| c.is_alphabetic()), "this year shows day and month");
    assert!(crate::mail::ui::list_date(Some(now - 800 * 86_400), now).starts_with("202"), "older shows the date");
}

// spec: MAIL-083, MAIL-084, MAIL-086, MAIL-120
#[test]
fn an_oauth2_account_signs_in_through_the_dialog_syncs_renews_its_token_and_asks_to_sign_in_again_when_revoked() {
    use crate::http_test_client::{http_get, try_http_get};
    use crate::mail::oauth_fake_tests::FakeOAuth;
    use std::sync::atomic::{AtomicBool, Ordering};
    if !crate::test_net::curl_usable() {
        return;
    }
    let provider = FakeOAuth::start();
    let mut w = W::new("oauth", false);
    {
        let mut s = w.server.state();
        s.valid_tokens = Some(provider.valid_access());
    }
    // the pretend browser: waits to be let go, then asks the provider and follows its redirect
    let go = Arc::new(AtomicBool::new(false));
    let opened = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let (go2, opened2) = (go.clone(), opened.clone());
    let _browser = crate::opener::install_test_browser(Box::new(move |url| {
        opened2.lock().unwrap().push(url.to_string());
        let (url, go) = (url.to_string(), go2.clone());
        std::thread::spawn(move || {
            while !go.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(10));
            }
            let (_, head, _) = http_get(&url);
            if let Some(loc) = head.lines().find_map(|l| l.strip_prefix("Location: ")) {
                // the sign-in of an old browser is over and its listener closed: nobody answers, and that is fine
                let _ = try_http_get(loc.trim());
            }
        });
    }));

    w.until("the empty view", |a| a.mail.rects.iter().any(|r| r.0 == "mail:add-account"));
    w.click("mail:add-account");
    w.settle();
    w.click("md:add");
    w.typ("md:name", "OAuth mail");
    w.typ("md:host", "localhost");
    w.typ("md:port", &w.server.port.to_string());
    w.typ("md:user", "ada");
    w.click("md:auth-oauth2");
    // the Google preset also fills the SMTP server; this test is about reading, and must never reach a real server
    if let Some(d) = w.app.modal.as_mut().and_then(Modal::as_mail_accounts_mut) {
        assert_eq!(d.accounts[0].smtp_host, "smtp.gmail.com", "the preset fills the SMTP server (MAIL-120)");
        assert!(d.accounts[0].server_stores_sent);
        d.accounts[0].smtp_host.clear();
    }
    w.click("md:provider:Custom");
    assert!(!w.has("md:password"), "an OAuth2 account has no password field");
    // nothing typed yet: the sign-in is refused with a clear message
    w.click("md:signin");
    let id = match &w.app.modal {
        Some(modal_) if modal_.as_mail_accounts().is_some() => {
            let d = modal_.as_mail_accounts().unwrap();
            d.accounts[0].id.clone()
        }
        _ => unreachable!(),
    };
    let id1 = id.clone();
    w.until("the first attempt fails", move |a| matches!(a.mail.signins.get(&id1), Some(crate::mail::ui::SignInState::Failed(_))));
    w.frame(vec![]);
    assert!(w.shows("client ID"), "the missing client ID is said in words");
    w.typ("md:oauth-auth-url", &format!("http://127.0.0.1:{}/authorize", provider.port));
    w.typ("md:oauth-token-url", &format!("http://127.0.0.1:{}/token", provider.port));
    w.typ("md:oauth-scope", "mail");
    w.typ("md:oauth-client-id", "shale-test");

    // sign in: waiting state with Cancel, then cancel it
    w.click("md:signin");
    w.frame(vec![]);
    assert!(w.shows("Waiting for the browser") && w.has("md:signin-cancel"));
    let o = opened.clone();
    w.until("the browser got the address", move |_| !o.lock().unwrap().is_empty());
    w.until("the address is offered", |a| a.mail.signins.values().any(|s| matches!(s, crate::mail::ui::SignInState::Waiting { url: Some(_), .. })));
    w.click("md:signin-cancel");
    let id2 = id.clone();
    w.until("the cancelled sign-in ends", move |a| matches!(a.mail.signins.get(&id2), Some(crate::mail::ui::SignInState::Failed(_))));
    w.frame(vec![]);
    assert!(w.shows("The sign-in was cancelled."));
    assert!(secrets::mail_secret(&id, MailSecret::RefreshToken).is_none(), "a cancelled sign-in keeps nothing");
    go.store(true, Ordering::SeqCst); // the old pretend browser answers late: nobody listens any more

    // sign in for real
    w.click("md:signin");
    let id3 = id.clone();
    w.until("the sign-in ends", move |a| matches!(a.mail.signins.get(&id3), Some(crate::mail::ui::SignInState::Done { .. })));
    w.frame(vec![]);
    assert!(w.shows("Signed in as ada@example.com"), "who signed in is shown");
    assert!(secrets::mail_secret(&id, MailSecret::RefreshToken).is_some(), "the refresh token is in the keyring");
    {
        let urls = opened.lock().unwrap();
        let last = urls.last().unwrap();
        assert!(last.starts_with(&format!("http://127.0.0.1:{}/authorize?", provider.port)) && last.contains("code_challenge_method=S256") && last.contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A"), "{last}");
    }

    // "Test connection" works with OAuth2 (OAUTHBEARER is preferred: the pretend server offers both)
    w.click("md:test");
    let id4 = id.clone();
    w.until("the test ends", move |a| matches!(a.mail.tests.get(&id4), Some(TestState::Ok(_)) | Some(TestState::Failed(_))));
    assert!(
        matches!(w.app.mail.tests.get(&id), Some(TestState::Ok(m)) if m.contains("4 folders")),
        "{}",
        match w.app.mail.tests.get(&id) {
            Some(TestState::Failed(e)) => e.clone(),
            _ => "?".into(),
        }
    );
    assert_eq!(w.server.state().auth_mechs.last().map(String::as_str), Some("OAUTHBEARER"));
    w.click("md:done");
    assert!(w.app.modal.is_none());
    let a = &w.app.cfg.mail_accounts[0];
    assert_eq!((a.auth, a.oauth_client_id.as_str()), (crate::config::MailAuth::OAuth2, "shale-test"));
    let json = serde_json::to_string(&w.app.cfg).unwrap();
    assert!(!json.contains("rt-") && !json.contains("at-"), "no token in the settings file");
    let id5 = id.clone();
    w.until("the first sync ends", move |a| a.mail.syncs.get(&id5).is_some_and(|r| r.finished.is_some()));
    assert!(w.app.mail.syncs[&id].errors.is_empty(), "{:?}", w.app.mail.syncs[&id].errors);

    // the server stops accepting the access token (it expired): the sync renews it by itself
    let before = provider.state.lock().unwrap().token_requests.len();
    provider.expire_access_tokens();
    w.app.mail.syncs.remove(&id);
    w.account = w.app.cfg.mail_accounts[0].clone();
    w.sync_and_wait();
    assert!(w.app.mail.syncs[&id].errors.is_empty(), "{:?}", w.app.mail.syncs[&id].errors);
    assert!(provider.state.lock().unwrap().token_requests.len() > before, "a new access token was fetched");

    // the provider revokes the sign-in: a clear message and a way to sign in again
    {
        let mut st = provider.state.lock().unwrap();
        st.revoked = true;
    }
    provider.expire_access_tokens();
    w.sync_and_wait();
    let errs = w.app.mail.syncs[&id].errors.join(" ");
    let fin = w.app.mail.syncs[&id].finished.as_ref().map(|s| s.errors.join(" ")).unwrap_or_default();
    assert!(crate::mail::oauth::needs_sign_in(&errs) || crate::mail::oauth::needs_sign_in(&fin), "{errs} / {fin}");
    assert!(crate::mail::oauth::needs_sign_in(&format!("{errs}{fin}")) && format!("{errs}{fin}").contains("revoked"));
    assert_eq!(w.app.mail.signed_in.get(&id), Some(&false));
    assert!(secrets::mail_secret(&id, MailSecret::RefreshToken).is_none(), "a dead refresh token is dropped");
    w.frame(vec![]);
    assert!(w.shows("sign-in expired"), "the mail view says so");
    w.app.open_mail_settings();
    w.settle();
    w.frame(vec![]);
    assert!(w.has("md:signin"));
    // sign in again
    provider.state.lock().unwrap().revoked = false;
    go.store(true, Ordering::SeqCst);
    // the state of the first sign-in is still `Done`: only the new one may end the wait
    w.app.mail.signins.remove(&id);
    w.click("md:signin");
    let id6 = id.clone();
    w.until("signed in again", move |a| matches!(a.mail.signins.get(&id6), Some(crate::mail::ui::SignInState::Done { .. })));
    w.click("md:done");
    w.app.mail.syncs.remove(&id);
    w.sync_and_wait();
    assert!(w.app.mail.syncs[&id].errors.is_empty(), "{:?}", w.app.mail.syncs[&id].errors);
    secrets::clear_mail_secret(&id, MailSecret::RefreshToken);
    secrets::clear_mail_secret(&id, MailSecret::ClientSecret);
    crate::mail::oauth::forget_source(&id);
}

// ------------------------------------------------------------ phase 2: flags, move, delete

/// A synced window with the Inbox open, the first row under the cursor.
fn inbox_with_cursor(tag: &str) -> W {
    let mut w = W::new(tag, true);
    w.sync_and_wait();
    w.until("the Inbox is open", |a| a.mail.total == 3);
    w.frame(vec![]);
    w.press(Key::J, Modifiers::NONE);
    assert_eq!(w.app.mail.cursor, Some(0));
    w
}

// spec: MAIL-102, MAIL-110, MAIL-111
#[test]
fn keys_mark_read_flag_delete_and_move_work_on_the_cursor_and_on_the_marked_mails_without_the_mouse() {
    let mut w = inbox_with_cursor("keys2");
    // u: read (the list is bold and dotted for unread, plain for read); the server is told
    assert!(w.has("mail:unread:0"));
    // the pretend server cannot answer while the test holds its state (#1128)
    let state = w.server.state.clone();
    let held = state.lock().unwrap();
    w.press(Key::U, Modifiers::NONE);
    w.frame(vec![]);
    assert!(!w.has("mail:unread:0"), "read mail is not marked as unread");
    assert!(w.has("mail:pending-mark:0"), "while the server has not answered, the row says so");
    drop(held);
    w.settle_ops();
    w.frame(vec![]);
    assert_eq!(w.server_flags("INBOX", 3), vec!["\\Seen"]);
    assert!(w.shows("INBOX  (2)"), "the unread count follows");
    assert!(!w.has("mail:pending-mark:0"));
    w.press(Key::U, Modifiers::NONE);
    w.settle_ops();
    w.frame(vec![]);
    assert!(w.server_flags("INBOX", 3).is_empty(), "u again: unread");
    assert!(w.has("mail:unread:0"));
    // s and f: the flag
    w.press(Key::S, Modifiers::NONE);
    w.settle_ops();
    w.frame(vec![]);
    assert_eq!(w.server_flags("INBOX", 3), vec!["\\Flagged"]);
    assert!(w.has("mail:flag-mark:0"), "a flagged mail has a flag in the list");
    w.press(Key::F, Modifiers::NONE);
    w.settle_ops();
    w.frame(vec![]);
    assert!(w.server_flags("INBOX", 3).is_empty());
    assert!(!w.has("mail:flag-mark:0"));
    // a key with Ctrl, or while a text field has the keyboard, does nothing
    w.press(Key::D, Modifiers::COMMAND);
    w.click("mail:search");
    w.type_text("d");
    w.frame(vec![Event::Key { key: Key::D, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
    w.frame(vec![Event::Key { key: Key::Delete, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
    w.settle_ops();
    assert_eq!(w.server_uids("INBOX"), vec![1, 2, 3], "nothing was deleted");
    w.press(Key::Escape, Modifiers::NONE);
    w.app.mail.query.clear();
    // Space marks two mails, d moves both to Trash (never STORE \Deleted + EXPUNGE)
    w.frame(vec![Event::PointerMoved(Pos2::new(5.0, 5.0))]);
    w.app.mail.cursor = Some(0);
    w.press(Key::X, Modifiers::NONE);
    w.press(Key::J, Modifiers::NONE);
    w.press(Key::X, Modifiers::NONE);
    assert_eq!(w.app.mail.marked.len(), 2);
    w.press(Key::D, Modifiers::NONE);
    assert!(w.app.mail.marked.is_empty(), "the marks are used up");
    w.settle_ops();
    w.frame(vec![]);
    assert_eq!(w.server_uids("INBOX"), vec![1]);
    assert_eq!(w.server_uids("Trash").len(), 4, "the two that were there and the two moved");
    assert_eq!(w.subjects(), vec!["Invoice 2026"]);
    let verbs = w.server.state().verbs();
    assert!(verbs.iter().all(|v| !v.contains("Deleted") && !v.starts_with("EXPUNGE") && !v.starts_with("UID EXPUNGE")), "{verbs:?}");
    // m: the folder picker, typing filters, Enter moves
    w.app.mail.cursor = Some(0);
    w.press(Key::M, Modifiers::NONE);
    assert!(w.app.mail.mover.is_some(), "m opens the picker");
    w.frame(vec![]);
    assert!(w.has("mail:mover-field"));
    assert_eq!(w.app.mail.mover.as_ref().unwrap().query, "", "the m that opened it is not typed into it");
    w.type_text("sen");
    w.frame(vec![]);
    let names: Vec<String> = w.app.mail.mover_candidates().iter().map(|f| f.name.clone()).collect();
    assert_eq!(names, vec!["Sent"], "typing filters the folders");
    w.press(Key::Enter, Modifiers::NONE);
    assert!(w.app.mail.mover.is_none());
    w.settle_ops();
    assert_eq!(w.server_uids("Sent").len(), 2);
    assert!(w.server_uids("INBOX").is_empty());
    // Esc leaves the picker without moving anything
    w.frame(vec![]);
    w.app.mail.cursor = None;
    w.open_folder("Sent");
    w.press(Key::J, Modifiers::NONE);
    w.press(Key::M, Modifiers::NONE);
    w.press(Key::Escape, Modifiers::NONE);
    assert!(w.app.mail.mover.is_none());
    assert_eq!(w.server_uids("Sent").len(), 2);
}

// spec: MAIL-111
#[test]
fn the_reading_pane_buttons_the_marked_bar_and_the_row_menu_do_the_same_things() {
    let mut w = inbox_with_cursor("buttons2");
    w.open_mail("Lunch plans"); // uid 2
    w.frame(vec![]);
    w.click("mail:read-toggle");
    w.settle_ops();
    w.frame(vec![]);
    assert_eq!(w.server_flags("INBOX", 2), vec!["\\Seen"]);
    assert!(w.shows("Mark unread"), "the button says what it does next");
    w.click("mail:flag-toggle");
    w.settle_ops();
    w.frame(vec![]);
    assert_eq!(w.server_flags("INBOX", 2), vec!["\\Flagged", "\\Seen"]);
    assert!(w.shows("Unflag") && w.shows("Flagged"));
    // Move…: the list of folders, a click on one
    w.click("mail:move");
    w.frame(vec![]);
    assert!(w.has("mail:mover-item:0"));
    let first = w.app.mail.mover_candidates()[0].name.clone();
    w.click("mail:mover-item:0");
    w.settle_ops();
    assert_eq!(w.server_uids("INBOX"), vec![1, 3], "mail 2 left the Inbox");
    assert_eq!(w.server_uids(&first).len(), if first == "Trash" { 3 } else { w.server.state().messages(&first).len() });
    assert!(!w.server.state().messages(&first).is_empty());
    // the reading pane no longer shows mail that left
    w.frame(vec![]);
    assert!(w.app.mail.open.is_none());
    // Delete in the reading pane
    w.open_mail("Invoice 2026");
    w.click("mail:delete");
    w.settle_ops();
    assert_eq!(w.server_uids("INBOX"), vec![3]);
    // the marked bar
    w.frame(vec![]);
    w.app.mail.cursor = Some(0);
    w.app.mail.pane = Pane::List; // the clicks into the reading pane gave it the keyboard
    w.press(Key::X, Modifiers::NONE);
    w.frame(vec![]);
    w.click("mail:marked-flag");
    w.settle_ops();
    assert_eq!(w.server_flags("INBOX", 3), vec!["\\Flagged"]);
    w.click("mail:marked-delete");
    w.settle_ops();
    assert!(w.server_uids("INBOX").is_empty());
    // the menu of a row (a right click)
    w.open_folder("Sent");
    w.frame(vec![]);
    let row = w.rect("mail:row:0");
    let p = row.center();
    let b = |pressed| Event::PointerButton { pos: p, button: PointerButton::Secondary, pressed, modifiers: Modifiers::NONE };
    w.frame(vec![Event::PointerMoved(p)]);
    w.frame(vec![b(true)]);
    w.frame(vec![b(false)]);
    w.frame(vec![]);
    assert!(w.has("mail:ctx-read") && w.has("mail:ctx-flag") && w.has("mail:ctx-move") && w.has("mail:ctx-delete"), "right click opens the menu");
    w.click("mail:ctx-flag");
    w.settle_ops();
    assert_eq!(w.server_flags("Sent", 1), vec!["\\Flagged"]);
}

// spec: MAIL-105, MAIL-110
#[test]
fn delete_in_trash_asks_first_and_names_the_count_and_only_the_confirmation_deletes() {
    let mut w = W::new("forever2", true);
    w.sync_and_wait();
    w.open_folder("Trash");
    let trash = w.folder_id("Trash");
    w.until("the listing arrives", move |a| matches!(a.mail.paging.listings.get(&trash), Some(ListingState::Done(_))) && a.mail.total == 2);
    w.frame(vec![]);
    // another program flagged mail 2 as deleted: it must survive "delete forever" of mail 1
    w.server.state().set_flags("Trash", 2, &["\\Deleted"]);
    let i = w.row_of("Old newsletter");
    w.open_row(i);
    w.frame(vec![]);
    assert!(w.shows("Delete forever…"), "in Trash the button says what it does");
    w.press(Key::D, Modifiers::NONE);
    w.frame(vec![]);
    assert!(w.app.mail.forever.is_some());
    assert!(w.shows("Delete 1 message forever?"), "the dialog names the count");
    assert_eq!(w.server_uids("Trash"), vec![1, 2], "nothing happened yet");
    // Esc and Enter do not delete; Cancel does not either
    w.press(Key::Enter, Modifiers::NONE);
    assert!(w.app.mail.forever.is_some() && w.server_uids("Trash") == vec![1, 2]);
    w.press(Key::Escape, Modifiers::NONE);
    assert!(w.app.mail.forever.is_none());
    w.press(Key::D, Modifiers::NONE);
    w.frame(vec![]);
    w.click("mail:forever-cancel");
    assert!(w.app.mail.forever.is_none());
    assert_eq!(w.server_uids("Trash"), vec![1, 2]);
    assert!(w.pending_is_empty());
    // the button asks the same question, and only "Delete 1 forever" deletes
    w.click("mail:delete");
    w.frame(vec![]);
    w.click("mail:forever-confirm");
    w.settle_ops();
    assert_eq!(w.server_uids("Trash"), vec![2], "only the chosen mail is gone; the other program's \\Deleted mail stays");
    let cmds = w.server.state().verbs();
    assert!(cmds.iter().any(|c| c == "UID EXPUNGE 1") && cmds.iter().all(|c| c != "EXPUNGE"), "{cmds:?}");
}

// spec: MAIL-107, MAIL-111
#[test]
fn changes_made_offline_show_as_waiting_survive_and_go_out_when_the_network_returns() {
    let mut w = inbox_with_cursor("offline2");
    w.app.mail.ops_retry = Duration::from_millis(100);
    w.offline.store(true, std::sync::atomic::Ordering::SeqCst);
    w.press(Key::U, Modifiers::NONE);
    w.press(Key::S, Modifiers::NONE);
    w.frame(vec![]);
    w.until("the attempt fails", |a| a.mail.offline.values().next().is_some());
    w.frame(vec![]);
    assert!(w.shows("2 changes are waiting for the server"), "{:?}", w.texts.iter().map(|t| &t.0).collect::<Vec<_>>());
    assert!(w.has("mail:pending-mark:0") && w.has("mail:flag-mark:0"), "shown as done, marked as waiting");
    assert!(w.server_flags("INBOX", 3).is_empty(), "the server was not touched");
    // the network is back: the next retry sends it
    w.offline.store(false, std::sync::atomic::Ordering::SeqCst);
    w.settle_ops();
    w.frame(vec![]);
    assert_eq!(w.server_flags("INBOX", 3), vec!["\\Flagged", "\\Seen"]);
    assert!(!w.has("mail:pending-mark:0") && !w.shows("waiting for the server"));
}

// spec: MAIL-107, MAIL-111
#[test]
fn a_refused_action_is_undone_in_the_list_and_the_person_is_told_why() {
    let mut w = inbox_with_cursor("refused2");
    w.server.state().fail_next_write = Some("[NOPERM] this folder is read-only for you".into());
    w.press(Key::U, Modifiers::NONE);
    w.frame(vec![]);
    assert!(!w.has("mail:unread:0"), "shown as read at first");
    w.until("the refusal arrives", |a| !a.mail.problems.is_empty());
    w.settle_ops();
    w.frame(vec![]);
    assert!(w.has("mail:unread:0"), "and unread again when the server said no");
    assert!(w.shows("Not done:") && w.shows("read-only for you") || w.app.mail.problems.iter().any(|p| p.contains("read-only for you")));
    assert!(w.server_flags("INBOX", 3).is_empty());
    assert!(w.pending_is_empty());
    w.click("mail:problem-dismiss");
    w.frame(vec![]);
    assert!(w.app.mail.problems.is_empty() && !w.has("mail:problem-dismiss"));
}

// spec: MAIL-109
#[test]
fn opening_a_message_marks_it_read_after_the_delay_only_if_the_setting_is_on_and_fetching_stays_peek() {
    // off: nothing is written however long it stays open
    let mut w = W::new("markread-off", true);
    w.app.cfg.mail_mark_read = false;
    w.app.cfg.mail_mark_read_secs = 0;
    w.sync_and_wait();
    w.until("the Inbox is open", |a| a.mail.total == 3);
    w.open_mail("Invoice 2026");
    for _ in 0..30 {
        w.frame(vec![]);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(w.server_flags("INBOX", 1).is_empty());
    drop(w);
    // on, with a delay: not at once, then yes (the delay is a long one and the test moves the clock of the delay, DEV-130)
    super::ui::READ_CLOCK_SKEW.with(|c| c.set(Duration::ZERO));
    let mut w = W::new("markread-on", true);
    w.app.cfg.mail_mark_read = true;
    w.app.cfg.mail_mark_read_secs = 60;
    w.sync_and_wait();
    w.until("the Inbox is open", |a| a.mail.total == 3);
    w.open_mail("Invoice 2026");
    for _ in 0..8 {
        w.frame(vec![]);
    }
    assert!(w.server_flags("INBOX", 1).is_empty(), "not before the delay");
    super::ui::READ_CLOCK_SKEW.with(|c| c.set(Duration::from_secs(60)));
    w.until("it is marked read", |a| a.mail.pending_total == 0 && a.mail.open.as_ref().is_some_and(|o| o.msg.is_seen()));
    w.settle_ops();
    assert_eq!(w.server_flags("INBOX", 1), vec!["\\Seen"]);
    assert!(w.server.state().verbs().iter().all(|v| !v.contains("BODY[") || v.contains("BODY.PEEK[")), "bodies are always fetched with PEEK");
    // closing the message before the delay: it stays unread, however far the clock moves afterwards
    super::ui::READ_CLOCK_SKEW.with(|c| c.set(Duration::ZERO));
    w.open_mail("Lunch plans");
    w.press(Key::Escape, Modifiers::NONE);
    super::ui::READ_CLOCK_SKEW.with(|c| c.set(Duration::from_secs(3600)));
    for _ in 0..5 {
        w.frame(vec![]);
    }
    super::ui::READ_CLOCK_SKEW.with(|c| c.set(Duration::ZERO));
    assert!(w.server_flags("INBOX", 2).is_empty(), "a message closed before the delay was not read");
}

// spec: MAIL-109
#[test]
fn the_account_settings_have_the_mark_as_read_setting_and_its_delay() {
    let mut w = W::new("readsetting", true);
    w.app.cfg.mail_mark_read = true;
    w.app.cfg.mail_mark_read_secs = 2;
    w.app.open_mail_settings();
    w.settle();
    assert!(w.has("md:mark-read") && w.has("md:mark-read-secs"));
    w.typ("md:mark-read-secs", "x");
    w.click("md:done");
    assert!(w.app.modal.as_ref().is_some_and(Modal::is_mail_accounts), "a bad number keeps the dialog open");
    w.typ("md:mark-read-secs", "5");
    w.click("md:mark-read");
    w.click("md:done");
    assert!(w.app.modal.is_none());
    assert!(!w.app.cfg.mail_mark_read);
    assert_eq!(w.app.cfg.mail_mark_read_secs, 5);
}

// spec: MAIL-202
#[test]
fn queued_actions_of_an_account_that_is_not_configured_any_more_are_never_sent_and_stay_queued() {
    let mut w = inbox_with_cursor("orphan-ops");
    w.app.mail.ops_retry = Duration::from_millis(50);
    w.offline.store(true, std::sync::atomic::Ordering::SeqCst);
    w.press(Key::S, Modifiers::NONE);
    w.until("the attempt fails", |a| a.mail.offline.values().next().is_some());
    let queued = |w: &W| w.app.mail.ready_store().unwrap().reader().unwrap().pending_ops(None).unwrap().len();
    assert_eq!(queued(&w), 1);
    // the account is gone from the settings; a retry started before that (every 50 ms) ends offline first
    w.app.cfg.mail_accounts.clear();
    w.until("no attempt of the old settings is running", |a| !a.mail.busy_with_ops());
    // the network is back
    w.offline.store(false, std::sync::atomic::Ordering::SeqCst);
    let flags = w.server_flags("INBOX", 3);
    let id = w.account.id.clone();
    let cfg = w.app.cfg.clone();
    w.app.mail.start_ops(&cfg, &id);
    assert!(!w.app.mail.busy_with_ops(), "no job is started for an account that is not configured");
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_millis(400) {
        w.frame(vec![]);
        assert!(!w.app.mail.busy_with_ops());
        std::thread::sleep(Duration::from_millis(8));
    }
    assert_eq!(w.server_flags("INBOX", 3), flags, "nothing reached the server");
    assert_eq!(queued(&w), 1, "and nothing was deleted from the queue");
}

/// A world after a sync, with `n` local sent copies whose queued append is gone (as after a restore from a backup).
fn world_with_unsent(tag: &str, n: u32) -> W {
    let mut w = W::new(tag, true);
    w.sync_and_wait();
    let store = w.app.mail.ready_store().unwrap();
    for i in 0..n {
        let raw = dated(&format!("Lost copy {i}"), "ada@example.com", "only here", 14 + i);
        crate::mail::ops::record_sent_copy(&store, &w.account.id, &raw, NOW + i64::from(i)).unwrap().unwrap();
    }
    let ids: Vec<i64> = store.reader().unwrap().pending_ops(None).unwrap().iter().map(|p| p.id).collect();
    store.commit(ids.into_iter().map(|id| crate::mail::db::Op::PendingDone { id }).collect()).unwrap();
    w.app.mail.refresh();
    w.frame(vec![]);
    w
}

// spec: MAIL-214, MAIL-211
#[test]
fn sent_copies_that_only_exist_here_are_announced_and_uploaded_again_once_even_when_clicked_twice() {
    let mut w = world_with_unsent("unsent-up", 2);
    assert!(w.shows("2 sent mails are only on this computer"), "{:?}", w.texts);
    assert_eq!(w.server_uids("Sent").len(), 1);
    w.click("mail:unsent-open");
    w.settle();
    assert!(w.shows("Lost copy 0") && w.shows("Lost copy 1"));
    assert!(w.shows("Test mail"), "the account is named");
    // two quick clicks on the same row: the second works on the stale list and queues nothing
    let stale = w.app.mail.unsent.clone();
    let cfg = w.app.cfg.clone();
    assert_eq!(w.app.mail.unsent_upload(&cfg, &stale[..1]), 1);
    assert_eq!(w.app.mail.unsent_upload(&cfg, &stale[..1]), 1);
    assert_eq!(w.app.mail.ready_store().unwrap().reader().unwrap().pending_ops(None).unwrap().len(), 1, "one append queued");
    w.settle_ops();
    assert_eq!(w.server_uids("Sent").len(), 2, "one copy arrived");
    // the other one through the button of the list
    w.click("mail:unsent-upload-all");
    w.settle_ops();
    assert_eq!(w.server_uids("Sent").len(), 3);
    w.frame(vec![]);
    assert!(w.app.mail.unsent.is_empty());
    assert!(!w.shows("only on this computer"));
}

// spec: MAIL-212
#[test]
fn dismissing_in_the_list_keeps_the_mail_and_stops_the_notice() {
    let mut w = world_with_unsent("unsent-dismiss", 2);
    w.click("mail:unsent-open");
    w.settle();
    w.click("mail:unsent-dismiss:0");
    w.frame(vec![]);
    assert_eq!(w.app.mail.unsent.len(), 1);
    assert!(w.shows("1 sent mail is only on this computer"), "{:?}", w.texts);
    w.click("mail:unsent-dismiss-all");
    w.frame(vec![]);
    assert!(w.app.mail.unsent.is_empty() && !w.has("mail:unsent-notice"));
    assert_eq!(w.server_uids("Sent").len(), 1, "nothing was uploaded");
    let r = w.app.mail.ready_store().unwrap().reader().unwrap();
    let sent = w.folder_id("Sent");
    assert_eq!(r.list(sent, 10, 0).unwrap().iter().filter(|m| m.uidvalidity == 0).count(), 2, "both stay in the local Sent folder");
}

// spec: MAIL-213
#[test]
fn a_copy_of_an_account_that_is_not_set_up_any_more_can_only_be_dismissed() {
    let mut w = world_with_unsent("unsent-gone", 1);
    // the account of the copy was removed; another one is set up
    w.app.cfg.mail_accounts = vec![MailAccount { id: "other".into(), name: "Other".into(), host: "localhost".into(), ..MailAccount::default() }];
    w.frame(vec![]);
    w.click("mail:unsent-open");
    w.settle();
    assert!(w.shows("not set up any more"));
    assert!(!w.has("mail:unsent-upload:0") && !w.has("mail:unsent-upload-all"));
    assert!(w.has("mail:unsent-dismiss:0"));
    // even asked directly, nothing is queued for it
    let stale = w.app.mail.unsent.clone();
    let cfg = w.app.cfg.clone();
    assert_eq!(w.app.mail.unsent_upload(&cfg, &stale), 0);
    assert!(w.app.mail.ready_store().unwrap().reader().unwrap().pending_ops(None).unwrap().is_empty());
}

// spec: MAIL-201
#[test]
fn an_open_draft_is_saved_when_the_app_closes_without_waiting_for_the_autosave() {
    let (mut w, _smtp) = compose_world("exit-draft", 10);
    w.press_text(Key::C, Modifiers::NONE, "c");
    w.typ("mail:compose:to", "bob@x.de");
    w.typ("mail:compose:subject", "Typed just before closing");
    w.write_body("these words must survive");
    assert!(w.drafts_on_disk().is_empty(), "the autosave has not run yet");
    // the question dialog pauses the autosave; closing the app must save anyway
    w.app.mail.compose.as_mut().unwrap().ask = Some(crate::mail::compose_ui::Ask::Close);
    eframe::App::on_exit(&mut w.app);
    let ob = crate::mail::outbox::Outbox::new(&w.app.mail.root);
    let drafts = w.drafts_on_disk();
    assert_eq!(drafts.len(), 1);
    let (d, problems) = ob.load_draft(&drafts[0].account, &drafts[0].id).unwrap();
    assert!(problems.is_empty());
    assert_eq!((d.subject.as_str(), d.to.as_str()), ("Typed just before closing", "bob@x.de"));
    assert!(d.body.contains("these words must survive"), "{}", d.body);
}

// spec: MAIL-201
#[test]
fn when_the_draft_cannot_be_saved_at_exit_its_text_goes_to_the_recovery_folder() {
    let (mut w, _smtp) = compose_world("exit-rescue", 10);
    w.app.recovery.root = w.dir.join("recovery");
    w.press_text(Key::C, Modifiers::NONE, "c");
    w.typ("mail:compose:to", "bob@x.de");
    w.typ("mail:compose:subject", "Rescue me");
    w.write_body("unsaved words");
    // a file where the drafts folder should be: the save fails
    let drafts = w.app.mail.root.join("drafts");
    let _ = std::fs::remove_dir_all(&drafts);
    std::fs::write(&drafts, b"in the way").unwrap();
    assert!(w.app.mail.flush_draft().is_err());
    eframe::App::on_exit(&mut w.app);
    let mut found = vec![];
    fn walk(p: &Path, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(p).into_iter().flatten().flatten() {
            if e.path().is_dir() {
                walk(&e.path(), out);
            } else {
                out.push(e.path());
            }
        }
    }
    walk(&w.dir.join("recovery"), &mut found);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].to_string_lossy().contains("mail-drafts"));
    let text = std::fs::read_to_string(&found[0]).unwrap();
    assert!(text.contains("bob@x.de") && text.contains("Rescue me") && text.contains("unsaved words"), "{text}");
}

// ---------------------------------------------------------------- phase 3: writing and sending (MAIL-120…MAIL-151)

use crate::mail::compose_ui::LocalView;
use crate::mail::outbox::State as OutState;
use crate::mail::smtp_fake_tests::FakeSmtp;

/// An app with the pretend IMAP server synced and a pretend SMTP server wired in; the undo time is `undo` seconds.
fn compose_world(tag: &str, undo: u32) -> (W, FakeSmtp) {
    let mut w = W::new(tag, true);
    let smtp = FakeSmtp::start(MailSecurity::ImplicitTls);
    {
        let a = &mut w.app.cfg.mail_accounts[0];
        a.smtp_host = "localhost".into();
        a.smtp_port = smtp.port;
        a.from_name = "Ada Lovelace".into();
        a.from_address = "ada@example.com".into();
        a.signature = "Ada".into();
    }
    w.app.cfg.mail_undo_secs = undo;
    let (settings, user, password) = {
        let g = smtp.state();
        (smtp.settings(), g.user.clone(), g.password.clone())
    };
    w.app.mail.smtp_factory = Arc::new(move |_, _| {
        Ok(Arc::new(crate::mail::send::tests::TestSmtp { settings: settings.clone(), user: user.clone(), password: password.clone(), connects: std::sync::atomic::AtomicUsize::new(0) }) as Arc<dyn crate::mail::send::SmtpConnector>)
    });
    w.sync_and_wait();
    w.until("the Inbox is open", |a| a.mail.total == 3);
    w.until("the start-up check is done", |a| a.mail.outbox.is_some() && a.mail.outbox_ready());
    w.frame(vec![]);
    (w, smtp)
}

impl W {
    /// A key with the text the keyboard would type with it.
    fn press_text(&mut self, key: Key, modifiers: Modifiers, text: &str) {
        self.frame(vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }, Event::Text(text.into())]);
        self.frame(vec![]);
    }

    fn compose_field(&self, f: &str) -> String {
        let c = self.app.mail.compose.as_ref().expect("a compose window is open");
        match f {
            "to" => c.draft.to.clone(),
            "cc" => c.draft.cc.clone(),
            "bcc" => c.draft.bcc.clone(),
            "subject" => c.draft.subject.clone(),
            _ => c.draft.body.clone(),
        }
    }

    /// Type into the body, above the signature.
    fn write_body(&mut self, text: &str) {
        self.click("mail:compose:body");
        self.press(Key::ArrowUp, Modifiers::COMMAND);
        self.type_text(text);
    }

    fn compose_open(&self) -> bool {
        self.app.mail.compose.is_some()
    }

    fn ctrl_enter(&mut self) {
        self.frame(vec![Event::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::COMMAND }]);
        self.frame(vec![]);
    }

    fn esc(&mut self) {
        self.frame(vec![Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
        self.frame(vec![]);
    }

    fn items(&self) -> Vec<crate::mail::outbox::Item> {
        crate::mail::outbox::Outbox::new(&self.app.mail.root).list(None)
    }

    fn drafts_on_disk(&self) -> Vec<crate::mail::outbox::DraftInfo> {
        crate::mail::outbox::Outbox::new(&self.app.mail.root).list_drafts(None)
    }
}

// spec: UX-004
#[test]
fn ux_004_esc_in_the_from_list_of_the_compose_view_leaves_the_view_open() {
    // the break: in `compose_view` delete `!egui::Popup::is_any_open(&ctx) &&`
    let (mut w, _smtp) = compose_world("fromlist", 10);
    let mut second = w.app.cfg.mail_accounts[0].clone();
    second.id = "t-fromlist-second".into();
    second.name = "Second".into();
    w.app.cfg.mail_accounts.push(second);
    w.press_text(Key::C, Modifiers::NONE, "c");
    w.frame(vec![]);
    w.click("mail:compose:from");
    w.frame(vec![]);
    assert!(egui::Popup::is_any_open(&w.ctx), "the list is open");
    w.esc();
    assert!(!egui::Popup::is_any_open(&w.ctx));
    assert!(w.compose_open(), "the Esc of the list closes the list only");
    assert!(w.app.mail.compose.as_ref().is_some_and(|c| c.ask.is_none()));
}

// spec: MEDIA-033
#[test]
fn media_033_text_naming_a_file_stays_text_in_a_mail() {
    let (mut w, _smtp) = compose_world("pastetext", 1);
    w.press_text(Key::C, Modifiers::NONE, "c");
    let out = test_dir::TestDir::new("mailui-pastetext-out");
    let f = out.join("x.png");
    std::fs::write(&f, b"x").unwrap();
    let pasted = format!("x-special/nautilus-clipboard\ncopy\n{}\n", crate::media::intake::file_uri(&f));
    w.write_body("");
    let mut raw = RawInput { events: vec![Event::Paste(pasted.clone())], ..Default::default() };
    assert_eq!(crate::media::clipboard::Watch::default().arrive(&w.ctx, &mut raw, &crate::media::clipboard::Reader::none()), None);
    w.frame(raw.events);
    w.frame(vec![]);
    assert!(w.compose_field("body").contains(&pasted), "{}", w.compose_field("body"));
    assert!(w.app.mail.compose.as_ref().unwrap().draft.attachments.is_empty() && w.app.drag.paste.running.is_empty());
}

// spec: MAIL-150, MAIL-151, MAIL-132, MAIL-141, MAIL-128
#[test]
fn compose_with_c_complete_an_address_send_with_ctrl_enter_and_the_mail_appears_in_sent() {
    let (mut w, smtp) = compose_world("send1", 1);
    w.press_text(Key::C, Modifiers::NONE, "c");
    assert!(w.compose_open(), "c opens a new mail");
    assert_eq!(w.compose_field("to"), "", "the letter c was not typed into the window");
    assert!(w.shows("Ada Lovelace") && w.shows("ada@example.com"), "the sender is shown");
    assert!(w.compose_field("body").contains("-- \nAda"), "the signature is below the cursor");
    // completion: "bo" offers Bob, whom the person wrote to (a mail in Sent); a click takes it
    w.click("mail:compose:to");
    w.type_text("bo");
    w.frame(vec![]);
    assert!(w.has("mail:suggest:0"), "a suggestion is offered for what is typed");
    w.click("mail:suggest:0");
    assert!(w.compose_field("to").contains("bob@x.de"), "{}", w.compose_field("to"));
    w.typ("mail:compose:subject", "Plans für Köln");
    w.write_body("Hello Bob, the plans are ready.");
    w.ctrl_enter();
    assert!(!w.compose_open(), "Ctrl+Enter sends: the window closes");
    assert_eq!(w.items().len(), 1);
    // the outbox item itself records the undo time, however long the frames above took (#106)
    let it = &w.items()[0];
    assert_eq!(it.send_after - it.created, 1, "the mail waits for the undo time: {it:?}");
    // sent after the undo time, exactly once
    w.until("the mail was sent", |_| !smtp.state().received.is_empty());
    w.until("the outbox says sent and the copy is made", |a| a.mail.pending_total == 0 && !a.mail.busy_with_ops() && crate::mail::outbox::Outbox::new(&a.mail.root).list(None).iter().all(|i| i.state == OutState::Sent && i.copy_done));
    assert_eq!(smtp.state().received.len(), 1);
    let got = crate::mail::parse(&smtp.state().received[0].data);
    assert_eq!(got.subject, "Plans für Köln");
    assert!(got.to.contains("bob@x.de") && got.text.contains("Hello Bob, the plans are ready."), "{got:?}");
    assert_eq!(smtp.state().received[0].rcpts, vec!["bob@x.de"]);
    w.settle_ops();
    // the queued append may not be counted yet when the wait above ends: wait for the copy on the server itself
    let end = Instant::now() + test_dir::HANG_GUARD;
    while w.server.state().messages("Sent").len() < 2 {
        assert!(Instant::now() < end, "the copy never reached the Sent folder on the server");
        w.frame(vec![]);
        std::thread::sleep(Duration::from_millis(10));
    }
    // the Sent folder on the server has it, flagged read, once; and the list shows it
    let on = w.server.state().messages("Sent");
    assert_eq!(on.len(), 2, "the seeded one and ours");
    assert_eq!(on.iter().filter(|m| crate::mail::parse(&m.2).subject == "Plans für Köln").count(), 1);
    w.open_folder("Sent");
    w.until("the Sent list has it", |a| a.mail.total == 2);
    assert!(w.subjects().contains(&"Plans für Köln".to_string()));
}

// spec: JOB-031
#[test]
fn job_031_the_mail_view_lists_a_send_with_its_account_while_it_runs_and_a_failure_ends_the_task_and_says_so() {
    use crate::mail::ui::MAIL_SEND;
    let (mut w, _smtp) = compose_world("job031", 0);
    let (reached_tx, reached) = std::sync::mpsc::channel();
    let (open, gate) = std::sync::mpsc::channel::<()>();
    let gate = std::sync::Mutex::new(gate);
    w.app.mail.smtp_factory = Arc::new(move |_, _| {
        let _ = reached_tx.send(());
        let _ = gate.lock().unwrap().recv_timeout(test_dir::HANG_GUARD);
        Err("the SMTP server is down".to_string())
    });
    let acct = w.app.cfg.mail_accounts[0].clone();
    let key = MAIL_SEND.with(&acct.id);
    w.press_text(Key::C, Modifiers::NONE, "c");
    w.typ("mail:compose:to", "bob@x.de");
    w.typ("mail:compose:subject", "Plans");
    w.write_body("Hallo Bob");
    w.ctrl_enter();
    // the send starts by itself and, held at the gate, is a task with the account's name and a Cancel
    w.until("the send is on its way", |a| a.mail.busy.is_running(&key));
    reached.recv_timeout(test_dir::HANG_GUARD).expect("the connector was asked");
    let info = w.app.mail.busy.info(&key).expect("listed");
    assert_eq!(info.label, format!("Sending mail from {}…", if acct.name.is_empty() { &acct.host } else { &acct.name }));
    assert!(info.cancellable);
    assert!(w.shows(&info.label), "the mail view shows what is sending");
    open.send(()).unwrap();
    // it ends with the job and says what went wrong, in the view's problem line and in the Outbox
    w.until("the failure is reported", |a| !a.mail.busy.is_running(&key) && a.mail.problems.iter().any(|p| p.contains("A mail was not sent") && p.contains("the SMTP server is down")));
    assert!(w.app.mail.busy.list().is_empty());
    assert!(w.items().iter().all(|i| i.state == OutState::Failed), "{:?}", w.items());
}

// spec: MAIL-126, MAIL-150
#[test]
fn reply_reply_all_and_forward_start_with_the_right_fields_and_quote_the_original() {
    let (mut w, _smtp) = compose_world("answer1", 10);
    w.open_mail("Invoice 2026"); // from Bob, to ada
    w.click("mail:reply");
    assert!(
        w.compose_open() || {
            w.until("the answer opens", |a| a.mail.compose.is_some());
            true
        }
    );
    assert_eq!(w.compose_field("to"), "Bob <bob@x.de>");
    assert_eq!(w.compose_field("subject"), "Re: Invoice 2026");
    let body = w.compose_field("body");
    assert!(body.contains(" wrote:\n> Please pay the invoice for the lecture hall."), "{body}");
    let d = w.app.mail.compose.as_ref().unwrap().draft.clone();
    assert_eq!(d.in_reply_to, "<10-Invoice-2026@fake>");
    assert_eq!(d.references, vec!["<10-Invoice-2026@fake>"]);
    // Esc on an untouched answer closes without asking and leaves no draft
    w.esc();
    assert!(!w.compose_open(), "a mail the person has not typed into closes without a question");
    assert!(w.drafts_on_disk().is_empty());
    // Shift+R: reply all (the mail went to ada only: the same as a reply); Shift+F: forward with the attachment of another mail
    w.press_text(Key::R, Modifiers::SHIFT, "R");
    w.until("reply all opens", |a| a.mail.compose.is_some());
    assert_eq!(w.compose_field("to"), "Bob <bob@x.de>");
    w.esc();
    w.open_mail("Report attached");
    w.press_text(Key::F, Modifiers::SHIFT, "F");
    w.until("forward opens", |a| a.mail.compose.is_some());
    assert_eq!(w.compose_field("subject"), "Fwd: Report attached");
    assert_eq!(w.compose_field("to"), "");
    let atts = w.app.mail.compose.as_ref().unwrap().draft.attachments.clone();
    assert_eq!((atts.len(), atts[0].name.as_str(), atts[0].data.as_slice()), (1, "report.pdf", &b"Hello PDF"[..]), "the original's attachment comes along");
    assert!(w.shows("report.pdf"));
    w.esc();
    // f is still the flag key
    assert!(!w.compose_open());
    w.open_mail("Lunch plans");
    w.press_text(Key::F, Modifiers::NONE, "f");
    w.settle_ops();
    assert!(w.server_flags("INBOX", 2).contains(&"\\Flagged".to_string()), "plain f flags, Shift+F forwards");
}

// spec: MAIL-134, MAIL-151
#[test]
fn undo_send_pulls_the_mail_back_into_the_editor_and_nothing_goes_out() {
    let (mut w, smtp) = compose_world("undo1", 30);
    w.press_text(Key::C, Modifiers::NONE, "c");
    w.typ("mail:compose:to", "bob@x.de");
    w.typ("mail:compose:subject", "Take me back");
    w.write_body("precious words");
    w.click("mail:compose:send");
    assert!(!w.compose_open(), "{:?} {:?}", w.app.mail.compose.as_ref().map(|c| c.error.clone()), w.app.mail.compose.as_ref().map(|c| (c.draft.to.clone(), c.draft.subject.clone(), c.ask.clone())));
    w.until("the strip with Undo shows", |a| a.mail.rects.iter().any(|r| r.0 == "mail:undo-send"));
    assert_eq!(w.items()[0].state, OutState::Queued);
    w.click("mail:undo-send");
    w.until("the editor is back", |a| a.mail.compose.is_some());
    assert_eq!((w.compose_field("subject").as_str(), w.compose_field("to").as_str()), ("Take me back", "bob@x.de"));
    assert!(w.compose_field("body").contains("precious words"));
    assert!(w.items().is_empty(), "the outbox is empty again");
    for _ in 0..30 {
        w.frame(vec![]);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(smtp.state().received.is_empty() && smtp.state().commands.is_empty(), "nothing was sent, not even a connection");
    // 0 seconds: sent at once (no strip needed)
    w.app.cfg.mail_undo_secs = 0;
    w.click("mail:compose:send");
    w.until("sent at once", |_| smtp.state().received.len() == 1);
}

// spec: MAIL-135, MAIL-127
#[test]
fn a_forgotten_attachment_an_empty_subject_and_an_empty_body_each_ask_before_sending() {
    let (mut w, smtp) = compose_world("confirm1", 0);
    w.press_text(Key::C, Modifiers::NONE, "c");
    w.typ("mail:compose:to", "bob@x.de");
    w.typ("mail:compose:subject", "Plans");
    w.write_body("Please see the attached plan.");
    w.click("mail:compose:send");
    assert!(w.has("mail:compose:confirm-yes"), "the text mentions an attachment, nothing is attached");
    w.settle();
    assert!(w.shows("mentions an attachment"));
    assert!(w.compose_open() && w.items().is_empty() && smtp.state().commands.is_empty());
    w.click("mail:compose:confirm-no");
    assert!(w.compose_open() && !w.has("mail:compose:confirm-yes"), "back to the mail");
    // no subject and attachment words: two questions, one after the other
    w.click("mail:compose:subject");
    w.press(Key::A, Modifiers::COMMAND);
    w.press(Key::Delete, Modifiers::NONE);
    assert_eq!(w.compose_field("subject"), "");
    w.ctrl_enter();
    w.settle();
    assert!(w.shows("no subject"));
    w.click("mail:compose:confirm-yes");
    w.settle();
    assert!(w.shows("mentions an attachment"), "the next question");
    w.click("mail:compose:confirm-yes");
    assert!(!w.compose_open(), "now it goes");
    w.until("sent", |_| smtp.state().received.len() == 1);
    // an empty body
    w.press_text(Key::C, Modifiers::NONE, "c");
    w.typ("mail:compose:to", "bob@x.de");
    w.typ("mail:compose:subject", "Only a subject");
    w.click("mail:compose:body");
    w.press(Key::A, Modifiers::COMMAND);
    w.press(Key::Delete, Modifiers::NONE);
    w.click("mail:compose:send");
    w.settle();
    assert!(w.shows("has no text"), "an empty body asks");
    w.click("mail:compose:confirm-no");
    // an attachment from the vault answers the reminder
    w.type_text("see attached");
    w.typ("mail:compose:att-path", &w.dir.join("Welcome.md").to_string_lossy());
    w.click("mail:compose:att-add");
    assert_eq!(w.app.mail.compose.as_ref().unwrap().draft.attachments.len(), 1);
    w.click("mail:compose:send");
    assert!(!w.has("mail:compose:confirm-yes"), "nothing to ask: the attachment is there");
    w.until("the second mail was sent", |_| smtp.state().received.len() == 2);
    let m = crate::mail::parse(&smtp.state().received[1].data);
    assert_eq!((m.attachments.len(), m.attachments[0].name.as_str()), (1, "Welcome.md"));
}

/// A system dialog that answers these files.
struct Answers(Vec<PathBuf>);

impl crate::file_picker::Native for Answers {
    fn pick(&self, _: &crate::file_picker::Request) -> crate::file_picker::Outcome {
        crate::file_picker::Outcome::Picked(self.0.clone())
    }
}

// spec: MAIL-243
#[test]
fn mail_243_choose_files_attaches_the_files_the_picker_answers() {
    let (mut w, _smtp) = compose_world("choose-files", 10);
    std::fs::write(w.dir.join("b.txt"), "second").unwrap();
    let files = vec![w.dir.join("Welcome.md"), w.dir.join("b.txt"), w.dir.join("missing.bin")];
    w.app.pick = crate::file_picker::Host::with_native(Arc::new(Answers(files)));
    w.press_text(Key::C, Modifiers::NONE, "c");
    w.click("mail:compose:att-browse");
    w.until("the two files are attached", |a| a.mail.compose.as_ref().is_some_and(|c| c.draft.attachments.len() == 2));
    let c = w.app.mail.compose.as_ref().unwrap();
    assert_eq!(c.draft.attachments.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["Welcome.md", "b.txt"]);
    assert!(c.error.as_deref().is_some_and(|e| e.contains("missing.bin")), "the file that cannot be read says so: {:?}", c.error);
}

// spec: MAIL-130, MAIL-131, MAIL-150, MAIL-151
#[test]
fn closing_with_changes_asks_keep_or_discard_and_nothing_is_lost_either_way() {
    let (mut w, _smtp) = compose_world("close1", 10);
    w.press_text(Key::C, Modifiers::NONE, "c");
    w.esc();
    assert!(!w.compose_open(), "nothing typed: closes without a question");
    assert!(w.drafts_on_disk().is_empty());
    w.press_text(Key::C, Modifiers::NONE, "c");
    w.typ("mail:compose:subject", "Unsent thoughts");
    w.esc();
    assert!(w.compose_open() && w.has("mail:compose:keep") && w.has("mail:compose:discard"), "asked: keep draft / discard");
    // Esc again (or Keep writing) goes back to the mail
    w.esc();
    assert!(w.compose_open() && !w.has("mail:compose:keep"));
    // Discard: the draft goes to the trash folder, not away
    w.esc();
    w.click("mail:compose:discard");
    assert!(!w.compose_open());
    assert!(w.drafts_on_disk().is_empty());
    let trashed: Vec<_> = std::fs::read_dir(w.app.mail.root.join(".trash")).unwrap().flatten().collect();
    assert!(!trashed.is_empty(), "the discarded draft is in .trash");
    // Keep draft: it is in Drafts, and a click opens it again with everything in it
    w.press_text(Key::C, Modifiers::NONE, "c");
    w.typ("mail:compose:subject", "Kept for later");
    w.write_body("half a sentence");
    w.click("mail:compose:close");
    w.click("mail:compose:keep");
    assert!(!w.compose_open());
    let acct = w.account.id.clone();
    assert_eq!(w.drafts_on_disk().len(), 1);
    w.until("the folder list has Drafts (1)", |a| a.mail.rects.iter().any(|r| r.0 == format!("mail:drafts:{}", acct)));
    w.click(&format!("mail:drafts:{acct}"));
    w.until("the draft is listed", |a| a.mail.rects.iter().any(|r| r.0 == "mail:draft:0"));
    assert!(w.shows("Kept for later"));
    w.click("mail:draft:0");
    w.until("the draft opens", |a| a.mail.compose.is_some());
    assert_eq!(w.compose_field("subject"), "Kept for later");
    assert!(w.compose_field("body").contains("half a sentence"));
    // closing it again without a change asks nothing and keeps it
    w.esc();
    assert!(!w.compose_open());
    assert_eq!(w.drafts_on_disk().len(), 1);
    assert!(matches!(w.app.mail.local_view, Some(LocalView::Drafts(_))));
}

// spec: MAIL-130
#[test]
fn a_draft_is_saved_by_itself_after_a_pause_and_a_crash_leaves_it_in_drafts() {
    let (mut w, _smtp) = compose_world("autosave1", 10);
    w.press_text(Key::C, Modifiers::NONE, "c");
    w.typ("mail:compose:subject", "Autosaved");
    w.write_body("typed before the crash");
    assert!(w.drafts_on_disk().is_empty(), "not yet: the pause has not passed");
    w.until("the draft was saved by itself", |a| crate::mail::outbox::Outbox::new(&a.mail.root).list_drafts(None).len() == 1);
    // the program dies here: a new run finds it
    let root = w.app.mail.root.clone();
    let ob = crate::mail::outbox::Outbox::new(&root);
    let r = ob.recover(NOW, "2026-11-14").unwrap();
    assert_eq!(r, crate::mail::outbox::Recovery::default());
    let drafts = ob.list_drafts(None);
    assert_eq!(drafts.len(), 1);
    let (d, problems) = ob.load_draft(&drafts[0].account, &drafts[0].id).unwrap();
    assert!(problems.is_empty());
    assert_eq!(d.subject, "Autosaved");
    assert!(d.body.contains("typed before the crash"));
    // a new mail view announces what it finds
    let mut view = crate::mail::ui::MailView::new(root);
    view.open_store();
    let cfg = w.app.cfg.clone();
    let end = Instant::now() + test_dir::HANG_GUARD;
    while view.notices.iter().all(|n| !n.contains("unsent draft")) {
        view.tick(&cfg, true);
        assert!(Instant::now() < end, "the restored draft is announced: {:?}", view.notices);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(view.local_drafts.len(), 1);
}

// spec: MAIL-133, MAIL-136, MAIL-151
#[test]
fn a_mail_that_may_have_been_sent_waits_for_the_person_and_a_failed_one_can_be_retried() {
    let (mut w, smtp) = compose_world("unsure1", 0);
    smtp.state().drop_after_data = true;
    w.press_text(Key::C, Modifiers::NONE, "c");
    w.typ("mail:compose:to", "bob@x.de");
    w.typ("mail:compose:subject", "Did it go");
    w.write_body("hello");
    w.ctrl_enter();
    // the entry is Unsure on disk (and re-read while it was Sending) before the job's answer adds the notice: wait for both
    w.until("the mail is unsure and the notice is shown", |a| a.mail.local_items.iter().any(|i| i.state == OutState::Unsure) && a.mail.problems.iter().any(|p| p.contains("may have been sent")));
    assert_eq!(smtp.state().received.len(), 1, "it did arrive: nobody could have known");
    let acct = w.account.id.clone();
    w.click(&format!("mail:outbox:{acct}"));
    w.until("the entry is listed", |a| a.mail.rects.iter().any(|r| r.0 == "mail:outbox:0"));
    w.click("mail:outbox:0");
    w.frame(vec![]);
    assert!(w.shows("may have been sent") && w.shows("Check your Sent folder"), "the entry says what to do");
    // nothing resends it by itself
    for _ in 0..40 {
        w.frame(vec![]);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(smtp.state().received.len(), 1);
    // Send again is the person's choice
    smtp.state().drop_after_data = false;
    w.click("mail:outbox:send-again");
    w.until("sent again", |_| smtp.state().received.len() == 2);
    // a refused recipient: failed, with the server's words, retry sends
    smtp.state().fail_rcpt = Some("bob@x.de".into());
    w.press_text(Key::C, Modifiers::NONE, "c");
    w.typ("mail:compose:to", "bob@x.de");
    w.typ("mail:compose:subject", "Refused");
    w.write_body("hello");
    w.ctrl_enter();
    // the entry is Failed on disk before the job's answer (with the server's words) arrives: wait for both
    w.until("the mail failed and the server's words are shown", |a| a.mail.local_items.iter().any(|i| i.subject == "Refused" && i.state == OutState::Failed) && a.mail.problems.iter().any(|p| p.contains("550")));
    w.frame(vec![]);
    w.until("both entries listed", |a| a.mail.local_items.iter().filter(|i| i.state != OutState::Sent).count() >= 1);
    let i = w.app.mail.local_items.iter().filter(|i| i.account == acct).position(|i| i.subject == "Refused").unwrap();
    w.click(&format!("mail:outbox:{i}"));
    w.frame(vec![]);
    assert!(w.shows("was not sent") && w.shows("550"));
    smtp.state().fail_rcpt = None;
    w.click("mail:outbox:retry");
    w.until("the retry went out", |_| smtp.state().received.len() == 3);
}

// spec: MAIL-120, MAIL-121
#[test]
fn the_account_settings_have_the_sending_section_with_presets_and_test_connection_signs_in_to_smtp() {
    let mut w = W::new("smtp-dialog", false);
    // the account form with its Sending section is taller than 900 points since the dialogs have
    // more room between their items (NAV-042): the window is taller, so its buttons are not scrolled out
    w.size = Vec2::new(1500.0, 1300.0);
    let smtp = FakeSmtp::start(MailSecurity::ImplicitTls);
    let (settings, user) = {
        let g = smtp.state();
        (smtp.settings(), g.user.clone())
    };
    // like the real factory: the password is the one handed over (typed in the dialog), else
    // the keyring's, which the unsaved account does not have yet (MAIL-121)
    w.app.mail.smtp_factory = Arc::new(move |_, session| {
        let password = session.ok_or_else(|| crate::mail::imap_sync::NO_PASSWORD.to_string())?.expose().to_string();
        Ok(Arc::new(crate::mail::send::tests::TestSmtp { settings: settings.clone(), user: user.clone(), password, connects: std::sync::atomic::AtomicUsize::new(0) }) as Arc<dyn crate::mail::send::SmtpConnector>)
    });
    w.app.open_mail_settings();
    w.settle();
    w.click("md:add");
    w.typ("md:host", "localhost");
    w.typ("md:port", &w.server.port.to_string());
    w.typ("md:user", "ada");
    w.typ("md:password", PASSWORD);
    // the Sending section is folded; opening it shows the fields
    assert!(!w.has("md:smtp-host"));
    w.click("md:smtp-header");
    w.settle();
    w.typ("md:smtp-host", "localhost");
    w.typ("md:smtp-port", &smtp.port.to_string());
    w.typ("md:from-name", "Ada Lovelace");
    w.typ("md:from-addr", "ada@example.com");
    w.click("md:test");
    w.until("the test ends", |a| a.mail.tests.values().any(|t| matches!(t, TestState::Ok(_) | TestState::Failed(_))));
    let t = w.app.mail.tests.values().next().unwrap();
    assert!(
        matches!(t, TestState::Ok(m) if m.contains("Sending works")),
        "{}",
        match t {
            TestState::Failed(e) => e.clone(),
            TestState::Ok(m) => m.clone(),
            _ => "?".into(),
        }
    );
    assert!(smtp.state().received.is_empty(), "testing never sends a mail");
    assert!(smtp.commands().iter().all(|c| !c.starts_with("MAIL FROM") && !c.starts_with("DATA")), "{:?}", smtp.commands());
    assert!(smtp.commands().iter().any(|c| c.starts_with("AUTH")));
    // a wrong password for SMTP is told in words
    smtp.state().password = "other".into();
    w.click("md:test");
    w.until("the second test ends", |a| a.mail.tests.values().any(|t| matches!(t, TestState::Failed(_))));
    let TestState::Failed(e) = w.app.mail.tests.values().next().unwrap() else { unreachable!() };
    assert!(e.contains("Reading works") && e.contains("535"), "{e}");
    // Done saves the sending settings
    w.click("md:done");
    let a = &w.app.cfg.mail_accounts[0];
    assert_eq!((a.smtp_host.as_str(), a.smtp_port, a.from_name.as_str(), a.from_address.as_str()), ("localhost", smtp.port, "Ada Lovelace", "ada@example.com"));
}

// spec: MAIL-127, MAIL-128
#[test]
fn attachments_come_from_the_vault_and_notes_and_addresses_from_the_people_notes() {
    let (mut w, smtp) = compose_world("attach2", 0);
    std::fs::create_dir_all(w.dir.join("Adressbuch")).unwrap();
    std::fs::write(w.dir.join("Adressbuch/Dora Dobler.md"), "# Dora Dobler\n- E-mail: dora.dobler@people.example\n").unwrap();
    std::fs::write(w.dir.join("Plan.md"), "# The plan\n\n- Größe äöü\n").unwrap();
    std::fs::create_dir_all(w.dir.join("z_media")).unwrap();
    std::fs::write(w.dir.join("z_media/picture.png"), [0x89, b'P', b'N', b'G', 1, 2, 3]).unwrap();
    w.app.actions.push(crate::app::Action::Rescan);
    w.until("the vault is known to the mail view", |a| a.mail.vault.as_ref().is_some_and(|v| v.files.iter().any(|f| f.0 == "z_media/picture.png") && v.people.iter().any(|p| p.1 == "dora.dobler@people.example")));
    w.press_text(Key::C, Modifiers::NONE, "c");
    // a name from a people note is completed
    w.click("mail:compose:to");
    w.type_text("dobl");
    w.frame(vec![]);
    assert!(w.has("mail:suggest:0") && w.shows("dora.dobler@people.example"), "completed from the people notes");
    w.click("mail:suggest:0");
    assert!(w.compose_field("to").contains("Dora Dobler <dora.dobler@people.example>"), "{}", w.compose_field("to"));
    w.typ("mail:compose:subject", "Files");
    w.write_body("Hello");
    // a file of the vault, from its media folder
    w.click("mail:compose:att-vault");
    w.settle();
    w.type_text("picture");
    w.frame(vec![]);
    w.click("mail:picker:0");
    // a note, as markdown
    w.click("mail:compose:att-note");
    w.settle();
    w.type_text("plan");
    w.frame(vec![]);
    w.click("mail:picker:0");
    let atts = w.app.mail.compose.as_ref().unwrap().draft.attachments.clone();
    assert_eq!(atts.iter().map(|a| (a.name.as_str(), a.mime.as_str())).collect::<Vec<_>>(), vec![("picture.png", "image/png"), ("Plan.md", "text/markdown")]);
    assert_eq!(atts[0].data.as_slice(), &[0x89, b'P', b'N', b'G', 1, 2, 3]);
    assert_eq!(atts[1].data.as_slice(), "# The plan\n\n- Größe äöü\n".as_bytes());
    w.click("mail:compose:att-remove:0");
    assert_eq!(w.app.mail.compose.as_ref().unwrap().draft.attachments.len(), 1);
    w.click("mail:compose:send");
    w.until("sent", |_| smtp.state().received.len() == 1);
    let m = crate::mail::parse(&smtp.state().received[0].data);
    assert_eq!((m.attachments.len(), m.attachments[0].name.as_str(), m.attachments[0].mime.as_str()), (1, "Plan.md", "text/markdown"));
    assert!(m.to.contains("dora.dobler@people.example"));
    // a file that is not there is told, not attached
    w.press_text(Key::C, Modifiers::NONE, "c");
    w.typ("mail:compose:att-path", "/nonexistent/file.pdf");
    w.click("mail:compose:att-add");
    assert!(w.app.mail.compose.as_ref().unwrap().error.as_deref().is_some_and(|e| e.contains("nonexistent")));
    assert!(w.app.mail.compose.as_ref().unwrap().draft.attachments.is_empty());
}

/// A note with a comment and an own version, both holding SECRET.
const PRIVATE_NOTE: &str = "# Priv\nhello %%SECRET%%\n\n<!-- shale: mine -->\nSECRET2\n<!-- /shale: mine -->\nend\n";

// spec: MAIL-127, #1482
#[test]
fn mail_127_attach_note_says_how_many_comments_go_along_and_the_old_notice_for_the_versions_stays() {
    let (mut w, _smtp) = compose_world("attach-private", 0);
    std::fs::write(w.dir.join("Priv.md"), PRIVATE_NOTE).unwrap();
    std::fs::write(w.dir.join("Quiet.md"), "# Quiet\nnothing\n").unwrap();
    w.app.actions.push(crate::app::Action::Rescan);
    w.until("the vault knows the notes", |a| a.mail.vault.as_ref().is_some_and(|v| v.files.iter().any(|f| f.0 == "Priv.md") && v.files.iter().any(|f| f.0 == "Quiet.md")));
    w.press_text(Key::C, Modifiers::NONE, "c");
    for name in ["priv", "quiet"] {
        w.click("mail:compose:att-note");
        w.settle();
        w.type_text(name);
        w.frame(vec![]);
        w.click("mail:picker:0");
    }
    w.frame(vec![]);
    // the comment goes along; the own version was left out as before (OWN-020), so it is not counted
    assert!(w.shows("Priv.md: This note holds 1 comment. It is sent with the file."), "{:?}", w.texts);
    assert!(!w.shows("version of your own"), "{:?}", w.texts);
    assert!(w.shows("1 of your versions was not attached"), "the old notice is still there: {:?}", w.texts);
    // a note with nothing private has no line, and the text of the note is never painted
    assert!(!w.shows("Quiet.md: This note holds") && !w.shows("SECRET"), "{:?}", w.texts);
    // nothing was changed in the bytes
    let atts = w.app.mail.compose.as_ref().unwrap().draft.attachments.clone();
    let text = String::from_utf8(atts[0].data.to_vec()).unwrap();
    assert!(text.contains("%%SECRET%%") && !text.contains("SECRET2"), "{text:?}");
    w.frame(vec![]);
    assert!(Arc::ptr_eq(&atts[0].data, &w.app.mail.compose.as_ref().unwrap().draft.attachments[0].data));
    // removing the attachment removes its line
    w.click("mail:compose:att-remove:0");
    w.frame(vec![]);
    assert!(!w.shows("This note holds"), "{:?}", w.texts);
}

// spec: MAIL-127, MAIL-253, #1482, #1491
#[test]
fn mail_127_a_note_picked_from_disk_by_path_is_counted_with_its_versions_and_a_reopened_draft_says_it_again() {
    let (mut w, _smtp) = compose_world("attach-private-path", 0);
    let path = w.dir.join("Own.md");
    std::fs::write(&path, PRIVATE_NOTE).unwrap();
    w.press_text(Key::C, Modifiers::NONE, "c");
    w.typ("mail:compose:att-path", &path.display().to_string());
    w.click("mail:compose:att-add");
    w.settle();
    // the note holds private parts, so it is asked about first (MAIL-253); the whole note carries the person's versions too
    assert!(w.app.mail.compose.as_ref().unwrap().draft.attachments.is_empty());
    w.click("mail:compose:disk:0:whole");
    w.frame(vec![]);
    assert!(w.shows("Own.md: the whole note is attached, with 1 comment and 1 version of your own."), "{:?}", w.texts);
    assert!(!w.shows("SECRET"), "{:?}", w.texts);
    let draft = w.app.mail.compose.as_ref().unwrap().draft.clone();
    assert_eq!(draft.attachments[0].data.as_slice(), PRIVATE_NOTE.as_bytes(), "the bytes are the file");
    // a draft that is opened again
    w.app.mail.compose = Some(crate::mail::compose_ui::Compose::from_saved(draft, 0));
    w.frame(vec![]);
    assert!(w.shows("Own.md: the whole note is attached, with 1 comment and 1 version of your own."), "{:?}", w.texts);
    // the bytes of an attachment that is replaced are counted again
    w.app.mail.compose.as_mut().unwrap().draft.attachments[0].data = Arc::new(b"plain\n".to_vec());
    w.frame(vec![]);
    assert!(!w.shows("This note holds") && !w.shows("the whole note is attached"), "{:?}", w.texts);
}

/// A note with umlauts, a comment and an own version, all holding SECRET.
const ENCODED_NOTE: &str = "# Größe\nÄpfel, Übermut, Café, naïve, déjà vu, “quotes” – 5 €\nhello %%SECRET%%\n\n<!-- shale: mine -->\nSECRET2 äöü\n<!-- /shale: mine -->\nend ß\n";

/// The notes in other encodings of #1486, by file name: what is written to the vault and what the name is called in the picker.
fn encoded_notes() -> Vec<(&'static str, Vec<u8>)> {
    use crate::encoding::Charset;
    let damaged = ["Größe, Übergröße, Äpfel %%SECRET%% ".as_bytes(), &[0xff][..], " und mehr".as_bytes()].concat();
    vec![
        ("alpha.md", Charset::Windows1252.encode_single(ENCODED_NOTE).unwrap()),
        ("bravo.md", Charset::encode_utf16(PRIVATE_NOTE, true, true)),
        ("charlie.md", Charset::encode_utf16(PRIVATE_NOTE, false, true)),
        ("delta.md", Charset::encode_utf16(PRIVATE_NOTE, true, false)),
        ("echo.md", Charset::encode_utf16(PRIVATE_NOTE, false, false)),
        ("foxtrot.md", damaged),
    ]
}

/// "Attach note" for the note whose name starts with `query`, through the picker.
fn attach_note_by_picker(w: &mut W, query: &str) {
    w.click("mail:compose:att-note");
    w.settle();
    w.type_text(query);
    w.frame(vec![]);
    assert!(w.has("mail:picker:0"), "the picker offers the file {query}");
    w.click("mail:picker:0");
    w.frame(vec![]);
}

// spec: MAIL-127, OWN-020, #1486
// Put `from_utf8_lossy` back in `MailView::attach_from_vault` (or in `attach_note_checked`) and the umlauts are U+FFFD: this fails.
#[test]
fn mail_127_a_windows_1252_note_is_attached_as_whole_utf8_text_without_its_own_versions() {
    let (mut w, _smtp) = compose_world("attach-1252", 0);
    let (name, bytes) = encoded_notes().remove(0);
    std::fs::write(w.dir.join(name), &bytes).unwrap();
    w.app.actions.push(crate::app::Action::Rescan);
    w.until("the vault knows the note", |a| a.mail.vault.as_ref().is_some_and(|v| v.files.iter().any(|f| f.0 == name)));
    w.press_text(Key::C, Modifiers::NONE, "c");
    attach_note_by_picker(&mut w, "alpha");
    let c = w.app.mail.compose.as_ref().unwrap();
    assert!(c.error.is_none(), "{:?}", c.error);
    let text = String::from_utf8(c.draft.attachments[0].data.to_vec()).expect("UTF-8");
    assert!(!text.contains('\u{FFFD}'), "{text:?}");
    assert!(text.starts_with("# Größe\nÄpfel, Übermut, Café, naïve, déjà vu, “quotes” – 5 €\nhello %%SECRET%%\n"), "{text:?}");
    assert!(text.ends_with("end ß\n") && !text.contains("SECRET2") && !text.contains("shale: mine"), "{text:?}");
    assert!(w.shows("1 of your versions was not attached"), "{:?}", w.texts);
    assert_eq!(std::fs::read(w.dir.join(name)).unwrap(), bytes, "the file on disk is not changed");
}

// spec: MAIL-127, #1527
// Take `if v.cut {` away in the picker of `compose_ui.rs` (or set `cut` never) and the line is missing in every case: this fails;
// show the line only under `hits.is_empty()` and the case with hits fails; drop the condition and the case without `cut` fails.
#[test]
fn mail_127_a_cut_vault_list_says_so_in_both_pickers_with_hits_and_with_none() {
    let (mut w, _smtp) = compose_world("picker-cut", 0);
    std::fs::write(w.dir.join("Plan.md"), "# The plan\n").unwrap();
    w.app.actions.push(crate::app::Action::Rescan);
    w.until("the vault knows the note", |a| a.mail.vault.as_ref().is_some_and(|v| v.files.iter().any(|f| f.0 == "Plan.md")));
    w.press_text(Key::C, Modifiers::NONE, "c");
    let line = "files of this vault are searched. Any other file can be attached with a drag from the file list.";
    for (cut, button) in [(false, "mail:compose:att-vault"), (true, "mail:compose:att-vault"), (false, "mail:compose:att-note"), (true, "mail:compose:att-note")] {
        w.app.mail.vault.as_mut().unwrap().cut = cut;
        w.click(button);
        w.settle();
        w.type_text("plan");
        w.frame(vec![]);
        assert!(w.has("mail:picker:0"), "a hit for plan");
        assert_eq!(w.shows(line), cut, "with a hit, cut = {cut}, {button}");
        w.type_text("zzzzqq");
        w.frame(vec![]);
        assert!(!w.has("mail:picker:0"), "no hit");
        assert_eq!(w.shows(line), cut, "with no hit, cut = {cut}, {button}");
        w.app.mail.compose.as_mut().unwrap().picker = None;
        w.frame(vec![]);
    }
}

/// What the menu of the file list does for the file `rel` ("Attach to mail", MAIL-249), whether the mail view's list of vault files holds it or not.
fn attach_by_menu(w: &mut W, rel: &str) {
    w.app.actions.push(crate::app::Action::AttachToMail(PathBuf::from(rel)));
    w.frame(vec![]);
    w.frame(vec![]);
}

/// Make the mail view's list of vault files lack `name`, as a vault of more than 50,000 files does for the files after the first 50,000 (the list is not made again while the vault does not change).
fn forget_in_list(w: &mut W, name: &str) {
    let v = w.app.mail.vault.as_mut().expect("the mail view knows the vault");
    assert!(v.files.iter().any(|f| f.0 == name), "{name} was in the list");
    v.files.retain(|f| f.0 != name);
}

// spec: MAIL-127, OWN-020, MAIL-249, #1500
// Put `v.files.iter().any(|(f, n)| f == rel && *n)` back in `MailView::attach_from_vault` (instead of `vault::kind_of`): the note beyond the list keeps its own version and its check line, and the notice about what was left out is missing.
#[test]
fn mail_127_a_note_that_the_capped_list_lacks_is_attached_as_a_note_just_like_one_in_the_list() {
    let (mut w, _smtp) = compose_world("attach-beyond", 0);
    let text = "# Plan\nhello %%SECRET%%\n\n<!-- shale: mine -->\nSECRET2\n<!-- /shale: mine -->\nend\n\n<!-- shale: check 1 sha256-64 a=0123456789abcdef -->\n";
    std::fs::write(w.dir.join("Plan.md"), text).unwrap();
    w.app.actions.push(crate::app::Action::Rescan);
    w.until("the vault knows the note", |a| a.mail.vault.as_ref().is_some_and(|v| v.files.iter().any(|f| f.0 == "Plan.md")));
    w.press_text(Key::C, Modifiers::NONE, "c");
    // the note is in the list: the bytes and the notices to compare with
    attach_by_menu(&mut w, "Plan.md");
    assert_eq!(att_names(&w), ["Plan.md"]);
    let listed = compose_of(&w).draft.attachments[0].data.to_vec();
    let listed_notices = compose_of(&w).private_notices();
    let listed_said = compose_of(&w).notes.clone();
    assert!(!String::from_utf8_lossy(&listed).contains("SECRET2"), "the own version is left out");
    assert!(w.shows("1 of your versions was not attached"), "{:?}", w.texts);
    // the same note, now missing from the list
    let c = w.app.mail.compose.as_mut().unwrap();
    c.draft.attachments.clear();
    c.notes.clear();
    w.frame(vec![]);
    forget_in_list(&mut w, "Plan.md");
    attach_by_menu(&mut w, "Plan.md");
    assert!(compose_of(&w).error.is_none(), "{:?}", compose_of(&w).error);
    assert_eq!(att_names(&w), ["Plan.md"]);
    let beyond = compose_of(&w).draft.attachments[0].data.to_vec();
    assert_eq!(beyond, listed, "the same bytes as for a note in the list");
    assert_eq!(compose_of(&w).private_notices(), listed_notices, "the same notices of the comment");
    assert_eq!(compose_of(&w).notes, listed_said, "the same notice about what was left out");
    assert!(listed_notices.iter().any(|n| n == "Plan.md: This note holds 1 comment. It is sent with the file."), "{listed_notices:?}");
    assert!(w.shows("1 of your versions was not attached"), "{:?}", w.texts);
    let beyond = String::from_utf8(beyond).unwrap();
    assert!(!beyond.contains("SECRET2") && !beyond.contains("shale: check") && beyond.contains("%%SECRET%%"), "{beyond:?}");
    assert_eq!(std::fs::read_to_string(w.dir.join("Plan.md")).unwrap(), text, "the file on disk is not changed");
}

// spec: MAIL-127, OWN-020, #1500
// Same line as above: the note beyond the list with a marker without its partner is attached as a plain file, with the marker and the text after it.
#[test]
fn mail_127_a_note_beyond_the_list_with_a_marker_without_partner_is_not_attached_and_the_error_names_it() {
    let (mut w, _smtp) = compose_world("attach-beyond-bad", 0);
    std::fs::write(w.dir.join("Bad.md"), "# Bad\n<!-- shale: mine -->\nSECRET\n").unwrap();
    w.app.actions.push(crate::app::Action::Rescan);
    w.until("the vault knows the note", |a| a.mail.vault.as_ref().is_some_and(|v| v.files.iter().any(|f| f.0 == "Bad.md")));
    w.press_text(Key::C, Modifiers::NONE, "c");
    forget_in_list(&mut w, "Bad.md");
    attach_by_menu(&mut w, "Bad.md");
    let c = compose_of(&w);
    assert!(c.draft.attachments.is_empty(), "nothing is attached");
    let e = c.error.clone().unwrap_or_default();
    assert!(e.contains("“Bad”") && e.contains("line 2") && !e.contains("SECRET"), "{e}");
    assert!(!w.shows("SECRET"), "{:?}", w.texts);
}

// spec: MAIL-127, OWN-020, #1500
// Make the note test `name.ends_with(".md")` (case sensitive): `Plan.MD` goes as a plain file. Make it `ends_with(".md")` without the drawing test: `Draw.excalidraw.md` loses its version.
#[test]
fn mail_127_beyond_the_list_the_kind_comes_from_the_name_a_note_in_any_case_a_drawing_and_a_data_file_as_they_are() {
    let (mut w, _smtp) = compose_world("attach-beyond-kinds", 0);
    let files: [(&str, &[u8]); 3] = [("Plan.MD", PRIVATE_NOTE.as_bytes()), ("Draw.excalidraw.md", PRIVATE_NOTE.as_bytes()), ("data.csv", b"a,b\n%%x%%\n")];
    for (name, bytes) in files {
        std::fs::write(w.dir.join(name), bytes).unwrap();
    }
    w.app.actions.push(crate::app::Action::Rescan);
    w.until("the vault knows the files", |a| a.mail.vault.as_ref().is_some_and(|v| files.iter().all(|f| v.files.iter().any(|g| g.0 == f.0))));
    w.press_text(Key::C, Modifiers::NONE, "c");
    for (name, _) in files {
        forget_in_list(&mut w, name);
        attach_by_menu(&mut w, name);
    }
    let atts = compose_of(&w).draft.attachments.clone();
    assert_eq!(atts.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["Plan.MD", "Draw.excalidraw.md", "data.csv"], "{:?}", compose_of(&w).error);
    let plan = String::from_utf8(atts[0].data.to_vec()).unwrap();
    assert!(plan.contains("%%SECRET%%") && !plan.contains("SECRET2") && !plan.contains("shale: mine"), "Plan.MD is a note: {plan:?}");
    assert_eq!(atts[1].data.as_slice(), PRIVATE_NOTE.as_bytes(), "a drawing goes as it is");
    assert_eq!(atts[2].data.as_slice(), b"a,b\n%%x%%\n", "a data file goes as it is");
}

// spec: MAIL-127, OWN-020, #1486
// With `from_utf8_lossy` back, every one of these is attached (damaged, own versions not recognised): the error is missing and the attachment list is not empty.
// Without the NUL check of `compose::note_text`, the two files without a byte order mark are attached with their NUL bytes.
#[test]
fn mail_127_a_note_that_cannot_be_read_as_text_is_not_attached_and_says_so() {
    let (mut w, _smtp) = compose_world("attach-unreadable", 0);
    let notes = encoded_notes();
    for (name, bytes) in &notes[1..] {
        std::fs::write(w.dir.join(name), bytes).unwrap();
    }
    w.app.actions.push(crate::app::Action::Rescan);
    w.until("the vault knows the notes", |a| a.mail.vault.as_ref().is_some_and(|v| notes[1..].iter().all(|n| v.files.iter().any(|f| f.0 == n.0))));
    w.press_text(Key::C, Modifiers::NONE, "c");
    for (name, bytes) in &notes[1..] {
        attach_note_by_picker(&mut w, name.trim_end_matches(".md"));
        let c = w.app.mail.compose.as_ref().unwrap();
        assert!(c.draft.attachments.is_empty(), "{name}: nothing is attached");
        let e = c.error.clone().unwrap_or_default();
        assert!(e.contains(&format!("“{name}” was not attached")) && e.contains("Convert it to UTF-8, or attach it from disk as it is"), "{name}: {e}");
        assert!(w.shows(&format!("“{name}” was not attached")), "{name}: {:?}", w.texts);
        assert!(!w.shows("SECRET"), "{name}: the text is nowhere: {:?}", w.texts);
        assert_eq!(&std::fs::read(w.dir.join(name)).unwrap(), bytes, "{name}: the file on disk is not changed");
        // the picker stays open after a refusal, for another choice: close it before the next note
        let c = w.app.mail.compose.as_mut().unwrap();
        assert!(c.picker.take().is_some(), "{name}: the picker is still there");
        c.error = None;
        w.frame(vec![]);
    }
}

// spec: MAIL-127, #1486
// With `from_utf8_lossy` back in `Compose::refresh_private`, the UTF-16 files (with and without mark) get no line, and the damaged one gets none either.
#[test]
fn mail_127_a_note_from_disk_is_counted_in_utf16_too_and_a_note_nothing_reads_is_said_and_all_bytes_stay() {
    let (mut w, _smtp) = compose_world("attach-disk-encoded", 0);
    let notes = encoded_notes();
    w.press_text(Key::C, Modifiers::NONE, "c");
    for (name, bytes) in &notes {
        std::fs::write(w.dir.join(name), bytes).unwrap();
        let path = w.dir.join(name);
        w.typ("mail:compose:att-path", &path.display().to_string());
        w.click("mail:compose:att-add");
        w.settle();
        // every one of them is asked about first (MAIL-253); here the whole note is attached
        assert!(w.has("mail:compose:disk:0:whole"), "{name}: the question is open");
        w.click("mail:compose:disk:0:whole");
        w.frame(vec![]);
        let atts = w.app.mail.compose.as_ref().unwrap().draft.attachments.clone();
        assert_eq!(atts.last().unwrap().data.as_slice(), bytes.as_slice(), "{name}: the bytes are the file");
        assert!(!w.shows("SECRET"), "{name}: {:?}", w.texts);
        if *name == "foxtrot.md" {
            assert!(w.shows(&format!("{name}: Shale could not check this note for comments and versions of your own. It is sent as it is.")), "{:?}", w.texts);
        } else {
            assert!(w.shows(&format!("{name}: the whole note is attached, with 1 comment and 1 version of your own.")), "{name}: {:?}", w.texts);
        }
        // one attachment at a time, so that the window never grows past what it paints
        w.app.mail.compose.as_mut().unwrap().draft.attachments.clear();
        w.frame(vec![]);
    }
}

// ------------------------------------------------------------ MAIL-253: the question before a note from disk is attached

/// A second note with a comment, holding OTHER.
const OTHER_NOTE: &str = "# Other\n%%OTHER%% x\n";

/// The note `name` with `bytes` written into the vault folder, typed as a path and attached with the button: the question opens. Returns the path.
fn ask_by_path(w: &mut W, name: &str, bytes: &[u8]) -> PathBuf {
    let path = w.dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    // the window as it is now: an error that a test set without a frame moves the fields
    w.frame(vec![]);
    w.typ("mail:compose:att-path", &path.display().to_string());
    w.click("mail:compose:att-add");
    w.settle();
    path
}

fn compose_of(w: &W) -> &crate::mail::compose_ui::Compose {
    w.app.mail.compose.as_ref().expect("a compose window is open")
}

fn att_names(w: &W) -> Vec<String> {
    compose_of(w).draft.attachments.iter().map(|a| a.name.clone()).collect()
}

fn ask_names(w: &W) -> Vec<String> {
    compose_of(w).disk_asks.iter().map(|q| q.name().to_string()).collect()
}

/// Apply what the compose view would ask for, without a click (where two dialogs would lie over each other).
fn apply_out(w: &mut W, out: crate::mail::compose_ui::ComposeOut) {
    let cfg = w.app.cfg.clone();
    w.app.mail.apply_compose_out(&cfg, out);
}

// spec: MAIL-253, #1491
// Take out `.map(crate::mail::disk_note::judge)` and the `Ask` arm in `MailView::attach_from_disk` (attach every file at once): the first assertions fail.
// Make `answer_disk_note` take `whole()` for `DiskAnswer::Stripped`: the secret is in the attachment and the line says "the whole note".
#[test]
fn mail_253_a_note_from_disk_with_private_parts_asks_first_shows_them_and_each_choice_does_what_it_says() {
    let (mut w, _smtp) = compose_world("disk-ask", 0);
    w.press_text(Key::C, Modifiers::NONE, "c");
    let path = ask_by_path(&mut w, "Own.md", PRIVATE_NOTE.as_bytes());
    // nothing is attached before the click; the field is cleared because the file is waiting
    assert!(compose_of(&w).draft.attachments.is_empty());
    assert_eq!(ask_names(&w), ["Own.md"]);
    assert!(compose_of(&w).path.is_empty());
    // the window: the name, what the note holds, each part with its kind and lines and its text
    assert!(w.shows("What should go with this note?") && w.shows("Own.md"), "{:?}", w.texts);
    assert!(w.shows("It holds 1 comment and 1 version of your own."), "{:?}", w.texts);
    assert!(w.shows("Comment, line 2") && w.shows("Your version, lines 4 to 6"), "{:?}", w.texts);
    assert!(w.shows("%%SECRET%%") && w.shows("SECRET2"), "the text of the parts is shown: {:?}", w.texts);
    assert!(w.has("mail:compose:disk:0:strip") && w.has("mail:compose:disk:0:whole") && w.has("mail:compose:disk:0:cancel") && !w.has("mail:compose:disk:cancel-all"));
    // one click: the copy without them
    w.click("mail:compose:disk:0:strip");
    w.frame(vec![]);
    assert!(ask_names(&w).is_empty() && !w.has("mail:compose:disk:0:strip"), "the question is gone");
    let a = compose_of(&w).draft.attachments[0].clone();
    assert_eq!(a.choice, Some(crate::mail::compose::PrivateChoice::Stripped { comments: 1, versions: 1 }));
    let text = String::from_utf8(a.data.to_vec()).unwrap();
    assert!(text.starts_with("# Priv\nhello ") && text.contains("\nend\n") && !text.contains("SECRET") && !text.contains("shale"), "{text:?}");
    assert!(w.shows("Own.md: attached without 1 comment and 1 version of your own."), "{:?}", w.texts);
    assert!(!w.shows("SECRET") && !w.shows("This note holds"), "{:?}", w.texts);
    assert!(compose_of(&w).rev > 0, "the draft changed");
    assert_eq!(std::fs::read(&path).unwrap(), PRIVATE_NOTE.as_bytes(), "the file on disk is not changed");
    // one click: the whole note, the very bytes of the file
    ask_by_path(&mut w, "Own.md", PRIVATE_NOTE.as_bytes());
    w.click("mail:compose:disk:0:whole");
    w.frame(vec![]);
    let a = compose_of(&w).draft.attachments[1].clone();
    assert_eq!((a.data.as_slice(), a.choice), (PRIVATE_NOTE.as_bytes(), Some(crate::mail::compose::PrivateChoice::Whole)));
    assert!(w.shows("Own.md: the whole note is attached, with 1 comment and 1 version of your own."), "{:?}", w.texts);
    // one click: not at all
    ask_by_path(&mut w, "Own.md", PRIVATE_NOTE.as_bytes());
    w.click("mail:compose:disk:0:cancel");
    w.frame(vec![]);
    assert!(ask_names(&w).is_empty() && att_names(&w).len() == 2, "{:?}", att_names(&w));
    assert_eq!(std::fs::read(&path).unwrap(), PRIVATE_NOTE.as_bytes());
}

// spec: MAIL-253, #1491
// Make `answer_disk_note` read the file again (`read_for_attachment`) instead of using the question's bytes: the changed file is attached.
#[test]
fn mail_253_a_file_that_changed_on_disk_after_the_question_opened_attaches_the_bytes_that_were_read() {
    let (mut w, _smtp) = compose_world("disk-changed", 0);
    w.press_text(Key::C, Modifiers::NONE, "c");
    let path = ask_by_path(&mut w, "Own.md", PRIVATE_NOTE.as_bytes());
    std::fs::write(&path, "changed meanwhile\n").unwrap();
    w.click("mail:compose:disk:0:whole");
    w.frame(vec![]);
    assert_eq!(compose_of(&w).draft.attachments[0].data.as_slice(), PRIVATE_NOTE.as_bytes());
    ask_by_path(&mut w, "Own.md", PRIVATE_NOTE.as_bytes());
    std::fs::write(&path, "changed again, %%SECRET%%\n").unwrap();
    w.click("mail:compose:disk:0:strip");
    w.frame(vec![]);
    let text = String::from_utf8(compose_of(&w).draft.attachments[1].data.to_vec()).unwrap();
    assert!(text.starts_with("# Priv\n") && !text.contains("SECRET") && !text.contains("changed"), "{text:?}");
}

// spec: MAIL-253, #1491
// Make `attach_from_disk` set `c.error` inside the loop (before the later files are attached): the error of the first file is cleared by `touch`.
// Replace `c.disk_asks.push(q)` by `c.disk_asks = vec![q]`: the second picked note replaces the first.
#[test]
fn mail_253_several_files_get_a_choice_each_plain_ones_attach_at_once_and_no_error_is_hidden() {
    let (mut w, _smtp) = compose_world("disk-several", 0);
    for (name, text) in [("Plain.md", "# Plain\n"), ("Own.md", PRIVATE_NOTE), ("Other.md", OTHER_NOTE)] {
        std::fs::write(w.dir.join(name), text).unwrap();
    }
    let files = vec![w.dir.join("missing.bin"), w.dir.join("Plain.md"), w.dir.join("Own.md"), w.dir.join("Other.md")];
    w.app.pick = crate::file_picker::Host::with_native(Arc::new(Answers(files)));
    w.press_text(Key::C, Modifiers::NONE, "c");
    w.click("mail:compose:att-browse");
    w.until("the two questions are open", |a| a.mail.compose.as_ref().is_some_and(|c| c.disk_asks.len() == 2));
    w.settle();
    assert_eq!(att_names(&w), ["Plain.md"], "the plain note is attached at once");
    assert!(compose_of(&w).error.as_deref().is_some_and(|e| e.contains("missing.bin")), "the error of the first file is not hidden: {:?}", compose_of(&w).error);
    assert_eq!(ask_names(&w), ["Own.md", "Other.md"]);
    assert!(w.shows("Do not attach any of them") && w.has("mail:compose:disk:1:strip") && w.shows("OTHER") && w.shows("SECRET2"), "{:?}", w.texts);
    // a choice each: the second one without its comment, then the first one whole
    w.click("mail:compose:disk:1:strip");
    w.frame(vec![]);
    assert_eq!((att_names(&w), ask_names(&w)), (vec!["Plain.md".to_string(), "Other.md".to_string()], vec!["Own.md".to_string()]));
    w.click("mail:compose:disk:0:whole");
    w.frame(vec![]);
    let atts = compose_of(&w).draft.attachments.clone();
    assert_eq!(atts.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["Plain.md", "Other.md", "Own.md"]);
    use crate::mail::compose::PrivateChoice;
    assert_eq!(atts.iter().map(|a| a.choice).collect::<Vec<_>>(), [None, Some(PrivateChoice::Stripped { comments: 1, versions: 0 }), Some(PrivateChoice::Whole)]);
    assert_eq!(atts[1].data.as_slice(), "# Other\n x\n".as_bytes());
    // more files picked while a question is open join the list; one button leaves out all that are open
    let (own, other) = (w.dir.join("Own.md"), w.dir.join("Other.md"));
    apply_out(&mut w, crate::mail::compose_ui::ComposeOut { attach_files: vec![own], ..Default::default() });
    apply_out(&mut w, crate::mail::compose_ui::ComposeOut { attach_files: vec![other], ..Default::default() });
    assert_eq!(ask_names(&w), ["Own.md", "Other.md"]);
    w.settle();
    w.click("mail:compose:disk:cancel-all");
    w.frame(vec![]);
    assert!(ask_names(&w).is_empty() && att_names(&w).len() == 3, "{:?}", att_names(&w));
}

// spec: MAIL-253, #1491
// Take out the `undecided_words` test at the top of `compose_send` (and of `compose_queue`, `compose_close`): the mail goes out with a question open, or the window closes.
// Take out the `if let Some(c) = self.compose.as_mut().filter(|c| before.is_some() && c.error == before)` block in `apply_disk_answers`: the refusal stays after Cancel.
#[test]
fn mail_253_while_a_question_is_open_the_mail_cannot_be_sent_or_closed_and_after_the_answer_it_can() {
    use crate::mail::compose_ui::{Ask, ComposeOut};
    let (mut w, smtp) = compose_world("disk-send", 1);
    w.press_text(Key::C, Modifiers::NONE, "c");
    w.typ("mail:compose:to", "bob@x.de");
    w.typ("mail:compose:subject", "Plans");
    w.write_body("Hello Bob");
    ask_by_path(&mut w, "Own.md", PRIVATE_NOTE.as_bytes());
    let said = "Decide first what is attached of “Own.md”.";
    // the button is disabled and says why
    w.click("mail:compose:send");
    assert!(w.compose_open() && w.items().is_empty() && smtp.state().commands.is_empty());
    // the shortcut
    w.ctrl_enter();
    assert!(w.compose_open() && w.items().is_empty() && smtp.state().commands.is_empty());
    assert_eq!(compose_of(&w).error.as_deref(), Some(said));
    assert!(w.shows(said), "said in the compose window: {:?}", w.texts);
    // "Send anyway"
    w.app.mail.compose.as_mut().unwrap().error = None;
    w.app.mail.compose.as_mut().unwrap().ask = Some(Ask::Confirm(vec![crate::mail::compose::Confirm::NoBody]));
    apply_out(&mut w, ComposeOut { confirm_yes: true, ..Default::default() });
    assert!(w.compose_open() && w.items().is_empty() && smtp.state().commands.is_empty());
    assert_eq!(compose_of(&w).error.as_deref(), Some(said));
    w.app.mail.compose.as_mut().unwrap().ask = None;
    // closing
    w.app.mail.compose.as_mut().unwrap().error = None;
    apply_out(&mut w, ComposeOut { close: true, ..Default::default() });
    assert!(w.compose_open() && compose_of(&w).ask.is_none(), "the window did not close and asked nothing else");
    assert_eq!(compose_of(&w).error.as_deref(), Some(said));
    // leaving the question out takes its refusal away; any other error stays
    apply_out(&mut w, ComposeOut { disk_answer: Some((0, crate::mail::compose_ui::DiskAnswer::Cancel)), ..Default::default() });
    assert!(ask_names(&w).is_empty() && compose_of(&w).error.is_none(), "the refusal went with the question: {:?}", compose_of(&w).error);
    ask_by_path(&mut w, "Own.md", PRIVATE_NOTE.as_bytes());
    let missing = w.dir.join("missing.bin");
    apply_out(&mut w, ComposeOut { attach_files: vec![missing], ..Default::default() });
    assert!(compose_of(&w).error.as_deref().is_some_and(|e| e.contains("missing.bin")));
    apply_out(&mut w, ComposeOut { disk_cancel_all: true, ..Default::default() });
    assert!(ask_names(&w).is_empty() && compose_of(&w).error.as_deref().is_some_and(|e| e.contains("missing.bin")), "another error stays");
    ask_by_path(&mut w, "Own.md", PRIVATE_NOTE.as_bytes());
    // the answer, and then the mail goes (the choice is in it)
    w.click("mail:compose:disk:0:strip");
    w.frame(vec![]);
    w.ctrl_enter();
    w.until("sent", |_| smtp.state().received.len() == 1);
    let m = crate::mail::parse(&smtp.state().received[0].data);
    assert_eq!(m.attachments.len(), 1);
    assert!(!String::from_utf8_lossy(&m.attachments[0].data).contains("SECRET"), "the copy without the parts went");
}

// spec: MAIL-253, #1491
// Make the Enter of the path field attach (call `answer_disk_note` for the first question when a question opens): the attachment list is not empty after Enter.
// Take out `.lock_focus(c.disk_asks.is_empty())` in `compose_view` (use `.lock_focus(true)`): Tab stops in the text of the mail and never reaches the buttons.
#[test]
fn mail_253_enter_attaches_nothing_tab_reaches_every_button_and_esc_leaves_the_note_out() {
    let (mut w, _smtp) = compose_world("disk-keys", 0);
    w.press_text(Key::C, Modifiers::NONE, "c");
    let path = w.dir.join("Own.md");
    std::fs::write(&path, PRIVATE_NOTE).unwrap();
    w.typ("mail:compose:att-path", &path.display().to_string());
    w.press(Key::Enter, Modifiers::NONE);
    w.settle();
    assert_eq!(ask_names(&w), ["Own.md"], "Enter in the path field opened the question");
    for _ in 0..3 {
        w.press(Key::Enter, Modifiers::NONE);
    }
    assert!(compose_of(&w).draft.attachments.is_empty() && ask_names(&w) == ["Own.md"], "Enter attaches nothing");
    // Tab walks to every button of the question
    let mut reached = std::collections::BTreeSet::new();
    for _ in 0..200 {
        w.press(Key::Tab, Modifiers::NONE);
        let Some(id) = w.ctx.memory(|m| m.focused()) else { continue };
        let Some(r) = w.ctx.read_response(id) else { continue };
        for which in ["strip", "whole", "cancel"] {
            if r.rect == w.rect(&format!("mail:compose:disk:0:{which}")) {
                reached.insert(which);
            }
        }
    }
    assert_eq!(reached.len(), 3, "reached: {reached:?}");
    assert!(compose_of(&w).draft.attachments.is_empty(), "no Tab or Enter attached anything");
    // back to a button of the question: Esc on a widget beside the panes is not the mail's (NAV-032)
    let on_cancel = |w: &W| w.ctx.memory(|m| m.focused()).and_then(|id| w.ctx.read_response(id)).is_some_and(|r| r.rect == w.rect("mail:compose:disk:0:cancel"));
    for _ in 0..200 {
        if on_cancel(&w) {
            break;
        }
        w.press(Key::Tab, Modifiers::NONE);
    }
    assert!(on_cancel(&w), "Tab came back to the question");
    // Esc: the note is left out, the window stays
    w.esc();
    assert!(w.compose_open() && ask_names(&w).is_empty() && compose_of(&w).draft.attachments.is_empty());
    assert!(!w.has("mail:compose:disk:0:whole"));
}

// spec: MAIL-253, #1491
// Take out `c.crypting.is_none()` in `answer_disk_note` (and the `enabled` of the buttons): the click decides while signing runs.
#[test]
fn mail_253_nothing_is_decided_while_signing_or_encrypting_runs() {
    let (mut w, _smtp) = compose_world("disk-crypting", 0);
    w.press_text(Key::C, Modifiers::NONE, "c");
    ask_by_path(&mut w, "Own.md", PRIVATE_NOTE.as_bytes());
    w.app.mail.compose.as_mut().unwrap().crypting = Some(Arc::new(std::sync::atomic::AtomicBool::new(false)));
    w.frame(vec![]);
    w.click("mail:compose:disk:0:whole");
    apply_out(&mut w, crate::mail::compose_ui::ComposeOut { disk_answer: Some((0, crate::mail::compose_ui::DiskAnswer::Whole)), ..Default::default() });
    assert!(compose_of(&w).draft.attachments.is_empty() && ask_names(&w) == ["Own.md"]);
    w.app.mail.compose.as_mut().unwrap().crypting = None;
    w.frame(vec![]);
    w.click("mail:compose:disk:0:whole");
    assert_eq!(att_names(&w), ["Own.md"]);
}

// spec: MAIL-253, #1491
// Take out the `stop.store(true, Ordering::SeqCst)` block in `attach_from_disk`: the job is not stopped. Take out `.filter(|_| added)`: it is stopped by files that all failed.
// Take out `std::mem::take(&mut c.stopped_by_files)` in `queue_failed` (use `false`): the words are "Cancelled." instead.
#[test]
fn mail_253_files_that_arrive_while_signing_stop_the_sending() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let (mut w, _smtp) = compose_world("disk-sign", 0);
    w.press_text(Key::C, Modifiers::NONE, "c");
    std::fs::write(w.dir.join("Own.md"), PRIVATE_NOTE).unwrap();
    std::fs::write(w.dir.join("Plain.md"), "# Plain\n").unwrap();
    let flag = Arc::new(AtomicBool::new(false));
    w.app.mail.compose.as_mut().unwrap().crypting = Some(flag.clone());
    let pick = |w: &mut W, name: &str| {
        let p = w.dir.join(name);
        apply_out(w, crate::mail::compose_ui::ComposeOut { attach_files: vec![p], ..Default::default() });
    };
    // every file failed to read: the job goes on
    pick(&mut w, "missing.bin");
    assert!(!flag.load(Ordering::SeqCst) && !compose_of(&w).stopped_by_files);
    // a question
    pick(&mut w, "Own.md");
    assert!(flag.load(Ordering::SeqCst) && compose_of(&w).stopped_by_files);
    assert_eq!(ask_names(&w), ["Own.md"]);
    // a plain file
    flag.store(false, Ordering::SeqCst);
    pick(&mut w, "Plain.md");
    assert!(flag.load(Ordering::SeqCst));
    assert_eq!(att_names(&w), ["Plain.md"]);
    // the job ends with its own "Cancelled.": the window says why instead, once
    let words = "Files were added while the mail was being signed or encrypted, so it was not sent. Look at them and send again.";
    w.app.mail.compose.as_mut().unwrap().crypting = None;
    w.app.mail.queue_failed("Cancelled.".into());
    assert_eq!(compose_of(&w).error.as_deref(), Some(words));
    w.frame(vec![]);
    assert!(w.shows(words), "{:?}", w.texts);
    assert!(compose_of(&w).disk_asks.len() == 1, "the question is open");
    w.app.mail.queue_failed("Cancelled.".into());
    assert_eq!(compose_of(&w).error.as_deref(), Some("Cancelled."));
}

/// A compose window with a mail written and one question open, as a job that signs would have left it; and the mail queued from that draft, as the job does.
fn late_files_world(tag: &str) -> (W, crate::mail::outbox::Item, FakeSmtp) {
    let (mut w, smtp) = compose_world(tag, 10);
    w.press_text(Key::C, Modifiers::NONE, "c");
    w.typ("mail:compose:to", "bob@x.de");
    w.typ("mail:compose:subject", "Plans");
    w.write_body("Hello Bob");
    ask_by_path(&mut w, "Own.md", PRIVATE_NOTE.as_bytes());
    let att = crate::mail::compose::Att { name: "a.txt".into(), mime: "text/plain".into(), data: Arc::new(b"x".to_vec()), ..Default::default() };
    w.app.mail.compose.as_mut().unwrap().draft.attachments.push(att);
    let ob = w.app.mail.outbox.clone().unwrap();
    let acct = w.app.cfg.mail_accounts[0].clone();
    let draft = compose_of(&w).draft.clone();
    let item = crate::mail::send::queue_draft(&ob, &acct, &draft, 10, crate::time::now(), &crate::today::today_string()).unwrap();
    let c = w.app.mail.compose.as_mut().unwrap();
    c.crypting = Some(Arc::new(std::sync::atomic::AtomicBool::new(true)));
    c.stopped_by_files = true;
    (w, item, smtp)
}

// spec: MAIL-253, #1491
// Take out the `ob.undo(…)` branch in `MailView::queued_ok` (call `finish_queued` at once): the window closes and the question is lost.
#[test]
fn mail_253_a_mail_queued_after_files_arrived_is_taken_back_and_the_window_stays_as_it_is() {
    let (mut w, item, smtp) = late_files_world("disk-late");
    assert_eq!(w.items().len(), 1, "the job queued it");
    w.app.mail.queued_ok(item.clone());
    assert!(w.compose_open() && ask_names(&w) == ["Own.md"], "the window stays with its question");
    assert!(w.items().is_empty(), "the outbox has no entry for it any more");
    let words = "Files were added while the mail was being signed or encrypted, so it was not sent. Look at them and send again.";
    assert_eq!(compose_of(&w).error.as_deref(), Some(words));
    w.frame(vec![]);
    assert!(w.shows(words), "{:?}", w.texts);
    assert!(smtp.state().commands.is_empty() && smtp.state().received.is_empty(), "nothing reached the server");
    // the draft is in Drafts again, and the window saves over it
    let ob = w.app.mail.outbox.clone().unwrap();
    assert!(ob.load_draft(&item.account, &item.id).is_ok());
    w.app.mail.compose.as_mut().unwrap().crypting = None;
    w.app.mail.compose.as_mut().unwrap().draft.subject = "Plans, later".into();
    w.app.mail.compose.as_mut().unwrap().touch();
    assert!(w.app.mail.compose_save());
    assert_eq!(ob.load_draft(&item.account, &item.id).unwrap().0.subject, "Plans, later");
}

// spec: MAIL-253, MAIL-130, #1458
// Take out the `c.touch();` before the words in the `None` arm of `queued_ok`: the window counts as saved (the save before the job), `unsaved()` is false, `flush_draft` writes nothing
// and the draft cannot be loaded. Put it after `c.error = …`: the touch clears the words.
#[test]
fn mail_253_a_queued_mail_whose_entry_cannot_be_read_leaves_the_window_unsaved_so_that_the_text_is_saved_again() {
    let (mut w, item, smtp) = late_files_world("disk-late-damaged");
    let entry = w.app.mail.root.join("outbox").join(&item.account).join(format!("{}.json", item.id));
    std::fs::write(&entry, b"{ damaged").unwrap();
    let damaged = std::fs::read(&entry).unwrap();
    // the state after the save of #1458 just before the job: the draft is on disk as the window has it
    {
        let c = w.app.mail.compose.as_mut().unwrap();
        c.saved_rev = Some(c.rev);
    }
    assert!(!compose_of(&w).unsaved());
    w.app.mail.queued_ok(item.clone());
    assert!(w.compose_open(), "the window stays");
    let words = "Shale could not tell whether the mail was sent.";
    assert!(compose_of(&w).error.as_deref().is_some_and(|e| e.starts_with(words)), "{:?}", compose_of(&w).error);
    assert!(compose_of(&w).unsaved(), "the text is in no draft any more: it counts as changed");
    // closing the app: the flush writes it, and the words stay
    assert_eq!(w.app.mail.flush_draft(), Ok(()));
    assert!(!compose_of(&w).unsaved());
    assert!(compose_of(&w).error.as_deref().is_some_and(|e| e.starts_with(words)), "the save does not take the words away: {:?}", compose_of(&w).error);
    let ob = w.app.mail.outbox.clone().unwrap();
    let (d, problems) = ob.load_draft(&item.account, &item.id).unwrap();
    assert!(problems.is_empty(), "{problems:?}");
    let window = compose_of(&w).draft.clone();
    assert_eq!((d.subject.as_str(), d.body.as_str(), d.attachments.len()), (window.subject.as_str(), window.body.as_str(), window.attachments.len()));
    assert!(d.body.contains("Hello Bob"), "{:?}", d.body);
    assert_eq!(std::fs::read(&entry).unwrap(), damaged, "the damaged entry is as it was, byte for byte");
    w.frame(vec![]);
    assert!(w.shows(words), "{:?}", w.texts);
    assert!(smtp.state().commands.is_empty() && smtp.state().received.is_empty(), "nothing reached the server");
}

// spec: MAIL-253, #1491
// Take out the `self.notices.push(…)` in `queued_ok`: the window closes with nothing said. Make it call `queue_failed` whatever `undo` says: the window claims it was not sent.
#[test]
fn mail_253_a_mail_that_is_already_on_its_way_is_not_claimed_unsent_and_says_what_it_went_without() {
    for state in ["sending", "sent"] {
        let (mut w, item, _smtp) = late_files_world(&format!("disk-gone-{state}"));
        let ob = w.app.mail.outbox.clone().unwrap();
        let later = crate::time::now() + 100;
        ob.begin_send(&item.account, &item.id, later).unwrap();
        if state == "sent" {
            ob.finish(&item.account, &item.id, crate::mail::outbox::Outcome::Sent, later).unwrap();
        }
        w.app.mail.queued_ok(item);
        assert!(!w.compose_open(), "{state}: the window is done");
        assert_eq!(w.app.mail.notices.last().map(String::as_str), Some("The mail was already on its way and went without the files you added last."), "{state}");
    }
}

// spec: MAIL-253, #1491
// Take out the `ob.list(…)` state in `queued_ok` (decide by the answer of `undo` alone): the window closes and says the mail was on its way, though it was never sent.
// Take out the `c.touch()` there: the next autosave does not write the draft.
#[test]
fn mail_253_an_undo_that_fails_after_it_marked_the_entry_is_still_a_mail_taken_back() {
    let (mut w, item, smtp) = late_files_world("disk-undo-fails");
    let ob = w.app.mail.outbox.clone().unwrap();
    // the attachment file of the queued mail is gone: `undo` marks the entry Undone and then cannot read it
    let file = w.app.mail.root.join("outbox").join(&item.account).join(format!("{}.att", item.id)).join(&item.draft.attachments[0].file);
    assert!(file.is_file(), "{}", file.display());
    std::fs::remove_file(&file).unwrap();
    w.app.mail.queued_ok(item.clone());
    assert!(w.app.mail.notices.is_empty(), "{:?}", w.app.mail.notices);
    assert!(w.compose_open() && ask_names(&w) == ["Own.md"], "the window stays with its question");
    assert_eq!(ob.list(None).iter().map(|i| i.state).collect::<Vec<_>>(), [crate::mail::outbox::State::Undone], "the entry was marked");
    assert!(compose_of(&w).error.as_deref().is_some_and(|e| e.starts_with("Files were added while the mail was being signed")));
    assert!(smtp.state().commands.is_empty());
    // autosave would write it: the window counts as unsaved
    assert!(compose_of(&w).unsaved() && compose_of(&w).last_edit.is_some());
    assert!(w.app.mail.compose_save());
    assert_eq!(ob.load_draft(&item.account, &item.id).unwrap().0.subject, "Plans");
}

// spec: MAIL-253, MAIL-134, #1507
// Take out the `Undone` arm of `Outbox::queue`: the second queue is refused and the window can never send the mail.
#[test]
fn mail_253_the_window_of_an_undo_that_failed_after_the_mark_sends_the_mail_once() {
    let (mut w, item, _smtp) = late_files_world("disk-undo-then-send");
    let ob = w.app.mail.outbox.clone().unwrap();
    std::fs::remove_file(w.app.mail.root.join("outbox").join(&item.account).join(format!("{}.att", item.id)).join(&item.draft.attachments[0].file)).unwrap();
    w.app.mail.queued_ok(item.clone());
    assert_eq!(ob.list(None).iter().map(|i| i.state).collect::<Vec<_>>(), [crate::mail::outbox::State::Undone]);
    // the window sends again the normal way
    let acct = w.app.cfg.mail_accounts[0].clone();
    let draft = compose_of(&w).draft.clone();
    let now = crate::time::now();
    let queued = crate::mail::send::queue_draft(&ob, &acct, &draft, 0, now, &crate::today::today_string()).unwrap();
    assert_eq!(queued.state, crate::mail::outbox::State::Queued);
    assert_eq!(ob.list(None).len(), 1);
    assert!(w.drafts_on_disk().is_empty());
    assert!(ob.begin_send(&item.account, &item.id, now).is_ok());
    assert!(ob.begin_send(&item.account, &item.id, now).is_err(), "it goes out once");
}

// spec: MAIL-254, #1512
// Take out the `Found::Unreadable(p, why) => return Err(cannot_read(&p, &why)),` arm of `Outbox::queue`: the window queues over the damaged entry and closes.
#[test]
fn mail_254_a_window_whose_mail_has_an_entry_that_cannot_be_read_says_why_keeps_everything_and_sends_nothing() {
    let (mut w, smtp) = compose_world("entry-damaged", 0);
    w.press_text(Key::C, Modifiers::NONE, "c");
    w.typ("mail:compose:to", "bob@x.de");
    w.typ("mail:compose:subject", "Plans");
    w.write_body("Hello Bob");
    let att = crate::mail::compose::Att { name: "a.txt".into(), mime: "text/plain".into(), data: Arc::new(b"x".to_vec()), ..Default::default() };
    w.app.mail.compose.as_mut().unwrap().draft.attachments.push(att);
    let (account, id) = {
        let d = &compose_of(&w).draft;
        (d.account.clone(), d.id.clone())
    };
    let json = w.app.mail.root.join("outbox").join(&account).join(format!("{id}.json"));
    std::fs::create_dir_all(json.parent().unwrap()).unwrap();
    std::fs::write(&json, b"{ not json").unwrap();
    w.click("mail:compose:send");
    assert!(w.compose_open(), "the window stays");
    let error = compose_of(&w).error.clone().unwrap_or_default();
    assert!(error.contains("cannot read") && error.contains("Look in Sent") && error.contains(&json.display().to_string()), "{error}");
    w.frame(vec![]);
    assert!(w.shows("Look in Sent"), "{:?}", w.texts);
    assert!(compose_of(&w).draft.body.contains("Hello Bob") && compose_of(&w).draft.attachments.len() == 1);
    assert_eq!(std::fs::read(&json).unwrap(), b"{ not json", "the entry is as it was");
    for _ in 0..20 {
        w.frame(vec![]);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(smtp.state().received.is_empty() && smtp.state().commands.is_empty(), "nothing went out");
}

// spec: MAIL-253, #1491
// Take out the `stopped_by_files` test at the top of `queued_ok`: a mail that was queued as usual is taken back again.
#[test]
fn mail_253_a_mail_queued_with_no_file_added_meanwhile_finishes_the_window_as_before() {
    let (mut w, item, _smtp) = late_files_world("disk-plain");
    w.app.mail.compose.as_mut().unwrap().stopped_by_files = false;
    w.app.mail.queued_ok(item);
    assert!(!w.compose_open() && w.items().len() == 1);
}

// spec: MAIL-253, #1491
// Make `answer_disk_note` remove the question before `add_attachment` is tried: a file over the limit is lost with its error.
#[test]
fn mail_253_a_file_that_does_not_fit_stays_in_the_window_with_the_error_said_there() {
    let (mut w, _smtp) = compose_world("disk-limit", 0);
    w.press_text(Key::C, Modifiers::NONE, "c");
    ask_by_path(&mut w, "Own.md", PRIVATE_NOTE.as_bytes());
    let rest = 50;
    let big = crate::mail::compose::Att { name: "big.bin".into(), mime: "application/octet-stream".into(), data: Arc::new(vec![0u8; crate::mail::compose::MAX_ATTACHMENTS_TOTAL - rest]), ..Default::default() };
    w.app.mail.compose.as_mut().unwrap().draft.attachments.push(big);
    w.click("mail:compose:disk:0:whole");
    // (the window of the question grows to the line of the error)
    w.settle();
    assert_eq!((att_names(&w), ask_names(&w)), (vec!["big.bin".to_string()], vec!["Own.md".to_string()]), "the whole note (80 bytes) does not fit");
    assert!(w.shows("The attachments together may not be bigger than 25 MB"), "said in the window: {:?}", w.texts);
    // the copy without the parts (about 19 bytes) fits
    w.click("mail:compose:disk:0:strip");
    w.frame(vec![]);
    assert_eq!((att_names(&w), ask_names(&w)), (vec!["big.bin".to_string(), "Own.md".to_string()], Vec::<String>::new()));
}

// spec: MAIL-253, #1491
// Make `Compose::undecided_words` ignore `disk_asks` for the draft (put the undecided file into `draft.attachments`): the saved draft would hold it; the first assertion fails.
// Take out `choice` of the serialized `Att` (`skip`): the reopened draft has no choice and no line.
#[test]
fn mail_253_a_saved_and_reopened_draft_does_not_ask_again_and_keeps_its_line() {
    let (mut w, _smtp) = compose_world("disk-reopen", 0);
    w.press_text(Key::C, Modifiers::NONE, "c");
    w.typ("mail:compose:subject", "Saved");
    ask_by_path(&mut w, "Own.md", PRIVATE_NOTE.as_bytes());
    assert!(w.app.mail.compose_save());
    let (account, id) = {
        let d = &compose_of(&w).draft;
        (d.account.clone(), d.id.clone())
    };
    let (saved, _) = w.app.mail.outbox.clone().unwrap().load_draft(&account, &id).unwrap();
    assert!(saved.attachments.is_empty(), "a draft saved while a question is open holds no undecided file");
    w.click("mail:compose:disk:0:strip");
    w.frame(vec![]);
    assert!(w.app.mail.compose_save());
    w.app.mail.compose = None;
    w.app.mail.open_draft(&account, &id);
    w.settle();
    assert!(ask_names(&w).is_empty(), "no file is asked about again");
    let a = compose_of(&w).draft.attachments[0].clone();
    assert_eq!(a.choice, Some(crate::mail::compose::PrivateChoice::Stripped { comments: 1, versions: 1 }));
    assert!(!String::from_utf8_lossy(&a.data).contains("SECRET"));
    assert!(w.shows("Own.md: attached without 1 comment and 1 version of your own."), "{:?}", w.texts);
}

// spec: MAIL-253, MAIL-127, #1491
// Make `attach_from_vault` call `attach_from_disk`: the vault note is asked about.
#[test]
fn mail_253_a_note_from_the_vault_picker_is_not_asked_about() {
    let (mut w, _smtp) = compose_world("disk-vault", 0);
    std::fs::write(w.dir.join("Priv.md"), PRIVATE_NOTE).unwrap();
    w.app.actions.push(crate::app::Action::Rescan);
    w.until("the vault knows the note", |a| a.mail.vault.as_ref().is_some_and(|v| v.files.iter().any(|f| f.0 == "Priv.md")));
    w.press_text(Key::C, Modifiers::NONE, "c");
    w.click("mail:compose:att-vault");
    w.settle();
    w.type_text("priv");
    w.frame(vec![]);
    w.click("mail:picker:0");
    w.frame(vec![]);
    assert_eq!(att_names(&w), ["Priv.md"]);
    assert!(ask_names(&w).is_empty() && compose_of(&w).draft.attachments[0].choice.is_none());
    assert!(w.shows("1 of your versions was not attached"), "the old notice is as before: {:?}", w.texts);
}

// spec: MAIL-253, #1491
// Put the text of a part into `rec(rects, format!(…))`, the title, or `q.error`: the secret is in a key or a title.
#[test]
fn mail_253_the_text_of_a_part_is_painted_only_as_the_part_and_in_no_title_key_error_or_line() {
    let (mut w, _smtp) = compose_world("disk-nosecret", 0);
    w.press_text(Key::C, Modifiers::NONE, "c");
    ask_by_path(&mut w, "Own.md", PRIVATE_NOTE.as_bytes());
    let c = compose_of(&w);
    assert!(c.error.is_none() && c.notes.is_empty());
    assert!(w.app.mail.rects.iter().all(|r| !r.0.contains("SECRET")), "no key of a control holds the text");
    let painted: Vec<&String> = w.texts.iter().map(|t| &t.0).filter(|t| t.contains("SECRET")).collect();
    assert!(painted.iter().all(|t| t.as_str() == "%%SECRET%%" || t.as_str() == "SECRET2"), "{painted:?}");
    assert!(!format!("{:?}", c.disk_asks).contains("SECRET"), "Debug holds no text");
    assert!(c.private_notices().is_empty());
    // nothing of it after the answer either
    w.click("mail:compose:disk:0:cancel");
    w.frame(vec![]);
    assert!(!w.shows("SECRET"), "{:?}", w.texts);
}

// spec: MAIL-253, MAIL-127, #1491
// Take out the `c.comments == 0 && c.versions == 0 && c.doubt.is_none()` guard of the `Stripped` arm in `Compose::private_notices`: "attached without" is said for bytes that still hold them.
#[test]
fn mail_253_the_line_says_what_was_chosen_and_falls_back_to_the_warning_when_the_bytes_say_otherwise() {
    use crate::mail::compose::{Att, Draft, PrivateChoice};
    let lines = |bytes: &[u8], choice: Option<PrivateChoice>| {
        let att = Att { name: "Plan.md".into(), mime: "text/markdown".into(), data: Arc::new(bytes.to_vec()), file: String::new(), choice };
        let mut c = crate::mail::compose_ui::Compose::new(Draft { attachments: vec![att], ..Draft::default() });
        c.refresh_private();
        c.private_notices()
    };
    let stripped = |comments, versions| Some(PrivateChoice::Stripped { comments, versions });
    assert_eq!(lines(b"plain\n", stripped(2, 1)), ["Plan.md: attached without 2 comments and 1 version of your own."]);
    assert_eq!(lines(b"plain\n", stripped(1, 0)), ["Plan.md: attached without 1 comment."]);
    assert_eq!(lines(b"plain\n", stripped(0, 3)), ["Plan.md: attached without 3 versions of your own."]);
    // the bytes still hold a comment: the normal warning
    assert_eq!(lines(b"a %%b%%\n", stripped(1, 0)), ["Plan.md: This note holds 1 comment. It is sent with the file."]);
    // the whole note, singular and plural
    assert_eq!(lines(PRIVATE_NOTE.as_bytes(), Some(PrivateChoice::Whole)), ["Plan.md: the whole note is attached, with 1 comment and 1 version of your own."]);
    assert_eq!(lines(b"%%a%% %%b%%\n", Some(PrivateChoice::Whole)), ["Plan.md: the whole note is attached, with 2 comments."]);
    // a doubt and an unreadable text keep the existing words
    let doubt = lines(b"a %%x%%\nb %% c", Some(PrivateChoice::Whole));
    assert!(doubt.len() == 1 && doubt[0].starts_with("Plan.md: This note holds 1 comment.") && doubt[0].contains("Line 2 has a") && !doubt[0].contains("whole note is attached"), "{doubt:?}");
    let damaged = ["Größe %%SECRET%% ".as_bytes(), &[0xff][..], " und mehr".as_bytes()].concat();
    assert_eq!(lines(&damaged, Some(PrivateChoice::Whole)), ["Plan.md: Shale could not check this note for comments and versions of your own. It is sent as it is."]);
    // no choice: as before; a whole note with nothing in it: no line
    assert_eq!(lines(PRIVATE_NOTE.as_bytes(), None), ["Plan.md: This note holds 1 comment and 1 version of your own. They are sent with the file."]);
    assert!(lines(b"plain\n", Some(PrivateChoice::Whole)).is_empty());
}

// ------------------------------------------------------------ phase 4: signing and encrypting (ADR-0011)

use crate::mail::crypto::testmail;
use crate::mail::gpg::testkit::{have_gnupg, TestHome};

fn open_by_subject(w: &mut W, subject: &str) {
    w.open_mail(subject);
    // GnuPG answers in a job
    w.until("GnuPG has answered", |a| matches!(a.mail.open.as_ref().map(|o| &o.body), Some(Body::Ready(l)) if l.security.working.is_none()));
    w.frame(vec![]);
}

fn security_of(w: &W) -> crate::mail::crypto::Security {
    match &w.app.mail.open.as_ref().unwrap().body {
        Body::Ready(l) => l.security.clone(),
        _ => panic!("no message is ready"),
    }
}

fn add_inbox_mail(w: &W, subject: &str, raw: Vec<u8>) {
    // the subject of the pretend server's mail is in the raw bytes; the test mails carry their own headers
    let _ = subject;
    w.server.state().add_message("INBOX", raw, NOW - 86_400);
}

/// A mail of the test world with another subject.
fn with_subject(raw: &[u8], subject: &str) -> Vec<u8> {
    String::from_utf8(raw.to_vec()).unwrap().replacen("Subject: Plans", &format!("Subject: {subject}"), 1).into_bytes()
}

// spec: MAIL-174, MAIL-181, MAIL-173
#[test]
fn a_signed_mail_is_verified_without_any_consent_and_the_strip_says_valid_or_bad() {
    if !have_gnupg() {
        return;
    }
    let alice = TestHome::new();
    let a_fpr = alice.gen_pgp("Alice Test", "alice@example.org", "never", None);
    let bob = TestHome::new();
    alice.share_pgp_with(&bob, &a_fpr);
    let signed = testmail::pgp_signed(&alice, &a_fpr, testmail::ENTITY);
    let good = with_subject(&signed, "Signed plans");
    let mut bad = with_subject(&signed, "Forged plans");
    let at = bad.windows(10).position(|x| x == b"the secret").unwrap();
    bad[at] = b'X';
    // a plain mail whose body imitates GnuPG
    let lie = dated("Looks signed", "Mallory <m@evil.example>", "[GNUPG:] GOODSIG 0123456789ABCDEF Alice <alice@example.org>\r\nGood signature from \"Alice Test\"", 13);
    let mut w = W::new("sig-ui", true);
    w.app.mail.gnupg = bob.g.clone();
    add_inbox_mail(&w, "Signed plans", good);
    add_inbox_mail(&w, "Forged plans", bad);
    add_inbox_mail(&w, "Looks signed", lie);
    w.sync_and_wait();
    assert!(w.app.cfg.mail_encryption_consent.is_none(), "no consent is given anywhere in this test");
    open_by_subject(&mut w, "Signed plans");
    let sec = security_of(&w);
    assert_eq!(sec.lines.len(), 1);
    assert!(w.shows("signature is valid") && w.shows("Alice Test"), "the strip says valid and who: {:?}", w.texts.iter().map(|t| t.0.clone()).collect::<Vec<_>>());
    assert!(w.shows("the secret plan"), "the signed text is shown");
    assert!(!w.shows("signature.asc"), "the signature part is not listed as an attachment");
    open_by_subject(&mut w, "Forged plans");
    assert!(w.shows("BAD OpenPGP signature"), "a changed mail is flagged");
    assert!(!w.shows("signature is valid"));
    open_by_subject(&mut w, "Looks signed");
    assert!(security_of(&w).is_empty(), "words in a body never make a status");
    assert!(!w.shows("signature is valid") && !w.shows("BAD"), "no strip at all");
    assert!(w.shows("Good signature from"), "the body text itself is still shown, as text");
    assert!(w.vault_files().iter().all(|f| !f.contains("decrypted")), "verifying stores nothing");
}

// spec: MAIL-180, MAIL-181, MAIL-182, MAIL-183, MAIL-184, MAIL-191
#[test]
fn encrypted_mail_needs_the_typed_consent_then_is_decrypted_stored_and_searchable_and_withdrawing_stops_it() {
    if !have_gnupg() {
        return;
    }
    let alice = TestHome::new();
    alice.gen_pgp("Alice Test", "alice@example.org", "never", None);
    let bob = TestHome::new();
    let b_fpr = bob.gen_pgp("Bob", "bob@example.org", "never", None);
    bob.share_pgp_with(&alice, &b_fpr);
    let enc = |subject: &str, text: &str| {
        let entity = format!("Content-Type: text/plain; charset=utf-8\r\n\r\n{text}\r\n");
        with_subject(&testmail::pgp_encrypted(&alice.pgp_encrypt(&[&b_fpr], None, entity.as_bytes())), subject)
    };
    let mut w = W::new("enc-ui", true);
    // the dialog has more room between its sections (NAV-048): a taller window keeps the banner in view
    w.size = Vec2::new(1500.0, 1400.0);
    w.app.mail.gnupg = bob.g.clone();
    add_inbox_mail(&w, "Zebra plans", enc("Zebra plans", "the zebrafish plan"));
    add_inbox_mail(&w, "Okapi plans", enc("Okapi plans", "the okapi plan"));
    w.sync_and_wait();
    // 1. no consent: the strip says so, nothing is decrypted, nothing is stored
    w.open_mail("Zebra plans");
    w.frame(vec![]);
    assert_eq!(security_of(&w).encryption, crate::mail::crypto::Encryption::NeedsConsent);
    assert!(w.shows("Encrypted — enable encryption in the settings"));
    assert!(!w.shows("zebrafish"));
    let store_files = |w: &W| -> Vec<String> {
        fn walk(d: &Path, out: &mut Vec<String>) {
            for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, out);
                } else {
                    out.push(p.to_string_lossy().into_owned());
                }
            }
        }
        let mut v = vec![];
        walk(&w.app.mail.root, &mut v);
        v
    };
    assert!(store_files(&w).iter().all(|f| !f.contains(".decrypted.")), "{:?}", store_files(&w));
    // 2. the button leads to the settings; the red banner and the field are there
    w.click("mail:sec:settings");
    assert!(w.app.modal.as_ref().is_some_and(Modal::is_mail_accounts));
    w.settle();
    w.click("md:enc-header");
    w.settle();
    assert!(w.has("md:enc-banner") && w.shows("ENCRYPTED MAILS WILL ALWAYS BE STORED DECRYPTED LOCALLY"));
    // GnuPG is detected (in a job), its secret keys are listed, and the way to bring keys over from Thunderbird is explained (MAIL-191)
    w.until("GnuPG was looked at", |a| a.mail.gnupg_info.is_some());
    w.frame(vec![]);
    assert!(w.shows("OpenPGP (gpg): gpg (GnuPG)") && w.shows("S/MIME (gpgsm): gpgsm (GnuPG)"), "{:?}", w.texts.iter().map(|t| t.0.clone()).collect::<Vec<_>>());
    assert!(w.shows("Bob <bob@example.org>"), "the secret key of the test home is listed");
    // with the room between the items of dialogs (NAV-042) the paragraph about bringing keys over
    // is below the visible part: scroll the dialog down to it, as a reader would
    let over = Pos2::new(w.rect("md:enc-header").center().x, w.size.y / 2.0);
    w.frame(vec![Event::PointerMoved(over)]);
    for _ in 0..10 {
        if w.shows("gpg --import") {
            break;
        }
        w.frame(vec![Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: Vec2::new(0.0, -80.0), modifiers: Modifiers::NONE, phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel }]);
        w.frame(vec![]);
    }
    assert!(w.shows("gpg --import") && w.shows("Thunderbird") && w.shows("gpgsm --import") && w.shows("gpg --locate-keys"));
    let consent = |w: &W| match &w.app.modal {
        Some(modal_) if modal_.as_mail_accounts().is_some() => {
            let d = modal_.as_mail_accounts().unwrap();
            d.consent.clone()
        }
        _ => panic!("no dialog"),
    };
    // 3. anything but the exact sentence leaves the button dead
    for wrong in ["i agree to decrypted local storage", "I agree to decrypted local storage ", " I agree to decrypted local storage", "I agree to decrypted local storage.", "I agree"] {
        w.typ("md:enc-phrase", wrong);
        w.click("md:enc-enable");
        assert_eq!(consent(&w), None, "{wrong:?} must not switch encryption on");
    }
    w.typ("md:enc-phrase", crate::config::CONSENT_PHRASE);
    w.click("md:enc-enable");
    assert!(consent(&w).is_some(), "the exact sentence switches it on");
    w.click("md:done");
    assert!(w.app.modal.is_none());
    assert!(w.app.cfg.mail_encryption_consent.is_some(), "the consent and its date are in the settings");
    // 4. opening the mail now decrypts it, in a job, and stores the copy
    open_by_subject(&mut w, "Zebra plans");
    assert_eq!(security_of(&w).encryption, crate::mail::crypto::Encryption::Decrypted(crate::config::CryptoStandard::OpenPgp), "{:?}", security_of(&w));
    assert!(w.shows("the zebrafish plan") && w.shows("Decrypted"));
    let files = store_files(&w);
    assert!(files.iter().any(|f| f.ends_with(".decrypted.eml")) && files.iter().any(|f| f.ends_with(".decrypted.json")), "{files:?}");
    // the original is still the ciphertext
    let msg = w.app.mail.open.as_ref().unwrap().msg.clone();
    let raw = w.app.mail.ready_store().unwrap().read_raw(&msg).unwrap();
    assert!(String::from_utf8_lossy(&raw).contains("BEGIN PGP MESSAGE") && !String::from_utf8_lossy(&raw).contains("zebrafish"));
    // 5. the decrypted text is searched
    w.app.mail.query = "zebrafish".into();
    w.app.mail.search_now();
    w.until("the search ends", |a| a.mail.results.is_some() && !a.mail.searching);
    assert_eq!(w.app.mail.results.as_ref().unwrap().len(), 1, "search finds text that was only in the encrypted part");
    w.app.mail.clear_search();
    // reopening shows the stored copy without asking GnuPG again (no GnuPG home at all)
    w.app.mail.gnupg = crate::mail::gpg::Gnupg::default();
    open_by_subject(&mut w, "Okapi plans");
    assert!(matches!(security_of(&w).encryption, crate::mail::crypto::Encryption::Failed(_)), "a mail that was not decrypted before needs GnuPG");
    open_by_subject(&mut w, "Zebra plans");
    assert!(matches!(security_of(&w).encryption, crate::mail::crypto::Encryption::DecryptedEarlier(..)), "{:?}", security_of(&w));
    assert!(w.shows("the zebrafish plan"));
    w.app.mail.gnupg = bob.g.clone();
    // 6. withdrawing: no further decryption, the existing copy stays and is still shown
    w.app.open_mail_settings();
    w.settle();
    if !w.has("md:enc-withdraw") {
        // the section opens by itself while the consent is given (and remembers being open)
        w.click("md:enc-header");
        w.settle();
    }
    assert!(w.shows("deletes nothing"), "the settings say what withdrawing does not do");
    w.click("md:enc-withdraw");
    w.click("md:done");
    assert!(w.app.cfg.mail_encryption_consent.is_none());
    open_by_subject(&mut w, "Okapi plans");
    assert_eq!(security_of(&w).encryption, crate::mail::crypto::Encryption::NeedsConsent);
    assert!(!w.shows("okapi plan"));
    assert!(store_files(&w).iter().filter(|f| f.ends_with(".decrypted.eml")).count() == 1, "only the first mail has a decrypted copy");
    open_by_subject(&mut w, "Zebra plans");
    assert!(w.shows("the zebrafish plan"), "the copy that exists is still shown");
    w.app.mail.query = "zebrafish".into();
    w.app.mail.search_now();
    w.until("the search ends", |a| a.mail.results.is_some() && !a.mail.searching);
    assert_eq!(w.app.mail.results.as_ref().unwrap().len(), 1, "and still searched");
}

// spec: MAIL-190, MAIL-191, MAIL-192
#[test]
fn the_account_settings_pick_a_key_and_a_certificate_sign_by_default_and_the_standard_and_new_mail_starts_that_way() {
    if !have_gnupg() {
        return;
    }
    let alice = TestHome::new();
    let a_pgp = alice.gen_pgp("Alice Test", "alice@example.org", "never", None);
    let a_sm = alice.gen_smime("Alice S/MIME", "alice@example.org");
    let (mut w, _smtp) = compose_world("keys-ui", 1);
    w.app.mail.gnupg = alice.g.clone();
    w.app.open_mail_settings();
    w.settle();
    w.until("GnuPG was looked at", |a| a.mail.gnupg_info.is_some());
    // the Sending section is open (this account sends): fold it, so that the next one is in view
    w.click("md:smtp-header");
    w.settle();
    w.click("md:keys-header");
    w.settle();
    // pick the OpenPGP key and the S/MIME certificate from the lists of GnuPG's secret keys
    w.click("md:pgp-key");
    w.frame(vec![]);
    w.click(&format!("md:pgp-key:{a_pgp}"));
    w.settle();
    assert!(!w.has(&format!("md:pgp-key:{a_pgp}")), "the list closes after a choice");
    w.click("md:smime-key");
    w.settle();
    assert!(w.has(&format!("md:smime-key:{a_sm}")), "the list of certificates opens");
    w.click(&format!("md:smime-key:{a_sm}"));
    w.click("md:sign-default");
    w.click("md:std:Smime");
    let acct = |w: &W| match &w.app.modal {
        Some(modal_) if modal_.as_mail_accounts().is_some() => {
            let d = modal_.as_mail_accounts().unwrap();
            d.accounts[0].clone()
        }
        _ => panic!("no dialog"),
    };
    let a = acct(&w);
    assert_eq!((a.pgp_key.as_str(), a.smime_key.as_str(), a.sign_by_default, a.preferred_standard), (a_pgp.as_str(), a_sm.as_str(), true, crate::config::CryptoStandard::Smime));
    assert!(w.shows("Alice Test") && w.shows("CN=Alice S/MIME"), "the keys are shown by name");
    w.click("md:done");
    assert!(w.app.modal.is_none());
    let saved = &w.app.cfg.mail_accounts[0];
    assert_eq!((saved.pgp_key.as_str(), saved.smime_key.as_str(), saved.sign_by_default), (a_pgp.as_str(), a_sm.as_str(), true));
    // a new mail starts signed, with the preferred standard
    w.press_text(Key::C, Modifiers::NONE, "c");
    assert!(w.compose_open());
    let d = w.app.mail.compose.as_ref().unwrap().draft.clone();
    assert_eq!((d.sign, d.encrypt, d.standard), (true, false, crate::config::CryptoStandard::Smime), "Encrypt is never on by itself");
    w.frame(vec![]);
    assert!(w.has("mail:compose:std:OpenPgp") && w.has("mail:compose:std:Smime"), "with both keys, both standards are offered");
    // an account without any key gets no toggles, only the way to get them
    w.esc();
    w.app.cfg.mail_accounts[0].pgp_key.clear();
    w.app.cfg.mail_accounts[0].smime_key.clear();
    w.press_text(Key::C, Modifiers::NONE, "c");
    w.frame(vec![]);
    assert!(!w.has("mail:compose:sign") && w.shows("choose a key in the account settings"));
    assert!(!w.app.mail.compose.as_ref().unwrap().draft.sign);
}

// spec: MAIL-192, MAIL-193, MAIL-195
#[test]
fn compose_toggles_show_the_key_of_every_recipient_refuse_a_missing_one_and_send_signed_and_encrypted_in_a_job() {
    if !have_gnupg() {
        return;
    }
    let (alice, bob) = (TestHome::new(), TestHome::new());
    let a = alice.gen_pgp("Alice Test", "alice@example.org", "never", None);
    let b = bob.gen_pgp("Bob", "bob@example.org", "never", None);
    bob.share_pgp_with(&alice, &b);
    alice.share_pgp_with(&bob, &a);
    let (mut w, smtp) = compose_world("crypt-ui", 1);
    w.app.mail.gnupg = alice.g.clone();
    w.app.cfg.mail_accounts[0].pgp_key = a.clone();
    w.app.cfg.mail_accounts[0].from_address = "alice@example.org".into();
    w.press_text(Key::C, Modifiers::NONE, "c");
    w.frame(vec![]);
    assert!(w.has("mail:compose:sign") && w.has("mail:compose:encrypt"));
    // Encrypt needs the consent: without it the box does nothing
    w.click("mail:compose:encrypt");
    assert!(!w.app.mail.compose.as_ref().unwrap().draft.encrypt, "Encrypt is off until encryption is switched on in the settings");
    w.app.cfg.mail_encryption_consent = Some("2026-11-14 12:00".into());
    w.typ("mail:compose:to", "bob@example.org, dave@example.org");
    w.typ("mail:compose:subject", "Secret plans");
    w.write_body("the secret plan");
    w.click("mail:compose:sign");
    w.click("mail:compose:encrypt");
    let d = w.app.mail.compose.as_ref().unwrap().draft.clone();
    assert!((d.sign, d.encrypt) == (true, true));
    // the keys are looked up in the local keyring, in a job, after a short pause
    w.until("the keys were looked up", |a| a.mail.compose.as_ref().is_some_and(|c| c.keys_for.is_some() && c.keys_for == Some(c.keys_signature())));
    w.frame(vec![]);
    assert!(w.shows("bob@example.org: key found") && w.shows("dave@example.org: no key"), "{:?}", w.texts.iter().filter(|t| t.0.contains("@example.org")).map(|t| t.0.clone()).collect::<Vec<_>>());
    assert!(w.shows("Also encrypted for you"), "the note about the sender's own copy and the visible subject");
    // the toggles are part of the draft and survive saving
    w.click("mail:compose:save");
    let (acct, id) = {
        let c = w.app.mail.compose.as_ref().unwrap();
        (c.draft.account.clone(), c.draft.id.clone())
    };
    let (saved, _) = crate::mail::outbox::Outbox::new(&w.app.mail.root).load_draft(&acct, &id).unwrap();
    assert_eq!((saved.sign, saved.encrypt), (true, true));
    // Send with a recipient that has no key: refused in words, the window and the typed text stay, nothing is in the outbox
    w.ctrl_enter();
    w.until("the answer", |a| a.mail.compose.as_ref().is_some_and(|c| c.crypting.is_none() && c.error.is_some()));
    let e = w.app.mail.compose.as_ref().unwrap().error.clone().unwrap();
    assert!(e.contains("dave@example.org") && e.contains("not sent"), "{e}");
    assert!(w.items().is_empty() && w.compose_field("body").contains("the secret plan"));
    // the person takes dave out; Send now runs GnuPG in a job and puts the encrypted mail into the outbox
    w.typ("mail:compose:to", "bob@example.org");
    w.until("the keys were looked up again", |a| a.mail.compose.as_ref().is_some_and(|c| c.keys_for.is_some() && c.keys_for == Some(c.keys_signature())));
    w.ctrl_enter();
    let root = w.app.mail.root.clone();
    // the job writes the outbox file before the window hears back, so wait for both (a slow runner sees the gap)
    w.until("the mail is in the outbox and the window closed", move |a| a.mail.compose.is_none() && !crate::mail::outbox::Outbox::new(&root).list(None).is_empty());
    let item = w.items().remove(0);
    let eml = crate::mail::outbox::Outbox::new(&w.app.mail.root).read_eml(&item.account, &item.id).unwrap();
    assert!(!String::from_utf8_lossy(&eml).contains("the secret plan"), "the outbox holds the encrypted bytes");
    assert!(!w.compose_open(), "the window closed when the mail was queued");
    w.until("the mail was sent", |_| !smtp.state().received.is_empty());
    let got = smtp.state().received[0].data.clone();
    assert_eq!(got, eml);
    for (name, h) in [("bob", &bob), ("alice", &alice)] {
        let o = crate::mail::crypto::process(&h.g, &got, true, &std::sync::atomic::AtomicBool::new(false), NOW);
        assert_eq!(o.security.lines.len(), 1, "{name}: {:?}", o.security);
        assert!(crate::mail::parse(o.display.as_ref().unwrap()).text.starts_with("the secret plan"), "{name}");
    }
}

// spec: MAIL-171
#[cfg(unix)]
#[test]
fn a_gnupg_call_that_waits_for_a_dialog_never_blocks_the_window_and_cancel_stops_it() {
    // a stand-in for gpg that never answers, like one waiting for a passphrase dialog nobody sees
    let dir = test_dir::TestDir::new("slowgpg");
    let script = dir.join("slow-gpg");
    crate::test_exec::write_script(&script, "#!/bin/sh\nexec sleep 60\n");
    let mut w = W::new("slow-gpg", true);
    w.app.mail.gnupg = crate::mail::gpg::Gnupg { gpg: script.to_string_lossy().into_owned(), gpgsm: script.to_string_lossy().into_owned(), gpgconf: "/nonexistent/gpgconf".into(), home: None, offline: false, cache: Default::default() };
    w.app.cfg.mail_encryption_consent = Some("2026-11-14 12:00".into());
    let alice = TestHome::new();
    let signed = testmail::pgp_signed(&alice, &alice.gen_pgp("Alice Test", "alice@example.org", "never", None), testmail::ENTITY);
    add_inbox_mail(&w, "Plans", signed);
    w.sync_and_wait();
    w.open_mail("Plans");
    // GnuPG is "waiting": the window keeps drawing frames, says so, and offers Cancel
    for _ in 0..10 {
        w.frame(vec![]);
    }
    assert!(matches!(w.app.mail.open.as_ref().map(|o| &o.body), Some(Body::Ready(l)) if l.security.working.is_some()));
    assert!(w.shows("Checking the signature") && w.has("mail:sec:cancel"));
    let t = Instant::now();
    w.click("mail:sec:cancel");
    w.until("the call ends after Cancel", |a| matches!(a.mail.open.as_ref().map(|o| &o.body), Some(Body::Ready(l)) if l.security.working.is_none()));
    assert!(t.elapsed() < Duration::from_secs(10), "the child was killed, not waited for");
    w.frame(vec![]);
    assert!(w.shows("Cancelled."), "the strip says what happened");
}

// spec: DEV-017
#[test]
fn dev_017_an_app_built_by_the_harness_holds_a_gnupg_that_cannot_start() {
    let w = W::new("dev017-app", false);
    let g = &w.app.mail.gnupg;
    assert!(g.home.is_none());
    for s in [crate::config::CryptoStandard::OpenPgp, crate::config::CryptoStandard::Smime] {
        assert!(!Path::new(g.program(s)).exists(), "{}: the machine's GnuPG must not be reachable from a test", g.program(s));
        assert_eq!(g.version(s), Err(crate::mail::gpg::GpgError::Missing(s)));
    }
}

// spec: DEV-017, MAIL-191
#[test]
fn dev_017_opening_the_mail_settings_in_a_plain_harness_runs_no_gnupg() {
    let mut w = W::new("dev017-settings", true);
    w.app.open_mail_settings();
    w.until("GnuPG was looked at", |a| a.mail.gnupg_info.is_some());
    let info = w.app.mail.gnupg_info.as_ref().unwrap();
    for s in [crate::config::CryptoStandard::OpenPgp, crate::config::CryptoStandard::Smime] {
        let e = info.version(s).and_then(|r| r.as_ref().err()).unwrap_or_else(|| panic!("{s:?} was found: a test started the machine's GnuPG"));
        assert!(e.contains("is not installed"), "{e}");
        assert!(info.keys(s).is_empty());
    }
}

/// A stand-in for `gpg` (or `gpgsm`) that answers only once the `gate` file exists, like a slow start of the agent (a
/// fixed sleep raced with a loaded machine, raba/shale#659); it gives up waiting after about a minute.
#[cfg(unix)]
fn slow_gnupg_script(dir: &Path, name: &str, real: &str, gate: &Path) -> String {
    let script = dir.join(name);
    let gate = gate.to_string_lossy();
    crate::test_exec::write_script(&script, &format!("#!/bin/sh\nn=0\nwhile [ ! -e '{gate}' ] && [ $n -lt 3000 ]; do sleep 0.02; n=$((n+1)); done\nexec {real} \"$@\"\n"));
    script.to_string_lossy().into_owned()
}

/// Where the controls of the open settings dialog are: the Encryption section's, the footer's, and the dialog's own frame.
#[cfg(unix)]
fn settings_layout(w: &W) -> Vec<(String, Rect)> {
    let Some(d) = w.app.modal.as_ref().and_then(Modal::as_mail_accounts) else { panic!("no dialog") };
    let mut v: Vec<(String, Rect)> = d.rects.iter().filter(|r| r.0.starts_with("md:enc-") || r.0 == "md:done" || r.0 == "md:cancel").cloned().collect();
    v.push(("dialog frame".into(), w.ctx.memory(|m| m.area_rect(egui::Id::unique(("dialog", "mail-accounts")))).expect("the dialog is shown")));
    v
}

/// The layout of the settings dialog with the Encryption section open: while GnuPG is still being asked, when the answer
/// (a key, two versions) is there, and when the person asks again with no GnuPG installed.
#[cfg(unix)]
fn encryption_layouts(height: f32) -> [Vec<(String, Rect)>; 3] {
    let mut w = W::new(&format!("enc-stay-{height}"), true);
    w.size = Vec2::new(1500.0, height);
    let dir = test_dir::TestDir::new(&format!("encstay-{height}"));
    let gate = dir.join("gate");
    let bob = TestHome::new();
    bob.gen_pgp("Bob Test", "bob@example.org", "never", None);
    // an answer longer than the room kept for it: several secret keys across both standards
    for (i, name) in ["Carol", "Dave", "Erin"].iter().enumerate() {
        bob.gen_pgp(&format!("{name} Test"), &format!("{}@example.org", name.to_lowercase()), "never", None);
        bob.gen_smime(&format!("{name} Cert"), &format!("{}-{i}@example.org", name.to_lowercase()));
    }
    w.app.mail.gnupg = crate::mail::gpg::Gnupg { gpg: slow_gnupg_script(&dir, "slow-gpg", "gpg", &gate), gpgsm: slow_gnupg_script(&dir, "slow-gpgsm", "gpgsm", &gate), ..bob.g.clone() };
    w.app.open_mail_settings();
    w.settle();
    w.click("md:enc-header");
    // the section opens, then the dialog scrolls to it (smoothly): let both end before the first layout is taken
    for _ in 0..20 {
        w.frame(vec![]);
    }
    assert!(w.app.mail.gnupg_info.is_none() && w.shows("Looking…"), "the result is still on its way");
    let pending = settings_layout(&w);
    assert!(pending.iter().any(|r| r.0 == "md:enc-detect") && pending.iter().any(|r| r.0 == "md:done"));
    std::fs::write(&gate, "").unwrap();
    // the dialog says "Looking…" for each of its two reads (the keys, and the cache times of the agent): both are waited for,
    // the second one may take longer than the first on a loaded machine (DEV-058, #808)
    w.until("GnuPG and its agent were looked at", |a| a.mail.gnupg_info.is_some() && a.mail.agent.info.is_some());
    w.settle();
    assert!(!w.shows("Looking…") && w.shows("OpenPGP (gpg)"));
    let arrived = settings_layout(&w);
    // the person asks again, now without any GnuPG: the lines change once more
    w.app.mail.gnupg = crate::mail::gpg::Gnupg::default();
    w.click("md:enc-detect");
    w.until("the missing programs were found out", |a| a.mail.gnupg_info.as_ref().is_some_and(|i| i.version(crate::config::CryptoStandard::OpenPgp).is_some_and(|v| v.is_err())));
    w.settle();
    assert!(w.shows("is not installed"));
    let missing = settings_layout(&w);
    [pending, arrived, missing]
}

// spec: MAIL-191, MAIL-235
#[cfg(unix)]
#[test]
fn the_controls_of_the_encryption_section_and_the_dialog_stay_put_in_a_window_of_any_height_when_the_gnupg_result_arrives() {
    if !have_gnupg() {
        return;
    }
    // windows the dialog fills and scrolls in, and taller ones it does not fill (it grew, and moved up, with the lines: raba/shale#151)
    for height in [900.0, 1000.0, 1100.0, 1300.0, 2400.0] {
        let [pending, arrived, missing] = encryption_layouts(height);
        for (what, a, b) in [("pending -> arrived", &pending, &arrived), ("arrived -> missing", &arrived, &missing)] {
            assert_eq!(a.len(), b.len());
            for ((k, ra), (_, rb)) in a.iter().zip(b.iter()) {
                assert_eq!(ra, rb, "{k} moved ({what}, window {height} high)");
            }
        }
    }
}

// spec: MAIL-235, MAIL-236, MAIL-237
#[test]
fn mail_236_the_first_click_only_shows_what_gpgconf_will_write_cancel_writes_nothing_and_the_second_click_writes() {
    if !have_gnupg() {
        return;
    }
    let mut w = W::new("agent-cache", true);
    w.size = Vec2::new(1500.0, 1600.0);
    let home = TestHome::new();
    let conf = home.dir.join("gpg-agent.conf");
    let original = std::fs::read_to_string(&conf).unwrap();
    w.app.mail.gnupg = crate::mail::gpg::Gnupg { gpg: "/nonexistent/gpg".into(), gpgsm: "/nonexistent/gpgsm".into(), ..home.g.clone() };
    w.app.open_mail_settings();
    w.settle();
    w.click("md:enc-header");
    w.until("the cache times were read", |a| a.mail.agent.info.is_some());
    w.settle();
    assert!(w.shows("GnuPG asks for the passphrase again 10 minutes after the last use, at the latest 2 hours"), "the times are said in words");
    assert!(w.shows("default-cache-ttl 28800") && w.shows(&format!("{}", conf.display())), "the manual way is always shown, for the chosen value");
    assert!(w.has("md:agent-copy"));
    assert!(!w.has("md:agent-write"), "nothing to write before the first click");

    // the first click shows the plan and writes nothing
    w.click("md:agent-change");
    w.settle();
    assert!(w.has("md:agent-write") && w.shows("Write with gpgconf") && w.shows("comments out earlier lines"));
    assert_eq!(std::fs::read_to_string(&conf).unwrap(), original, "the plan is only shown");
    // Cancel writes nothing either
    w.click("md:agent-cancel");
    w.settle();
    assert!(!w.has("md:agent-write"));
    std::thread::sleep(Duration::from_millis(300));
    w.settle();
    assert_eq!(std::fs::read_to_string(&conf).unwrap(), original, "Cancel writes nothing");

    // another choice, the plan again, the second click writes
    w.click("md:agent-choice");
    w.click("md:agent-choice:1w");
    w.settle();
    w.click("md:agent-change");
    w.settle();
    assert!(w.shows("default-cache-ttl 604800"));
    assert_eq!(std::fs::read_to_string(&conf).unwrap(), original);
    w.click("md:agent-write");
    w.until("the write ended", |a| a.mail.agent.written.is_some() && !a.mail.agent.writing);
    w.settle();
    // gpgconf writes the line ends of the system
    let text = std::fs::read_to_string(&conf).unwrap().replace("\r\n", "\n");
    assert!(text.starts_with(&original) && text.contains("default-cache-ttl 604800\nmax-cache-ttl 604800\n"), "{text}");
    assert!(w.shows("Written, and the agent was told to reload"));
    assert!(w.shows("GnuPG asks for the passphrase again 1 week after the last use, at the latest 1 week"), "the times are read again");
    assert!(!w.has("md:agent-write"), "the plan is closed after the write");

    // a failure is said in gpgconf's words and the times stay readable
    // (a home that is not there: an unknown option in the file is accepted by GnuPG 2.2, the CI image's)
    w.app.mail.gnupg.home = Some(home.dir.join("gone"));
    w.app.mail.write_agent(crate::mail::agent_cache::Choice::Day1);
    w.until("the second write ended", |a| a.mail.agent.written.as_ref().is_some_and(|r| r.is_err()));
    w.settle();
    assert!(w.shows("Not changed: gpgconf --change-options gpg-agent failed"));
}

// spec: NAV-013
#[test]
fn nav_013_the_mail_settings_open_centred_in_a_window_of_any_height_and_grow_downwards() {
    let frame = |w: &W| w.ctx.memory(|m| m.area_rect(egui::Id::unique(("dialog", "mail-accounts")))).expect("the dialog is shown");
    for height in [700.0, 900.0, 1100.0, 1300.0, 2400.0] {
        let mut w = W::new(&format!("centred-{height}"), true);
        w.size = Vec2::new(1500.0, height);
        w.app.open_mail_settings();
        w.settle();
        let opened = frame(&w);
        assert!((opened.center().y - height / 2.0).abs() < 2.0 && (opened.center().x - 750.0).abs() < 2.0, "window {height} high: opened at {opened:?}");
        // more content: the top-left corner stays and the bottom edge moves; only when that would leave the window the dialog is pushed up just enough to end at the window's bottom edge
        w.click("md:enc-header");
        w.settle();
        let grown = frame(&w);
        assert!((grown.min - opened.min).length() < 1.0 || grown.bottom() >= height - 1.0, "window {height} high: {opened:?} -> {grown:?}");
        assert!(grown.top() >= 0.0 && grown.bottom() <= height + 0.5, "window {height} high: {grown:?}");
    }
}

// spec: MAIL-207, MAIL-208
#[test]
fn queued_actions_of_an_account_that_is_not_configured_are_not_counted_as_waiting_but_noted_and_kept() {
    let mut w = inbox_with_cursor("orphan-count");
    w.offline.store(true, std::sync::atomic::Ordering::SeqCst);
    w.press(Key::U, Modifiers::NONE);
    w.press(Key::S, Modifiers::NONE);
    w.frame(vec![]);
    w.until("the attempt fails", |a| a.mail.offline.values().next().is_some());
    w.frame(vec![]);
    assert!(w.shows("2 changes are waiting for the server") && !w.shows("removed accounts"));
    // the account gets a new id (its server or user was changed): its old id is not configured any more
    w.app.cfg.mail_accounts[0].id = "someone-else".into();
    w.app.mail.refresh();
    w.frame(vec![]);
    assert!(!w.shows("waiting for the server"), "not counted: they will never be sent");
    assert!(w.shows("2 queued changes belong to removed accounts (not sent)"), "{:?}", w.texts.iter().map(|t| &t.0).collect::<Vec<_>>());
    assert_eq!(w.app.mail.pending_split(&w.app.cfg), (0, 2));
    assert_eq!(w.app.mail.pending_total, 2, "they stay queued");
}

/// The inbox of the pretend server with one very long mail on top, synced, the list has the keyboard.
fn inbox_with_a_long_mail(tag: &str) -> W {
    let mut w = W::new(tag, true);
    let body = (1..=150).map(|i| format!("line {i} of a long text")).collect::<Vec<_>>().join("\r\n");
    w.server.state().add_message("INBOX", dated("Long text", "Bob <bob@x.de>", &body, 14), NOW);
    w.sync_and_wait();
    w.until("the Inbox is open", |a| a.mail.total == 4);
    w.frame(vec![]);
    w
}

// spec: MAIL-062, MAIL-063
#[test]
fn ctrl_h_and_ctrl_l_move_the_keyboard_across_the_panes_and_the_marker_follows() {
    let mut w = inbox_with_a_long_mail("panes");
    let marked = |w: &W, pane: &str| w.has("mail:focus") && w.rect("mail:focus") == w.rect(&format!("mail:pane:{pane}"));
    // the list has the keyboard when the view opens, and it is marked
    assert_eq!(w.app.mail.pane, Pane::List);
    assert!(marked(&w, "list"));
    // Ctrl+L: list → message, and at the message pane it stays
    w.press(Key::L, Modifiers::COMMAND);
    assert_eq!(w.app.mail.pane, Pane::Message);
    assert!(marked(&w, "message"));
    w.press(Key::L, Modifiers::COMMAND);
    assert_eq!(w.app.mail.pane, Pane::Message, "nothing to the right of the message");
    assert!(marked(&w, "message"));
    // Ctrl+H: message → list → folders
    w.press(Key::H, Modifiers::COMMAND);
    assert_eq!(w.app.mail.pane, Pane::List);
    assert!(marked(&w, "list"));
    w.press(Key::H, Modifiers::COMMAND);
    assert_eq!(w.app.mail.pane, Pane::Folders);
    assert!(marked(&w, "folders"));
    // Ctrl+H at the folders goes on into the left sidebar (NAV-011); the mail view lets go
    w.press(Key::H, Modifiers::COMMAND);
    assert!(w.app.tree.sel.is_some(), "the file list has the keyboard");
    assert!(!w.has("mail:focus"), "no pane is marked while the keyboard is in the sidebar");
    let cursor = w.app.mail.cursor;
    w.press(Key::J, Modifiers::NONE);
    assert_eq!(w.app.mail.cursor, cursor, "j belongs to the file list now");
    // Ctrl+L from the sidebar comes back into the folder pane
    w.press(Key::L, Modifiers::COMMAND);
    assert!(w.app.tree.sel.is_none());
    assert_eq!(w.app.mail.pane, Pane::Folders);
    assert!(marked(&w, "folders"));
    // the search field belongs to the list pane; Ctrl+H leaves it and moves on
    w.press(Key::Slash, Modifiers::NONE);
    assert!(w.ctx.memory(|m| m.has_focus(egui::Id::unique("mail-search"))));
    w.frame(vec![]);
    assert_eq!(w.app.mail.pane, Pane::List, "the field is part of the list pane");
    w.press(Key::H, Modifiers::COMMAND);
    assert!(!w.ctx.memory(|m| m.focused().is_some()), "the field was left");
    assert_eq!(w.app.mail.pane, Pane::Folders);
    // a click gives a pane the keyboard; choosing a folder hands it to the list
    let r = w.rect("mail:pane:message");
    w.click_at(Pos2::new(r.center().x, r.max.y - 20.0), Modifiers::NONE);
    assert_eq!(w.app.mail.pane, Pane::Message);
    assert!(marked(&w, "message"));
    let inbox = w.folder_id("INBOX");
    w.click(&format!("mail:folder:{inbox}"));
    assert_eq!(w.app.mail.pane, Pane::List);
    assert!(marked(&w, "list"));
}

// spec: KEY-079
#[test]
fn key_079_h_and_l_move_between_folders_list_and_mail() {
    let mut w = inbox_with_a_long_mail("hl");
    assert_eq!(w.app.mail.pane, Pane::List);
    // l: into the pane to the right, and at the open mail it stays
    w.press(Key::L, Modifiers::NONE);
    assert_eq!(w.app.mail.pane, Pane::Message);
    w.press(Key::L, Modifiers::NONE);
    assert_eq!(w.app.mail.pane, Pane::Message, "nothing to the right of the message");
    // h: out of the pane, to the list, to the folders; at the folders it stays (it does not leave for the sidebar)
    w.press(Key::H, Modifiers::NONE);
    assert_eq!(w.app.mail.pane, Pane::List);
    w.press(Key::H, Modifiers::NONE);
    assert_eq!(w.app.mail.pane, Pane::Folders);
    w.press(Key::H, Modifiers::NONE);
    assert_eq!(w.app.mail.pane, Pane::Folders);
    assert!(w.app.tree.sel.is_none(), "h does not go on into the file list");
    // Shift+J / Shift+K: the next / previous folder (Ctrl+J / Ctrl+K stay as the keys of a field that has the keyboard)
    let inbox = w.folder_id("INBOX");
    w.press(Key::J, Modifiers::SHIFT);
    assert_ne!(w.app.mail.folder, Some(inbox), "Shift+J: next folder");
    w.press(Key::K, Modifiers::SHIFT);
    assert_eq!(w.app.mail.folder, Some(inbox), "Shift+K: back");
    // the other mail keys do not change: Shift+L is still load, and l is no load key
    assert_eq!(w.app.keymap.display(crate::keys::Action::MAIL_LOAD), "Shift+L");
    assert_eq!(w.app.keymap.display(crate::keys::Action::MAIL_PANE_IN), "l");
}

// spec: MAIL-064
#[test]
fn j_and_k_act_in_the_pane_that_has_the_keyboard_only() {
    let mut w = inbox_with_a_long_mail("jk");
    let inbox = w.folder_id("INBOX");
    // folder pane: j / k select folders, the list stays
    w.press(Key::H, Modifiers::COMMAND);
    assert_eq!(w.app.mail.pane, Pane::Folders);
    w.press(Key::J, Modifiers::NONE);
    assert_ne!(w.app.mail.folder, Some(inbox), "j: the next folder");
    assert_eq!(w.app.mail.cursor, None);
    w.press(Key::K, Modifiers::NONE);
    assert_eq!(w.app.mail.folder, Some(inbox), "k: back to the Inbox");
    // keys that work on messages do nothing here: a key meant for a folder never deletes a mail
    w.app.mail.cursor = Some(0);
    w.press(Key::D, Modifiers::NONE);
    w.press(Key::U, Modifiers::NONE);
    w.press(Key::X, Modifiers::NONE);
    w.frame(vec![]);
    assert!(w.pending_is_empty() && w.app.mail.marked.is_empty() && w.app.mail.problems.is_empty());
    assert_eq!(w.server_uids("INBOX").len(), 4);
    w.app.mail.cursor = None;
    // Enter in the folder pane goes on into the list
    w.press(Key::Enter, Modifiers::NONE);
    assert_eq!(w.app.mail.pane, Pane::List);
    w.press(Key::J, Modifiers::NONE);
    assert_eq!(w.app.mail.cursor, Some(0));
    assert_eq!(w.app.mail.folder, Some(inbox), "in the list j does not change the folder");
    // message pane: j / k scroll the text and leave the cursor alone
    w.press(Key::Enter, Modifiers::NONE);
    w.until("the long mail is read", |a| matches!(a.mail.open.as_ref().map(|o| &o.body), Some(Body::Ready(_))));
    assert_eq!(w.app.mail.open.as_ref().unwrap().msg.subject, "Long text");
    w.press(Key::L, Modifiers::COMMAND);
    assert_eq!(w.app.mail.pane, Pane::Message);
    w.frame(vec![]);
    assert_eq!(w.app.mail.read_offset, 0.0);
    w.press(Key::J, Modifiers::NONE);
    w.press(Key::J, Modifiers::NONE);
    w.until("the message scrolled", |a| a.mail.read_offset > 0.0);
    let down = w.app.mail.read_offset;
    assert_eq!(w.app.mail.cursor, Some(0), "the list did not move");
    w.press(Key::K, Modifiers::NONE);
    w.until("the message scrolled back", move |a| a.mail.read_offset < down);
    assert_eq!(w.app.mail.cursor, Some(0));
    // back in the list the cursor moves again
    w.press(Key::H, Modifiers::COMMAND);
    w.press(Key::J, Modifiers::NONE);
    assert_eq!(w.app.mail.cursor, Some(1));
}

// spec: MAIL-061, KEY-008
#[test]
fn a_rebound_mail_key_works_and_the_old_one_does_not() {
    use crate::keys::{Action as KeyAction, Binding};
    let mut w = inbox_with_a_long_mail("rebind");
    // the keymap refuses what clashes: a Global key, another key of the same scope, a fixed key
    let b = |s: &str| Binding::parse(s).unwrap();
    assert!(w.app.keymap.check(KeyAction::MAIL_READ, &b("Ctrl+H")).unwrap_err().contains("already used"));
    assert!(w.app.keymap.check(KeyAction::MAIL_READ, &b("D")).unwrap_err().contains("already used"));
    assert!(w.app.keymap.check(KeyAction::MAIL_READ, &b("Enter")).unwrap_err().contains("fixed"));
    w.app.keymap.set(KeyAction::MAIL_READ, b("G")).unwrap();
    w.press(Key::J, Modifiers::NONE);
    assert_eq!(w.app.mail.cursor, Some(0));
    // the old key does nothing now
    w.press(Key::U, Modifiers::NONE);
    w.frame(vec![]);
    assert!(w.pending_is_empty() && w.has("mail:unread:0"), "u no longer marks read");
    // the new key does
    w.press(Key::G, Modifiers::NONE);
    w.settle_ops();
    w.frame(vec![]);
    assert!(!w.has("mail:unread:0"), "g marks read");
    assert_eq!(w.server_flags("INBOX", 4), vec!["\\Seen"]);
}

// spec: MAIL-065, MAIL-066
#[test]
fn sync_load_attachments_search_scope_and_the_password_field_work_from_the_keyboard() {
    let mut w = W::new("kbd", true);
    secrets::clear_mail_secret(&w.account.id, MailSecret::Password);
    w.frame(vec![]);
    // Ctrl+R syncs; with no password the question appears with the keyboard in its field, so the
    // letters of the password are typed and trigger no mail key (s, e, c, r, t)
    w.press(Key::R, Modifiers::COMMAND);
    w.until("the question appears", |a| a.mail.prompt.is_some());
    w.frame(vec![]);
    assert!(w.ctx.memory(|m| m.focused().is_some()), "the password field has the keyboard");
    w.type_text(PASSWORD);
    assert_eq!(w.app.mail.prompt.as_ref().map(|p| p.text.expose()), Some(PASSWORD));
    assert!(w.app.mail.compose.is_none(), "the letters typed no mail keys");
    w.frame(vec![Event::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
    let id = w.account.id.clone();
    w.until("the sync ends well", move |a| a.mail.syncs.get(&id).is_some_and(|r| r.finished.is_some() && r.errors.is_empty()) && a.mail.total == 3);
    w.frame(vec![]);
    // `t` switches the search between all folders and this one
    assert!(w.app.mail.search_all);
    w.press(Key::T, Modifiers::NONE);
    assert!(!w.app.mail.search_all);
    w.press(Key::T, Modifiers::NONE);
    assert!(w.app.mail.search_all);
    // `]` selects the attachment, Shift+O saves it into the vault
    w.open_mail("Report attached");
    w.frame(vec![]);
    w.press(Key::CloseBracket, Modifiers::NONE);
    assert_eq!(w.app.mail.att_sel, 0);
    assert!(w.shows("▸ report.pdf"), "the selected attachment is marked");
    let before = w.vault_files();
    w.press(Key::O, Modifiers::SHIFT);
    let saved: Vec<String> = w.vault_files().into_iter().filter(|f| !before.contains(f)).collect();
    assert_eq!(saved.len(), 1, "{saved:?}");
    assert_eq!(std::fs::read(w.dir.join(&saved[0])).unwrap(), b"Hello PDF");
    // Shift+L loads a message that is not here
    w.open_folder("Trash");
    let trash = w.folder_id("Trash");
    w.until("the listing arrives", move |a| matches!(a.mail.paging.listings.get(&trash), Some(ListingState::Done(_))) && a.mail.total == 2);
    w.open_row(0);
    assert!(matches!(w.app.mail.open.as_ref().map(|o| &o.body), Some(Body::NeedsDownload)));
    w.press(Key::L, Modifiers::SHIFT);
    w.until("the message arrives", |a| matches!(a.mail.open.as_ref().map(|o| &o.body), Some(Body::Ready(_))));
    // Esc closes the message, and at last dismisses the note of a failed action
    w.app.mail.problems.push("the server said no".into());
    w.press(Key::Escape, Modifiers::NONE);
    assert!(w.app.mail.open.is_none());
    assert_eq!(w.app.mail.problems.len(), 1);
    w.press(Key::Escape, Modifiers::NONE);
    assert!(w.app.mail.problems.is_empty());
    // `a` opens the account settings
    w.press(Key::A, Modifiers::NONE);
    w.frame(vec![]);
    assert!(w.app.modal.as_ref().is_some_and(Modal::is_mail_accounts));
}

// ------------------------------------------------------------ the keyboard of drafts, outbox, the menu and the unsent window

use crate::mail::outbox::{Outbox, Outcome};

impl W {
    /// Is the cursor colour painted over this control?
    fn cursor_painted_on(&self, key: &str) -> bool {
        let r = self.rect(key);
        let c = crate::theme::palette().accent.gamma_multiply(0.25);
        self.fills.iter().any(|(f, col)| *col == c && f.intersects(r))
    }

    /// Put mails into the outbox files: `kind` 0 waits (for an hour), 1 failed, 2 may have been sent.
    fn put_in_outbox(&mut self, subject: &str, kind: u8) {
        self.put_in_outbox_with(subject, kind, "the text", "550 no such user");
    }

    /// The same with the text of the mail and the words of the server (or of the connection) given.
    fn put_in_outbox_with(&mut self, subject: &str, kind: u8, body: &str, error: &str) {
        let account = self.account.id.clone();
        self.put_in_outbox_for(&account, subject, kind, body, error);
    }

    /// The same for the account with this id, set up or not.
    fn put_in_outbox_for(&mut self, account: &str, subject: &str, kind: u8, body: &str, error: &str) {
        let ob = Outbox::new(&self.app.mail.root);
        let real = crate::time::now();
        let d = crate::mail::outbox::tests::draft(account, subject, body);
        let b = crate::mail::compose::build(&d, &crate::mail::compose::BuildOptions { now: real, ..Default::default() }).unwrap();
        ob.queue(&d, &b, real, real + 3600, "2026-11-14").unwrap();
        if kind > 0 {
            ob.begin_send(&d.account, &d.id, real + 4000).unwrap();
            let out = if kind == 1 { Outcome::Failed(error.into()) } else { Outcome::Unsure(error.into()) };
            ob.finish(&d.account, &d.id, out, real).unwrap();
        }
        self.app.mail.refresh_local();
        self.frame(vec![]);
    }

    /// Move the cursor of the outbox list to the mail with this subject, with the keys.
    fn outbox_go(&mut self, subject: &str) {
        let acct = self.account.id.clone();
        let at = self.app.mail.local_items.iter().filter(|i| i.account == acct).position(|i| i.subject == subject).unwrap_or_else(|| panic!("no {subject:?} in the outbox"));
        for _ in 0..8 {
            self.press(Key::K, Modifiers::NONE);
        }
        for _ in 0..at {
            self.press(Key::J, Modifiers::NONE);
        }
        assert_eq!(self.app.mail.outbox_sel.as_ref().map(|k| k.1.clone()), self.app.mail.local_items.iter().find(|i| i.subject == subject).map(|i| i.id.clone()), "the mail under the cursor is the selected one");
    }
}

// spec: MAIL-067
#[test]
fn drafts_and_outbox_lists_work_from_the_keyboard() {
    let (mut w, smtp) = compose_world("kbd-local", 30);
    let acct = w.account.id.clone();
    let ob = Outbox::new(&w.app.mail.root);
    for (i, subject) in ["First draft", "Second draft"].iter().enumerate() {
        ob.save_draft(&crate::mail::outbox::tests::draft(&acct, subject, "words"), NOW + i as i64).unwrap();
    }
    for (subject, kind) in [("Waiting", 0), ("Failed A", 1), ("Unsure", 2), ("Failed B", 1), ("Failed C", 1)] {
        w.put_in_outbox(subject, kind);
    }
    // Drafts: j / k move a visible cursor; a message key does not touch the Inbox
    w.click(&format!("mail:drafts:{acct}"));
    w.frame(vec![]);
    assert_eq!(w.app.mail.pane, Pane::List);
    w.press(Key::J, Modifiers::NONE);
    assert_eq!(w.app.mail.cursor, Some(0));
    assert!(w.cursor_painted_on("mail:draft:0"), "the row under the cursor is painted");
    w.press(Key::J, Modifiers::NONE);
    assert_eq!(w.app.mail.cursor, Some(1));
    w.press(Key::J, Modifiers::NONE);
    assert_eq!(w.app.mail.cursor, Some(1), "the last row stops the cursor");
    w.press(Key::K, Modifiers::NONE);
    assert_eq!(w.app.mail.cursor, Some(0));
    w.press(Key::U, Modifiers::NONE);
    w.press(Key::S, Modifiers::NONE);
    w.settle_ops();
    assert!(w.server_flags("INBOX", 3).is_empty(), "u and s did not act on a message of the Inbox");
    // e (and Enter) open the draft under the cursor
    let first = w.app.mail.local_drafts[0].subject.clone();
    w.press_text(Key::E, Modifiers::NONE, "e");
    w.until("the draft opens", |a| a.mail.compose.is_some());
    assert_eq!(w.compose_field("subject"), first);
    w.app.mail.compose_close();
    w.until("the editor is closed", |a| a.mail.compose.is_none());
    w.frame(vec![Event::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
    w.until("Enter opens it too", |a| a.mail.compose.is_some());
    w.app.mail.compose_close();
    w.until("the editor is closed again", |a| a.mail.compose.is_none());
    // d discards the draft; the cursor stays in the list
    w.press(Key::D, Modifiers::NONE);
    assert_eq!(w.drafts_on_disk().len(), 1);
    assert_eq!(w.app.mail.cursor, Some(0));
    w.press(Key::Delete, Modifiers::NONE);
    assert!(w.drafts_on_disk().is_empty());
    assert_eq!(w.app.mail.cursor, None, "no row is left to stand on");

    // Outbox: the cursor selects the mail, the detail shows it
    w.click(&format!("mail:outbox:{acct}"));
    w.frame(vec![]);
    w.outbox_go("Failed A");
    assert!(w.cursor_painted_on(&format!("mail:outbox:{}", w.app.mail.cursor.unwrap())));
    w.frame(vec![]);
    assert!(w.shows("was not sent") && w.shows("550"), "the detail shows what happened");
    // Shift+S retries a failed mail
    w.press_text(Key::S, Modifiers::SHIFT, "S");
    w.until("the failed mail went out", |_| smtp.state().received.len() == 1);
    // and sends one that may have been sent again
    w.outbox_go("Unsure");
    w.press_text(Key::S, Modifiers::SHIFT, "S");
    w.until("the unsure mail went out again", |_| smtp.state().received.len() == 2);
    // e takes a failed mail back into the editor
    w.outbox_go("Failed B");
    w.press_text(Key::E, Modifiers::NONE, "e");
    w.until("the editor opens", |a| a.mail.compose.is_some());
    assert_eq!(w.compose_field("subject"), "Failed B");
    w.app.mail.compose_close();
    w.until("the editor is closed", |a| a.mail.compose.is_none());
    // e does nothing for a mail that waits; z takes it back into the editor
    w.outbox_go("Waiting");
    w.press_text(Key::E, Modifiers::NONE, "e");
    assert!(w.app.mail.compose.is_none(), "a waiting mail is taken back with z");
    w.press_text(Key::Z, Modifiers::NONE, "z");
    w.until("the waiting mail is back in the editor", |a| a.mail.compose.is_some());
    assert_eq!(w.compose_field("subject"), "Waiting");
    w.app.mail.compose_close();
    w.until("the editor is closed once more", |a| a.mail.compose.is_none());
    // d discards the record of a failed mail
    w.click(&format!("mail:outbox:{acct}"));
    w.frame(vec![]);
    w.outbox_go("Failed C");
    let before = w.items().len();
    w.press(Key::D, Modifiers::NONE);
    assert_eq!(w.items().len(), before - 1);
    assert!(w.items().iter().all(|i| i.subject != "Failed C"));
}

// spec: MAIL-067
#[test]
fn the_cursor_of_the_outbox_stays_where_it_is_when_the_index_is_read_again() {
    let (mut w, _smtp) = compose_world("kbd-local-refresh", 30);
    let acct = w.account.id.clone();
    // more rows than the Inbox behind the list has (3)
    for subject in ["One", "Two", "Three", "Four", "Five"] {
        w.put_in_outbox(subject, 1);
    }
    w.click(&format!("mail:outbox:{acct}"));
    w.frame(vec![]);
    w.outbox_go("Five");
    let (cursor, selected) = (w.app.mail.cursor, w.app.mail.outbox_sel.clone());
    // a send that ends reports to the window, which reads the index again: the Inbox behind the list has other rows
    w.app.mail.mark_dirty();
    w.frame(vec![]);
    assert_eq!((w.app.mail.cursor, w.app.mail.outbox_sel.clone()), (cursor, selected), "the index was read again and the cursor did not move");
}

// spec: MAIL-068
#[test]
fn the_menu_of_a_row_opens_by_key_and_is_driven_by_the_arrows_enter_and_esc() {
    let (mut w, _smtp) = compose_world("menukey", 30);
    w.press(Key::J, Modifiers::NONE);
    assert_eq!(w.app.mail.cursor, Some(0));
    w.press(Key::X, Modifiers::NONE);
    assert_eq!(w.app.mail.marked.len(), 1);
    // Shift+F10 opens the menu at the row, the first entry is marked
    w.press(Key::F10, Modifiers::SHIFT);
    assert!(w.has("mail:ctx-read") && w.has("mail:ctx-flag") && w.has("mail:ctx-move") && w.has("mail:ctx-delete"));
    assert_eq!(w.rect("mail:menu-sel"), w.rect("mail:ctx-read"));
    // no other key acts meanwhile: d would delete
    w.press(Key::D, Modifiers::NONE);
    w.settle_ops();
    assert_eq!(w.server_uids("INBOX").len(), 3, "d did not delete");
    assert!(w.has("mail:ctx-read"), "the menu is still open");
    // ↓ marks the next entry
    w.press(Key::ArrowDown, Modifiers::NONE);
    assert_eq!(w.rect("mail:menu-sel"), w.rect("mail:ctx-flag"));
    w.press(Key::J, Modifiers::NONE);
    assert_eq!(w.rect("mail:menu-sel"), w.rect("mail:ctx-move"));
    w.press(Key::K, Modifiers::NONE);
    w.press(Key::ArrowUp, Modifiers::NONE);
    w.press(Key::ArrowUp, Modifiers::NONE);
    assert_eq!(w.rect("mail:menu-sel"), w.rect("mail:ctx-read"), "the mark stops at the first entry");
    // Esc closes only the menu: the mark of the message stays
    w.press(Key::Escape, Modifiers::NONE);
    assert!(!w.has("mail:ctx-read"));
    assert_eq!(w.app.mail.marked.len(), 1, "Esc closed the menu and nothing else");
    // the Menu key opens it again; ↓ Enter flags the marked mail
    w.press(Key::Menu, Modifiers::NONE);
    assert!(w.has("mail:ctx-flag"));
    w.press(Key::ArrowDown, Modifiers::NONE);
    w.press(Key::Enter, Modifiers::NONE);
    assert!(!w.has("mail:ctx-flag"), "Enter ran the entry and closed the menu");
    w.settle_ops();
    assert_eq!(w.server_flags("INBOX", 3), vec!["\\Flagged"]);
    // a click outside closes it
    w.press(Key::Menu, Modifiers::NONE);
    assert!(w.has("mail:ctx-read"));
    w.click_at(Pos2::new(1400.0, 800.0), Modifiers::NONE);
    assert!(!w.has("mail:ctx-read"));
    // a draft has a menu too
    let acct = w.account.id.clone();
    Outbox::new(&w.app.mail.root).save_draft(&crate::mail::outbox::tests::draft(&acct, "Menu draft", "words"), NOW).unwrap();
    w.app.mail.refresh_local();
    w.click(&format!("mail:drafts:{acct}"));
    w.frame(vec![]);
    w.press(Key::Menu, Modifiers::NONE);
    assert!(!w.has("mail:draft-discard:0"), "no cursor, no menu");
    w.press(Key::J, Modifiers::NONE);
    w.press(Key::Menu, Modifiers::NONE);
    assert!(w.has("mail:draft-discard:0"));
    w.press(Key::Enter, Modifiers::NONE);
    assert!(w.drafts_on_disk().is_empty(), "the menu entry discarded the draft");
    assert!(!w.has("mail:draft-discard:0"));
    // the Outbox has no row menu
    w.click(&format!("mail:outbox:{acct}"));
    w.press(Key::J, Modifiers::NONE);
    w.press(Key::Menu, Modifiers::NONE);
    assert!(w.app.mail.kbd.menu.is_none());
}

// spec: TXT-013
#[test]
fn txt_013_the_text_cursor_takes_the_arrows_from_the_mail_list_only_while_it_is_on() {
    let (mut w, _smtp) = compose_world("textcursor", 30);
    w.app.keymap.set(crate::keys::Action::TextCursor, crate::keys::Binding::parse("F7").unwrap()).unwrap();
    let open = |w: &W| w.app.mail.open.as_ref().map(|o| o.msg.uid);
    w.press(Key::J, Modifiers::NONE);
    w.press(Key::Enter, Modifiers::NONE);
    w.until("the message is read", |a| matches!(a.mail.open.as_ref().map(|o| &o.body), Some(Body::Ready(_))));
    w.settle();
    let first = open(&w).expect("a message is open");
    w.press(Key::F7, Modifiers::NONE);
    w.settle();
    // the cursor is in the mail: Shift and an arrow select, which is copied
    w.press(Key::ArrowRight, Modifiers::SHIFT);
    w.copied = None;
    w.frame(vec![Event::Copy]);
    assert_eq!(w.copied.as_ref().map(|t| t.chars().count()), Some(1), "{:?}", w.copied);
    w.press(Key::ArrowDown, Modifiers::NONE);
    w.settle();
    assert_eq!(open(&w), Some(first), "the arrows are the cursor's");
    w.press(Key::Escape, Modifiers::NONE);
    w.press(Key::ArrowDown, Modifiers::NONE);
    w.settle();
    assert_ne!(open(&w), Some(first), "without it they move in the list");
}

// spec: MAIL-068, UX-003
#[test]
fn mail_068_a_letter_set_for_the_menu_key_works_in_the_mail_view() {
    let (mut w, _smtp) = compose_world("menuletter", 30);
    w.app.keymap.set(crate::keys::Action::MAIL_MENU, crate::keys::Binding::parse("Q").unwrap()).unwrap();
    w.press(Key::J, Modifiers::NONE);
    w.press(Key::Q, Modifiers::NONE);
    assert!(w.has("mail:ctx-read"), "the letter opens the menu of the row");
    w.press(Key::Escape, Modifiers::NONE);
    assert!(!w.has("mail:ctx-read"));
}

// spec: MAIL-069
#[test]
fn the_unsent_window_is_driven_from_the_keyboard() {
    let mut w = world_with_unsent("unsent-kbd", 3);
    assert!(!w.app.mail.unsent_open);
    w.press_text(Key::U, Modifiers::SHIFT, "U");
    w.settle();
    assert!(w.app.mail.unsent_open, "Shift+U opens the window");
    let first = w.rect("mail:unsent-sel");
    // the window has the keyboard: c does not start a mail, j moves the mark
    w.press_text(Key::C, Modifiers::NONE, "c");
    assert!(w.app.mail.compose.is_none());
    w.press(Key::J, Modifiers::NONE);
    w.frame(vec![]);
    assert!(w.rect("mail:unsent-sel").min.y > first.min.y, "the mark moved down");
    let marked = w.app.mail.unsent[1].subject.clone();
    // Enter uploads the marked mail again, once
    w.frame(vec![Event::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
    w.until("the copy was queued and is not listed any more", |a| a.mail.unsent.len() == 2);
    assert!(w.app.mail.unsent.iter().all(|c| c.subject != marked));
    w.settle_ops();
    let server = w.server.state.clone();
    w.until("it reached the server", |_| server.lock().unwrap().messages("Sent").len() == 2);
    // d dismisses the marked one
    let next = w.app.mail.unsent[1.min(w.app.mail.unsent.len() - 1)].subject.clone();
    w.press(Key::J, Modifiers::NONE);
    w.press(Key::D, Modifiers::NONE);
    assert_eq!(w.app.mail.unsent.len(), 1);
    assert!(w.app.mail.unsent.iter().all(|c| c.subject != next));
    // Esc closes the window, Shift+U opens and closes it
    w.press(Key::Escape, Modifiers::NONE);
    assert!(!w.app.mail.unsent_open);
    w.press_text(Key::U, Modifiers::SHIFT, "U");
    assert!(w.app.mail.unsent_open);
    w.press_text(Key::U, Modifiers::SHIFT, "U");
    assert!(!w.app.mail.unsent_open);
    // the last one dismissed: the window goes, and Shift+U has nothing to show
    w.press_text(Key::U, Modifiers::SHIFT, "U");
    assert!(w.app.mail.unsent_open);
    w.press(Key::Delete, Modifiers::NONE);
    w.frame(vec![]);
    assert!(w.app.mail.unsent.is_empty() && !w.app.mail.unsent_open);
    w.press_text(Key::U, Modifiers::SHIFT, "U");
    assert!(!w.app.mail.unsent_open);
}

fn two_attachments(day: u32) -> Vec<u8> {
    format!("From: Carol <carol@x.de>\r\nTo: ada@example.com\r\nSubject: Two files\r\nDate: {day:02} Nov 2026 09:30:00 +0100\r\nMessage-ID: <two@fake>\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"b2\"\r\n\r\n--b2\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nBoth files are attached.\r\n--b2\r\nContent-Type: text/plain; name=\"a.txt\"\r\nContent-Disposition: attachment; filename=\"a.txt\"\r\nContent-Transfer-Encoding: base64\r\n\r\nSGVsbG8gQQ==\r\n--b2\r\nContent-Type: text/plain; name=\"b.txt\"\r\nContent-Disposition: attachment; filename=\"b.txt\"\r\nContent-Transfer-Encoding: base64\r\n\r\nSGVsbG8gQg==\r\n--b2--\r\n").into_bytes()
}

/// What the pretend opener was given: the target and the bytes of the file it points to.
type OpenedTarget = (String, Vec<u8>);

// spec: MAIL-065
#[test]
fn o_opens_the_selected_attachment_through_the_opener_and_the_bracket_key_cycles_through_several() {
    let mut w = W::new("att-two", true);
    w.server.state().add_message("INBOX", two_attachments(15), NOW - 86_400);
    w.sync_and_wait();
    w.until("the Inbox is open", |a| a.mail.total == 4);
    // a pretend program: nothing starts, the opener tells what it was given
    let opened: Arc<std::sync::Mutex<Vec<OpenedTarget>>> = Arc::default();
    let seen = opened.clone();
    let _program = crate::opener::install_test_browser(Box::new(move |target| {
        let bytes = std::fs::read(target).unwrap_or_default();
        seen.lock().unwrap().push((target.to_string(), bytes));
    }));
    w.open_mail("Two files");
    w.frame(vec![]);
    assert_eq!(w.app.mail.att_sel, 0);
    w.press(Key::CloseBracket, Modifiers::NONE);
    assert_eq!(w.app.mail.att_sel, 1);
    assert!(w.shows("▸ b.txt") && !w.shows("▸ a.txt"), "the second attachment is marked");
    w.press_text(Key::O, Modifiers::NONE, "o");
    w.press(Key::CloseBracket, Modifiers::NONE);
    assert_eq!(w.app.mail.att_sel, 0, "after the last one it goes round to the first");
    assert!(w.shows("▸ a.txt"));
    w.press_text(Key::O, Modifiers::NONE, "o");
    w.press(Key::CloseBracket, Modifiers::NONE);
    assert_eq!(w.app.mail.att_sel, 1);
    let got = opened.lock().unwrap().clone();
    assert_eq!(got.len(), 2, "o opened exactly twice: {got:?}");
    assert!(got[0].0.ends_with("b.txt") && got[0].1 == b"Hello B", "{got:?}");
    assert!(got[1].0.ends_with("a.txt") && got[1].1 == b"Hello A", "{got:?}");
    // in the folder pane o opens nothing (MAIL-064)
    w.app.mail.pane = Pane::Folders;
    w.press_text(Key::O, Modifiers::NONE, "o");
    assert_eq!(opened.lock().unwrap().len(), 2);
}

// spec: MAIL-065, MAIL-134
#[test]
fn z_takes_back_the_waiting_mail() {
    let (mut w, smtp) = compose_world("zkey", 30);
    w.press_text(Key::C, Modifiers::NONE, "c");
    w.typ("mail:compose:to", "bob@x.de");
    w.typ("mail:compose:subject", "Back with z");
    w.write_body("precious words");
    w.click("mail:compose:send");
    assert!(!w.compose_open());
    w.until("the strip with Undo shows", |a| a.mail.rects.iter().any(|r| r.0 == "mail:undo-send"));
    assert_eq!(w.items()[0].state, OutState::Queued);
    w.press_text(Key::Z, Modifiers::NONE, "z");
    w.until("the editor is back", |a| a.mail.compose.is_some());
    assert_eq!(w.compose_field("subject"), "Back with z");
    assert!(w.items().is_empty());
    for _ in 0..20 {
        w.frame(vec![]);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(smtp.state().received.is_empty() && smtp.state().commands.is_empty(), "nothing was sent");
}

impl W {
    /// Is a text drawn that is exactly this (a key hint is a text of its own)?
    fn shows_exactly(&self, text: &str) -> bool {
        self.texts.iter().any(|(t, _)| t == text)
    }

    /// Rest the pointer on a control long enough for its tooltip to show.
    fn hover(&mut self, key: &str) {
        let p = self.rect(key).center();
        self.frame(vec![Event::PointerMoved(p)]);
        for _ in 0..16 {
            self.frame(vec![]);
        }
    }

    /// Move the pointer away, so the tooltip goes.
    fn unhover(&mut self) {
        self.frame(vec![Event::PointerMoved(Pos2::new(1400.0, 880.0))]);
        for _ in 0..3 {
            self.frame(vec![]);
        }
    }
}

// spec: MAIL-072
#[test]
fn key_hints_on_menu_entries_and_tooltips_follow_the_registry() {
    use crate::keys::{Action as KeyAction, Binding};
    let (mut w, _smtp) = compose_world("hints", 30);
    let acct = w.account.id.clone();
    // the row menu shows the keys that are set now (the keymap belongs to this app only)
    w.press(Key::J, Modifiers::NONE);
    w.press(Key::Menu, Modifiers::NONE);
    assert!(w.has("mail:ctx-read"));
    for hint in ["u", "s / f", "m", "d / Delete"] {
        assert!(w.shows_exactly(hint), "the menu shows {hint:?}");
    }
    w.press(Key::Escape, Modifiers::NONE);
    // a rebound key shows the new key, an unbound action none
    w.app.keymap.set(KeyAction::MAIL_READ, Binding::parse("G").unwrap()).unwrap();
    w.app.keymap.clear(KeyAction::MAIL_FLAG);
    w.press(Key::Menu, Modifiers::NONE);
    assert!(w.has("mail:ctx-flag"), "the entry stays");
    assert!(w.shows_exactly("g") && !w.shows_exactly("u"), "the rebound key replaces the old one");
    assert!(!w.shows_exactly("s / f") && !w.shows_exactly("s") && !w.shows_exactly("f"), "an unbound action shows no hint");
    assert!(w.shows_exactly("m") && w.shows_exactly("d / Delete"));
    w.press(Key::Escape, Modifiers::NONE);
    // the menu of a draft
    Outbox::new(&w.app.mail.root).save_draft(&crate::mail::outbox::tests::draft(&acct, "Hint draft", "words"), NOW).unwrap();
    w.app.mail.refresh_local();
    w.click(&format!("mail:drafts:{acct}"));
    w.press(Key::J, Modifiers::NONE);
    w.press(Key::Menu, Modifiers::NONE);
    assert!(w.has("mail:draft-discard:0") && w.shows_exactly("d / Delete"));
    w.press(Key::Escape, Modifiers::NONE);

    // a button of the outbox shows its key in its tooltip
    w.app.keymap.reset(KeyAction::MAIL_FLAG);
    w.put_in_outbox("Failed hint", 1);
    w.click(&format!("mail:outbox:{acct}"));
    w.frame(vec![]);
    w.outbox_go("Failed hint");
    w.frame(vec![]);
    // the buttons of the detail also paint the key on the button itself (no hover needed)
    assert!(w.shows_exactly("Shift+S") && w.shows_exactly("e") && w.shows_exactly("d / Delete"), "painted keys: {:?}", w.texts);
    assert!(w.shows_exactly("Retry") && w.shows_exactly("Edit") && w.shows_exactly("Discard"), "the labels stay");
    w.hover("mail:outbox:retry");
    assert!(w.shows("Send the mail again (Shift+S)"), "the default key");
    w.hover("mail:outbox:edit");
    assert!(w.shows("(e)"), "Edit shows e");
    w.unhover();
    w.app.keymap.set(KeyAction::MAIL_RETRY, Binding::parse("Y").unwrap()).unwrap();
    w.frame(vec![]);
    assert!(w.shows_exactly("y") && !w.shows_exactly("Shift+S"), "the rebound key is painted");
    w.hover("mail:outbox:retry");
    assert!(w.shows("Send the mail again (y)") && !w.shows("Shift+S"), "the rebound key");
    w.unhover();
    w.app.keymap.clear(KeyAction::MAIL_RETRY);
    w.frame(vec![]);
    assert!(!w.shows_exactly("y") && !w.shows_exactly("Shift+S") && w.shows_exactly("Retry"), "unbound: no key on the button");
    w.hover("mail:outbox:retry");
    assert!(w.shows_exactly("Send the mail again"), "no key, no hint: {:?}", w.texts);
}

// spec: MAIL-073
#[test]
fn tab_focus_is_drawn_on_the_rows_of_drafts_and_outbox() {
    let (mut w, _smtp) = compose_world("tabfocus", 30);
    let acct = w.account.id.clone();
    Outbox::new(&w.app.mail.root).save_draft(&crate::mail::outbox::tests::draft(&acct, "Focus draft", "words"), NOW).unwrap();
    w.put_in_outbox("Focus failed", 1);
    for (folder, mark) in [(format!("mail:drafts:{acct}"), "mail:draft-focus:0"), (format!("mail:outbox:{acct}"), "mail:outbox-focus:0")] {
        w.click(&folder);
        w.frame(vec![]);
        assert!(!w.has(mark), "{mark} is not drawn before Tab moves there");
        let mut found = false;
        for _ in 0..80 {
            w.frame(vec![Event::Key { key: Key::Tab, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
            w.frame(vec![]);
            if w.has(mark) {
                found = true;
                break;
            }
        }
        assert!(found, "Tab reaches the row and {mark} is drawn");
        assert!(w.rect(mark).width() > 100.0, "it frames the whole row");
    }
}

// spec: MAIL-228
#[test]
fn the_rows_of_drafts_and_outbox_keep_their_margin_whether_selected_or_not() {
    let (mut w, _smtp) = compose_world("row-margin", 30);
    let acct = w.account.id.clone();
    let ob = Outbox::new(&w.app.mail.root);
    for (i, subject) in ["Margin draft A", "Margin draft B"].iter().enumerate() {
        ob.save_draft(&crate::mail::outbox::tests::draft(&acct, subject, "words"), NOW + i as i64).unwrap();
    }
    w.put_in_outbox("Margin failed", 1);
    w.put_in_outbox("Margin unsure", 2);
    // where the text of each row starts, measured from the left edge of its row (the rows are
    // found by their key, the order of mails queued in the same second is not fixed)
    let insets = |w: &W, rows: &[&str]| -> Vec<f32> {
        rows.iter()
            .map(|key| {
                let row = w.rect(key);
                let text = w.text_rects.iter().find(|(t, r)| t.starts_with("Margin ") && row.contains_rect(*r)).unwrap_or_else(|| panic!("a subject is painted inside the row {key} {row:?}: {:?}", w.text_rects)).1;
                text.min.x - row.min.x
            })
            .collect()
    };
    w.click(&format!("mail:drafts:{acct}"));
    w.settle();
    let drafts = insets(&w, &["mail:draft:0", "mail:draft:1"]);
    assert!(drafts.iter().all(|x| *x >= 4.0), "the draft texts keep a margin: {drafts:?}");
    w.open_outbox();
    for subject in ["Margin failed", "Margin unsure"] {
        w.outbox_go(subject);
        w.settle();
        let x = insets(&w, &["mail:outbox:0", "mail:outbox:1"]);
        assert!(x.iter().all(|x| *x >= 4.0), "with {subject} selected every outbox text keeps a margin: {x:?}");
        assert!((x[0] - x[1]).abs() < 0.5, "with {subject} selected the selected and the other row start at the same place: {x:?}");
        assert!((x[0] - drafts[0]).abs() < 0.5, "drafts and outbox rows start at the same place: {x:?} {drafts:?}");
    }
}

impl W {
    /// Tab until the frame of a row with this record key is drawn.
    fn tab_to(&mut self, mark: &str) {
        for _ in 0..80 {
            self.frame(vec![Event::Key { key: Key::Tab, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
            self.frame(vec![]);
            if self.has(mark) {
                return;
            }
        }
        panic!("Tab never reached {mark}");
    }
}

// spec: MAIL-073
#[test]
fn tab_focus_is_drawn_on_the_rows_of_the_message_list() {
    let (mut w, _smtp) = compose_world("tabfocus-list", 30);
    assert!(!w.has("mail:row-focus:0") && !w.has("mail:row-focus:1"), "no frame before Tab moves to a row");
    w.tab_to("mail:row-focus:0");
    assert!(w.rect("mail:row-focus:0").width() > 100.0, "it frames the whole row");
    assert_eq!(w.app.mail.cursor, Some(0), "the framed row is the cursor");
}

// spec: MAIL-224
#[test]
fn the_mail_keys_work_while_tab_has_put_the_focus_on_a_row() {
    let (mut w, _smtp) = compose_world("tabkeys", 30);
    let acct = w.account.id.clone();
    Outbox::new(&w.app.mail.root).save_draft(&crate::mail::outbox::tests::draft(&acct, "Focus draft", "words"), NOW).unwrap();
    w.click(&format!("mail:drafts:{acct}"));
    w.frame(vec![]);
    w.tab_to("mail:draft-focus:0");
    assert!(w.app.mail.compose.is_none());
    w.press_text(Key::E, Modifiers::NONE, "e");
    assert!(w.app.mail.compose.is_some(), "e opens the draft although a row has the focus");
    assert_eq!(w.compose_field("subject"), "Focus draft");
}

// spec: MAIL-224
#[test]
fn a_key_typed_in_a_text_field_stays_with_the_field_and_triggers_no_mail_action() {
    let (mut w, _smtp) = compose_world("tabtext", 30);
    w.click("mail:search");
    w.press_text(Key::C, Modifiers::NONE, "c");
    assert!(w.app.mail.compose.is_none(), "c is typed, it does not start a new mail");
    assert_eq!(w.app.mail.query, "c");
}

// ------------------------------------------------------------ narrow windows (MAIL-225, MAIL-226)

/// The sizes of the window the narrow-window tests run in: (width, height, both sidebars open).
const SMALL: (f32, f32, bool) = (720.0, 480.0, false);
const MEDIUM: (f32, f32, bool) = (960.0, 600.0, true);
const SMALL_WITH_SIDEBARS: (f32, f32, bool) = (720.0, 480.0, true);

impl W {
    /// Run the frames in a window of this size, with both sidebars of the app open or hidden.
    fn resize(&mut self, (w, h, sidebars): (f32, f32, bool)) {
        self.size = Vec2::new(w, h);
        self.app.cfg.show_left = sidebars;
        self.app.cfg.show_right = sidebars;
        for _ in 0..6 {
            self.frame(vec![]);
        }
    }

    /// Is the whole control inside the window, inside the view and inside the message pane?
    fn in_view(&self, key: &str) -> bool {
        let r = self.rect(key);
        Rect::from_min_size(Pos2::ZERO, self.size).contains_rect(r) && self.rect("mail:body").contains_rect(r) && self.rect("mail:pane:message").contains_rect(r)
    }

    /// Turn the wheel over the message pane until the control is in view (it takes a few frames to scroll).
    fn reach(&mut self, key: &str) {
        for _ in 0..40 {
            if self.in_view(key) {
                // the scrolling takes a few frames to come to rest
                let mut r = self.rect(key);
                for _ in 0..60 {
                    self.frame(vec![]);
                    let now = self.rect(key);
                    if now == r {
                        break;
                    }
                    r = now;
                }
                if self.in_view(key) {
                    return;
                }
            }
            let at = self.rect("mail:pane:message").intersect(self.rect("mail:body")).center();
            self.frame(vec![Event::PointerMoved(at)]);
            self.frame(vec![Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: Vec2::new(0.0, -80.0), modifiers: Modifiers::NONE, phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel }]);
            self.frame(vec![]);
        }
        panic!("{key} is not reachable: {:?} in a window of {:?}, view {:?}, message pane {:?}", self.rect(key), self.size, self.rect("mail:body"), self.rect("mail:pane:message"));
    }

    /// Run frames until the panes stand still (scrolling takes a few of them).
    fn rest(&mut self) {
        let mut at = self.rect("mail:pane:message");
        let mut same = 0;
        for _ in 0..120 {
            self.frame(vec![]);
            let now = self.rect("mail:pane:message");
            same = if now == at { same + 1 } else { 0 };
            at = now;
            if same >= 6 {
                break;
            }
        }
    }

    /// Show the outbox of the account, with the keyboard in the list.
    fn open_outbox(&mut self) {
        let acct = self.account.id.clone();
        self.app.mail.select_local(crate::mail::compose_ui::LocalView::Outbox(acct));
        self.app.mail.pane = Pane::List;
        self.frame(vec![]);
    }
}

// spec: MAIL-225, MAIL-226
#[test]
fn the_buttons_of_the_outbox_detail_are_reachable_and_work_in_narrow_windows() {
    for (n, size) in [SMALL, MEDIUM].into_iter().enumerate() {
        let (mut w, _smtp) = compose_world(&format!("narrow-outbox-{n}"), 30);
        w.put_in_outbox("Failed one", 1);
        w.put_in_outbox("Unsure one", 2);
        w.resize(size);
        w.open_outbox();
        for (subject, buttons) in [("Failed one", ["retry", "edit", "discard"]), ("Unsure one", ["send-again", "edit", "discard"])] {
            w.app.mail.pane = Pane::List;
            w.outbox_go(subject);
            w.press(Key::L, Modifiers::COMMAND);
            assert_eq!(w.app.mail.pane, Pane::Message);
            for _ in 0..4 {
                w.frame(vec![]);
            }
            for b in buttons {
                w.reach(&format!("mail:outbox:{b}"));
            }
            // reachable means it can be clicked: Discard takes the mail out of the outbox
            let before = w.app.mail.local_items.len();
            w.click("mail:outbox:discard");
            w.until("the mail is out of the outbox", move |a| a.mail.local_items.len() == before - 1);
            assert!(!w.app.mail.local_items.iter().any(|i| i.subject == subject), "{subject} was discarded at {size:?}");
        }
    }
}

// spec: MAIL-226
#[test]
fn a_long_outbox_detail_scrolls_so_that_its_buttons_stay_reachable_in_a_short_window() {
    let (mut w, _smtp) = compose_world("narrow-long", 30);
    let words = "The server answered that it will not take this mail because of the size, the sender, the weather and a lot of other things. ".repeat(6);
    w.put_in_outbox_with("A long story", 2, &"the text of the mail\n".repeat(60), &words);
    w.resize((720.0, 400.0, false));
    w.open_outbox();
    w.outbox_go("A long story");
    w.press(Key::L, Modifiers::COMMAND);
    for _ in 0..4 {
        w.frame(vec![]);
    }
    assert!(!w.in_view("mail:outbox:discard"), "the buttons are below the end of the pane before it is scrolled: {:?} {:?}", w.rect("mail:outbox:discard"), w.rect("mail:pane:message"));
    let y = w.rect("mail:outbox:discard").min.y;
    w.reach("mail:outbox:discard");
    assert!(w.rect("mail:outbox:discard").min.y < y, "the content moved up");
    w.click("mail:outbox:discard");
    w.until("the mail is out of the outbox", |a| !a.mail.local_items.iter().any(|i| i.subject == "A long story"));
}

// spec: MAIL-225
#[test]
fn the_panes_keep_their_minimum_widths_and_the_one_with_the_keyboard_is_scrolled_into_view() {
    let mut w = W::new("narrow-panes", true);
    let window = |w: &W| Rect::from_min_size(Pos2::ZERO, w.size);
    // all three fit at the smallest window with the sidebars hidden: nothing scrolls
    w.resize(SMALL);
    for (pane, min) in [("folders", 170.0), ("list", 220.0), ("message", 280.0)] {
        let r = w.rect(&format!("mail:pane:{pane}"));
        assert!(r.width() >= min, "{pane} is {} wide", r.width());
        assert!(w.rect("mail:body").contains_rect(r) && window(&w).contains_rect(r), "{pane} {r:?} is inside the view without scrolling");
    }
    // narrower than the three minimums: no pane gives way, and the keyboard pane is in view
    for size in [MEDIUM, SMALL_WITH_SIDEBARS] {
        w.resize(size);
        let body = w.rect("mail:body");
        assert!(body.width() < 670.0, "{size:?} is a narrow view: {body:?}");
        for (pane, min) in [("folders", 170.0), ("list", 220.0), ("message", 280.0)] {
            assert!(w.rect(&format!("mail:pane:{pane}")).width() >= min, "{pane} keeps its minimum at {size:?}");
        }
        let in_view = |w: &W, pane: &str| {
            let r = w.rect(&format!("mail:pane:{pane}"));
            let shown = r.intersect(w.rect("mail:body")).width();
            assert!(shown >= r.width().min(body.width()) - 8.0, "{pane} at {size:?}: {shown} of {} points are in view ({r:?} in {body:?})", r.width());
        };
        w.app.mail.pane = Pane::List;
        w.rest();
        in_view(&w, "list");
        for (key, pane, name) in [(Key::L, Pane::Message, "message"), (Key::H, Pane::List, "list"), (Key::H, Pane::Folders, "folders"), (Key::L, Pane::List, "list"), (Key::L, Pane::Message, "message")] {
            w.press(key, Modifiers::COMMAND);
            w.rest();
            assert_eq!(w.app.mail.pane, pane);
            in_view(&w, name);
        }
    }
}

// spec: MAIL-225
#[test]
fn the_buttons_of_an_open_message_are_reachable_in_narrow_windows() {
    let mut w = W::new("narrow-read", true);
    w.sync_and_wait();
    w.until("the Inbox is open", |a| a.mail.total == 3);
    for (n, size) in [SMALL, MEDIUM].into_iter().enumerate() {
        w.resize(size);
        w.app.mail.pane = Pane::List;
        w.open_mail(if n == 0 { "Invoice 2026" } else { "Lunch plans" });
        w.press(Key::L, Modifiers::COMMAND);
        w.rest();
        for b in ["reply", "reply-all", "forward", "import", "read-toggle", "flag-toggle", "move", "delete"] {
            w.reach(&format!("mail:{b}"));
        }
        let message = w.rect("mail:pane:message");
        assert!(message.width() >= 280.0 && w.rect("mail:body").contains_rect(message), "the message pane is whole in the view at {size:?}: {message:?} in {:?}", w.rect("mail:body"));
    }
}

/// A key press with Alt held; the letter comes with it as text, as it does from a real keyboard.
fn alt(w: &mut W, key: Key, letter: &str) {
    w.press_text(key, Modifiers::ALT, letter);
}

// spec: MAIL-229, KEY-012
#[test]
fn alt_keys_do_what_the_buttons_of_the_open_mail_do() {
    let mut w = inbox_with_cursor("altbuttons");
    w.open_mail("Lunch plans"); // uid 2
    w.frame(vec![]);
    // Alt+U: mark read; Alt+G: flag
    alt(&mut w, Key::U, "u");
    w.settle_ops();
    assert_eq!(w.server_flags("INBOX", 2), vec!["\\Seen"]);
    alt(&mut w, Key::G, "g");
    w.settle_ops();
    assert!(w.server_flags("INBOX", 2).contains(&"\\Flagged".to_string()));
    // the bare letters still do their own work, and Alt+letter is not a bare letter
    assert!(w.app.mail.compose.is_none());
    // Alt+M: the list of folders; Esc closes it
    alt(&mut w, Key::M, "m");
    assert!(w.app.mail.mover.is_some(), "Alt+M opens the list of folders");
    w.esc();
    assert!(w.app.mail.mover.is_none());
    // Alt+I: the Import dialog
    alt(&mut w, Key::I, "i");
    w.until("the dialog opens", |a| matches!(a.modal, Some(Modal::Import(_))));
    w.app.modal = None;
    w.frame(vec![]);
    // Alt+D: Trash
    alt(&mut w, Key::D, "d");
    w.settle_ops();
    assert_eq!(w.server_uids("INBOX"), vec![1, 3], "Alt+D moved mail 2 to Trash");
    // Alt+C: closes the open mail
    w.open_mail("Invoice 2026");
    alt(&mut w, Key::C, "c");
    assert!(w.app.mail.open.is_none(), "Alt+C closes the mail");
    // nothing open: the others do nothing
    alt(&mut w, Key::D, "d");
    w.settle_ops();
    assert_eq!(w.server_uids("INBOX"), vec![1, 3], "Alt+D without an open mail deletes nothing");
}

// spec: MAIL-229
#[test]
fn alt_r_a_and_f_answer_and_forward_the_open_mail() {
    let (mut w, _smtp) = compose_world("altanswer", 10);
    w.open_mail("Invoice 2026"); // from Bob
    alt(&mut w, Key::R, "r");
    w.until("reply opens", |a| a.mail.compose.is_some());
    assert_eq!(w.compose_field("subject"), "Re: Invoice 2026");
    w.esc();
    alt(&mut w, Key::A, "a");
    w.until("reply all opens", |a| a.mail.compose.is_some());
    assert_eq!(w.compose_field("to"), "Bob <bob@x.de>");
    w.esc();
    alt(&mut w, Key::F, "f");
    w.until("forward opens", |a| a.mail.compose.is_some());
    assert_eq!(w.compose_field("subject"), "Fwd: Invoice 2026");
    assert!(!w.server.state().messages("INBOX").iter().any(|m| m.1.contains(&"\\Flagged".to_string())), "Alt+F forwards, it does not flag");
}

/// The buttons of the open mail: the record name of each (Close has none) and the action whose key it shows.
const MAIL_BUTTONS: [(&str, crate::keys::Action); 9] = {
    use crate::keys::Action as A;
    [
        ("mail:import", A::MAIL_BTN_IMPORT),
        ("Close", A::MAIL_BTN_CLOSE),
        ("mail:reply", A::MAIL_BTN_REPLY),
        ("mail:reply-all", A::MAIL_BTN_REPLY_ALL),
        ("mail:forward", A::MAIL_BTN_FORWARD),
        ("mail:read-toggle", A::MAIL_BTN_READ),
        ("mail:flag-toggle", A::MAIL_BTN_FLAG),
        ("mail:move", A::MAIL_BTN_MOVE),
        ("mail:delete", A::MAIL_BTN_DELETE),
    ]
};

/// The badges drawn on the button `key` of the open mail.
fn badges_at(w: &W, key: &str) -> Vec<String> {
    let button = if key == "Close" { w.text_rects.iter().find(|(t, _)| t == "Close").expect("the Close button").1.expand(2.0) } else { w.rect(key) };
    // the badge sits at the bottom right corner, over the edge by 2 points
    w.badges.iter().filter(|(_, at)| button.expand(6.0).contains(*at) && at.x > button.center().x).map(|(t, _)| t.clone()).collect()
}

// spec: MAIL-229, KEY-012, KEY-016
#[test]
fn holding_alt_shows_the_key_badge_of_each_button_of_the_open_mail_and_a_rebound_key_moves_it() {
    use crate::keys::{Action as KeyAction, Binding};
    let mut w = inbox_with_cursor("altbadges");
    w.open_mail("Lunch plans");
    w.frame(vec![]);
    assert!(w.badges.is_empty(), "no badge without Alt: {:?}", w.badges);
    w.frame_held(vec![], Modifiers::ALT);
    for (key, a) in MAIL_BUTTONS {
        let want = w.app.keymap.alt_badge(a).expect("a default Alt key");
        assert_eq!(badges_at(&w, key), vec![want], "{key}: {:?}", w.badges);
    }
    // no letter of the label needs to be the key, and a button that had no key of its own gets one
    w.app.keymap.set(KeyAction::MAIL_BTN_DELETE, Binding::parse("Alt+Q").unwrap()).unwrap();
    w.app.keymap.clear(KeyAction::MAIL_BTN_MOVE);
    w.app.keymap.set(KeyAction::MAIL_COMPOSE, Binding::parse("Alt+Z").unwrap()).unwrap();
    w.frame_held(vec![], Modifiers::ALT);
    assert_eq!(badges_at(&w, "mail:delete"), vec!["Q".to_string()]);
    assert!(badges_at(&w, "mail:move").is_empty(), "no key, no badge");
    assert_eq!(badges_at(&w, "mail:compose"), vec!["Z".to_string()]);
    // over the list of folders nothing of the view shows through
    w.press(Key::M, Modifiers::NONE);
    assert!(w.app.mail.mover.is_some());
    w.frame_held(vec![], Modifiers::ALT);
    assert!(badges_at(&w, "mail:delete").is_empty(), "no badge over the list of folders: {:?}", w.badges);
    w.esc();
    // releasing Alt takes the badges away
    w.frame(vec![]);
    assert!(w.badges.is_empty(), "{:?}", w.badges);
}

// spec: KEY-016, MAIL-229
#[test]
fn key_016_no_badge_of_the_open_mail_covers_another_button_or_word_where_the_buttons_wrap() {
    let mut w = inbox_with_cursor("altplace");
    w.resize(SMALL);
    w.app.mail.pane = Pane::List;
    w.open_mail("Lunch plans");
    w.press(Key::L, Modifiers::COMMAND);
    w.rest();
    w.frame(vec![]);
    // (an empty text has no place, and its NaN equals nothing; the ink of a comma lies some way below where its badge begins)
    let placed = |texts: &[(String, Rect)]| texts.iter().filter(|(_, at)| at.is_finite()).cloned().collect::<Vec<_>>();
    let plain = placed(&w.text_rects);
    w.frame_held(vec![], Modifiers::ALT);
    let words: Vec<(String, Rect)> = placed(&w.text_rects).iter().filter(|(t, at)| !w.badges.iter().any(|(b, pos)| b == t && at.expand(12.0).contains(*pos))).cloned().collect();
    assert_eq!(words, plain, "Alt moves and resizes nothing");
    let badge_fill = crate::theme::palette().bg_active;
    let keys: Vec<&str> = MAIL_BUTTONS.iter().map(|b| b.0).chain(["mail:sync", "mail:compose", "mail:accounts"]).filter(|k| w.app.mail.rects.iter().any(|r| r.0 == *k)).collect();
    let mut seen = 0;
    for (text, pos) in &w.badges {
        let Some(&(badge, _)) = w.fills.iter().find(|(r, c)| *c == badge_fill && r.width() < 40.0 && r.height() < 24.0 && r.contains(*pos + Vec2::splat(1.0))) else { continue };
        // its own button: the one that holds its middle; badges outside the mail view (the ribbon) have none
        let Some(own) = keys.iter().copied().find(|k| w.rect(k).contains(badge.center())) else { continue };
        seen += 1;
        let meets = |r: Rect| badge.shrink(0.5).intersects(r);
        for other in keys.iter().filter(|k| **k != own) {
            assert!(!meets(w.rect(other)), "the badge {text} of {own} covers {other}");
        }
        for (word, at) in &words {
            let own_word = w.rect(own).contains(at.center());
            // a button at the edge of the pane has no room: its badge may move back over its word
            let room = w.rect(own).right() + 8.0 <= w.rect("mail:pane:message").right();
            if !own_word || (room && badge.width() <= 13.5) {
                assert!(!meets(*at), "the badge {text} of {own} covers {word:?}: {badge:?} {at:?}");
            }
        }
    }
    assert!(seen >= 5, "{seen} badges: {:?}", w.badges);
}

// spec: MAIL-229, KEY-019, KEY-015
#[test]
fn on_macos_the_alt_keys_of_the_open_mail_do_nothing_and_show_no_badge_until_one_is_bound() {
    use crate::keys::{Action as KeyAction, Binding, Keymap};
    let mut w = inbox_with_cursor("altmac");
    w.app.keymap = Keymap::from_overrides_for(&w.app.cfg.keybindings, true);
    w.open_mail("Lunch plans");
    w.frame(vec![]);
    w.frame_held(vec![], Modifiers::ALT);
    for (key, _) in MAIL_BUTTONS {
        assert!(badges_at(&w, key).is_empty(), "no key, no badge at {key}: {:?}", w.badges);
    }
    alt(&mut w, Key::D, "d");
    w.settle_ops();
    assert_eq!(w.server_uids("INBOX"), vec![1, 2, 3], "Option+D is no delete key on a Mac");
    alt(&mut w, Key::C, "c");
    assert!(w.app.mail.open.is_some(), "Option+C does not close the mail");
    // bound by hand, the key works and has its badge
    w.app.keymap.set(KeyAction::MAIL_BTN_DELETE, Binding::parse("Alt+D").unwrap()).unwrap();
    w.frame_held(vec![], Modifiers::ALT);
    assert_eq!(badges_at(&w, "mail:delete"), vec!["D".to_string()]);
    alt(&mut w, Key::D, "d");
    w.settle_ops();
    assert_eq!(w.server_uids("INBOX"), vec![1, 3], "the bound key deletes");
}

// spec: MAIL-229
#[test]
fn alt_keys_do_nothing_while_the_search_field_has_the_keyboard() {
    let mut w = inbox_with_cursor("altsearch");
    w.open_mail("Lunch plans");
    w.press(Key::Slash, Modifiers::NONE);
    w.frame(vec![]);
    alt(&mut w, Key::D, "d");
    w.settle_ops();
    assert_eq!(w.server_uids("INBOX"), vec![1, 2, 3], "the field has the keyboard: Alt+D deletes nothing");
    assert!(w.app.mail.open.is_some());
}

// spec: JOB-032
#[test]
fn job_032_the_browser_sign_in_is_a_listed_task_that_cancel_and_closing_the_dialog_stop_and_success_ends() {
    use crate::mail::oauth_fake_tests::{pretend_browser, FakeOAuth, Visit};
    use crate::mail::ui::{SignInState, MAIL_SIGNIN};
    if !crate::test_net::curl_usable() {
        return;
    }
    let provider = FakeOAuth::start();
    let mut w = W::new("job032", true);
    let mut acct = w.account.clone();
    acct.auth = crate::config::MailAuth::OAuth2;
    acct.oauth_provider = crate::config::OAuthProvider::Custom;
    acct.oauth_client_id = "shale-test".into();
    acct.oauth_auth_url = format!("http://127.0.0.1:{}/authorize", provider.port);
    acct.oauth_token_url = format!("http://127.0.0.1:{}/token", provider.port);
    acct.oauth_scope = "mail".into();
    let id = acct.id.clone();
    let key = MAIL_SIGNIN.with(&id);
    let cancelled = |a: &ShaleApp| !a.mail.busy.is_running(&MAIL_SIGNIN.with(&a.cfg.mail_accounts[0].id)) && matches!(a.mail.signins.get(&a.cfg.mail_accounts[0].id), Some(SignInState::Failed(e)) if e == "The sign-in was cancelled.");

    // waiting for the browser: a task with the account's name and a Cancel; a second sign-in of the account is refused
    let (guard, log) = pretend_browser(Visit::Silent);
    w.app.mail.start_sign_in(&acct, None);
    log.wait_opened(1);
    let info = w.app.mail.busy.info(&key).expect("listed while it waits for the browser");
    assert_eq!(info.label, "Signing in Test mail in the browser…");
    assert!(info.cancellable && !info.cancelling);
    w.frame(vec![]);
    assert!(w.shows(&info.label), "the mail view shows the sign-in");
    w.app.mail.start_sign_in(&acct, None);
    assert_eq!((w.app.mail.busy.list().len(), log.opened.lock().unwrap().len()), (1, 1), "no second sign-in opens a second browser page");

    // Cancel of the registry (the indicator) stops the wait; nothing is kept
    assert!(w.app.mail.busy.cancel(info.id));
    w.until("the cancelled sign-in ends", cancelled);
    assert!(w.app.mail.busy.list().is_empty());
    assert!(secrets::mail_secret(&id, MailSecret::RefreshToken).is_none());

    // closing the account dialog stops it too
    w.app.open_mail_settings();
    w.frame(vec![]);
    w.app.mail.start_sign_in(&acct, None);
    log.wait_opened(2);
    w.until("it waits again", |a| a.mail.busy.is_running(&MAIL_SIGNIN.with("t-job032")));
    w.click("md:cancel");
    assert!(w.app.modal.is_none());
    w.until("closing the dialog stopped the sign-in", cancelled);
    assert!(w.app.mail.busy.list().is_empty());
    assert!(provider.state.lock().unwrap().token_requests.is_empty(), "no code was ever exchanged");

    // a sign-in that succeeds ends its task with the job and keeps the token
    drop(guard);
    let (_guard, _log) = pretend_browser(Visit::Approve);
    w.app.mail.start_sign_in(&acct, None);
    w.until("the sign-in ends", |a| matches!(a.mail.signins.get("t-job032"), Some(SignInState::Done { .. })));
    assert!(w.app.mail.busy.list().is_empty(), "the task ended with the job");
    assert!(secrets::mail_secret(&id, MailSecret::RefreshToken).is_some());
    secrets::clear_mail_secret(&id, MailSecret::RefreshToken);
    crate::mail::oauth::forget_source(&id);
}

// spec: MAIL-244
#[test]
fn an_answer_to_a_decrypted_mail_starts_encrypted() {
    use crate::config::CryptoStandard;
    use crate::mail::crypto::{Encryption, Security};
    let (mut w, _smtp) = compose_world("answer-enc", 10);
    w.app.cfg.mail_accounts[0].pgp_key = "0123456789ABCDEF0123456789ABCDEF01234567".into();
    w.app.cfg.mail_encryption_consent = Some("2026-11-14 12:00".into());
    w.frame(vec![]);
    // a plain mail is answered plain
    w.open_mail("Invoice 2026");
    w.click("mail:reply");
    w.until("the answer opens", |a| a.mail.compose.is_some());
    let d = w.app.mail.compose.as_ref().unwrap().draft.clone();
    assert_eq!((d.encrypt, d.quotes_encrypted), (false, false));
    w.esc();
    // the same mail, decrypted before: the answer starts encrypted
    let msg = w.app.mail.open.as_ref().unwrap().msg.clone();
    let store = w.app.mail.ready_store().unwrap();
    let mut sec = Security::new();
    sec.encryption = Encryption::Decrypted(CryptoStandard::OpenPgp);
    store.save_decrypted(&msg, &store.read_raw(&msg).unwrap(), &sec, "2026-11-28").unwrap();
    w.click("mail:reply");
    w.until("the answer opens", |a| a.mail.compose.is_some());
    let d = w.app.mail.compose.as_ref().unwrap().draft.clone();
    assert_eq!((d.encrypt, d.quotes_encrypted, d.standard), (true, true, CryptoStandard::OpenPgp));
    assert!(!crate::mail::compose::confirmations(&d).contains(&crate::mail::compose::Confirm::QuotesEncryptedInPlain), "encrypted: nothing to ask");
    w.esc();
    // without a key for it the answer is plain, and sending it asks first
    w.app.cfg.mail_accounts[0].pgp_key.clear();
    w.frame(vec![]);
    w.click("mail:reply");
    w.until("the answer opens", |a| a.mail.compose.is_some());
    let d = w.app.mail.compose.as_ref().unwrap().draft.clone();
    assert_eq!((d.encrypt, d.quotes_encrypted), (false, true));
    assert!(crate::mail::compose::confirmations(&d).contains(&crate::mail::compose::Confirm::QuotesEncryptedInPlain));
}

// spec: MAIL-245
#[test]
fn the_address_completion_learns_only_the_people_that_were_written_to() {
    let (mut w, _smtp) = compose_world("complete-sent", 10);
    w.press_text(Key::C, Modifiers::NONE, "c");
    assert!(w.compose_open());
    let known: Vec<String> = w.app.mail.compose.as_ref().unwrap().contacts.iter().map(|c| c.1.to_lowercase()).collect();
    assert!(known.contains(&"bob@x.de".to_string()), "the recipient of a mail in Sent is known: {known:?}");
    for sender in ["dora@x.de", "carol@x.de", "n@x.de"] {
        assert!(!known.contains(&sender.to_string()), "{sender} only wrote to the person: {known:?}");
    }
}

// spec: PERF-024, MAIL-233
#[test]
fn perf_024_a_mail_that_arrives_in_the_watched_folder_wakes_the_window_with_no_frame_and_shows_in_a_few_frames() {
    let mut w = W::new("watch-wake", true);
    w.sync_and_wait();
    w.until("the Inbox is open", |a| a.mail.total == 3);
    w.app.mail.watch.enabled = true;
    let st = w.server.state.clone();
    w.until("the folder is watched with IDLE", move |_| st.lock().unwrap().verbs().iter().any(|v| v == "IDLE"));
    let wakes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = wakes.clone();
    w.ctx.set_repaint_observer(move |info| {
        if info.delay.is_zero() {
            count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    });
    // no frame runs from here until the thread of the watching has asked for one
    w.server.state().add_message("INBOX", dated("Just arrived", "Eve <eve@x.de>", "hello", 20), NOW);
    let end = Instant::now() + test_dir::HANG_GUARD;
    while wakes.load(std::sync::atomic::Ordering::SeqCst) == 0 {
        assert!(Instant::now() < end, "the watching never woke the window");
        std::thread::sleep(Duration::from_millis(5));
    }
    // the frames that follow are the window's own: the list is read again while the view is busy
    w.until("the new mail is in the list", |a| a.mail.total == 4);
}

// ---------------------------------------------------------------- MAIL-255: an account that is not in the settings (#1510)

/// The pretend SMTP server of `smtp` wired into the first account of the settings (as `compose_world` does).
fn wire_smtp(w: &mut W, smtp: &FakeSmtp) {
    {
        let a = &mut w.app.cfg.mail_accounts[0];
        a.smtp_host = "localhost".into();
        a.smtp_port = smtp.port;
        a.from_name = "Ada Lovelace".into();
        a.from_address = "ada@example.com".into();
    }
    let (settings, user, password) = {
        let g = smtp.state();
        (smtp.settings(), g.user.clone(), g.password.clone())
    };
    w.app.mail.smtp_factory = Arc::new(move |_, _| {
        Ok(Arc::new(crate::mail::send::tests::TestSmtp { settings: settings.clone(), user: user.clone(), password: password.clone(), connects: std::sync::atomic::AtomicUsize::new(0) }) as Arc<dyn crate::mail::send::SmtpConnector>)
    });
}

/// Frames with short pauses: whatever a job would start has had its chance.
fn quiet(w: &mut W, frames: usize) {
    for _ in 0..frames {
        w.frame(vec![]);
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// A mail that is due now, queued on disk for `account` (set up or not).
fn queue_due_for(w: &W, account: &crate::config::MailAccount, subject: &str) -> crate::mail::outbox::Item {
    let mut d = crate::mail::send::new_draft(account);
    d.to = "bob@x.de".into();
    d.subject = subject.into();
    d.body = "words".into();
    crate::mail::send::queue_draft(&Outbox::new(&w.app.mail.root), account, &d, 0, crate::time::now(), &crate::today::today_string()).unwrap()
}

// spec: MAIL-255, #1510
// Take out the `self.hold_away_mail();` call in `tick_local`: the mail stays Queued while the account is away, and when it is back it is sent (the server gets it).
// Take out the `is_away` branch in `apply_local_out` for `retry` only for the last step: Retry of a mail that is marked works as before (this test then still passes: the
// refusal has its own test below).
#[test]
fn mail_255_a_queued_mail_of_an_account_that_dropped_out_waits_for_the_person_when_it_is_back_also_after_a_restart_and_retry_sends_it_once() {
    let (mut w, smtp) = compose_world("away-hold", 0);
    let acct = w.app.cfg.mail_accounts[0].clone();
    // the account drops out of the settings (edited, damaged, rolled back or synced)
    w.app.cfg.mail_accounts.clear();
    w.frame(vec![]);
    let item = queue_due_for(&w, &acct, "Waited for weeks");
    w.app.mail.refresh_local();
    w.until("the mail is marked", |a| a.mail.local_items.iter().any(|i| i.state == OutState::Failed));
    let on_disk = w.items();
    assert_eq!((on_disk.len(), on_disk[0].state), (1, OutState::Failed));
    assert_eq!(on_disk[0].error.as_deref(), Some(crate::mail::ui::AWAY_MARK_WHY));
    assert!(w.app.toasts.iter().any(|(t, _)| t.contains("1 mail for an account that is not in Shale's settings was not sent")), "{:?}", w.app.toasts);
    // the account is back in the same run: nothing goes out by itself
    w.app.cfg.mail_accounts = vec![acct.clone()];
    quiet(&mut w, 40);
    assert!(smtp.state().received.is_empty() && smtp.state().commands.is_empty(), "the server got nothing");
    assert_eq!(w.items()[0].state, OutState::Failed);
    // a restart (a new view over the same folder): still nothing
    w.restart(|_| {});
    wire_smtp(&mut w, &smtp);
    w.until("the store is open and the check is done", |a| a.mail.ready_store().is_some() && a.mail.outbox.is_some() && a.mail.outbox_ready());
    quiet(&mut w, 40);
    assert!(smtp.state().received.is_empty() && smtp.state().commands.is_empty(), "after the restart too");
    assert_eq!(w.items()[0].state, OutState::Failed);
    // it is under the account again, as a failed mail with the reason, and Retry sends it exactly once
    let id = acct.id.clone();
    w.click(&format!("mail:outbox:{id}"));
    w.until("the entry is listed", |a| a.mail.rects.iter().any(|r| r.0 == "mail:outbox:0"));
    w.click("mail:outbox:0");
    w.frame(vec![]);
    assert!(w.shows("was not sent") && w.shows("not in Shale's settings"), "the reason is shown: {:?}", w.texts);
    w.click("mail:outbox:retry");
    w.until("sent", |_| smtp.state().received.len() == 1);
    quiet(&mut w, 40);
    assert_eq!(smtp.state().received.len(), 1, "exactly once");
    assert_eq!(w.items()[0].id, item.id);
    assert_eq!(w.items()[0].state, OutState::Sent);
}

// spec: MAIL-255, #1510
// Take out the `self.hold_away_mail();` call in `tick_local`: the mail of the missing account is still Queued at the end.
// Make `send_due` list the mails of every account (`ob.list(None)`): the mail of the missing account is sent through the other one and the server gets two.
#[test]
fn mail_255_the_mail_of_a_missing_account_is_not_sent_through_another_account_and_the_other_accounts_mail_goes_as_usual() {
    let (mut w, smtp) = compose_world("away-two", 0);
    let live = w.app.cfg.mail_accounts[0].clone();
    // the same server settings, another id: were its mail sent through the live account, the server would get it
    let gone = crate::config::MailAccount { id: "mail77".into(), ..live.clone() };
    queue_due_for(&w, &gone, "Away mail");
    queue_due_for(&w, &live, "Live mail");
    w.app.mail.refresh_local();
    w.until("the live mail went out", |_| smtp.state().received.len() == 1);
    w.until("the other is marked", |a| a.mail.local_items.iter().any(|i| i.account == "mail77" && i.state == OutState::Failed));
    quiet(&mut w, 40);
    let got = smtp.state().received.clone();
    assert_eq!(got.len(), 1, "only the live mail");
    assert!(String::from_utf8_lossy(&got[0].data).contains("Subject: Live mail"));
    let away = w.items().into_iter().find(|i| i.account == "mail77").unwrap();
    assert_eq!((away.state, away.error.as_deref()), (OutState::Failed, Some(crate::mail::ui::AWAY_MARK_WHY)));
}

// spec: MAIL-255, #1510
// Take out the `for a in self.away_accounts()` block of `folder_pane`: no entry shows the mails of the missing account and the first assertion fails.
// Take out the `if self.is_away(&a)` branch of `out.retry` in `apply_local_out`: the key press (Shift+S) puts the mail in the queue.
// Replace `add_enabled_ui(!off, …)` in `outbox_detail` by `add_enabled_ui(true, …)`: the click on Retry works.
#[test]
fn mail_255_the_drafts_and_mails_of_an_account_that_is_not_in_the_settings_are_shown_and_cannot_be_sent() {
    let (mut w, smtp) = compose_world("away-pane", 30);
    let gone = "mail77".to_string();
    let ob = Outbox::new(&w.app.mail.root);
    ob.save_draft(&crate::mail::outbox::tests::draft(&gone, "Old draft", "words"), NOW).unwrap();
    w.put_in_outbox_for(&gone, "Failed away", 1, "the text", "550 no such user");
    w.put_in_outbox_for(&gone, "Unsure away", 2, "the text", "no answer");
    w.frame(vec![]);
    w.frame(vec![]);
    assert!(w.shows("Not in the settings: ada@example.com"), "named by the sender address: {:?}", w.texts);
    assert!(w.has(&format!("mail:drafts:{gone}")) && w.has(&format!("mail:outbox:{gone}")));
    assert!(w.shows_exactly("Drafts  (1)") && w.shows_exactly("Outbox  (2)"), "the same entries with their counts: {:?}", w.texts);
    // a draft opens (for reading, copying, editing); From says it is not an account of the settings; Send is refused with the reason that exists
    w.click(&format!("mail:drafts:{gone}"));
    w.click("mail:draft:0");
    assert!(w.compose_open());
    w.frame(vec![]);
    assert!(w.shows("Not in the settings: ada@example.com  ·"), "From does not look like the first account: {:?}", w.texts);
    w.click("mail:compose:send");
    assert!(w.app.mail.compose.as_ref().unwrap().error.as_deref().is_some_and(|e| e.contains("does not exist")), "{:?}", w.app.mail.compose.as_ref().unwrap().error);
    w.app.mail.compose = None;
    w.frame(vec![]);
    // the outbox: Retry and Send again are off by mouse and by key
    w.click(&format!("mail:outbox:{gone}"));
    let at = |w: &W, subject: &str| w.app.mail.local_items.iter().filter(|i| i.account == "mail77").position(|i| i.subject == subject).unwrap();
    let state_of = |w: &W, subject: &str| w.items().into_iter().find(|i| i.subject == subject).unwrap().state;
    let i = at(&w, "Failed away");
    w.click(&format!("mail:outbox:{i}"));
    w.frame(vec![]);
    w.click("mail:outbox:retry");
    quiet(&mut w, 10);
    assert_eq!(state_of(&w, "Failed away"), OutState::Failed, "the click did nothing");
    w.press_text(Key::S, Modifiers::SHIFT, "S");
    assert_eq!(state_of(&w, "Failed away"), OutState::Failed, "the key did nothing");
    assert!(w.app.mail.problems.iter().any(|p| p.starts_with("Retry: ") && p.contains("not in Shale's settings")), "{:?}", w.app.mail.problems);
    w.app.mail.problems.clear();
    // the list without the line of the problems
    w.frame(vec![]);
    let i = at(&w, "Unsure away");
    w.click(&format!("mail:outbox:{i}"));
    w.frame(vec![]);
    w.click("mail:outbox:send-again");
    w.press_text(Key::S, Modifiers::SHIFT, "S");
    quiet(&mut w, 10);
    assert_eq!(state_of(&w, "Unsure away"), OutState::Unsure);
    assert!(w.app.mail.problems.iter().any(|p| p.starts_with("Send again: ")), "{:?}", w.app.mail.problems);
    assert!(smtp.state().received.is_empty() && smtp.state().commands.is_empty(), "nothing went out");
    // Edit takes the mail back into the editor, Discard puts it in the trash
    w.click("mail:outbox:edit");
    assert!(w.compose_open(), "Edit works");
    assert!(w.items().iter().all(|i| i.subject != "Unsure away"));
    w.app.mail.compose = None;
    w.frame(vec![]);
    w.click(&format!("mail:outbox:{gone}"));
    let i = at(&w, "Failed away");
    w.click(&format!("mail:outbox:{i}"));
    w.frame(vec![]);
    w.click("mail:outbox:discard");
    assert!(w.items().is_empty(), "Discard works: {:?}", w.items());
    // the drafts are still there, whole
    assert_eq!(w.drafts_on_disk().iter().filter(|d| d.account == "mail77").count(), 2, "the draft and the one Edit made");
}

// spec: MAIL-255, #1510
// Take out the `&& self.compose.is_none() && self.away_accounts().is_empty()` of the first `StoreState::Ready(_)` arm in `show`: only "No mail account yet" is drawn.
#[test]
fn mail_255_with_no_account_at_all_the_panes_show_the_mails_of_the_missing_one_with_the_add_button_and_a_draft_opens() {
    let (mut w, _smtp) = compose_world("away-none", 30);
    let acct = w.account.id.clone();
    Outbox::new(&w.app.mail.root).save_draft(&crate::mail::outbox::tests::draft(&acct, "Kept draft", "words"), NOW).unwrap();
    w.put_in_outbox("Kept mail", 1);
    w.app.cfg.mail_accounts.clear();
    w.frame(vec![]);
    w.frame(vec![]);
    assert!(!w.shows("No mail account yet"), "the panes are shown: {:?}", w.texts);
    assert!(w.has("mail:add-account") && w.has(&format!("mail:drafts:{acct}")) && w.has(&format!("mail:outbox:{acct}")));
    assert!(w.shows("Not in the settings: Test mail"), "the name it had in this run: {:?}", w.texts);
    // a draft opens, and the window is drawn although there is no account
    w.click(&format!("mail:drafts:{acct}"));
    w.click("mail:draft:0");
    assert!(w.compose_open() && w.has("mail:compose:send"), "the compose window is drawn");
    w.app.mail.compose = None;
    w.frame(vec![]);
    // without a draft or a mail the old page is back
    w.app.mail.compose = None;
    let ob = Outbox::new(&w.app.mail.root);
    for d in ob.list_drafts(None) {
        ob.discard_draft(&d.account, &d.id, "2026-11-14").unwrap();
    }
    for i in ob.list(None) {
        ob.discard(&i.account, &i.id, "2026-11-14").unwrap();
    }
    w.app.mail.refresh_local();
    w.frame(vec![]);
    w.frame(vec![]);
    assert!(w.shows("No mail account yet"));
}

// spec: MAIL-255, #1510
// Take out the `!waits_for_person(i)` in `queued_text`: the strip says "will be sent in …" for a mail that is not sent by itself and offers Undo for it.
#[test]
fn mail_255_the_strip_does_not_promise_a_send_for_a_mail_of_a_missing_account() {
    let (mut w, _smtp) = compose_world("away-strip", 30);
    // the mark cannot be written, so the mail stays Queued (held back in memory) with a time in the future
    w.app.mail.outbox.as_ref().unwrap().crash_at_step(0);
    w.put_in_outbox_for("mail77", "Away and queued", 0, "the text", "");
    quiet(&mut w, 10);
    assert!(w.app.mail.local_items.iter().any(|i| i.subject == "Away and queued" && i.state == OutState::Queued));
    assert!(!w.has("mail:undo-send") && !w.shows("will be sent"), "no promise: {:?}", w.texts);
    // the mail of an account of the settings has its countdown
    w.put_in_outbox("Live and queued", 0);
    w.frame(vec![]);
    assert!(w.has("mail:undo-send") && w.shows("“Live and queued” will be sent"), "{:?}", w.texts);
}

// spec: MAIL-255, #1510
// Take out the `if !std::mem::take(&mut d.remove_confirmed) { … }` block in `Done`: the account goes at once, without a question.
// Take out the `d.remove_ask = None;` in the Cancel button of the question: the question stays open after Cancel.
#[test]
fn mail_255_removing_an_account_with_drafts_and_unsent_mails_asks_first_counts_them_and_keeps_every_file() {
    let (mut w, _smtp) = compose_world("remove-ask", 30);
    let acct = w.account.id.clone();
    let ob = Outbox::new(&w.app.mail.root);
    for (i, subject) in ["One", "Two"].iter().enumerate() {
        ob.save_draft(&crate::mail::outbox::tests::draft(&acct, subject, "words"), NOW + i as i64).unwrap();
    }
    w.put_in_outbox("Failed mail", 1);
    w.put_in_outbox("Unsure mail", 2);
    let snap = |w: &W| -> Vec<(PathBuf, Vec<u8>)> {
        let mut v: Vec<(PathBuf, Vec<u8>)> = ["drafts", "outbox", ".trash"].iter().flat_map(|k| walk_files(&w.app.mail.root.join(k))).map(|p| (p.clone(), std::fs::read(&p).unwrap())).collect();
        v.sort();
        v
    };
    let before = snap(&w);
    assert!(!before.is_empty());
    w.app.open_mail_settings();
    w.settle();
    w.click("md:remove");
    w.click("md:done");
    w.settle();
    assert_eq!(w.app.cfg.mail_accounts.len(), 1, "nothing changed yet");
    assert!(w.shows("Remove the account “Test mail”? It has 2 drafts and 2 mails that were not sent. They stay on this computer and are shown in Mail under “Not in the settings”; nothing is sent from them."), "{:?}", w.texts);
    // Cancel: back in the dialog, nothing changed, the question is gone
    w.click("md:remove-no");
    w.settle();
    assert!(!w.shows("Remove the account") && w.app.modal.is_some() && w.app.cfg.mail_accounts.len() == 1);
    // Done asks again, Remove removes
    w.click("md:done");
    w.settle();
    assert!(w.shows("Remove the account “Test mail”?"));
    w.click("md:remove-yes");
    w.until("the account is gone", |a| a.cfg.mail_accounts.is_empty());
    assert!(w.app.modal.is_none());
    assert!(w.app.toasts.iter().any(|(t, _)| t.contains("2 drafts and 2 mails that were not sent") && t.contains("Not in the settings")), "{:?}", w.app.toasts);
    quiet(&mut w, 10);
    assert_eq!(snap(&w), before, "every file is as it was");
    assert!(w.shows("Not in the settings: Test mail") && w.shows_exactly("Drafts  (2)") && w.shows_exactly("Outbox  (2)"), "{:?}", w.texts);
}

// ---------------------------------------------------------------- MAIL-256: changing From of a saved draft (#1526)

const FROM_OLD: &str = "acct-a";
const FROM_NEW: &str = "acct-b";
const FROM_THIRD: &str = "acct-c";

/// Every file below `dir` with its bytes, by its path below `dir` (with "/", so the expectations read the same on every system).
fn tree(dir: &Path) -> Vec<(String, Vec<u8>)> {
    fn walk(p: &Path, base: &Path, out: &mut Vec<(String, Vec<u8>)>) {
        for e in std::fs::read_dir(p).into_iter().flatten().flatten() {
            let q = e.path();
            if q.is_dir() {
                walk(&q, base, out);
            } else {
                let name = q.strip_prefix(base).unwrap().components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/");
                out.push((name, std::fs::read(&q).unwrap()));
            }
        }
    }
    let mut v = vec![];
    walk(dir, dir, &mut v);
    v.sort();
    v
}

/// Every file of drafts, outbox and trash with its bytes: what looking must not change (#1516).
fn mail_files(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut v: Vec<(PathBuf, Vec<u8>)> = ["drafts", "outbox", ".trash"].iter().flat_map(|k| walk_files(&root.join(k))).map(|p| (p.clone(), std::fs::read(&p).unwrap())).collect();
    v.sort();
    v
}

fn drafts_dir(w: &W, account: &str) -> PathBuf {
    w.app.mail.root.join("drafts").join(account)
}

/// The names of the files in the local trash.
fn trash_names(w: &W) -> Vec<String> {
    tree(&w.app.mail.root.join(".trash")).into_iter().map(|f| f.0).collect()
}

/// Is the draft file of `id` under `account` in the trash?
fn trashed(w: &W, account: &str, id: &str) -> bool {
    trash_names(w).iter().any(|n| n.contains(&format!("drafts/{account}/{id}.json")))
}

/// A window on a draft that was saved under `FROM_OLD` with the attachment a.txt (5 bytes) and opened again.
fn open_saved_draft(tag: &str) -> (W, FakeSmtp, String) {
    let (mut w, smtp) = compose_world(tag, 0);
    let ob = w.app.mail.outbox.clone().unwrap();
    let mut d = crate::mail::compose::new_draft(FROM_OLD, "Ada", "ada@example.com", "");
    d.to = "bob@x.de".into();
    d.subject = "Plans".into();
    d.body = "Text".into();
    d.attachments.push(crate::mail::compose::Att { name: "a.txt".into(), mime: "text/plain".into(), data: Arc::new(b"hello".to_vec()), ..Default::default() });
    ob.save_draft(&d, crate::time::now()).unwrap();
    w.app.mail.open_draft(FROM_OLD, &d.id);
    w.settle();
    assert!(w.compose_open(), "the draft is open");
    (w, smtp, d.id)
}

/// The attachment of the window is one whose bytes were not read back (its file is named, its bytes are empty).
fn unread(w: &mut W) {
    w.app.mail.compose.as_mut().unwrap().draft.attachments[0].data = Arc::new(vec![]);
}

/// The attachment is attached again (a new one with its bytes, no file yet).
fn attach_again(w: &mut W) {
    let c = w.app.mail.compose.as_mut().unwrap();
    c.draft.attachments[0] = crate::mail::compose::Att { name: "a.txt".into(), mime: "text/plain".into(), data: Arc::new(b"hello".to_vec()), ..Default::default() };
    c.touch();
}

/// The accounts have titles that are not their ids, as the panes show them: the words of the window use the titles.
fn title_accounts(w: &mut W) {
    w.app.mail.account_names.insert(FROM_OLD.into(), "Work mail".into());
    w.app.mail.account_names.insert(FROM_NEW.into(), "Private mail".into());
    w.app.mail.account_names.insert(FROM_THIRD.into(), "Club mail".into());
}

fn change_from(w: &mut W, account: &str) {
    let c = w.app.mail.compose.as_mut().unwrap();
    c.draft.account = account.into();
    c.touch();
}

/// A file where the folder of today's trash for drafts has to be, so that putting a draft away fails (nothing is moved); `unblock` heals it.
fn block_trash(w: &W) -> PathBuf {
    let dir = w.app.mail.root.join(".trash").join(crate::today::today_string());
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("drafts"), b"in the way").unwrap();
    dir.join("drafts")
}

// spec: MAIL-256, #1526
// Take out the `if !gaps.is_empty() { return Ok(Retired::Kept(gaps)); }` of `Outbox::retire_draft`: the old copy goes to the trash although the new draft lacks the file, and
// the assertion that the old folder is as it was fails.
// Take out the `if o.note != words {` check of `Compose::settle_old_copies` (push the line every time): the notes grow with every save and `notes.len() == 1` fails.
// Take out the `c.settle_old_copies(…)` call in `compose_save`: the old copy is never put away after the attachment is removed or attached again.
#[test]
fn mail_256_changing_from_with_an_attachment_that_was_not_read_keeps_the_old_draft_and_says_so_once_until_it_is_solved() {
    for how in ["removed", "attached again"] {
        let (mut w, _smtp, id) = open_saved_draft(&format!("from-keep-{}", how.len()));
        let ob = w.app.mail.outbox.clone().unwrap();
        title_accounts(&mut w);
        let old_dir = drafts_dir(&w, FROM_OLD);
        let before = tree(&old_dir);
        assert!(before.iter().any(|f| f.0.ends_with("a.txt") && f.1 == b"hello"), "the old draft holds the file: {:?}", before.iter().map(|f| &f.0).collect::<Vec<_>>());
        unread(&mut w);
        change_from(&mut w, FROM_NEW);
        let problems = w.app.mail.problems.len();
        for _ in 0..3 {
            assert!(w.app.mail.compose_save(), "{how}: the draft is saved under the new account");
        }
        assert_eq!(tree(&old_dir), before, "{how}: the old draft is exactly as it was");
        assert!(drafts_dir(&w, FROM_NEW).join(format!("{id}.json")).is_file(), "{how}: the new draft is saved");
        let c = compose_of(&w);
        assert_eq!(c.notes.len(), 1, "{how}: told once over three saves: {:?}", c.notes);
        assert!(c.notes[0].contains("a.txt") && c.notes[0].contains("Work mail") && c.notes[0].contains("Private mail"), "{how}: the titles: {:?}", c.notes);
        assert!(!c.notes[0].contains(FROM_OLD) && !c.notes[0].contains(FROM_NEW), "{how}: no account id: {:?}", c.notes);
        assert_eq!(w.app.mail.problems.len(), problems, "{how}: no problem line, the window says it");
        assert!(trash_names(&w).is_empty(), "{how}: nothing in the trash");
        // the person removes the attachment, or attaches the file again: the next save puts the old copy away
        if how == "removed" {
            let c = w.app.mail.compose.as_mut().unwrap();
            c.draft.attachments.clear();
            c.touch();
        } else {
            attach_again(&mut w);
        }
        assert!(w.app.mail.compose_save());
        assert!(!old_dir.join(format!("{id}.json")).exists(), "{how}: the old draft is gone from Drafts");
        assert!(trashed(&w, FROM_OLD, &id), "{how}: and in the trash: {:?}", trash_names(&w));
        let c = compose_of(&w);
        assert!(c.notes.is_empty() && c.old_copies.is_empty(), "{how}: the line goes with the copy: {:?}", c.notes);
        let (d, problems) = ob.load_draft(FROM_NEW, &id).unwrap();
        assert!(problems.is_empty(), "{how}: {problems:?}");
        assert_eq!(d.attachments.len(), usize::from(how != "removed"), "{how}");
    }
}

// spec: MAIL-256, #1526
// Take out `waiting.push(o);` in `settle_old_copies`: the copy is forgotten after the failed discard and the last assertions fail.
// Turn the `Err(e) => Some(format!(…))` arm of `settle_old_copies` into `Err(_) => None`: the failure is not told.
#[test]
fn mail_256_a_discard_of_the_old_copy_that_fails_is_told_once_and_done_at_the_next_save_that_works() {
    let (mut w, _smtp, id) = open_saved_draft("from-fail");
    // the day of the trash folder does not change while the test runs
    let _clock = crate::time::pin_now(crate::time::now());
    title_accounts(&mut w);
    let old_dir = drafts_dir(&w, FROM_OLD);
    let before = tree(&old_dir);
    let block = block_trash(&w);
    change_from(&mut w, FROM_NEW);
    for _ in 0..3 {
        assert!(w.app.mail.compose_save(), "the new draft is saved although the old copy cannot be put away");
    }
    assert_eq!(tree(&old_dir), before, "nothing of the old copy moved");
    let c = compose_of(&w);
    assert_eq!(c.notes.len(), 1, "told once: {:?}", c.notes);
    assert!(c.notes[0].contains("could not be moved to the trash") && c.notes[0].contains("Work mail") && c.notes[0].contains(&old_dir.display().to_string()), "{:?}", c.notes);
    assert!(!c.notes[0].contains("still in Drafts"), "it is not promised that the text is listed: {:?}", c.notes);
    std::fs::remove_file(block).unwrap();
    assert!(w.app.mail.compose_save());
    assert!(!old_dir.join(format!("{id}.json")).exists(), "tried again at the next save: gone");
    assert!(trashed(&w, FROM_OLD, &id), "{:?}", trash_names(&w));
    let c = compose_of(&w);
    assert!(c.notes.is_empty() && c.old_copies.is_empty(), "{:?}", c.notes);
}

// spec: MAIL-256, #1526
// Take out the `self.old_copies.push(…)` in `Compose::saved_under`: the first old copy is forgotten when the sender is changed again, and `old_copies` is empty.
#[test]
fn mail_256_a_to_b_to_c_remembers_every_old_copy_and_puts_each_away_when_the_draft_is_whole() {
    let (mut w, _smtp, id) = open_saved_draft("from-abc");
    let a_dir = drafts_dir(&w, FROM_OLD);
    let a_before = tree(&a_dir);
    unread(&mut w);
    change_from(&mut w, FROM_NEW);
    assert!(w.app.mail.compose_save());
    let b_dir = drafts_dir(&w, FROM_NEW);
    let b_before = tree(&b_dir);
    change_from(&mut w, FROM_THIRD);
    assert!(w.app.mail.compose_save());
    assert_eq!(tree(&a_dir), a_before, "A is as it was");
    assert_eq!(tree(&b_dir), b_before, "B is as it was");
    let c = compose_of(&w);
    assert_eq!(c.old_copies.iter().map(|o| o.account.as_str()).collect::<Vec<_>>(), [FROM_OLD, FROM_NEW]);
    assert_eq!(c.notes.len(), 2, "{:?}", c.notes);
    attach_again(&mut w);
    assert!(w.app.mail.compose_save());
    assert!(trashed(&w, FROM_OLD, &id) && trashed(&w, FROM_NEW, &id), "{:?}", trash_names(&w));
    assert!(drafts_dir(&w, FROM_THIRD).join(format!("{id}.json")).is_file());
    let c = compose_of(&w);
    assert!(c.old_copies.is_empty() && c.notes.is_empty(), "{:?}", c.notes);
}

// spec: MAIL-256, #1526
// Take out the `retain` of `Compose::saved_under` (the account the draft is under now is no old copy): A stays in the list of old copies and is put away as soon as the
// draft under A is whole, so `trashed(A)` holds and its assertion fails.
#[test]
fn mail_256_a_to_b_and_back_to_a_keeps_a_and_puts_b_away() {
    let (mut w, _smtp, id) = open_saved_draft("from-aba");
    unread(&mut w);
    change_from(&mut w, FROM_NEW);
    assert!(w.app.mail.compose_save());
    assert_eq!(compose_of(&w).notes.len(), 1);
    change_from(&mut w, FROM_OLD);
    assert!(w.app.mail.compose_save());
    let a_dir = drafts_dir(&w, FROM_OLD);
    assert!(a_dir.join(format!("{id}.json")).is_file(), "A is the draft again");
    assert!(tree(&a_dir).iter().any(|f| f.0.ends_with("a.txt") && f.1 == b"hello"), "with its file: {:?}", tree(&a_dir).iter().map(|f| &f.0).collect::<Vec<_>>());
    assert!(trashed(&w, FROM_NEW, &id), "B is the old copy now and goes: {:?}", trash_names(&w));
    assert!(!trashed(&w, FROM_OLD, &id), "A is never put away");
    let c = compose_of(&w);
    assert!(c.old_copies.is_empty() && c.notes.is_empty(), "{:?}", c.notes);
}

// spec: MAIL-256, #1526
// Take out the `!` before `self.att_whole(…)` in `Outbox::draft_gaps`: every attachment counts as a gap, the old copy stays and the first assertion fails.
#[test]
fn mail_256_with_every_attachment_readable_the_old_copy_goes_at_once() {
    let (mut w, _smtp, id) = open_saved_draft("from-whole");
    change_from(&mut w, FROM_NEW);
    assert!(w.app.mail.compose_save());
    assert!(!drafts_dir(&w, FROM_OLD).join(format!("{id}.json")).exists());
    assert!(trashed(&w, FROM_OLD, &id), "{:?}", trash_names(&w));
    let (d, problems) = w.app.mail.outbox.clone().unwrap().load_draft(FROM_NEW, &id).unwrap();
    assert!(problems.is_empty() && d.attachments[0].data.as_slice() == b"hello");
    let c = compose_of(&w);
    assert!(c.notes.is_empty() && c.old_copies.is_empty());
}

// spec: MAIL-256, #1526
// Take out the `self.problems.extend(told);` of `finish_queued`: the failure is not told and the first assertion fails.
// Replace the `ob.discard_draft(…)` loop in `finish_queued` by `let _ = …`: the same.
#[test]
fn mail_256_a_queued_mail_whose_old_copy_cannot_be_put_away_gives_a_problem_line_naming_the_folder() {
    let (mut w, _smtp, id) = open_saved_draft("from-queued");
    let _clock = crate::time::pin_now(crate::time::now());
    title_accounts(&mut w);
    let ob = w.app.mail.outbox.clone().unwrap();
    let old_dir = drafts_dir(&w, FROM_OLD);
    let before = tree(&old_dir);
    block_trash(&w);
    change_from(&mut w, FROM_NEW);
    let d = compose_of(&w).draft.clone();
    let now = crate::time::now();
    let built = crate::mail::compose::build(&d, &crate::mail::compose::BuildOptions { now, ..Default::default() }).unwrap();
    let item = ob.queue(&d, &built, now, now + 60, &crate::today::today_string()).unwrap();
    let problems = w.app.mail.problems.len();
    w.app.mail.queued_ok(item);
    assert!(!w.compose_open(), "the window is done");
    assert_eq!(w.app.mail.problems.len(), problems + 1, "{:?}", w.app.mail.problems);
    let line = w.app.mail.problems.last().unwrap();
    assert!(line.contains(&old_dir.display().to_string()) && line.contains("do not send it again") && line.contains("Work mail"), "{line}");
    assert!(!line.contains("still in Drafts"), "{line}");
    assert_eq!(tree(&old_dir), before, "the old draft is as it was");
    assert!(old_dir.join(format!("{id}.json")).is_file());
}

// spec: MAIL-256, #1526
// Take out `old_accounts("")` in `compose_discard` (use only `saved_account` and the draft's account again): the copy under A stays in Drafts after Discard.
#[test]
fn mail_256_discarding_the_window_puts_every_remembered_copy_away() {
    let (mut w, _smtp, id) = open_saved_draft("from-discard");
    unread(&mut w);
    change_from(&mut w, FROM_NEW);
    assert!(w.app.mail.compose_save());
    change_from(&mut w, FROM_THIRD);
    assert!(w.app.mail.compose_save());
    assert_eq!(compose_of(&w).old_copies.len(), 2);
    w.app.mail.compose.as_mut().unwrap().ask = Some(crate::mail::compose_ui::Ask::Close);
    w.frame(vec![]);
    w.click("mail:compose:discard");
    assert!(!w.compose_open());
    assert!(w.drafts_on_disk().is_empty(), "no draft in any account: {:?}", w.drafts_on_disk().len());
    for account in [FROM_OLD, FROM_NEW, FROM_THIRD] {
        assert!(trashed(&w, account, &id), "{account}: {:?}", trash_names(&w));
    }
}

impl W {
    /// The file of the outbox entry with this subject.
    fn entry_file(&self, subject: &str) -> PathBuf {
        let i = self.items().into_iter().find(|i| i.subject == subject).unwrap_or_else(|| panic!("no {subject:?} in the outbox"));
        self.app.mail.root.join("outbox").join(&i.account).join(format!("{}.json", i.id))
    }

    /// The file of the draft with this subject.
    fn draft_file(&self, subject: &str) -> PathBuf {
        let d = self.drafts_on_disk().into_iter().find(|d| d.subject == subject).unwrap_or_else(|| panic!("no {subject:?} among the drafts"));
        self.app.mail.root.join("drafts").join(&d.account).join(format!("{}.json", d.id))
    }

    /// Is a text drawn that holds this part, in the colour of warnings?
    fn warns(&self, part: &str) -> bool {
        self.texts.iter().any(|(t, c)| t.contains(part) && *c == crate::theme::palette().link_missing)
    }

    /// Read the lists again and draw.
    fn look(&mut self) {
        self.app.mail.refresh_local();
        self.frame(vec![]);
        self.frame(vec![]);
    }
}

// spec: MAIL-254, #1516
// Take out the `damage_label(ui, damage.as_deref());` line of the `LocalView::Outbox` arm of `local_list`: the Outbox pane says nothing and the first assertion fails.
// Take out the `damage_label(ui, damage.as_deref());` line of the `LocalView::Drafts` arm of `local_list`: the Drafts pane says nothing and the draft assertion fails.
// Take out the `+ self.damaged_files("outbox", account).len()` in `outbox_count`: the row says "Outbox  (1)" instead of 2.
// Take out the `+ self.damaged_files("drafts", account).len()` in `drafts_count`: the row says "Drafts  (1)" instead of 2.
// Take out the `self.local_damage = Damage { … };` line of `refresh_local`: the line stays when the file is repaired (or never comes).
#[test]
fn mail_254_the_panes_say_how_many_cannot_be_read_and_where_and_the_line_goes_with_the_fault() {
    let (mut w, _smtp) = compose_world("unread-panes", 30);
    let acct = w.account.id.clone();
    let root = w.app.mail.root.clone();
    let ob = Outbox::new(&root);
    ob.save_draft(&crate::mail::outbox::tests::draft(&acct, "Fine draft", "words"), NOW).unwrap();
    ob.save_draft(&crate::mail::outbox::tests::draft(&acct, "Broken draft", "words"), NOW + 1).unwrap();
    w.put_in_outbox("Fine mail", 1);
    w.put_in_outbox("Broken mail", 1);
    let (item_file, draft_file) = (w.entry_file("Broken mail"), w.draft_file("Broken draft"));
    let (good_item, good_draft) = (std::fs::read(&item_file).unwrap(), std::fs::read(&draft_file).unwrap());
    std::fs::write(&item_file, b"{ not json").unwrap();
    std::fs::write(&draft_file, b"").unwrap();
    let before = mail_files(&root);
    w.look();
    assert!(w.shows_exactly("Outbox  (2)") && w.shows_exactly("Drafts  (2)"), "the unreadable ones are counted: {:?}", w.texts);
    // the Outbox pane: how many, that they may have been sent, where
    w.click(&format!("mail:outbox:{acct}"));
    assert!(w.shows("1 mail in the outbox cannot be read"), "{:?}", w.texts);
    assert!(w.shows("look in Sent before you send it again"), "{:?}", w.texts);
    assert!(w.warns(&item_file.display().to_string()), "the path of the file, in the warning colour: {:?}", w.texts);
    assert!(w.shows("Fine mail"), "the readable one is listed: {:?}", w.texts);
    w.click("mail:outbox:0");
    assert!(w.app.mail.outbox_sel.is_some(), "and can be selected");
    // the Drafts pane
    w.click(&format!("mail:drafts:{acct}"));
    assert!(w.warns("1 draft cannot be read") && w.shows(&draft_file.display().to_string()), "{:?}", w.texts);
    assert!(w.shows("Fine draft"));
    assert_eq!(mail_files(&root), before, "looking changed nothing");
    w.click("mail:draft:0");
    assert!(w.compose_open(), "the readable draft opens");
    w.app.mail.compose = None;
    w.frame(vec![]);
    // repaired: the lines go at the next look
    std::fs::write(&item_file, &good_item).unwrap();
    std::fs::write(&draft_file, &good_draft).unwrap();
    w.look();
    assert!(!w.shows("cannot be read"), "{:?}", w.texts);
    assert!(w.shows_exactly("Outbox  (2)") && w.shows_exactly("Drafts  (2)"), "{:?}", w.texts);
    // gone: the same
    std::fs::write(&item_file, b"{ not json").unwrap();
    w.look();
    w.click(&format!("mail:outbox:{acct}"));
    assert!(w.shows("1 mail in the outbox cannot be read"));
    std::fs::remove_file(&item_file).unwrap();
    w.look();
    assert!(!w.shows("cannot be read"), "{:?}", w.texts);
}

// spec: MAIL-254, #1516
// Take out the `&& damage.is_none()` of the Outbox arm of `local_list`: "Nothing waits to be sent." is drawn beside the line.
// Take out the `&& damage.is_none()` of the Drafts arm of `local_list`: "No drafts." is drawn beside the line.
#[test]
fn mail_254_a_pane_with_nothing_readable_still_shows_the_line_and_not_the_words_for_empty() {
    let (mut w, _smtp) = compose_world("unread-empty", 30);
    let acct = w.account.id.clone();
    Outbox::new(&w.app.mail.root).save_draft(&crate::mail::outbox::tests::draft(&acct, "Only draft", "words"), NOW).unwrap();
    w.put_in_outbox("Only mail", 1);
    std::fs::write(w.entry_file("Only mail"), b"{ not json").unwrap();
    std::fs::write(w.draft_file("Only draft"), b"").unwrap();
    w.look();
    w.click(&format!("mail:outbox:{acct}"));
    assert!(w.warns("1 mail in the outbox cannot be read") && !w.shows("Nothing waits to be sent."), "{:?}", w.texts);
    assert!(w.shows_exactly("Outbox  (1)"), "it is not 0: {:?}", w.texts);
    w.click(&format!("mail:drafts:{acct}"));
    assert!(w.warns("1 draft cannot be read") && !w.shows("No drafts."), "{:?}", w.texts);
    // two files: the folder, not one path
    let second = w.app.mail.root.join("drafts").join(&acct).join("second.json");
    std::fs::write(&second, b"x").unwrap();
    w.look();
    let folder = w.app.mail.root.join("drafts").join(&acct);
    assert!(w.warns("2 drafts cannot be read") && w.shows(&folder.display().to_string()), "{:?}", w.texts);
}

// spec: MAIL-254, MAIL-255, #1516
// Take out the `.chain(files)` in `away_accounts`: the account of the damaged mail is not shown (and with no account at all "No mail account yet" is).
#[test]
fn mail_254_an_account_not_in_the_settings_with_only_unreadable_entries_is_shown_and_with_no_account_at_all_the_panes_are() {
    let (mut w, _smtp) = compose_world("unread-away", 30);
    w.put_in_outbox_for("mail77", "Away broken", 1, "the text", "550 no such user");
    std::fs::write(w.entry_file("Away broken"), b"{ not json").unwrap();
    let before = mail_files(&w.app.mail.root);
    w.look();
    assert!(w.shows("Not in the settings: mail77") && w.has("mail:outbox:mail77") && w.has("mail:drafts:mail77"), "{:?}", w.texts);
    w.click("mail:outbox:mail77");
    assert!(w.warns("1 mail in the outbox cannot be read") && w.shows_exactly("Outbox  (1)"), "{:?}", w.texts);
    assert_eq!(mail_files(&w.app.mail.root), before);
    // the same with no account at all
    w.app.cfg.mail_accounts.clear();
    w.look();
    assert!(!w.shows("No mail account yet") && w.has("mail:add-account") && w.has("mail:outbox:mail77"), "{:?}", w.texts);
}

// spec: MAIL-254, MAIL-255, #1516
// Take out the `cannot_read: …` line in `unsent_of`: the account has "nothing", so it is removed without the question.
// Take out the `if u.cannot_read > 0 { … }` part of `unsent_words`: the question has no words for it.
#[test]
fn mail_254_removing_an_account_whose_mails_cannot_be_read_asks_and_names_them_and_keeps_every_file() {
    let (mut w, _smtp) = compose_world("unread-remove", 30);
    let acct = w.account.id.clone();
    w.put_in_outbox("Broken mail", 1);
    std::fs::write(w.entry_file("Broken mail"), b"{ not json").unwrap();
    let before = mail_files(&w.app.mail.root);
    assert!(!before.is_empty());
    w.look();
    w.app.open_mail_settings();
    w.settle();
    w.click("md:remove");
    w.click("md:done");
    w.settle();
    assert_eq!(w.app.cfg.mail_accounts.len(), 1, "nothing changed yet");
    assert!(w.shows("Remove the account “Test mail”? It has 1 that cannot be read. They stay on this computer"), "{:?}", w.texts);
    w.click("md:remove-yes");
    w.until("the account is gone", |a| a.cfg.mail_accounts.is_empty());
    assert!(w.app.toasts.iter().any(|(t, _)| t.contains("1 that cannot be read") && t.contains("Not in the settings")), "{:?}", w.app.toasts);
    quiet(&mut w, 10);
    assert_eq!(mail_files(&w.app.mail.root), before, "every file is as it was");
    assert!(w.shows("Not in the settings: Test mail") && w.has(&format!("mail:outbox:{acct}")), "{:?}", w.texts);
}

// spec: MAIL-254, MAIL-255, #1516
// Take out the `folders: …` line in `unsent_of`: the question does not come for an account whose folders cannot be read.
// Take out the `Err(_) => { … folders.push(UnreadableFolder { kind, account: Some(acct), … }` arm of `survey`: no line, no question.
// Unix only: Windows may answer NotFound (not NotADirectory) when a file stands where a folder should be, so the kind is not portable.
#[cfg(unix)]
#[test]
fn mail_254_a_folder_that_cannot_be_read_is_shown_with_its_path_and_asks_before_the_account_is_removed() {
    let (mut w, _smtp) = compose_world("unread-folder", 30);
    let acct = w.account.id.clone();
    let root = w.app.mail.root.clone();
    Outbox::new(&root).save_draft(&crate::mail::outbox::tests::draft(&acct, "A draft", "words"), NOW).unwrap();
    w.put_in_outbox("A mail", 1);
    for kind in ["drafts", "outbox"] {
        std::fs::remove_dir_all(root.join(kind).join(&acct)).unwrap();
        std::fs::write(root.join(kind).join(&acct), b"in the way").unwrap();
    }
    let before = mail_files(&root);
    w.look();
    w.click(&format!("mail:outbox:{acct}"));
    let outbox = root.join("outbox").join(&acct);
    assert!(w.warns(&format!("The folder {} cannot be read", outbox.display())) && !w.shows("Nothing waits to be sent."), "{:?}", w.texts);
    assert!(w.warns("Outbox") && w.shows_exactly("Outbox"), "no number, but the warning colour: {:?}", w.texts);
    w.click(&format!("mail:drafts:{acct}"));
    assert!(w.warns(&format!("The folder {} cannot be read", root.join("drafts").join(&acct).display())) && !w.shows("No drafts."), "{:?}", w.texts);
    w.app.open_mail_settings();
    w.settle();
    w.click("md:remove");
    w.click("md:done");
    w.settle();
    assert!(w.shows("It has 2 folders that cannot be read."), "{:?}", w.texts);
    w.click("md:remove-no");
    w.settle();
    assert_eq!(w.app.cfg.mail_accounts.len(), 1);
    assert_eq!(mail_files(&root), before, "the files in the way are as they were");
}

// spec: MAIL-256, #1526
// Take out the `c.settle_old_copies(&ob, &date, &titles);` in the `Undone` arm of `MailView::queued_ok`: the old copy stays in Drafts of the old account after the undo.
#[test]
fn mail_256_a_mail_taken_back_after_files_arrived_puts_the_old_copy_away_when_the_draft_under_the_new_account_is_whole() {
    let (mut w, _smtp, id) = open_saved_draft("from-undone");
    let ob = w.app.mail.outbox.clone().unwrap();
    change_from(&mut w, FROM_NEW);
    let d = compose_of(&w).draft.clone();
    let now = crate::time::now();
    let built = crate::mail::compose::build(&d, &crate::mail::compose::BuildOptions { now, ..Default::default() }).unwrap();
    let item = ob.queue(&d, &built, now, now + 600, &crate::today::today_string()).unwrap();
    assert!(drafts_dir(&w, FROM_OLD).join(format!("{id}.json")).is_file(), "the old copy is there before the undo");
    w.app.mail.compose.as_mut().unwrap().stopped_by_files = true;
    w.app.mail.queued_ok(item);
    assert!(w.compose_open(), "the window stays");
    let (back, problems) = ob.load_draft(FROM_NEW, &id).unwrap();
    assert!(problems.is_empty() && back.attachments[0].data.as_slice() == b"hello", "the undone draft under the new account is whole: {problems:?}");
    assert!(!drafts_dir(&w, FROM_OLD).join(format!("{id}.json")).exists(), "the old copy is gone from Drafts");
    assert!(trashed(&w, FROM_OLD, &id), "{:?}", trash_names(&w));
    let c = compose_of(&w);
    assert!(c.old_copies.is_empty() && c.saved_account.as_deref() == Some(FROM_NEW));
}

// spec: TXT-011
#[test]
fn txt_011_select_all_of_the_open_message_takes_its_headers_and_whole_body_also_what_is_scrolled_away() {
    let mut w = W::new("select-all", true);
    let body = (0..200).map(|i| format!("body line {i}")).collect::<Vec<_>>().join("\r\n");
    w.server.state().add_message("INBOX", dated("Long letter", "Dora <dora@x.de>", &body, 14), NOW - 3600);
    w.sync_and_wait();
    w.open_mail("Long letter");
    w.frame(vec![]);
    let at = w.text_rects.iter().find(|(t, _)| t.starts_with("body line 0")).expect("the body is painted").1.left_top() + Vec2::new(10.0, 5.0);
    let button = |pos, button, pressed| Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE };
    w.frame(vec![Event::PointerMoved(at)]);
    w.frame(vec![button(at, PointerButton::Secondary, true)]);
    w.frame(vec![button(at, PointerButton::Secondary, false)]);
    w.settle();
    let entry = w.text_rects.iter().find(|(t, _)| t == "Select all").expect("the menu").1.center();
    w.click_at(entry, Modifiers::NONE);
    w.frame(vec![Event::Copy]);
    w.frame(vec![]);
    let copied = w.copied.clone().expect("copied");
    for part in ["Long letter", "dora@x.de", "body line 0", "body line 199"] {
        assert!(copied.contains(part), "{part}: {copied:?}");
    }
    assert!(!copied.contains("Lunch plans"), "nothing of the list beside it: {copied:?}");
}

// spec: DATA-041
// Read with `read_for_attachment` in `MailView::read_to_attach` (without `one_state::at_once`) and the held file is attached; drop the `unsaved` check and the old text of
// the unsaved note is attached; drop `save_before_send` in `attach_vault_files` and the menu refuses instead of attaching the typed text.
#[test]
fn data_041_a_vault_file_is_attached_whole_or_not_at_all_and_typed_text_is_saved_first() {
    let (mut w, _smtp) = compose_world("attach-one-state", 0);
    std::fs::write(w.dir.join("Plan.md"), "saved\n").unwrap();
    std::fs::write(w.dir.join("data.bin"), [1u8, 2, 3]).unwrap();
    w.app.actions.push(crate::app::Action::Rescan);
    w.until("the vault knows the note", |a| a.mail.vault.as_ref().is_some_and(|v| v.files.iter().any(|f| f.0 == "Plan.md")));
    w.press_text(Key::C, Modifiers::NONE, "c");
    w.settle();
    // a sync, a restore or a move has the files: nothing is read, and the mail stays as it is
    let tree = crate::git::TreeLock::for_vault(&crate::known_vaults::canonical(&w.dir));
    let held = tree.try_hold().expect("free");
    assert!(!w.app.mail.attach_from_vault("data.bin"));
    let c = w.app.mail.compose.as_ref().unwrap();
    assert_eq!(c.error, Some(crate::one_state::busy_words()));
    assert!(c.draft.attachments.is_empty());
    drop(held);
    assert!(w.app.mail.attach_from_vault("data.bin"));
    // typed text that is only in memory: the view refuses, the menu of the file list saves it first
    let note = PathBuf::from("Plan.md");
    w.app.open(&note, false);
    let doc = w.app.notes.get_mut(&note).unwrap();
    doc.text.push_str("typed\n");
    doc.dirty = true;
    doc.last_edit = crate::scheduler::now();
    w.app.mail.vault.as_mut().expect("the mail view knows the vault").unsaved = vec![note.clone()];
    assert!(!w.app.mail.attach_from_vault("Plan.md"));
    assert_eq!(w.app.mail.compose.as_ref().unwrap().draft.attachments.len(), 1);
    w.app.attach_vault_files(std::slice::from_ref(&note));
    let c = w.app.mail.compose.as_ref().unwrap();
    assert_eq!(c.draft.attachments.len(), 2, "{:?}", c.error);
    assert!(String::from_utf8_lossy(&c.draft.attachments[1].data).contains("typed"));
    assert!(std::fs::read_to_string(w.dir.join(&note)).unwrap().contains("typed"));
}

fn in_field(w: &W, f: crate::mail::compose_ui::Field) -> bool {
    w.ctx.memory(|m| m.has_focus(crate::mail::compose_ui::field_id(f)))
}

/// Click into an address field and type, then one more frame for the list.
fn type_into(w: &mut W, field: &str, text: &str) {
    w.click(&format!("mail:compose:{field}"));
    w.type_text(text);
    w.frame(vec![]);
}

// spec: MAIL-262
#[test]
fn mail_262_tab_and_enter_take_the_marked_address_and_the_field_keeps_the_keyboard() {
    use crate::mail::compose_ui::Field;
    let (mut w, _smtp) = compose_world("suggest-take", 10);
    w.press_text(Key::C, Modifiers::NONE, "c");
    for (field, f, key) in [("to", Field::To, Key::Tab), ("cc", Field::Cc, Key::Enter), ("bcc", Field::Bcc, Key::Tab)] {
        type_into(&mut w, field, "bo");
        assert!(w.has("mail:suggest:0"), "{field}: a suggestion is offered");
        w.press(key, Modifiers::NONE);
        assert_eq!(w.compose_field(field), "Bob <bob@x.de>, ", "{field}");
        assert!(in_field(&w, f), "{field}: the next address can be typed");
        assert!(!w.has("mail:suggest:0"), "{field}: the list is closed");
    }
    // without a list Tab moves on as before, and Enter leaves the field
    type_into(&mut w, "to", "zz");
    assert!(!w.has("mail:suggest:0"));
    w.press(Key::Tab, Modifiers::NONE);
    assert!(in_field(&w, Field::Cc) && !in_field(&w, Field::To));
    w.press(Key::Enter, Modifiers::NONE);
    assert!(!in_field(&w, Field::Cc));
}

// spec: MAIL-262
#[test]
fn mail_262_arrows_move_the_mark_and_shift_tab_still_goes_back() {
    use crate::mail::compose_ui::{suggestions, Field};
    let (mut w, _smtp) = compose_world("suggest-arrows", 10);
    w.press_text(Key::C, Modifiers::NONE, "c");
    let c = w.app.mail.compose.as_mut().unwrap();
    c.contacts.push(("Zora Quux".into(), "zora@q.de".into()));
    c.contacts.push(("Zed Quux".into(), "zed@q.de".into()));
    let listed = suggestions(&c.contacts, "quux", "", 6);
    assert_eq!(listed.len(), 2);
    let taken = |i: usize| format!("{} <{}>, ", listed[i].0, listed[i].1);
    type_into(&mut w, "to", "quux");
    w.press(Key::ArrowDown, Modifiers::NONE);
    w.press(Key::Enter, Modifiers::NONE);
    assert_eq!(w.compose_field("to"), taken(1), "Enter takes the second");
    type_into(&mut w, "cc", "quux");
    w.press(Key::ArrowDown, Modifiers::NONE);
    w.press(Key::ArrowUp, Modifiers::NONE);
    w.press(Key::Tab, Modifiers::NONE);
    assert_eq!(w.compose_field("cc"), taken(0), "Tab takes the first again");
    type_into(&mut w, "cc", "bo");
    w.press(Key::Tab, Modifiers::SHIFT);
    assert!(in_field(&w, Field::To), "Shift+Tab goes back");
    assert_eq!(w.compose_field("cc"), format!("{}bo", taken(0)), "nothing was taken");
}

// spec: MAIL-262
#[test]
fn mail_262_esc_closes_the_list_and_keeps_the_text_and_the_field() {
    use crate::mail::compose_ui::Field;
    let (mut w, _smtp) = compose_world("suggest-esc", 10);
    w.press_text(Key::C, Modifiers::NONE, "c");
    type_into(&mut w, "to", "bo");
    assert!(w.has("mail:suggest:0"));
    w.esc();
    assert!(!w.has("mail:suggest:0") && w.compose_open(), "Esc closes the list, not the window");
    assert_eq!(w.compose_field("to"), "bo");
    assert!(in_field(&w, Field::To));
    // typing opens it again
    w.type_text("b");
    w.frame(vec![]);
    assert!(w.has("mail:suggest:0"), "typing opens the list again");
    w.esc();
    w.press(Key::Tab, Modifiers::NONE);
    assert!(in_field(&w, Field::Cc), "with the list closed Tab moves on");
    assert_eq!(w.compose_field("to"), "bob", "nothing was taken");
}

// spec: MAIL-263
#[test]
fn mail_263_the_toolbar_goes_on_to_another_row_in_a_narrow_view() {
    let mut w = W::new("narrow-bar", true);
    w.size = Vec2::new(700.0, 900.0);
    w.settle();
    let keys = ["mail:compose", "mail:accounts", "mail:search", "mail:scope-all", "mail:scope-folder"];
    let bar: Vec<Rect> = keys.iter().map(|k| w.rect(k)).collect();
    for (i, a) in bar.iter().enumerate() {
        assert!(a.left() >= 0.0 && a.right() <= w.size.x, "{} is inside the window: {a:?}", keys[i]);
        for b in &bar[i + 1..] {
            assert!(!a.shrink(0.5).intersects(b.shrink(0.5)), "{keys:?} {bar:?}");
        }
    }
    assert!(bar.iter().any(|r| r.top() > bar[0].bottom()), "a second row: {bar:?}");
}

// spec: DEV-240
#[test]
fn dev_240_no_layout_faults_in_the_mail_view_with_an_account() {
    use crate::layout_check::{Look, CONDITIONS};
    let mut look = Look::default();
    // the four conditions of the table, and the narrow view in which the toolbar was cut (MAIL-263)
    let narrow = Vec2::new(700.0, 900.0);
    for (i, (condition, size)) in CONDITIONS.iter().map(|c| (c, c.size())).chain([(&CONDITIONS[0], narrow)]).enumerate() {
        let mut w = W::new(&format!("layout-{i}"), true);
        condition.apply(&mut w.app, &w.ctx);
        // the narrow cases are a view of that width: the sidebars are shut, or wide ones would take it
        if i >= CONDITIONS.len() {
            (w.app.cfg.show_left, w.app.cfg.show_right) = (false, false);
        }
        w.size = size;
        w.settle();
        w.t += 0.05;
        let screen = Rect::from_min_size(Pos2::ZERO, size);
        let raw = RawInput { screen_rect: Some(screen), time: Some(w.t), ..Default::default() };
        let app = &mut w.app;
        let mut out = w.ctx.run_ui(raw, |ui| app.run_frame(ui));
        out.textures_delta.clear();
        let wide = format!("{}, {} wide", condition.name, size.x);
        // narrower than the three panes need, their strip scrolls sideways and cuts at the edge of the view (MAIL-225)
        let body = w.rect("mail:body");
        let sideways: &[Rect] = if body.width() < super::view::PANES_MIN_W { &[body] } else { &[] };
        look.frame("mail with an account", &wide, &w.ctx, &out, screen, sideways);
    }
    look.finish();
}

// ------------------------------------------------------------ keys typed while the mail to answer is read (MAIL-264)

/// The mail to answer is not read until the test lets it go.
fn hold_read(w: &mut W) -> std::sync::mpsc::Sender<Result<(), String>> {
    let (open, gate) = std::sync::mpsc::channel();
    w.app.mail.read_gate = Some(Arc::new(std::sync::Mutex::new(gate)));
    open
}

/// A world with the invoice open, whose answer is held back.
fn answer_world(tag: &str) -> (W, FakeSmtp, std::sync::mpsc::Sender<Result<(), String>>) {
    let (mut w, smtp) = compose_world(tag, 10);
    w.open_mail("Invoice 2026");
    let open = hold_read(&mut w);
    (w, smtp, open)
}

/// The Inbox on the server: every message with its flags.
fn inbox_on_server(w: &W) -> Vec<(u32, Vec<String>)> {
    w.server_uids("INBOX").into_iter().map(|uid| (uid, w.server_flags("INBOX", uid))).collect()
}

fn typed(key: Key, text: &str) -> [Event; 2] {
    [Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }, Event::Text(text.into())]
}

/// Nothing was done to a message: not deleted, flagged, marked or moved.
fn assert_untouched(w: &mut W, before: &[(u32, Vec<String>)]) {
    assert!(w.pending_is_empty(), "an action on a message is waiting to be sent");
    assert!(w.app.mail.mover.is_none(), "the move window opened");
    assert_eq!(inbox_on_server(w), before);
    assert!(w.subjects().contains(&"Invoice 2026".to_string()));
}

// spec: MAIL-264
// the break: in `handle_keys` take the `if self.kbd.answering.is_some()` block out
#[test]
fn mail_264_letters_typed_while_the_answer_is_read_land_in_the_answer_and_touch_no_mail() {
    let (mut w, _smtp, open) = answer_world("wait1");
    let before = inbox_on_server(&w);
    w.press(Key::R, Modifiers::NONE);
    for (key, text) in [(Key::D, "d"), (Key::S, "s"), (Key::U, "u"), (Key::M, "m"), (Key::R, "r")] {
        w.press_text(key, Modifiers::NONE, text);
    }
    assert!(!w.compose_open(), "the read is held back");
    assert_untouched(&mut w, &before);
    for _ in 0..12 {
        w.frame(vec![]);
    }
    assert!(w.texts.iter().any(|t| t.0 == "Opening the answer… Esc cancels."), "a long wait is said");
    open.send(Ok(())).unwrap();
    w.until("the text is in the answer", |a| a.mail.compose.as_ref().is_some_and(|c| c.draft.body.contains("dsumr\n-- \n")));
    let body = w.compose_field("body");
    assert!(body.find("> Please pay the invoice").unwrap() < body.find("dsumr").unwrap(), "{body}");
    assert_untouched(&mut w, &before);
}

// spec: MAIL-264
// the break: in `handle_keys` take the `if self.kbd.answering.is_some()` block out
#[test]
fn mail_264_a_letter_in_the_same_frame_as_the_reply_key_lands_in_the_answer() {
    let (mut w, _smtp, open) = answer_world("wait2");
    let before = inbox_on_server(&w);
    w.frame([typed(Key::R, "r"), typed(Key::D, "d")].concat());
    w.frame(vec![]);
    assert_untouched(&mut w, &before);
    open.send(Ok(())).unwrap();
    w.until("the letter is in the answer", |a| a.mail.compose.as_ref().is_some_and(|c| c.draft.body.contains("d\n-- \n")));
    assert_untouched(&mut w, &before);
}

// spec: MAIL-264
// the break: in the mail entry of `view_sources/builtin.rs` leave `answering` out of `main_keys`: Space b shows the boards
#[test]
fn mail_264_spaces_typed_while_the_answer_is_read_are_text_and_start_no_sequence() {
    let (mut w, _smtp, open) = answer_world("wait-space");
    let before = inbox_on_server(&w);
    assert!(w.app.vault.is_some(), "without a vault no sequence is read");
    w.press(Key::R, Modifiers::NONE);
    for (key, text) in [(Key::A, "a"), (Key::Space, " "), (Key::C, "c"), (Key::Space, " "), (Key::B, "b"), (Key::Space, " "), (Key::F, "f"), (Key::F, "f")] {
        w.press_text(key, Modifiers::NONE, text);
    }
    assert!(w.app.modal.is_none(), "Space f f opens the picker");
    open.send(Ok(())).unwrap();
    w.until("the text is in the answer", |a| a.mail.compose.as_ref().is_some_and(|c| c.draft.body.contains("a c b ff\n-- \n")));
    assert_untouched(&mut w, &before);
}

// spec: MAIL-264, KEY-092
// the break: empty the body of `typed_ahead::end_frame`: the letter and the Esc wait for a focus that does not come back
#[test]
fn key_092_esc_right_after_the_answer_opened_keeps_what_was_typed_and_asks() {
    let (mut w, _smtp, open) = answer_world("wait6");
    let before = inbox_on_server(&w);
    w.press(Key::R, Modifiers::NONE);
    w.press_text(Key::D, Modifiers::NONE, "d");
    open.send(Ok(())).unwrap();
    w.until("the answer opens", |a| a.mail.compose.is_some());
    w.esc();
    for _ in 0..4 {
        w.frame(vec![]);
    }
    assert!(w.compose_field("body").contains("d\n-- \n"), "{}", w.compose_field("body"));
    let ask = &w.app.mail.compose.as_ref().unwrap().ask;
    assert!(matches!(ask, Some(crate::mail::compose_ui::Ask::Close)), "the person is asked whether to keep the draft");
    assert_untouched(&mut w, &before);
}

// spec: MAIL-061
// the break: let `esc_left_a_field` say false: egui has taken the focus from the field when the letters are read, so `d` deletes
#[test]
fn mail_061_letters_typed_into_the_search_field_right_before_esc_act_on_no_mail() {
    let mut w = inbox_with_cursor("search-esc");
    let before = inbox_on_server(&w);
    let esc = Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
    let up = |key| Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers: Modifiers::NONE };
    w.click("mail:search");
    assert!(w.ctx.text_edit_focused());
    let [d, d_text] = typed(Key::D, "d");
    let [s, s_text] = typed(Key::S, "s");
    w.frame(vec![d.clone(), d_text.clone(), up(Key::D), s, s_text, up(Key::S), d.clone(), d_text.clone(), esc.clone()]);
    w.frame(vec![]);
    assert!(!w.ctx.text_edit_focused(), "Esc leaves the field");
    assert_untouched(&mut w, &before);
    // what is pressed after the Esc is for the mails
    w.click("mail:search");
    w.frame(vec![esc, d, d_text]);
    w.settle_ops();
    assert_eq!(inbox_on_server(&w).len(), before.len() - 1, "d after the Esc deletes");
}

// spec: MAIL-061, NAV-032
// the break: in `handle_keys` take the `if self.kbd.elsewhere` return out
#[test]
fn mail_061_keys_do_nothing_to_mails_in_a_pane_without_the_focus() {
    let mut w = inbox_with_cursor("pane-keys");
    let before = inbox_on_server(&w);
    w.app.open_in_split_right(View::calendar());
    w.settle();
    let letters = [(Key::D, "d"), (Key::U, "u"), (Key::S, "s"), (Key::F, "f"), (Key::X, "x"), (Key::D, "d"), (Key::M, "m"), (Key::I, "i"), (Key::R, "r"), (Key::C, "c")];
    let bare = |key, modifiers| Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };
    for view in [View::calendar(), View::Boards, View::Unlinked, View::Note(PathBuf::from("Welcome.md"))] {
        match view {
            View::Note(rel) => {
                w.app.open(&rel, false);
                w.app.tabbar.tabs[w.app.tabbar.active].reading = true;
            }
            other => w.app.show_view(other, false),
        }
        w.settle();
        // with a widget that has the keyboard the keys would not act anyway: the test would show nothing
        assert!(w.ctx.memory(|m| m.focused()).is_none());
        for (key, text) in letters {
            w.frame(typed(key, text).to_vec());
        }
        w.frame(vec![bare(Key::Delete, Modifiers::NONE)]);
        w.frame(vec![bare(Key::D, Modifiers::SHIFT), Event::Text("D".into())]);
        w.settle();
        assert!(w.app.mail.marked.is_empty() && !w.compose_open());
        assert_untouched(&mut w, &before);
    }
    w.app.focus_pane(0);
    w.settle();
    w.frame(typed(Key::D, "d").to_vec());
    w.settle_ops();
    assert_eq!(inbox_on_server(&w).len(), before.len() - 1, "with its pane focused d deletes one mail");
}

// spec: MAIL-061, NAV-032
// the break: in `handle_keys` take the `if self.kbd.elsewhere` return out: each pane acts on the key
#[test]
fn mail_061_mail_in_two_panes_a_key_acts_once_in_the_focused_one() {
    let mut w = inbox_with_cursor("two-panes");
    w.app.open_in_split_right(View::mail());
    w.settle();
    for pane in [1, 0] {
        w.app.focus_pane(pane);
        w.settle();
        let before = inbox_on_server(&w);
        w.frame(typed(Key::U, "u").to_vec());
        w.settle_ops();
        let after = inbox_on_server(&w);
        assert_eq!(before.iter().zip(&after).filter(|(a, b)| a != b).count(), 1, "u changes the flag once: {before:?} {after:?}");
    }
    let before = inbox_on_server(&w);
    w.frame(typed(Key::X, "x").to_vec());
    w.settle();
    assert_eq!(w.app.mail.marked.len(), 1, "one mark, shared by both panes");
    w.app.focus_pane(1);
    w.settle();
    w.frame(typed(Key::D, "d").to_vec());
    w.settle_ops();
    assert_eq!(inbox_on_server(&w).len(), before.len() - 1, "the marked mail goes, once");
    w.app.focus_pane(0);
    w.settle();
    w.frame(typed(Key::D, "d").to_vec());
    w.settle_ops();
    assert_eq!(inbox_on_server(&w).len(), before.len() - 2);
}

// spec: MAIL-061, NAV-032
// the break: in `show` let every pane set `kbd.typing`: the pane drawn last forgets the field of the focused one
#[test]
fn mail_061_letters_and_esc_in_the_search_field_with_mail_in_two_panes() {
    let mut w = inbox_with_cursor("two-panes-esc");
    let before = inbox_on_server(&w);
    w.app.open_in_split_right(View::mail());
    w.settle();
    let esc = Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
    for pane in [0, 1] {
        w.app.focus_pane(pane);
        w.settle();
        w.frame(typed(Key::Slash, "/").to_vec());
        w.settle();
        assert!(w.ctx.text_edit_focused(), "pane {pane}");
        let mut events = typed(Key::D, "d").to_vec();
        events.extend(typed(Key::S, "s"));
        events.push(esc.clone());
        w.frame(events);
        w.settle();
        assert_untouched(&mut w, &before);
    }
}

// spec: MAIL-110, NAV-032, MAIL-061
// the break: let `window_key` ignore `elsewhere`
#[test]
fn mail_110_enter_in_another_pane_moves_nothing_from_the_open_move_window() {
    let mut w = inbox_with_cursor("pane-mover");
    let before = inbox_on_server(&w);
    w.frame(typed(Key::M, "m").to_vec());
    w.settle();
    assert!(w.app.mail.mover.is_some());
    w.app.open_in_split_right(View::calendar());
    w.settle();
    let enter = Event::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
    w.frame(vec![enter.clone()]);
    w.settle();
    assert!(w.pending_is_empty() && w.app.mail.mover.is_some());
    assert_eq!(inbox_on_server(&w), before);
    w.app.focus_pane(0);
    w.settle();
    w.frame(vec![enter]);
    w.settle_ops();
    assert_eq!(inbox_on_server(&w).len(), before.len() - 1, "with its pane focused Enter moves it");
}

// spec: MAIL-150, NAV-032
// the break: in `compose_view` let `here` be true
#[test]
fn mail_150_a_mail_being_written_is_not_sent_or_closed_from_elsewhere() {
    let (mut w, _smtp) = compose_world("pane-compose", 30);
    w.press_text(Key::C, Modifiers::NONE, "c");
    w.typ("mail:compose:to", "bob@x.de");
    w.typ("mail:compose:subject", "Not yet");
    w.write_body("Still writing.");
    let asked = |w: &W| w.app.mail.compose.as_ref().is_none_or(|c| c.ask.is_some());
    // the keyboard on the search box of the sidebar
    w.app.side.left = crate::app::LeftPanel::Search;
    w.app.search.focus = true;
    w.settle();
    assert_eq!(w.ctx.memory(|m| m.focused()), Some(egui::Id::unique("search-input")));
    w.ctrl_enter();
    w.esc();
    assert!(w.compose_open() && !asked(&w) && w.items().is_empty());
    // the empty search box keeps the keyboard: the file list takes its place, so that only the pane is left
    w.app.side.left = crate::app::LeftPanel::Files;
    w.settle();
    // another pane
    w.app.open_in_split_right(View::calendar());
    w.settle();
    w.ctrl_enter();
    w.esc();
    assert!(w.compose_open() && !asked(&w) && w.items().is_empty());
    w.app.focus_pane(0);
    w.settle();
    w.ctrl_enter();
    assert!(!w.compose_open(), "with its pane focused Ctrl+Enter sends");
    assert_eq!(w.items().len(), 1);
    w.press_text(Key::C, Modifiers::NONE, "c");
    assert!(w.compose_open());
    w.esc();
    assert!(asked(&w), "and Esc closes or asks");
}

// spec: MAIL-150, NAV-032
// the break: in `Panes::note_keyboard` take the center of `r.rect`, the whole field, not of the part that is seen
#[test]
fn mail_150_ctrl_enter_sends_a_mail_whose_text_is_longer_than_the_pane() {
    let (mut w, _smtp) = compose_world("long-compose", 30);
    w.press_text(Key::C, Modifiers::NONE, "c");
    w.typ("mail:compose:to", "bob@x.de");
    w.typ("mail:compose:subject", "Long");
    w.write_body("The first line.");
    w.app.mail.compose.as_mut().unwrap().draft.body = "A line of a long mail.\n".repeat(400);
    w.settle();
    let field = w.ctx.memory(|m| m.focused()).and_then(|id| w.ctx.read_response(id)).expect("the text has the keyboard");
    assert!(field.rect.height() > 2.0 * field.interact_rect.height(), "only a part of the text is seen: {:?} {:?}", field.rect, field.interact_rect);
    w.ctrl_enter();
    assert!(!w.compose_open(), "Ctrl+Enter sends");
    assert_eq!(w.items().len(), 1);
}

// spec: MAIL-264
// the break: in `wait_key` take the `consume_key(.., Key::Escape)` block out
#[test]
fn mail_264_esc_gives_the_answer_up_and_the_keys_act_again() {
    let (mut w, _smtp, open) = answer_world("wait3");
    w.press(Key::R, Modifiers::NONE);
    w.press(Key::D, Modifiers::NONE);
    w.esc();
    assert!(w.pending_is_empty());
    open.send(Ok(())).unwrap();
    w.until("the late read is back", |a| a.mail.reads_back == 1);
    w.frame(vec![]);
    assert!(!w.compose_open(), "a late answer opens nothing");
    assert!(w.app.mail.open.is_some(), "that Esc did nothing else");
    w.press(Key::D, Modifiers::NONE);
    w.until("d deletes again", |a| a.mail.total == 2);
    w.settle_ops();
}

// spec: MAIL-264
// the break: in `answer_read` take `self.kbd.answering` only in the `Ok` arm
#[test]
fn mail_264_a_read_that_fails_gives_the_keys_back_and_types_nothing() {
    let (mut w, _smtp, open) = answer_world("wait4");
    let before = inbox_on_server(&w);
    w.press(Key::R, Modifiers::NONE);
    w.press(Key::D, Modifiers::NONE);
    open.send(Err("the disk is gone".into())).unwrap();
    w.until("the failure is said", |a| a.mail.problems.iter().any(|p| p.contains("the disk is gone")));
    w.frame(vec![]);
    assert!(!w.compose_open());
    assert_untouched(&mut w, &before);
    w.press(Key::D, Modifiers::NONE);
    w.until("d deletes again", |a| a.mail.total == 2);
    w.settle_ops();
}

// spec: MAIL-264
// the break: in `hand_over` take the `typed_ahead::keep` line out
#[test]
fn mail_264_what_is_typed_while_a_forward_is_read_lands_in_to() {
    let (mut w, _smtp, open) = answer_world("wait5");
    let before = inbox_on_server(&w);
    w.press_text(Key::F, Modifiers::SHIFT, "F");
    w.press_text(Key::B, Modifiers::NONE, "b");
    w.press_text(Key::O, Modifiers::NONE, "o");
    open.send(Ok(())).unwrap();
    w.until("the text is in To", |a| a.mail.compose.as_ref().is_some_and(|c| c.draft.to == "bo"));
    assert_untouched(&mut w, &before);
}

// spec: KEY-091, KEY-092, MAIL-068
// the break: in `menu_and_shortcuts` use `take_untyped` whether or not a menu is open: Delete acts before the menu is there
#[test]
fn key_092_delete_in_the_frame_of_the_menu_key_deletes_nothing() {
    let (mut w, _smtp) = compose_world("menukey", 10);
    w.open_mail("Invoice 2026");
    let before = inbox_on_server(&w);
    let press = |key, modifiers| Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };
    w.frame(vec![press(Key::F10, Modifiers::SHIFT), press(Key::Delete, Modifiers::NONE)]);
    for _ in 0..8 {
        w.frame(vec![]);
    }
    assert!(w.app.mail.window_up(), "the menu is open");
    assert_untouched(&mut w, &before);
}

// spec: KEY-092, MAIL-068
// the break: in `menu_key::take` take the `typed_ahead::taken` call out: the j of the next frame is kept and dropped
#[test]
fn key_092_the_mail_menu_takes_the_keys_of_the_next_frame() {
    let (mut w, _smtp) = compose_world("menunext", 10);
    w.open_mail("Invoice 2026");
    w.frame(vec![Event::Key { key: Key::F10, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::SHIFT }]);
    w.frame(typed(Key::J, "j").to_vec());
    assert_eq!(w.app.mail.kbd.menu.as_ref().map(|m| m.sel), Some(1));
}

// spec: KEY-091, MAIL-068
// the break: in `slices` take the `is_repeat_of` arm out: each repeat of the held d deletes a mail
#[test]
fn key_091_a_held_d_of_a_stalled_frame_deletes_one_mail() {
    let (mut w, _smtp) = compose_world("held", 10);
    w.open_mail("Invoice 2026");
    w.frame([typed(Key::D, "d"), typed(Key::D, "d"), typed(Key::D, "d")].concat());
    w.until("d deletes", |a| a.mail.total == 2);
    for _ in 0..8 {
        w.frame(vec![]);
    }
    w.settle_ops();
    assert_eq!(w.app.mail.total, 2);
}

// spec: KEY-091
// the break: take the `typed_ahead::keep` line out of `menu_and_shortcuts`: Ctrl+P comes back before the d
#[test]
fn key_091_a_chord_behind_the_text_of_a_new_mail_still_comes_after_it() {
    let (mut w, _smtp) = compose_world("chordlast", 10);
    let chord = Event::Key { key: Key::P, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::COMMAND };
    w.frame([typed(Key::C, "c").to_vec(), typed(Key::D, "d").to_vec(), vec![chord]].concat());
    for _ in 0..8 {
        w.frame(vec![]);
    }
    assert_eq!(w.app.mail.compose.as_ref().map(|c| c.draft.to.as_str()), Some("d"));
    assert!(matches!(w.app.modal, Some(Modal::QuickSwitch { .. })), "Ctrl+P acted after the d");
}

// spec: MAIL-264, KEY-092
// the break: in `hand_over` take the `menu_key::take` line out: the frame's menu key drops what was typed before it
#[test]
fn mail_264_a_menu_key_as_the_answer_arrives_loses_nothing_typed_before_it() {
    let (mut w, _smtp, open) = answer_world("wait6");
    w.press_text(Key::F, Modifiers::SHIFT, "F");
    w.press_text(Key::B, Modifiers::NONE, "b");
    open.send(Ok(())).unwrap();
    let menu = |pressed| Event::Key { key: Key::F10, physical_key: None, pressed, repeat: false, modifiers: Modifiers::SHIFT };
    // every frame has the key, so the one that hands the text over has it too
    crate::ui_test_support::poll_until("the answer is open", || {
        w.frame(vec![menu(true), menu(false)]);
        w.compose_open()
    });
    w.until("the text is in To", |a| a.mail.compose.as_ref().is_some_and(|c| c.draft.to == "b"));
}

// spec: EDIT-511
#[test]
fn edit_511_ctrl_z_in_a_mail_brings_back_no_text_of_the_mail_written_before() {
    let (mut w, _smtp) = compose_world("undo-other-mail", 0);
    w.press_text(Key::C, Modifiers::NONE, "c");
    w.typ("mail:compose:subject", "SUBJECT ONE");
    w.typ("mail:compose:body", "TEXT ONE");
    let first = w.app.mail.compose.as_ref().unwrap().draft.clone();
    let mut second = first.clone();
    (second.id, second.subject, second.body) = ("second".into(), "Two".into(), "text two".into());
    w.app.mail.compose = Some(crate::mail::compose_ui::Compose::from_saved(second, 0));
    w.frame(vec![]);
    // the break: in `compose_area` leave out `forget_undo_of_the_last`
    for field in ["mail:compose:subject", "mail:compose:body"] {
        w.click(field);
        for _ in 0..3 {
            w.press(Key::Z, Modifiers::COMMAND);
        }
    }
    let draft = &w.app.mail.compose.as_ref().unwrap().draft;
    assert_eq!((draft.subject.as_str(), draft.body.as_str()), ("Two", "text two"));
}
