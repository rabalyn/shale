//! Settings → Add-ons (EXT-087, EXT-088, EXT-002, EXT-039), driven through the whole window with real clicks: the list with
//! the switch, Start and Stop, the banner of a crash loop with Retry, the note of an add-on the vault needs with its Enable
//! button, and the words on the page. A helper is an in-process source (`extension::app::testkit`); nothing is installed.

use crate::app::{Options, SettingsTab, ShaleApp};
use crate::extension::app::testkit::{fixture, plain, quick, Fixture};
use crate::extension::host::Status;
use crate::extension::package::installer::Kind;
use crate::ui_test_support::{poll_until, Headless};
use crate::vault_state::{SavedTab, VaultData};
use eframe::egui::PointerButton;
use std::sync::atomic::Ordering::SeqCst;

struct W {
    app: ShaleApp,
    hl: Headless,
    _dir: test_dir::TestDir,
}

/// What a test keeps of its fixture besides the add-on state that went into the window.
struct Keep {
    broken: std::sync::Arc<std::sync::atomic::AtomicBool>,
    _dir: test_dir::TestDir,
}

impl W {
    /// A window on a vault, with the add-on state of `f` (shipped `zammad`, downloaded `paper`) and Settings on the Add-ons tab.
    fn new(tag: &str, f: Fixture) -> (W, Keep) {
        let dir = test_dir::TestDir::new(&format!("addons-ui-{tag}"));
        std::fs::write(dir.join("A.md"), "# A\n").unwrap();
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        let Fixture { app: addons, made: _, broken, dir: fixture_dir, .. } = f;
        app.addons_app = addons;
        let mut hl = Headless::new_held();
        hl.set_size(eframe::egui::Vec2::new(1500.0, 1600.0));
        hl.frames(&mut app, 4);
        (W { app, hl, _dir: dir }, Keep { broken, _dir: fixture_dir })
    }

    fn open(&mut self) {
        self.app.open_settings(SettingsTab::Addons);
        self.hl.frames(&mut self.app, 4);
    }

    fn shows(&mut self, text: &str) -> bool {
        self.hl.frames(&mut self.app, 3);
        self.hl.text.iter().any(|(t, _)| t.contains(text))
    }

    fn click(&mut self, label: &str) {
        let r = self.hl.find_label(&mut self.app, label);
        self.hl.click(&mut self.app, r.left_center() + eframe::egui::vec2(8.0, 0.0), PointerButton::Primary);
        self.hl.frames(&mut self.app, 3);
    }

    fn wait_status(&mut self, id: &str, want: impl Fn(&Option<Status>) -> bool) {
        poll_until("the status of the add-on", || {
            self.hl.frames(&mut self.app, 1);
            want(&self.app.addons_app.status(id))
        });
    }
}

// spec: EXT-087
#[test]
fn ext_087_the_tab_lists_the_add_ons_and_the_switch_writes_the_setting() {
    let (mut w, _keep) = W::new("list", plain("ui-list"));
    w.open();
    for text in ["zammad 0.9.0", "paper 1.2.0", "From: ships with Shale", "From: downloaded", "It may: not known until it runs", "It may: may reach the network, sign in through the browser (OAuth)", "In this vault: not asked yet"] {
        assert!(w.shows(text), "{text:?} is on the page: {:?}", w.hl.text);
    }
    assert!(w.shows("Add-ons ship with Shale for now"), "the page says how add-ons come");
    assert!(w.app.cfg.enabled_addons.is_empty(), "off until the person turns one on");
    assert!(w.shows("off") && !w.hl.text.iter().any(|(t, _)| t == "Start"), "an add-on that is off has no Start");
    w.click("zammad 0.9.0");
    assert_eq!(w.app.cfg.enabled_addons, vec!["zammad".to_string()], "the switch writes the setting");
    assert!(w.shows("on, starts when something needs it") && w.shows("Start"));
    assert!(crate::config::text::to_toml(&w.app.cfg).contains("enabled_addons = [\"zammad\"]"), "and the settings file has it");
    w.click("zammad 0.9.0");
    assert!(w.app.cfg.enabled_addons.is_empty());
    assert!(w.app.addons_app.status("zammad").is_none() && w.app.addons_app.missing_views.is_empty(), "nothing was started by clicking");
}

// spec: EXT-002, EXT-088
#[test]
fn ext_002_start_starts_the_add_on_answers_a_ping_and_the_vault_records_that_it_uses_it() {
    let (mut w, _keep) = W::new("start", plain("ui-start"));
    w.app.cfg.enabled_addons = vec!["zammad".to_string()];
    w.open();
    assert!(w.app.vdata.settings.requires.is_empty());
    w.click("Start");
    w.wait_status("zammad", |s| *s == Some(Status::Running));
    poll_until("the answer of the ping on the page", || w.shows("Last start: started and answered"));
    assert_eq!(w.app.vdata.settings.requires, vec!["zammad".to_string()], "the vault records the add-on it uses for the first time (EXT-088)");
    assert!(w.shows("running") && w.shows("Stop"));
    w.click("Stop");
    assert_eq!(w.app.addons_app.status("zammad"), None);
    assert!(w.shows("Start"), "it can be started again");
}

// spec: EXT-002
#[test]
fn ext_002_a_start_that_is_refused_says_why_in_a_toast() {
    let (mut w, _keep) = W::new("refused", plain("ui-refused"));
    // switched on in the page, then off in the file before the click: the add-on state refuses
    w.app.cfg.enabled_addons = vec!["zammad".to_string()];
    w.open();
    let ctx = eframe::egui::Context::default();
    w.app.cfg.enabled_addons.clear();
    assert!(!w.app.addons_apply(&ctx, super::addons::Action::Start("zammad".into())));
    assert!(w.app.toasts.iter().any(|(t, _)| t.starts_with("Zammad is switched off")), "{:?}", w.app.toasts);
    assert!(w.app.vdata.settings.requires.is_empty() && w.app.addons_app.status("zammad").is_none());
}

// spec: EXT-002, EXT-087
#[test]
fn ext_002_the_banner_of_a_crash_loop_is_drawn_with_a_retry_that_starts_the_add_on_again() {
    let f = plain("ui-crash");
    f.broken.store(true, SeqCst);
    let (mut w, keep) = W::new("crash", f);
    w.app.cfg.enabled_addons = vec!["zammad".to_string()];
    w.open();
    w.click("Start");
    w.wait_status("zammad", |s| *s == Some(Status::CrashLoop));
    poll_until("the banner", || w.shows("zammad keeps stopping and was switched off"));
    assert!(w.shows("Retry") && w.shows("switched off after it kept stopping"));
    let toasts = w.app.toasts.iter().filter(|(t, _)| t.starts_with("Zammad keeps stopping")).count();
    assert_eq!(toasts, 1, "one toast for the crash loop: {:?}", w.app.toasts);
    w.hl.frames(&mut w.app, 5);
    assert_eq!(w.app.toasts.iter().filter(|(t, _)| t.starts_with("Zammad keeps stopping")).count(), 1, "not one at every frame");
    keep.broken.store(false, SeqCst);
    w.click("Retry");
    w.wait_status("zammad", |s| *s == Some(Status::Running));
    // (the toast "Zammad keeps stopping" stays on the held clock: only the banner goes)
    poll_until("the banner to go", || !w.shows("zammad keeps stopping and was switched off"));
}

// spec: EXT-088, EXT-029
#[test]
fn ext_088_the_note_of_a_needed_add_on_has_an_enable_button_and_a_missing_one_says_why_it_has_none() {
    let (mut w, _keep) = W::new("needs", plain("ui-needs"));
    w.app.vdata.settings.requires = vec!["ghost".to_string(), "zammad".to_string()];
    w.open();
    assert!(w.shows("This vault needs the add-on Zammad, which is switched off."), "{:?}", w.hl.text);
    assert!(w.shows("This vault needs the add-on Ghost, which is not installed."), "{:?}", w.hl.text);
    assert!(w.hl.try_label(&mut w.app, "Enable").is_some(), "a button for the add-on that is here");
    assert!(w.app.cfg.enabled_addons.is_empty(), "nothing is switched on by showing the note");
    w.click("Enable");
    assert_eq!(w.app.cfg.enabled_addons, vec!["zammad".to_string()], "the click switches it on");
    assert!(!w.shows("which is switched off"), "the note of Zammad is gone");
    assert!(w.shows("Ghost, which is not installed") && w.hl.try_label(&mut w.app, "Enable").is_none(), "Ghost has no button: there is no way to get it here");
    assert!(w.app.addons_app.installed().iter().all(|s| s.id != "ghost"), "nothing was installed");
}

// spec: EXT-088, EXT-029
#[test]
fn ext_088_opening_a_vault_that_needs_an_add_on_says_so_and_a_saved_tab_of_a_missing_add_on_is_noted() {
    let (mut w, _keep) = W::new("open", plain("ui-open"));
    let other = test_dir::TestDir::new("addons-ui-open-vault");
    let (mut d, _) = VaultData::load(&other);
    d.settings.requires = vec!["zammad".to_string()];
    d.save().unwrap();
    assert!(w.app.toasts.iter().all(|(t, _)| !t.contains("needs the add-on")));
    w.app.open_vault(&other);
    let notes: Vec<&String> = w.app.toasts.iter().map(|(t, _)| t).filter(|t| t.contains("needs the add-on")).collect();
    assert_eq!(notes.len(), 1, "{:?}", w.app.toasts);
    assert!(notes[0].starts_with("This vault needs the add-on Zammad, which is switched off.") && notes[0].contains("Settings → Add-ons"), "{notes:?}");
    // a saved tab of the view of an add-on that is not here is not brought back, and the add-on is noted
    let tab = SavedTab { view: Some("ghost/inbox".to_string()), ..SavedTab::default() };
    assert!(!w.app.restore_view_tab("ghost/inbox", &tab, true), "the caller keeps the saved tab as it is (EXT-046)");
    assert!(w.app.addons_app.missing_views.contains("ghost"));
    w.open();
    assert!(w.shows("This vault needs the add-on Ghost, which is not installed."), "{:?}", w.hl.text);
    // a vault that needs nothing says nothing, and the note of another vault does not stay
    let quiet = test_dir::TestDir::new("addons-ui-quiet-vault");
    // (a vault with a note: an empty one says "Empty vault opened", which is not what this is about)
    std::fs::write(quiet.join("Q.md"), "# Q\n").unwrap();
    let toasts = w.app.toasts.len();
    w.app.open_vault(&quiet);
    assert_eq!(w.app.toasts.len(), toasts, "nothing new to say");
    assert!(w.app.addons_app.missing_views.is_empty());
}

// spec: EXT-039
#[test]
fn ext_039_the_page_and_its_tab_say_add_on_and_the_search_finds_it() {
    let (mut w, _keep) = W::new("words", fixture("ui-words", Kind::InApp, quick(), true));
    w.app.cfg.enabled_addons = vec!["zammad".to_string()];
    w.app.vdata.settings.requires = vec!["ghost".to_string()];
    w.open();
    w.click("Start");
    w.wait_status("zammad", |s| matches!(s, Some(Status::Refused(_))));
    poll_until("the refusal", || w.shows("zammad was not started"));
    let all: Vec<String> = w.hl.text.iter().map(|(t, _)| t.clone()).collect();
    assert!(all.iter().any(|t| t == "Add-ons"), "the tab: {all:?}");
    for t in &all {
        assert!(!t.to_lowercase().contains("extension"), "{t:?} says extension, the person's word is add-on (EXT-039)");
    }
    // the settings search finds the page by what is typed
    let keymap = crate::keys::Keymap::from_overrides_for(&w.app.cfg.keybindings, false);
    for query in ["add-ons", "addons", "zammad", "enable", "requires", "revoke"] {
        let hits = super::registry::search(query, &keymap, &[]);
        assert!(hits.iter().any(|h| h.tab == SettingsTab::Addons), "{query:?} finds the Add-ons tab: {:?}", hits.iter().map(|h| (&h.id, h.tab)).collect::<Vec<_>>());
    }
}
