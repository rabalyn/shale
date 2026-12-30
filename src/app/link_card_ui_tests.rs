//! The card of a link in the whole window (#1584, EXT-437 to EXT-440), with a fixture add-on of the add-on test kit whose fake helper answers
//! `link/card`. What is counted is what the helper was asked.

use super::super::Options;
use super::*;
use crate::extension::app::testkit::{wait_for, with_manifest, Script};
use crate::ui_test_support::Headless;
use eframe::egui::{text::CCursor, text::CCursorRange, Event, Key, Modifiers, Pos2};
use serde_json::{json, Value};
use std::path::Path;

/// An address of the fixture's server that has a card.
fn address(n: usize) -> String {
    format!("https://box.example.org/dcim/devices/{n}/")
}

struct W {
    app: ShaleApp,
    hl: Headless,
    script: Arc<Script>,
    _dirs: [test_dir::TestDir; 2],
}

/// What the fixture is: whether its manifest has `[link_source]`, its helper lists `link-source`, and it is switched on.
#[derive(Clone, Copy)]
struct Made {
    source: bool,
    offers: bool,
    on: bool,
}

const ALL: Made = Made { source: true, offers: true, on: true };

impl W {
    /// A window on a note with the links 1 to 10, one a line, in vim's normal mode. `addon` is different in every test: the links of the
    /// add-ons are kept for the whole run.
    fn new(addon: &str, made: Made) -> W {
        let tail = if made.source { "\n[link_source]\nname = \"Fixture\"\nicon = \"server\"\ncard_paths = [\"/dcim/devices/{id}/\"]\n" } else { "" };
        // (a letter after `[[` of its own, as the registry of link sources is one for the whole run)
        let letter: String = addon.chars().filter(|c| *c != '-').rev().take(8).collect();
        let head = if made.source { format!("link_assist = \"{letter}\"") } else { String::new() };
        let f = with_manifest(addon, addon, &head, tail);
        if made.offers {
            f.script.features.lock().unwrap().push(shale_source_protocol::feature::LINK_SOURCE.to_string());
        }
        let vault = test_dir::TestDir::new(&format!("link-card-{addon}"));
        let note: String = std::iter::once("plain words\n\n".to_string()).chain((1..=10).map(|n| format!("{}\n\n", address(n)))).collect();
        std::fs::write(vault.join("A.md"), note).unwrap();
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(vault.to_path_buf()), view: None, keys: None }, false);
        app.addons_app = f.app;
        app.cfg.vim_mode = true;
        app.cfg.enabled_addons = if made.on { vec![addon.to_string()] } else { Vec::new() };
        let account = json!({"accounts": [{"id": "a1", "name": "Work", "url": "https://box.example.org", "sync_on_start": false}]});
        app.cfg.addons.insert(addon.to_string(), account);
        app.open(Path::new("A.md"), false);
        app.focus_editor();
        let mut w = W { app, hl: Headless::new_held(), script: f.script, _dirs: [vault, f.dir] };
        w.settle();
        w
    }

    fn settle(&mut self) {
        self.hl.frames(&mut self.app, 4);
    }

    fn asked(&self) -> Vec<String> {
        self.script.seen(shale_source_protocol::LINK_CARD).iter().filter_map(|p| p.get("url").and_then(Value::as_str).map(str::to_string)).collect()
    }

    fn painted(&self, what: &str) -> bool {
        self.hl.text.iter().any(|(t, _)| t.contains(what))
    }

    /// Frames until `what` is on screen.
    fn until(&mut self, what: &str) {
        wait_for(what, || {
            self.hl.frames(&mut self.app, 1);
            self.painted(what)
        });
    }

    /// Put the text box's cursor on the link `n`, as a click would.
    fn cursor_on(&mut self, n: usize) {
        let text = &self.app.notes[Path::new("A.md")].text;
        let at = text[..text.find(&address(n)).expect("the link is in the note")].chars().count() + 1;
        let id = self.app.tabbar.tabs[self.app.tabbar.active].editor.id;
        let mut state = egui::text_edit::TextEditState::load(self.hl.ctx(), id).unwrap_or_default();
        state.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(at))));
        state.store(self.hl.ctx(), id);
        self.settle();
    }

    fn key(&mut self, key: Key, modifiers: Modifiers, text: &str) {
        let event = |pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers };
        let mut down = vec![event(true)];
        if !text.is_empty() {
            down.push(Event::Text(text.to_string()));
        }
        self.hl.frame(&mut self.app, down);
        self.hl.frame(&mut self.app, vec![event(false)]);
        self.settle();
    }

    fn shift_k(&mut self) {
        self.key(Key::K, Modifiers::SHIFT, "K");
    }

    fn row_of(&mut self, n: usize) -> Pos2 {
        self.cursor_on(n);
        self.app.tabbar.tabs[self.app.tabbar.active].editor.vim_cursor_rect.expect("the cursor row is known").center()
    }

    fn pointer(&mut self, at: Pos2) {
        self.hl.frame(&mut self.app, vec![Event::PointerMoved(at)]);
    }

    fn is_card(&self) -> bool {
        self.app.link_preview.open.as_ref().is_some_and(|o| matches!(o.content, Content::Card(_)))
    }
}

// spec: EXT-438
#[test]
fn ext_438_moving_over_ten_links_asks_only_for_the_one_that_is_rested_on() {
    let mut w = W::new("card-hover", ALL);
    let rows: Vec<Pos2> = (1..=10).map(|n| w.row_of(n)).collect();
    for at in &rows {
        w.pointer(*at);
    }
    assert!(w.asked().is_empty(), "passing over asks nothing");
    w.until("Card of");
    assert!(w.is_card());
    w.hl.frames(&mut w.app, 40);
    assert_eq!(w.asked(), vec![address(10)]);
}

// spec: EXT-438, EXT-440
#[test]
fn ext_438_shift_k_shows_the_card_and_a_fresh_one_is_not_asked_again() {
    let mut w = W::new("card-keys", ALL);
    w.cursor_on(1);
    w.shift_k();
    w.until("Card of");
    w.key(Key::Escape, Modifiers::NONE, "");
    assert!(w.app.link_preview.open.is_none());
    w.shift_k();
    assert!(w.is_card() && w.painted("Card of"), "shown from memory");
    assert_eq!(w.asked(), vec![address(1)]);
}

// spec: EXT-438
#[test]
fn ext_438_the_command_opens_the_card_without_vim_keys() {
    let mut w = W::new("card-command", ALL);
    w.app.cfg.vim_mode = false;
    w.settle();
    w.cursor_on(2);
    let ctx = w.hl.ctx().clone();
    w.app.link_preview_key(&ctx);
    w.until("Card of");
    w.settle();
    assert!(w.is_card(), "it stays while the cursor and the text do");
    assert_eq!(w.asked(), vec![address(2)]);
}

// spec: EXT-430, EXT-439
#[test]
fn ext_430_an_add_on_that_does_not_list_the_feature_is_never_asked_for_a_card() {
    let mut w = W::new("card-no-feature", Made { offers: false, ..ALL });
    w.cursor_on(1);
    w.shift_k();
    w.until("did not answer");
    assert!(w.asked().is_empty());
}

// spec: EXT-437
#[test]
fn ext_437_an_add_on_without_a_link_source_makes_no_card_and_is_never_asked() {
    let mut w = W::new("card-no-source", Made { source: false, ..ALL });
    let at = w.row_of(1);
    w.pointer(at);
    w.hl.frames(&mut w.app, 40);
    assert!(w.app.link_preview.open.is_none(), "a web link without a card does as before");
    assert!(w.asked().is_empty());
}

// spec: EXT-439
#[test]
fn ext_439_a_switched_off_add_on_says_so_and_a_refused_answer_is_not_shown() {
    let mut off = W::new("card-off", Made { on: false, ..ALL });
    off.cursor_on(1);
    off.shift_k();
    off.until("is switched off");
    assert!(off.asked().is_empty());

    let mut bad = W::new("card-refused", ALL);
    bad.script.answer(shale_source_protocol::LINK_CARD, vec![json!({"card": {"title": "", "kind": "Secret kind"}})]);
    bad.cursor_on(1);
    bad.shift_k();
    bad.until("is not one that Shale accepts");
    assert!(!bad.painted("Secret kind"));
}

// spec: EXT-440
#[test]
fn ext_440_removing_the_account_closes_its_card_and_forgets_it() {
    let mut w = W::new("card-removed", ALL);
    w.cursor_on(1);
    w.shift_k();
    w.until("Card of");
    w.app.cfg.addons.remove("card-removed");
    w.settle();
    assert!(w.app.link_preview.open.is_none());
    assert!(w.app.link_preview.cards.is_empty());
}

// spec: EXT-437, EXT-194
#[test]
fn ext_437_an_account_with_a_shared_login_has_the_logins_address_and_a_changed_login_forgets() {
    let mut w = W::new("card-login", ALL);
    let account = json!({"accounts": [{"id": "a1", "name": "Work", "login": "l1", "sync_on_start": false}]});
    w.app.cfg.addons.insert("card-login".to_string(), account);
    let login = crate::logins::Login { id: "l1".into(), name: "Box".into(), url: "https://box.example.org/".into(), user: "ann".into() };
    w.app.cfg.logins = vec![login];
    w.settle();
    w.cursor_on(1);
    w.shift_k();
    w.until("Card of");
    assert_eq!(w.asked(), vec![address(1)]);
    let told = w.script.seen(shale_source_protocol::methods::INVOKE);
    assert!(told.iter().any(|p| p.pointer("/record/url").and_then(Value::as_str) == Some("https://box.example.org")), "{told:?}");
    w.app.cfg.logins[0].url = "https://other.example.org".into();
    w.settle();
    assert!(w.app.link_preview.open.is_none());
    assert!(w.app.link_preview.cards.is_empty());
}

// spec: DEV-007
#[test]
fn dev_007_the_demo_view_of_the_link_sources_does_nothing_outside_a_screenshot_run() {
    let mut w = W::new("card-no-demo", ALL);
    let (enabled, accounts) = (w.app.cfg.enabled_addons.clone(), w.app.cfg.addons.clone());
    for view in ["link-sources", "link-sources:A.md", "netbox-settings", "immich-settings"] {
        w.app.show_start_view(Some(view));
    }
    assert!(w.app.addons_app.link_demo.is_none());
    assert_eq!((w.app.cfg.enabled_addons.clone(), w.app.cfg.addons.clone()), (enabled, accounts));
}

// spec: DEV-007, EXT-441
#[test]
fn dev_007_a_download_with_made_up_link_sources_is_refused_before_the_consent() {
    let mut w = W::new("card-demo-download", ALL);
    let file = crate::link_file::Download { account: "a1".into(), url: address(1), title: "picture.jpg".into() };
    let request = crate::link_file::Request { owner: "card-demo-download".into(), file, choice: Default::default(), placeholder: address(1) };
    let ctx = w.hl.ctx().clone();
    let (toasts, note) = (w.app.toasts.len(), w.app.notes[Path::new("A.md")].text.clone());
    w.app.addons_app.link_demo = Some(crate::extension::link_demo::LinkDemo);
    w.app.link_download(request, Path::new("A.md"), &ctx);
    assert_eq!(w.app.toasts.len(), toasts + 1);
    assert!(w.app.modal.is_none(), "no consent is asked for");
    assert_eq!(w.app.notes[Path::new("A.md")].text, note);
}

impl W {
    /// A card with a picture at `picture`, from an add-on that also lists `link-picture`.
    fn with_card_picture(addon: &str, picture: &str) -> W {
        let w = W::new(addon, ALL);
        w.script.features.lock().unwrap().push(shale_source_protocol::feature::LINK_PICTURE.to_string());
        w.script.answer(shale_source_protocol::LINK_CARD, vec![json!({"card": {"title": "Card of one", "kind": "Picture", "picture": picture}})]);
        w
    }

    fn pictures_asked(&self) -> Vec<String> {
        self.script.seen(shale_source_protocol::LINK_PICTURE).iter().filter_map(|p| p.get("url").and_then(Value::as_str).map(str::to_string)).collect()
    }
}

// spec: EXT-458
#[test]
fn ext_458_a_card_asks_for_its_picture_once() {
    let mut w = W::with_card_picture("card-picture", &address(1));
    w.cursor_on(1);
    w.shift_k();
    wait_for("the picture request", || {
        w.hl.frames(&mut w.app, 1);
        !w.pictures_asked().is_empty()
    });
    w.hl.frames(&mut w.app, 20);
    w.key(Key::Escape, Modifiers::NONE, "");
    w.shift_k();
    w.hl.frames(&mut w.app, 20);
    assert_eq!(w.pictures_asked(), vec![address(1)]);
}

// spec: EXT-458
#[test]
fn ext_458_a_card_whose_picture_is_on_another_server_asks_nothing() {
    let mut w = W::with_card_picture("card-picture-away", "https://other.example.org/dcim/devices/1/");
    w.cursor_on(1);
    w.shift_k();
    w.until("Card of one");
    w.hl.frames(&mut w.app, 40);
    assert!(w.pictures_asked().is_empty());
}
