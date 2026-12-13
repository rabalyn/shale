//! The question about a redirect to a server that is not on a connector's list (SEC-066, #994): it names the connector and the
//! two servers, each of its answers does what its text says, and no answer is "Refuse".

use super::{Options, ShaleApp};
use crate::calendar::store::{CalendarSource, SourceKind};
use crate::config::testing::TestConfig;
use crate::connector_hosts;
use crate::http_curl::Origin;
use crate::http_redirect::HttpError;
use crate::ui_test_support::Headless;
use eframe::egui::{Event, Key, Modifiers, PointerButton};

struct W {
    app: ShaleApp,
    hl: Headless,
    _cfg: TestConfig,
}

/// The window's jobs end before the fields go (DEV-055, #898).
impl Drop for W {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            self.hl.settle(&mut self.app);
        }
    }
}

const ALLOW: &str = "Allow redirects to cdn994.example for this connector";
const NEW_ADDRESS: &str = "This is the new address of my server";
const REFUSE: &str = "Refuse";

impl W {
    fn new(tag: &str) -> W {
        let cfg = TestConfig::new(tag);
        let app = ShaleApp::build(Options { screenshot: None, vault: None, view: None, keys: None }, false);
        let mut w = W { app, hl: Headless::new(), _cfg: cfg };
        w.hl.frames(&mut w.app, 3);
        w
    }

    /// A request of the connector `key` was sent on from `from` to `to`: the core posts the question.
    fn ask(&mut self, key: &str, from: &str, to: &str, with_body: bool) {
        let (from, to) = (Origin::parse(from).unwrap(), Origin::parse(to).unwrap());
        let error = HttpError::NeedsApproval { connector: "Office calendar".into(), from: Box::new(from), to: Box::new(to), with_body };
        connector_hosts::post(Some(key), &error);
        self.hl.frames(&mut self.app, 3);
    }

    fn shown(&mut self, label: &str) -> bool {
        self.hl.try_label(&mut self.app, label).is_some()
    }

    fn click(&mut self, label: &str) {
        let r = self.hl.find_label(&mut self.app, label);
        self.hl.click(&mut self.app, r.center(), PointerButton::Primary);
        self.hl.frames(&mut self.app, 3);
    }

    fn esc(&mut self) {
        let ev = |pressed| Event::Key { key: Key::Escape, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
        self.hl.frame(&mut self.app, vec![ev(true)]);
        self.hl.frame(&mut self.app, vec![ev(false)]);
        self.hl.frames(&mut self.app, 3);
    }

    fn caldav(&mut self, url: &str) {
        let source = CalendarSource { id: "work".into(), name: "Work".into(), color: "#1971c2".into(), enabled: true, sync_minutes: 15, kind: SourceKind::Caldav { url: url.into(), username: "ada".into(), password: "x".into() } };
        self.app.cfg.calendars = vec![source];
    }

    fn calendar_url(&self) -> String {
        match &self.app.cfg.calendars[0].kind {
            SourceKind::Caldav { url, .. } => url.clone(),
            SourceKind::Local { .. } | SourceKind::Addon { .. } => String::new(),
        }
    }
}

// spec: SEC-066
#[test]
fn sec_066_the_question_names_the_connector_and_the_servers_and_allow_redirects_is_stored_for_the_connector() {
    let mut w = W::new("redirect-allow");
    let key = "allow994.example";
    w.caldav("https://allow994.example/dav/work/");
    w.ask(key, "https://allow994.example/dav/", "https://cdn994.example/x", false);
    assert!(w.shown(ALLOW) && w.shown(NEW_ADDRESS) && w.shown(REFUSE), "the three answers");
    let words = w.hl.text.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>().join("\n");
    assert!(words.contains("Office calendar") && words.contains("allow994.example") && words.contains("cdn994.example"), "the connector and both servers are named: {words}");
    w.click(ALLOW);
    assert_eq!(connector_hosts::approved(key), ["cdn994.example"], "stored for the connector, to show in its settings");
    assert!(connector_hosts::pending().is_none() && !w.shown(REFUSE), "the question is gone");
    assert_eq!(w.calendar_url(), "https://allow994.example/dav/work/", "the server did not change");
    connector_hosts::forget(key).unwrap();
}

// spec: SEC-066
#[test]
fn sec_066_this_is_the_new_address_changes_the_server_setting_and_forgets_the_old_list() {
    let mut w = W::new("redirect-new-address");
    let key = "old994.example";
    connector_hosts::allow_redirects(key, &Origin::parse("https://cdn994.example/").unwrap()).unwrap();
    w.caldav("https://old994.example/dav/work/");
    w.ask(key, "https://old994.example/dav/", "https://new994.example/dav/", false);
    w.click(NEW_ADDRESS);
    assert_eq!(w.calendar_url(), "https://new994.example/dav/work/", "the server setting is the new host, the path stays");
    assert!(connector_hosts::approved(key).is_empty(), "what was allowed for the old server is forgotten");
    assert!(connector_hosts::pending().is_none());
    // a server that no setting holds cannot be moved: the button is off and nothing changes
    w.ask("lost994.example", "https://lost994.example/", "https://elsewhere994.example/", false);
    w.click(NEW_ADDRESS);
    assert_eq!(w.calendar_url(), "https://new994.example/dav/work/");
    assert!(connector_hosts::pending().is_some(), "the disabled button answered nothing");
    w.click(REFUSE);
}

// spec: SEC-066, EXT-194
#[test]
fn sec_066_a_login_of_the_registry_is_a_setting_that_holds_a_server_and_moves_with_it() {
    let mut w = W::new("redirect-login");
    let key = "login995.example";
    w.app.cfg.logins = vec![crate::logins::Login { id: "work".into(), name: "Work".into(), url: "https://login995.example/dav".into(), user: "ada".into() }];
    w.ask(key, "https://login995.example/dav/", "https://moved995.example/dav/", false);
    assert!(w.shown(NEW_ADDRESS), "the login holds the server: the answer is possible");
    w.click(NEW_ADDRESS);
    assert_eq!(w.app.cfg.logins[0].url, "https://moved995.example/dav", "the login's server is the new host, the path stays");
    assert_eq!(w.app.cfg.logins[0].id, "work", "the accounts that name the login need no change");
    assert!(connector_hosts::pending().is_none());
}

// spec: SEC-066
#[test]
fn sec_066_refuse_and_esc_change_nothing_and_a_request_with_data_offers_no_allow() {
    let mut w = W::new("redirect-refuse");
    let key = "refuse994.example";
    w.caldav("https://refuse994.example/dav/work/");
    w.ask(key, "https://refuse994.example/", "https://cdn994.example/", false);
    w.click(REFUSE);
    w.ask(key, "https://refuse994.example/", "https://cdn2-994.example/", false);
    w.esc();
    assert!(connector_hosts::approved(key).is_empty() && connector_hosts::pending().is_none(), "nothing is stored and the question is gone");
    assert_eq!(w.calendar_url(), "https://refuse994.example/dav/work/");
    // an explicit Refuse is remembered for the run: the same host asks nothing again (a background sync only fails) ...
    w.ask(key, "https://refuse994.example/", "https://cdn994.example/", false);
    assert!(connector_hosts::pending().is_none() && !w.shown(REFUSE), "refused on purpose: not asked again");
    // ... until Settings brings the question back
    assert!(connector_hosts::refused().contains(&(key.to_string(), "cdn994.example".to_string())));
    connector_hosts::ask_again(key, "cdn994.example");
    w.ask(key, "https://refuse994.example/", "https://cdn994.example/", false);
    assert!(w.shown(REFUSE), "asked again");
    w.click(REFUSE);
    // a request that carries data: only the new address lets it go there, "Allow redirects" is not offered
    w.ask(key, "https://refuse994.example/", "https://cdn3-994.example/", true);
    assert!(!w.shown("Allow redirects to cdn3-994.example for this connector") && w.shown(NEW_ADDRESS) && w.shown(REFUSE));
    w.esc();
    // an extension's account has no server setting to move: Allow and Refuse only
    w.ask("addon/zammad/office", "https://tickets994.example/", "https://cdn994.example/", false);
    assert!(w.shown(ALLOW) && !w.shown(NEW_ADDRESS));
    w.click(ALLOW);
    assert_eq!(connector_hosts::approved("addon/zammad/office"), ["cdn994.example"], "an extension's answer extends its list");
    connector_hosts::forget("addon/zammad/office").unwrap();
}

// spec: SEC-066, EXT-181
#[test]
fn sec_066_this_is_the_new_address_moves_the_homeserver_of_a_matrix_account() {
    use crate::extension::chat::accounts_file;
    let mut w = W::new("redirect-matrix-account");
    // (the folder of the add-on is the one the window reads: this test adds an account with an id of its own to the list and puts the list back as it was)
    let dir = crate::extension::chat::accounts_root();
    std::fs::create_dir_all(&dir).unwrap();
    let list = dir.join(accounts_file::FILE);
    let kept = std::fs::read(&list).ok();
    let mut records: Vec<serde_json::Value> = kept.as_deref().and_then(|b| serde_json::from_slice::<serde_json::Value>(b).ok()).and_then(|v| v["accounts"].as_array().cloned()).unwrap_or_default();
    records.push(serde_json::json!({"id": "sec066-app", "user_id": "@a:x.org", "device_id": "D", "homeserver": "https://old994m.example/", "method": "sso"}));
    std::fs::write(&list, serde_json::json!({"accounts": records}).to_string()).unwrap();
    // a 307 with a body on the account's homeserver: only the new address lets it go
    w.ask("addon/matrix/sec066-app", "https://old994m.example/", "https://new994m.example/", true);
    assert!(w.shown(NEW_ADDRESS) && !w.shown("Allow redirects to new994m.example for this connector"));
    w.click(NEW_ADDRESS);
    assert_eq!(accounts_file::homeserver_of(&dir, "sec066-app").as_deref(), Some("https://new994m.example/"), "the account's homeserver moved");
    assert!(connector_hosts::pending().is_none());
    // a server that is no account's homeserver cannot be moved
    w.ask("addon/matrix/sec066-app", "https://other994m.example/", "https://x994m.example/", true);
    w.click(NEW_ADDRESS);
    assert!(connector_hosts::pending().is_some(), "the disabled button answered nothing");
    w.click(REFUSE);
    match kept {
        Some(bytes) => std::fs::write(&list, bytes).unwrap(),
        None => std::fs::remove_file(&list).unwrap(),
    }
}

// spec: SEC-065
#[test]
fn sec_065_the_question_of_a_sign_in_names_the_typed_and_the_delegated_server_and_allow_is_kept() {
    let mut w = W::new("redirect-matrix-login");
    let key = "matrix-login/example994.org";
    w.ask(key, "https://example994.org/", "https://matrix.example994.org/", false);
    let words = w.hl.text.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>().join("\n");
    assert!(words.contains("example994.org") && words.contains("matrix.example994.org"), "{words}");
    assert!(w.shown("Sign in through matrix.example994.org") && w.shown(REFUSE) && !w.shown(NEW_ADDRESS));
    w.click("Sign in through matrix.example994.org");
    assert_eq!(connector_hosts::approved(key), ["matrix.example994.org"]);
    connector_hosts::forget(key).unwrap();
}
