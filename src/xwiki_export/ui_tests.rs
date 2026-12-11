//! Settings → Publishing, the XWiki part (XWIKI-044 to XWIKI-046), driven through the whole window, headless: the switch and the fields, the
//! password that goes into the keyring only, the count of the chosen notes, the check of the connection and the push as tasks with Cancel
//! and their results. The server is a pretend XWiki on this computer (`publish_tests::Fake`), the jobs are the real ones.

use super::job::{check, push, XWIKI_CHECK, XWIKI_DRYRUN, XWIKI_PUSH};
use super::names::PageRef;
use super::publish_tests::Fake;
use crate::app::{Options, SettingsTab, ShaleApp};
use crate::busy::Cancel;
use crate::http_curl::tests::mock_http_with;
use crate::secret::Secret;
use crate::ui_test_support::Headless;
use eframe::egui::{Event, Key, Modifiers, PointerButton};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// Poll `done` until it says yes. The deadline is only a guard against a hang, long enough for any loaded machine (DEV-130); what is waited for is a
/// condition, never a time.
fn poll_until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = std::time::Instant::now() + Duration::from_secs(300);
    while !done() {
        assert!(std::time::Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

struct T {
    app: ShaleApp,
    hl: Headless,
    /// keeps the folder until the test ends
    _dir: test_dir::TestDir,
    vault: PathBuf,
}

/// The `xwiki` members of a vault that pushes everything to `base`.
fn on(base: &str) -> String {
    format!("\"enabled\": true, \"url\": \"{base}\", \"user\": \"ada\", \"rules\": {{\"all_notes\": true}}")
}

impl T {
    /// The window on Settings → Publishing of a vault with these notes; `xwiki`: the members of `.shale/settings.json`'s `xwiki` (none: no file).
    fn new(tag: &str, xwiki: &str, files: &[(&str, &str)]) -> T {
        let dir = test_dir::TestDir::new(tag);
        let vault = dir.join("vault");
        std::fs::create_dir_all(vault.join(".shale")).unwrap();
        if !xwiki.is_empty() {
            std::fs::write(vault.join(".shale/settings.json"), format!("{{\"version\": 1, \"xwiki\": {{{xwiki}}}}}")).unwrap();
        }
        for (path, text) in files {
            let p = vault.join(path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(vault.clone()), view: None, keys: None }, false);
        app.open_settings(SettingsTab::Publishing);
        let mut t = T { app, hl: Headless::new(), _dir: dir, vault };
        t.hl.set_size(eframe::egui::Vec2::new(1500.0, 3000.0));
        t.hl.settle(&mut t.app);
        t.hl.frames(&mut t.app, 3);
        t
    }

    fn shows(&mut self, text: &str) -> bool {
        self.hl.frames(&mut self.app, 3);
        self.hl.text.iter().any(|(t, _)| t.contains(text))
    }

    fn click(&mut self, label: &str) {
        let r = self.hl.find_label(&mut self.app, label);
        self.hl.click(&mut self.app, r.center(), PointerButton::Primary);
    }

    /// Replace the text of the field that shows `old` with `new`, typed as a person does.
    fn type_into(&mut self, old: &str, new: &str) {
        self.hl.frames(&mut self.app, 2);
        let at = self.hl.text.iter().find(|(t, _)| t == old).unwrap_or_else(|| panic!("no {old:?} painted: {:?}", self.hl.text)).1;
        self.hl.click(&mut self.app, at + eframe::egui::vec2(6.0, 6.0), PointerButton::Primary);
        self.hl.frames(&mut self.app, 3);
        let all = Event::Key { key: Key::A, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::COMMAND };
        self.hl.frame(&mut self.app, vec![all]);
        self.hl.frame(&mut self.app, vec![Event::Text(new.to_string())]);
        self.hl.frames(&mut self.app, 3);
    }

    /// Frames, with a rest between them, until no check and no push runs.
    fn wait(&mut self) {
        poll_until("the task did not end", || {
            self.hl.frames(&mut self.app, 1);
            if !self.app.xwiki.running() {
                self.hl.frames(&mut self.app, 3);
                return !self.app.xwiki.running();
            }
            false
        });
    }

    /// Frames until a task of the registry runs.
    fn until_running(&mut self, key: &crate::busy::Key) {
        poll_until("the task did not start", || {
            self.hl.frames(&mut self.app, 1);
            self.app.busy.is_running(key)
        });
    }
}

/// Wait until the push is at the server (the version and the first page were asked for), not still reading the vault.
fn at_server(fake: &Fake) {
    poll_until("the push never reached the server", || fake.requests() >= 2);
}

fn xml(version: &str) -> String {
    format!("<xwiki xmlns=\"http://www.xwiki.org\"><version>{version}</version></xwiki>")
}

// spec: XWIKI-044, XWIKI-040
#[test]
fn xwiki_044_the_page_has_a_switch_that_shows_the_fields_and_they_are_the_vaults_settings() {
    let mut t = T::new("xwiki-switch", "", &[("A.md", "a note\n")]);
    assert!(t.shows("Push notes of this vault to an XWiki") && t.shows("The XWiki export is off for this vault"));
    for hidden in ["Address of the XWiki", "Notes to push", "Check the connection", "Push to the XWiki", "Save the password"] {
        assert!(!t.shows(hidden), "{hidden} is shown while the switch is off");
    }
    assert!(!t.app.vdata.settings.xwiki.enabled, "off by default");
    t.click("Push notes of this vault to an XWiki");
    assert!(t.app.vdata.settings.xwiki.enabled);
    for shown in ["Address of the XWiki", "Wiki", "Home folder", "Target in the XWiki", "User name", "Save the password", "Notes to push", "All notes", "Check the connection", "Push to the XWiki", "Dry run"] {
        assert!(t.shows(shown), "{shown} is not shown with the switch on");
    }
    // the fields are the settings of the vault (XWIKI-040): typed values are written to its file
    t.app.vdata.settings.xwiki.url = "https://wiki.example.org".into();
    t.app.vdata.settings.xwiki.user = "ada".into();
    t.app.vdata.settings.xwiki.space = vec!["Notes".into()];
    t.app.vdata.save().unwrap();
    let file = std::fs::read_to_string(t.vault.join(".shale/settings.json")).unwrap();
    assert!(file.contains("\"enabled\": true") && file.contains("https://wiki.example.org") && file.contains("\"space\"") && file.contains("\"Notes\""), "{file}");
    // the site publishing of the same tab is untouched
    assert!(t.shows("Publishing is off for this vault"));
    // found by the search of the settings
    let keymap = crate::keys::Keymap::from_overrides_for(&Default::default(), false);
    assert!(crate::settings::registry::search("xwiki", &keymap, &[]).iter().any(|h| h.tab == SettingsTab::Publishing));
}

// spec: XWIKI-044, XWIKI-011, XWIKI-002, SEC-010
#[test]
fn xwiki_044_the_password_goes_into_the_keyring_only_and_an_address_with_a_password_or_a_bad_space_is_refused() {
    let base = "https://wiki-044.example.org";
    let mut t = T::new("xwiki-password", &format!("\"enabled\": true, \"url\": \"{base}\", \"user\": \"ada\""), &[("A.md", "a\n")]);
    assert!(t.shows("No password is stored for this server and user yet."), "{:?}", t.hl.text);
    // no keyring on this system: the field keeps what was typed and the person is told
    crate::secrets::pretend_no_keyring(true);
    t.app.xwiki.password = Secret::new("hunter2-xwiki");
    t.click("Save the password");
    crate::secrets::pretend_no_keyring(false);
    assert!(t.app.toasts.iter().any(|(m, _)| m.contains("could not be put into the keyring")), "{:?}", t.app.toasts);
    assert!(!t.app.xwiki.password.is_empty() && crate::secrets::xwiki_lookup(base, "ada").is_none());
    // with a keyring the password is stored, the field is emptied and the page says so
    t.click("Save the password");
    assert_eq!(crate::secrets::xwiki_lookup(base, "ada").unwrap().expose(), "hunter2-xwiki");
    assert!(t.app.xwiki.password.is_empty());
    assert!(t.shows("A password for this server and user is in the keyring."), "{:?}", t.hl.text);
    // never in the vault's files (XWIKI-011)
    t.app.vdata.save().unwrap();
    for file in [".shale/settings.json", ".shale/xwiki-state.json"] {
        let text = std::fs::read_to_string(t.vault.join(file)).unwrap_or_default();
        assert!(!text.contains("hunter2"), "{file}");
    }
    // an address with a password in it is not kept and not repeated; the buttons wait (SEC-010)
    t.app.xwiki.url_text = Some("https://me:secret-xw@wiki-044.example.org".into());
    assert!(t.shows("The address is not usable"));
    assert!(!t.hl.text.iter().any(|(s, _)| s.starts_with("The address is not usable") && s.contains("secret-xw")), "the message does not repeat the password");
    assert_eq!(t.app.vdata.settings.xwiki.url, base);
    t.click("Check the connection");
    assert!(!t.app.xwiki.running() && t.app.xwiki.checked.is_none(), "the button is off");
    // a space that XWiki cannot take in a name is said (XWIKI-002)
    t.app.xwiki.url_text = None;
    t.app.vdata.settings.xwiki.space = vec!["Team.Notes".into()];
    assert!(t.shows("The target is not usable: part 1 of the target holds a character that XWiki cannot take"), "{:?}", t.hl.text);
    t.app.vdata.settings.xwiki.space = vec!["Notes".into()];
    assert!(!t.shows("The target is not usable"));
}

// spec: XWIKI-044, XWIKI-001
#[test]
fn xwiki_044_the_page_counts_the_notes_the_rules_choose_lists_them_and_says_what_it_holds_back() {
    let mut t = T::new(
        "xwiki-count",
        "\"enabled\": true, \"rules\": {\"all_notes\": true}",
        &[("A.md", "a\n"), ("B.md", "b #wiki\n"), ("Folder/C.md", "c\n"), ("Hidden.md", "---\nxwiki: false\n---\nh\n"), ("Mail.md", "---\ntype: email\n---\nm\n")],
    );
    assert!(t.shows("3 notes are chosen by these rules."), "{:?}", t.hl.text);
    assert!(t.shows("1 note is held back") && t.shows("they do not say xwiki: true"));
    assert!(!t.shows("Folder/C.md"), "the list is closed");
    t.click("List the XWiki notes");
    for note in ["A.md", "B.md", "Folder/C.md"] {
        assert!(t.shows(note), "{note}");
    }
    assert!(!t.shows("Hidden.md"), "the note's own xwiki: false wins");
    // the list is the plan's: the same notes
    let listed: Vec<String> = t.app.xwiki_choice().chosen.iter().map(|p| crate::vault::rel_to_string(p)).collect();
    let settings = crate::publish_rules::rules::read_settings(&t.vault).unwrap();
    let vault = crate::vault::Vault::open(&t.vault).unwrap();
    let planned: Vec<String> = super::plan::build(&vault, &settings).unwrap().pages.iter().map(|p| crate::vault::rel_to_string(&p.note)).collect();
    assert_eq!(listed, planned);
    t.click("Hide the list of the XWiki notes");
    // the rules of the page: no rule, no note; a tag chooses one (and the count is singular); a ticked kind takes private notes in
    t.click("All notes (not e-mails, events, posts and contacts, unless ticked below)");
    assert!(t.shows("0 notes are chosen by these rules."));
    t.app.vdata.settings.xwiki.rules.include_tags = vec!["wiki".into()];
    assert!(t.shows("1 note is chosen by these rules."));
    t.app.vdata.settings.xwiki.rules.all_notes = true;
    t.click("e-mails");
    assert!(t.app.vdata.settings.xwiki.rules.private_types.iter().any(|k| k == "email"));
    assert!(t.shows("4 notes are chosen by these rules.") && !t.shows("held back"));
    // the lists are lines of text, written back into the vault's settings
    t.app.xwiki.lists.exclude_folders = " Folder \n\nFolder\n".into();
    t.app.vdata.settings.xwiki.rules.exclude_folders = vec![];
    assert!(t.app.xwiki.lists.apply(&mut t.app.vdata.settings.xwiki.rules));
    assert_eq!(t.app.vdata.settings.xwiki.rules.exclude_folders, vec!["Folder".to_string()]);
}

// spec: XWIKI-045, XWIKI-012
#[test]
fn xwiki_045_the_check_asks_the_server_in_the_background_and_says_its_version_or_what_is_wrong() {
    // an answer: the version
    // (the target page is asked for after the version, XWIKI-058: here it is not there yet)
    let (base, handle) = mock_http_with(2, |_, path, headers, _| {
        assert!(headers.to_ascii_lowercase().contains("authorization: basic"), "{headers}");
        if path.contains("/pages/") {
            (404, String::new(), String::new())
        } else {
            (200, "XWiki-User: xwiki:XWiki.ada\r\n".into(), xml("18.4.8"))
        }
    });
    let mut t = T::new("xwiki-check", &on(&base), &[("A.md", "a\n")]);
    // no password yet: nothing is sent and the page says where to put it
    t.click("Check the connection");
    t.wait();
    assert!(t.shows("no password for the XWiki is stored"), "{:?}", t.hl.text);
    assert!(crate::secrets::xwiki_store(&base, "ada", "pw-045"));
    t.click("Check the connection");
    assert!(t.app.busy.is_running(&XWIKI_CHECK) || t.app.xwiki.running() || t.app.xwiki.checked.is_some(), "a task of the registry");
    t.wait();
    assert!(t.shows("Checked at ") && t.shows(&format!("XWiki 18.4.8 answers at {base}")), "{:?}", t.hl.text);
    assert!(t.shows("The target vault does not exist yet"), "{:?}", t.hl.text);
    assert_eq!(handle.join().unwrap(), ["GET /rest/", "GET /rest/wikis/xwiki/spaces/vault/pages/WebHome?checkRight=edit"]);
    // a refusal is said in words
    let (refusing, _h) = mock_http_with(1, |_, _, _, _| (401, String::new(), String::new()));
    t.app.vdata.settings.xwiki.url = refusing.clone();
    t.app.xwiki.url_text = None;
    assert!(crate::secrets::xwiki_store(&refusing, "ada", "wrong"));
    t.click("Check the connection");
    t.wait();
    assert!(t.shows("did not work: the server refused the user name or password (401)"), "{:?}", t.hl.text);
    // the work itself, with no window: an address that is not set, and a server that is no XWiki
    assert_eq!(check(&Default::default(), None).unwrap_err(), "no address of the XWiki is set");
    let (html, _h) = mock_http_with(1, |_, _, _, _| (200, String::new(), "<html>hello</html>".into()));
    let xw = crate::vault_state::XwikiSettings { url: html, user: "ada".into(), ..Default::default() };
    assert!(check(&xw, Some(Secret::new("x"))).unwrap_err().contains("not as an XWiki does"));
}

// spec: XWIKI-051, XWIKI-044, XWIKI-047, XWIKI-048
#[test]
fn xwiki_051_the_login_choice_shows_the_cookie_field_stores_the_cookie_in_the_keyring_only_and_refuses_what_is_no_cookie() {
    let base = "https://wiki-048.example.org";
    let mut t = T::new("xwiki-cookie-field", &format!("\"enabled\": true, \"url\": \"{base}\""), &[("A.md", "a\n")]);
    // the default is the password: user name and password, and the choice
    for shown in ["User name and password", "Browser session cookie", "User name", "Save the password"] {
        assert!(t.shows(shown), "{shown}");
    }
    assert!(!t.shows("Save the cookie"));
    t.click("Browser session cookie");
    assert_eq!(t.app.vdata.settings.xwiki.login, crate::xwiki_export::login::LoginKind::Cookie);
    for shown in ["Save the cookie", "How to: sign in to the wiki in your browser", "No session is stored for this server yet."] {
        assert!(t.shows(shown), "{shown}: {:?}", t.hl.text);
    }
    assert!(t.shows("when a check or a push says that it has expired, sign in again in the browser and paste the new cookies"), "{:?}", t.hl.text);
    assert!(!t.shows("Save the password"), "the password button is shown for the cookie login");
    // what is no cookie is not kept, and not repeated
    t.app.xwiki.cookie = Secret::new("JSESSIONID=zz-first\nX-Evil: 1");
    t.click("Save the cookie");
    assert!(t.shows("The cookie was not kept: the cookie must be one line"), "{:?}", t.hl.text);
    assert!(!t.hl.text.iter().any(|(s, _)| s.contains("zz-first")));
    assert!(crate::secrets::xwiki_cookie_lookup(base).is_none() && !t.app.xwiki.cookie.is_empty(), "the field keeps what was typed");
    // no keyring on this system: said, nothing is kept
    crate::secrets::pretend_no_keyring(true);
    t.app.xwiki.cookie = Secret::new("JSESSIONID=sess-048");
    t.click("Save the cookie");
    crate::secrets::pretend_no_keyring(false);
    assert!(t.shows("could not be put into the keyring"), "{:?}", t.hl.text);
    assert!(crate::secrets::xwiki_cookie_lookup(base).is_none() && !t.app.xwiki.cookie.is_empty());
    // a whole Cookie: line of the developer tools is cleaned, put into the keyring, and the field is emptied
    t.app.xwiki.cookie = Secret::new("Cookie: JSESSIONID=sess-048; username=ada; Path=/");
    t.click("Save the cookie");
    assert_eq!(crate::secrets::xwiki_cookie_lookup(base).unwrap().expose(), "JSESSIONID=sess-048; username=ada");
    assert!(t.app.xwiki.cookie.is_empty() && t.app.xwiki.cookie_problem.is_none());
    assert!(crate::secrets::xwiki_lookup(base, "ada").is_none(), "not the entry of a password");
    assert!(t.shows("A session for this server is in the keyring (JSESSIONID, username)."), "{:?}", t.hl.text);
    // the settings say the kind of login and hold no cookie (XWIKI-048)
    t.app.vdata.save().unwrap();
    for file in [".shale/settings.json", ".shale/xwiki-state.json"] {
        let text = std::fs::read_to_string(t.vault.join(file)).unwrap_or_default();
        assert!(!text.contains("sess-048") && !text.contains("JSESSIONID"), "{file}");
        assert!(file != ".shale/settings.json" || text.contains("\"login\": \"cookie\""), "{text}");
    }
}

// spec: XWIKI-045, XWIKI-046, XWIKI-050, XWIKI-051
#[test]
fn xwiki_050_the_check_and_the_push_of_the_window_say_that_the_session_has_expired_and_send_no_write() {
    // a session that is alive: the check says who is signed in
    let (base, h) = mock_http_with(1, |_, _, headers, _| {
        assert!(headers.to_ascii_lowercase().contains("cookie: jsessionid=sess-045"), "{headers}");
        (200, "XWiki-User: xwiki:XWiki.ada\r\n".into(), xml("18.4.8"))
    });
    let xw = crate::vault_state::XwikiSettings { url: base.clone(), login: crate::xwiki_export::login::LoginKind::Cookie, ..Default::default() };
    assert_eq!(check(&xw, Some(Secret::new("Cookie: JSESSIONID=sess-045"))).unwrap(), format!("XWiki 18.4.8 answers at {base}, signed in as XWiki.ada"));
    h.join().unwrap();
    // no cookie stored: said, nothing is sent
    assert!(check(&xw, None).unwrap_err().contains("no session cookie for the XWiki is stored"));
    // a session that is over: the server answers as a guest; the check and the push say so in the same words
    let (base, h) = mock_http_with(2, |_, _, _, _| (200, String::new(), xml("18.4.8")));
    let mut t = T::new("xwiki-cookie-expired", &format!("\"enabled\": true, \"url\": \"{base}\", \"login\": \"cookie\", \"rules\": {{\"all_notes\": true}}"), &[("A.md", "a\n")]);
    assert!(t.app.vdata.settings.xwiki.user.is_empty(), "the cookie login needs no user name");
    assert!(crate::secrets::xwiki_cookie_store(&base, "JSESSIONID=sess-expired"));
    t.click("Check the connection");
    t.wait();
    assert!(t.shows("did not work: The XWiki session has expired: sign in again in the browser and paste the new cookie"), "{:?}", t.hl.text);
    t.click("Push to the XWiki");
    t.wait();
    assert!(t.shows("did not work: The XWiki session has expired: sign in again in the browser and paste the new cookie"), "{:?}", t.hl.text);
    assert_eq!(h.join().unwrap(), ["GET /rest/", "GET /rest/"], "no page was asked for and nothing was written");
    assert!(!t.vault.join(".shale/xwiki-state.json").exists());
}

fn page(name: &str) -> PageRef {
    PageRef(vec!["vault".into(), name.into()])
}

// spec: XWIKI-046, XWIKI-003, XWIKI-004, XWIKI-006
#[test]
fn xwiki_046_the_button_pushes_in_the_background_and_the_page_says_what_was_made_what_was_refused_and_what_stays() {
    let fake = Arc::new(Fake::default());
    let (base, _server) = fake.serve();
    let mut t = T::new("xwiki-push", &on(&base), &[("A.md", "# Alpha\n\nfirst\n"), ("Sub/B.md", "second\n")]);
    assert!(crate::secrets::xwiki_store(&base, "ada", "pw-046"));
    assert!(!t.shows("Pushed at "));
    t.click("Push to the XWiki");
    t.wait();
    assert!(t.app.toasts.iter().any(|(m, _)| m == "Pushed to the XWiki"), "{:?}", t.app.toasts);
    assert!(t.shows("Pushed at ") && t.shows("2 created, 0 changed, 0 unchanged, 0 attachment(s) sent."), "{:?}", t.hl.text);
    assert_eq!(fake.put_count(), 2);
    assert!(t.vault.join(".shale/xwiki-state.json").is_file());
    // a second push sends nothing (XWIKI-006)
    t.click("Push to the XWiki");
    t.wait();
    assert!(t.shows("0 created, 0 changed, 2 unchanged"), "{:?}", t.hl.text);
    assert_eq!(fake.put_count(), 2);
    // a colleague changes A in the XWiki and the note changes too: A is refused and listed, never overwritten (XWIKI-003); B's note is
    // deleted: its page stays and is listed (XWIKI-004)
    fake.edit(&page("A"));
    std::fs::write(t.vault.join("A.md"), "# Alpha\n\nchanged here\n").unwrap();
    std::fs::remove_file(t.vault.join("Sub/B.md")).unwrap();
    t.click("Push to the XWiki");
    t.wait();
    assert!(t.app.toasts.iter().any(|(m, _)| m.starts_with("Pushed to the XWiki, 1 page(s) not")), "{:?}", t.app.toasts);
    assert!(t.shows("1 not pushed:") && t.shows("refused vault.A.WebHome: it was changed in the XWiki"), "{:?}", t.hl.text);
    assert!(t.shows("1 stay in the XWiki, their note is gone:") && t.shows("vault.Sub.B.WebHome (was Sub/B.md)"), "{:?}", t.hl.text);
    assert_eq!(fake.put_count(), 2, "nothing was written for the refused page");
    assert_eq!(fake.deletes(), 0, "Shale never deletes a page");
}

// spec: XWIKI-046, JOB-003, JOB-006
#[test]
fn xwiki_046_cancel_stops_the_push_between_two_pages_and_leaving_the_vault_stops_it_too() {
    let fake = Arc::new(Fake::default());
    let (base, _server) = fake.serve();
    let mut t = T::new("xwiki-cancel", &on(&base), &[("A.md", "first\n"), ("B.md", "second\n"), ("C.md", "third\n")]);
    assert!(crate::secrets::xwiki_store(&base, "ada", "pw-046c"));
    // the server waits, so that the push surely runs while the test looks at it
    fake.hold.store(true, std::sync::atomic::Ordering::SeqCst);
    t.click("Push to the XWiki");
    t.until_running(&XWIKI_PUSH);
    at_server(&fake);
    assert!(t.shows("Pushing to the XWiki…"));
    // while it runs, neither button starts another task (JOB-005)
    t.click("Check the connection");
    assert!(!t.app.busy.is_running(&XWIKI_CHECK));
    t.click("Cancel");
    fake.hold.store(false, std::sync::atomic::Ordering::SeqCst);
    t.wait();
    assert!(t.shows("Cancelled at "), "{:?}", t.hl.text);
    assert!(t.app.toasts.iter().any(|(m, _)| m == "The push to the XWiki was cancelled"), "{:?}", t.app.toasts);
    assert_eq!(fake.put_count(), 1, "the page that was under way is done, the others are not started");
    // closing the vault asks a running push to stop (what the vault close does)
    let fake = Arc::new(Fake::default());
    let (base, _server) = fake.serve();
    t.app.vdata.settings.xwiki.url = base.clone();
    t.app.xwiki.url_text = None;
    assert!(crate::secrets::xwiki_store(&base, "ada", "pw-046c"));
    fake.hold.store(true, std::sync::atomic::Ordering::SeqCst);
    t.click("Push to the XWiki");
    t.until_running(&XWIKI_PUSH);
    at_server(&fake);
    t.app.xwiki.stop();
    fake.hold.store(false, std::sync::atomic::Ordering::SeqCst);
    t.wait();
    assert_eq!(fake.put_count(), 1);
    assert!(t.shows("Cancelled at "));
}

// spec: XWIKI-062, XWIKI-045, XWIKI-012
#[test]
fn xwiki_062_the_check_and_the_push_refuse_a_wrong_password_before_any_page_is_asked_for_and_the_check_names_the_user() {
    // the server answers as it does a wrong password: as a guest, 200 and a version, no XWiki-User header
    let (base, h) = mock_http_with(2, |_, _, _, _| (200, String::new(), xml("18.4.8")));
    let xw = crate::vault_state::XwikiSettings { url: base.clone(), user: "ada".into(), ..Default::default() };
    let e = check(&xw, Some(Secret::new("wrong"))).unwrap_err();
    assert!(e.contains("user name or password is wrong"), "{e}");
    let d = test_dir::TestDir::new("xwiki-basic-guest");
    let root = d.join("v");
    std::fs::create_dir_all(root.join(".shale")).unwrap();
    std::fs::write(root.join("A.md"), "a\n").unwrap();
    std::fs::write(root.join(".shale/settings.json"), format!("{{\"version\": 1, \"xwiki\": {{{}}}}}", on(&base))).unwrap();
    let e = push(&root, Some(Secret::new("wrong")), &Cancel::default(), &|_| {}).unwrap_err();
    assert!(e.contains("user name or password is wrong"), "{e}");
    assert_eq!(h.join().unwrap(), ["GET /rest/", "GET /rest/"], "no page was asked for and nothing was written");
    // a good login: the check says who is signed in
    let (base, _h) = mock_http_with(1, |_, _, _, _| (200, "XWiki-User: xwiki:XWiki.ada\r\n".into(), xml("18.4.8")));
    let xw = crate::vault_state::XwikiSettings { url: base.clone(), user: "ada".into(), ..Default::default() };
    assert_eq!(check(&xw, Some(Secret::new("right"))).unwrap(), format!("XWiki 18.4.8 answers at {base}, signed in as XWiki.ada"));
}

// spec: XWIKI-046, XWIKI-040, XWIKI-012
#[test]
fn xwiki_046_the_push_says_why_it_did_not_start_or_stopped() {
    let cancel = Cancel::default();
    let d = test_dir::TestDir::new("xwiki-push-errors");
    let root = d.join("v");
    std::fs::create_dir_all(root.join(".shale")).unwrap();
    std::fs::write(root.join("A.md"), "a\n").unwrap();
    // the export is off for the vault
    assert!(push(&root, None, &cancel, &|_| {}).unwrap_err().contains("is off"));
    // no address, then a settings file that cannot be read
    std::fs::write(root.join(".shale/settings.json"), "{\"version\": 1, \"xwiki\": {\"enabled\": true, \"rules\": {\"all_notes\": true}}}").unwrap();
    assert_eq!(push(&root, None, &cancel, &|_| {}).unwrap_err(), "no address of the XWiki is set");
    std::fs::write(root.join(".shale/settings.json"), "{ not json").unwrap();
    assert!(push(&root, None, &cancel, &|_| {}).unwrap_err().contains("cannot be read"));
    // a server that refuses the login stops the run, in the words of XWIKI-012
    let (base, _h) = mock_http_with(2, |_, path, _, _| if path == "/rest/" { (200, "XWiki-User: xwiki:XWiki.ada\r\n".into(), xml("18.4.8")) } else { (401, String::new(), String::new()) });
    std::fs::write(root.join(".shale/settings.json"), format!("{{\"version\": 1, \"xwiki\": {{{}}}}}", on(&base))).unwrap();
    let e = push(&root, Some(Secret::new("wrong")), &cancel, &|_| {}).unwrap_err();
    assert!(e.contains("user name or password"), "{e}");
}

// spec: XWIKI-053, XWIKI-054, XWIKI-055, XWIKI-056, XWIKI-057
#[test]
fn xwiki_057_the_page_shows_an_example_line_a_pasted_address_fills_the_fields_and_a_refused_part_is_said_without_repeating_it() {
    let mut t = T::new(
        "xwiki-where",
        "\"enabled\": true, \"url\": \"https://old.example.org\", \"home\": \"Work/Wiki\", \"space\": \"Main / Team X\", \"rules\": {\"all_notes\": true}",
        &[("Work/Wiki/Infra/Note.md", "n\n"), ("Other/Out.md", "o\n")],
    );
    for shown in ["Home folder", "Choose…", "Target in the XWiki"] {
        assert!(t.shows(shown), "{shown}: {:?}", t.hl.text);
    }
    // the example is made from the first chosen note of the home folder (XWIKI-057)
    assert!(t.shows("Example: Main / Team X / Infra / Note"), "{:?}", t.hl.text);
    // the line follows what is typed
    t.type_into("Main / Team X", "Main / Departments / Team X");
    assert_eq!(t.app.vdata.settings.xwiki.space, ["Main", "Departments", "Team X"]);
    assert!(t.shows("Example: Main / Departments / Team X / Infra / Note"), "{:?}", t.hl.text);
    // a pasted page address fills the address, the wiki and the target (XWIKI-055)
    t.type_into("Main / Departments / Team X", "https://wiki.example.org/xwiki/bin/view/Main/Departments/Infrastructure/Team%20X/");
    let xw = t.app.vdata.settings.xwiki.clone();
    assert_eq!((xw.url.as_str(), xw.wiki.as_str()), ("https://wiki.example.org/xwiki", "xwiki"));
    assert_eq!(xw.space, ["Main", "Departments", "Infrastructure", "Team X"]);
    assert_eq!(t.app.xwiki.url_text.as_deref(), Some("https://wiki.example.org/xwiki"), "the address field shows it");
    assert!(t.shows("Example: Main / Departments / Infrastructure / Team X / Infra / Note"), "{:?}", t.hl.text);
    // a part that is no page name is refused with its place, not its text, and nothing changes (XWIKI-056)
    t.type_into("Main / Departments / Infrastructure / Team X", "Main / Sec.ret / Team");
    assert!(t.shows("Not kept: part 2 of the target holds a character that XWiki cannot take"), "{:?}", t.hl.text);
    assert!(!t.hl.text.iter().any(|(s, _)| s.starts_with("Not kept") && s.contains("Sec.ret")), "the message does not repeat the part");
    assert_eq!(t.app.vdata.settings.xwiki.space, ["Main", "Departments", "Infrastructure", "Team X"]);
    // an address that is no page address of an XWiki, and one with a password in it: said, not repeated, nothing changes
    t.type_into("Main / Sec.ret / Team", "https://me:secret-xw@wiki.example.org/xwiki/bin/view/Main/");
    assert!(t.shows("Not kept: the address holds a user name or a password"), "{:?}", t.hl.text);
    assert!(!t.hl.text.iter().any(|(s, _)| s.starts_with("Not kept") && s.contains("secret-xw")));
    assert_eq!(t.app.vdata.settings.xwiki.url, "https://wiki.example.org/xwiki");
    // without a note in the home folder a made-up one stands in
    t.app.vdata.settings.xwiki.home = "Nothing".into();
    assert!(t.shows("Example: Main / Departments / Infrastructure / Team X / Infra / My note"), "{:?}", t.hl.text);
    assert!(t.shows("This folder is not in the vault yet"), "{:?}", t.hl.text);
    // a home folder that is no folder below the vault is said
    t.app.vdata.settings.xwiki.home = "../Elsewhere".into();
    assert!(t.shows("the XWiki home folder is no folder below the vault"), "{:?}", t.hl.text);
}

// spec: XWIKI-059, XWIKI-053, XWIKI-046
#[test]
fn xwiki_059_the_dry_run_button_lists_what_a_push_would_do_sends_nothing_and_leaves_no_state() {
    let fake = Arc::new(Fake::default());
    let (base, _server) = fake.serve();
    let mut t = T::new("xwiki-dryrun", &format!("{}, \"home\": \"Wiki\"", on(&base)), &[("Wiki/A.md", "# Alpha\n\nfirst\n"), ("Wiki/Sub/B.md", "second\n"), ("Outside.md", "not in the home folder\n")]);
    assert!(crate::secrets::xwiki_store(&base, "ada", "pw-059"));
    t.click("Dry run");
    t.wait();
    assert!(t.app.toasts.iter().any(|(m, _)| m.starts_with("Dry run done")), "{:?}", t.app.toasts);
    assert!(t.shows("Dry run at ") && t.shows("2 would be created, 0 would be changed, 0 unchanged, 0 attachment(s) would be sent."), "{:?}", t.hl.text);
    assert!(t.shows("2 would be created:") && t.shows("vault.A.WebHome") && t.shows("vault.Sub.B.WebHome"), "{:?}", t.hl.text);
    assert!(t.shows("1 not pushed, outside the home folder:") && t.shows("Outside.md"), "{:?}", t.hl.text);
    assert!(!t.shows("Pushed at "));
    assert_eq!(fake.put_count(), 0, "a dry run writes nothing");
    assert!(!t.vault.join(".shale/xwiki-state.json").exists(), "and keeps no state");
    // the push makes the two pages, and the dry run after it has nothing left to do
    t.click("Push to the XWiki");
    t.wait();
    assert_eq!(fake.put_count(), 2);
    t.click("Dry run");
    t.wait();
    assert!(t.shows("0 would be created, 0 would be changed, 2 unchanged"), "{:?}", t.hl.text);
    assert_eq!(fake.put_count(), 2);
    // while it runs, no other task starts (JOB-005)
    fake.hold.store(true, std::sync::atomic::Ordering::SeqCst);
    t.click("Dry run");
    t.until_running(&XWIKI_DRYRUN);
    t.click("Push to the XWiki");
    assert!(!t.app.busy.is_running(&XWIKI_PUSH));
    t.click("Cancel");
    fake.hold.store(false, std::sync::atomic::Ordering::SeqCst);
    t.wait();
}

// spec: XWIKI-058, XWIKI-045
#[test]
fn xwiki_058_the_check_says_whether_the_target_page_exists_and_whether_the_person_may_edit_it() {
    let right = |value: &str| format!("<page xmlns=\"http://www.xwiki.org\"><title>Team X</title><version>1.1</version><rights><right name=\"edit\" value=\"{value}\"/></rights></page>");
    let xw = crate::vault_state::XwikiSettings { url: String::new(), user: "ada".into(), ..Default::default() };
    let target = vec!["Main".to_string(), "Team X".to_string()];
    let said = |answer: Option<String>| {
        let (base, h) = mock_http_with(
            2,
            move |_, path, _, _| if path.contains("/pages/") { answer.clone().map_or((404, String::new(), String::new()), |a| (200, String::new(), a)) } else { (200, "XWiki-User: xwiki:XWiki.ada\r\n".into(), xml("18.4.8")) },
        );
        let xw = crate::vault_state::XwikiSettings { url: base.clone(), ..xw.clone() };
        let r = super::job::check_target(&xw, &target, Some(Secret::new("x")));
        (base, r, h.join().unwrap())
    };
    let (base, r, seen) = said(Some(right("true")));
    assert_eq!(r.unwrap(), format!("XWiki 18.4.8 answers at {base}, signed in as XWiki.ada. The target Main / Team X exists and you may edit it"));
    assert_eq!(seen, ["GET /rest/", "GET /rest/wikis/xwiki/spaces/Main/spaces/Team%20X/pages/WebHome?checkRight=edit"]);
    let (_, r, _) = said(Some(right("false")));
    assert!(r.unwrap().ends_with("exists, but you may not edit it: a push there would be refused"));
    let (_, r, _) = said(Some("<page xmlns=\"http://www.xwiki.org\"><version>1.1</version></page>".into()));
    assert!(r.unwrap().ends_with("exists; the server does not tell whether you may edit it"));
    // a target that is not there yet is no error: its pages are made on the way
    let (_, r, _) = said(None);
    assert!(r.unwrap().ends_with("does not exist yet: its pages are made on the way"));
}

impl T {
    /// Leave Settings and show the note `rel` in the window.
    fn show_note(&mut self, rel: &str) {
        self.app.modal = None;
        self.app.open(std::path::Path::new(rel), false);
        self.hl.frames(&mut self.app, 3);
    }
}

/// The settings of a vault with the login by the browser session, pushing everything to `base`.
fn cookie_on(base: &str) -> String {
    format!("\"enabled\": true, \"url\": \"{base}\", \"login\": \"cookie\", \"rules\": {{\"all_notes\": true}}")
}

// spec: XWIKI-103
#[test]
fn xwiki_103_the_strip_is_shown_only_for_a_chosen_note_and_not_when_the_export_is_off() {
    let mut t = T::new("xwiki-strip", &on("https://wiki-103.example.org"), &[("A.md", "a\n"), ("Hidden.md", "---\nxwiki: false\n---\nh\n")]);
    t.show_note("A.md");
    for shown in ["XWiki", "Publish this note", "Check the connection", "Open in XWiki"] {
        assert!(t.shows(shown), "{shown}: {:?}", t.hl.text);
    }
    assert!(!t.shows("Update cookie"), "the password login has no cookie to update");
    // never sent: the state letter N of the file list
    poll_until("the marks were not worked out", || {
        t.hl.frames(&mut t.app, 1);
        t.app.tree.marks.notes.contains_key(std::path::Path::new("A.md"))
    });
    assert!(t.shows("N"), "{:?}", t.hl.text);
    // a note the rules do not choose shows nothing
    t.show_note("Hidden.md");
    assert!(!t.shows("Publish this note") && !t.shows("Open in XWiki"), "{:?}", t.hl.text);
    // the export switched off: nothing for a note either
    t.app.vdata.settings.xwiki.enabled = false;
    t.show_note("A.md");
    assert!(!t.shows("Publish this note") && !t.shows("Check the connection"), "{:?}", t.hl.text);
}

// spec: XWIKI-104, XWIKI-006
#[test]
fn xwiki_104_publish_this_note_pushes_only_that_note() {
    let fake = Arc::new(Fake::default());
    let (base, _server) = fake.serve();
    let mut t = T::new("xwiki-publish-note", &on(&base), &[("A.md", "# Alpha\n\nfirst\n"), ("B.md", "second\n")]);
    assert!(crate::secrets::xwiki_store(&base, "ada", "pw-104"));
    t.show_note("A.md");
    t.click("Publish this note");
    t.wait();
    assert!(t.app.toasts.iter().any(|(m, _)| m == "Pushed this note to the XWiki"), "{:?}", t.app.toasts);
    assert_eq!(fake.put_count(), 1, "one page only");
    assert!(fake.log().iter().filter(|l| l.starts_with("PUT ")).all(|l| l.contains("/spaces/A/")), "{:?}", fake.log());
    let state = std::fs::read_to_string(t.vault.join(".shale/xwiki-state.json")).unwrap();
    assert!(state.contains("vault.A.WebHome") && !state.contains("vault.B.WebHome"), "{state}");
    // the other page is no orphan
    let Some((_, Ok(s))) = &t.app.xwiki.last else { panic!("{:?}", t.app.xwiki.last) };
    assert!(s.orphans.is_empty() && s.created.len() == 1, "{s:?}");
    // the second note is pushed the same way; the status of the first stays
    t.show_note("B.md");
    t.click("Publish this note");
    t.wait();
    assert_eq!(fake.put_count(), 2);
    let status = std::fs::read_to_string(t.vault.join(".shale/xwiki-status.json")).unwrap();
    assert!(status.contains("A.md") && status.contains("B.md"), "the status of the first note stayed: {status}");
    // a note the rules do not choose is refused by the same plan, before any request
    std::fs::write(t.vault.join("C.md"), "---\nxwiki: false\n---\nc\n").unwrap();
    let r = super::job::push_only(&t.vault, Some(std::path::Path::new("C.md")), Some(Secret::new("pw-104")), false, &Cancel::default(), &|_| {});
    assert!(r.unwrap_err().contains("C.md is not pushed"));
    assert_eq!(fake.put_count(), 2);
}

// spec: XWIKI-105, XWIKI-045
#[test]
fn xwiki_105_the_strip_checks_the_connection_and_says_who_is_signed_in() {
    let (base, handle) = mock_http_with(2, |_, path, _, _| if path.contains("/pages/") { (404, String::new(), String::new()) } else { (200, "XWiki-User: xwiki:XWiki.ada\r\n".into(), xml("18.4.8")) });
    let mut t = T::new("xwiki-strip-check", &on(&base), &[("A.md", "a\n")]);
    assert!(crate::secrets::xwiki_store(&base, "ada", "pw-105"));
    t.show_note("A.md");
    t.click("Check the connection");
    t.wait();
    assert!(t.app.xwiki.checked.as_ref().is_some_and(|(_, r)| r.as_ref().is_ok_and(|a| a.contains("signed in as XWiki.ada"))), "{:?}", t.app.xwiki.checked);
    assert_eq!(handle.join().unwrap().len(), 2);
}

// spec: XWIKI-106
#[test]
fn xwiki_106_the_actions_are_keys_without_a_default() {
    use crate::keys::{Action, Keymap};
    for a in [Action::NoteXwikiPublish, Action::NoteXwikiCheck, Action::NoteXwikiOpen, Action::NoteXwikiCookie] {
        assert!(Keymap::for_os(false).bindings(a).is_empty() && Keymap::for_os(true).bindings(a).is_empty(), "{a:?}");
    }
    for id in ["note.xwiki_publish", "note.xwiki_check", "note.xwiki_open", "note.xwiki_cookie"] {
        assert!(crate::keys::DEFS.iter().any(|d| d.id == id), "{id}");
    }
}

// spec: XWIKI-107, XWIKI-108, XWIKI-048
#[test]
fn xwiki_107_the_update_cookie_dialog_stores_to_the_keyring_and_checks_at_once() {
    let (base, handle) = mock_http_with(2, |_, path, headers, _| {
        assert!(headers.to_ascii_lowercase().contains("cookie: jsessionid=sess-107"), "{headers}");
        if path.contains("/pages/") {
            (404, String::new(), String::new())
        } else {
            (200, "XWiki-User: xwiki:XWiki.ada\r\n".into(), xml("18.4.8"))
        }
    });
    let mut t = T::new("xwiki-update-cookie", &cookie_on(&base), &[("A.md", "a\n")]);
    t.show_note("A.md");
    assert!(t.shows("Update cookie"));
    t.click("Update cookie");
    assert!(t.shows("Paste the JSESSIONID from your browser") && t.shows("ends when the XWiki ends it"), "{:?}", t.hl.text);
    // a bare value is JSESSIONID, kept in the keyring only
    assert!(crate::secrets::xwiki_cookie_lookup(&base).is_none());
    t.app.xwiki.cookie_dialog.as_mut().unwrap().set_pasted("sess-107");
    t.click("Save and check");
    t.wait();
    assert_eq!(crate::secrets::xwiki_cookie_lookup(&base).unwrap().expose(), "JSESSIONID=sess-107");
    assert!(t.shows("signed in as XWiki.ada"), "{:?}", t.hl.text);
    assert!(t.app.xwiki.cookie_dialog.as_ref().unwrap().is_empty(), "the field is emptied");
    t.app.vdata.save().unwrap();
    let settings = std::fs::read_to_string(t.vault.join(".shale/settings.json")).unwrap();
    assert!(!settings.contains("sess-107"), "never in a file");
    assert_eq!(handle.join().unwrap().len(), 2);
    // a paste that is no cookie is refused and not repeated
    t.app.xwiki.cookie_dialog.as_mut().unwrap().set_pasted("a\"b");
    t.click("Save and check");
    assert!(t.shows("The cookie was not kept"), "{:?}", t.hl.text);
    assert!(!t.hl.text.iter().any(|(s, _)| s.contains("a\"b")));
    assert_eq!(crate::secrets::xwiki_cookie_lookup(&base).unwrap().expose(), "JSESSIONID=sess-107");
}

// spec: XWIKI-109, XWIKI-050
#[test]
fn xwiki_109_an_expired_session_message_offers_update_cookie() {
    let (base, _h) = mock_http_with(1, |_, _, _, _| (200, String::new(), xml("18.4.8")));
    let mut t = T::new("xwiki-expired-offer", &cookie_on(&base), &[("A.md", "a\n")]);
    assert!(crate::secrets::xwiki_cookie_store(&base, "JSESSIONID=sess-109"));
    t.show_note("A.md");
    t.click("Check the connection");
    t.wait();
    assert!(t.shows("The XWiki session has expired"), "{:?}", t.hl.text);
    assert!(t.app.xwiki.cookie_dialog.is_none());
    t.click("Update cookie");
    assert!(t.app.xwiki.cookie_dialog.is_some());
    // Settings has the button next to the words and next to the cookie field
    t.app.xwiki.cookie_dialog = None;
    t.app.open_settings(SettingsTab::Publishing);
    t.hl.frames(&mut t.app, 3);
    assert!(t.shows("Update cookie") && t.shows("The XWiki session has expired"), "{:?}", t.hl.text);
}
