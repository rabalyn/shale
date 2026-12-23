//! The list of a link source that asks its server, in the whole window (#1584, EXT-431, EXT-435, EXT-436, EXT-448), with a fixture add-on
//! whose fake helper answers `link/search`. What is counted is what the helper was asked. The registry of link sources is one for the whole
//! run: each test has an add-on id and a letter of its own.

use super::super::Options;
use super::*;
use crate::extension::app::testkit::{wait_for, with_manifest, Script};
use crate::ui_test_support::Headless;
use eframe::egui::{text::CCursor, text::CCursorRange, Event, Key, Modifiers};
use serde_json::{json, Value};
use std::path::Path;

const BEFORE: &str = "plain words\n\n";
const URL: &str = "https://box.example.org/dcim/devices/1/";

struct W {
    app: ShaleApp,
    hl: Headless,
    script: Arc<Script>,
    _dirs: [test_dir::TestDir; 2],
}

impl W {
    fn new(addon: &str, letter: &str) -> W {
        let tail = "\n[link_source]\nname = \"Fixture\"\nicon = \"server\"\n";
        let f = with_manifest(addon, addon, &format!("link_assist = \"{letter}\""), tail);
        f.script.features.lock().unwrap().push(shale_source_protocol::feature::LINK_SOURCE.to_string());
        let vault = test_dir::TestDir::new(&format!("link-search-{addon}"));
        std::fs::write(vault.join("A.md"), BEFORE).unwrap();
        std::fs::write(vault.join(format!("{letter} rack plan.md")), "x\n").unwrap();
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(vault.to_path_buf()), view: None, keys: None }, false);
        app.addons_app = f.app;
        app.cfg.vim_mode = false;
        app.cfg.enabled_addons = vec![addon.to_string()];
        let account = json!({"accounts": [{"id": "a1", "name": "Work", "url": "https://box.example.org", "sync_on_start": false}]});
        app.cfg.addons.insert(addon.to_string(), account);
        app.open(Path::new("A.md"), false);
        app.focus_editor();
        let mut w = W { app, hl: Headless::new(), script: f.script, _dirs: [vault, f.dir] };
        w.hl.frames(&mut w.app, 4);
        w.cursor_at_end();
        w
    }

    fn cursor_at_end(&mut self) {
        let end = self.text().chars().count();
        let id = self.app.tabbar.tabs[self.app.tabbar.active].editor.id;
        let mut state = egui::text_edit::TextEditState::load(self.hl.ctx(), id).unwrap_or_default();
        state.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(end))));
        state.store(self.hl.ctx(), id);
        self.hl.frames(&mut self.app, 4);
    }

    fn text(&self) -> String {
        self.app.notes[Path::new("A.md")].text.clone()
    }

    fn asked(&self) -> Vec<String> {
        self.script.seen(shale_source_protocol::LINK_SEARCH).iter().filter_map(|p| p.get("query").and_then(Value::as_str).map(str::to_string)).collect()
    }

    fn type_text(&mut self, text: &str) {
        self.hl.frame(&mut self.app, vec![Event::Text(text.to_string())]);
        self.hl.frames(&mut self.app, 3);
    }

    fn press(&mut self, key: Key, modifiers: Modifiers) {
        let event = |pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers };
        self.hl.frame(&mut self.app, vec![event(true)]);
        self.hl.frame(&mut self.app, vec![event(false)]);
        self.hl.frames(&mut self.app, 3);
    }

    fn painted(&self, what: &str) -> bool {
        self.hl.text.iter().any(|(t, _)| t.contains(what))
    }

    fn until(&mut self, what: &str) {
        wait_for(what, || {
            self.hl.frames(&mut self.app, 1);
            self.painted(what)
        });
    }
}

// spec: EXT-431, EXT-435
#[test]
fn ext_435_the_typed_list_asks_once_and_a_pick_writes_a_web_link() {
    let mut w = W::new("search-typed", "qsa");
    w.type_text("[[qsa rack");
    w.until("Hit for rack");
    assert_eq!(w.asked(), ["rack"]);
    w.press(Key::Enter, Modifiers::NONE);
    assert_eq!(w.text(), format!("{BEFORE}[Hit for rack]({URL})"));
}

// spec: EXT-436
#[test]
fn ext_436_a_note_whose_name_begins_with_the_typed_text_stands_below_the_hits_and_is_there_offline() {
    let mut w = W::new("search-notes", "qsb");
    w.script.answer(shale_source_protocol::LINK_SEARCH, vec![json!({"hits": [{"title": "", "url": URL}]})]);
    w.type_text("[[qsb rack");
    w.until("The search failed");
    assert!(w.painted("qsb rack plan"));
    w.press(Key::Enter, Modifiers::NONE);
    assert_eq!(w.text(), format!("{BEFORE}[[qsb rack plan]]"));
}

// spec: EXT-444, EXT-448, IMM-011, NBX-010
#[test]
fn ext_448_the_opened_list_of_an_add_on_searches_and_one_undo_takes_the_pick_back() {
    let mut w = W::new("search-opened", "qsc");
    w.app.open_link_list("search-opened");
    w.hl.frames(&mut w.app, 4);
    w.type_text("switch");
    w.until("Hit for switch");
    assert_eq!(w.text(), BEFORE, "nothing is written before the pick");
    w.press(Key::Enter, Modifiers::NONE);
    assert_eq!(w.text(), format!("{BEFORE}[Hit for switch]({URL})"));
    w.press(Key::Z, Modifiers::COMMAND);
    assert_eq!(w.text(), BEFORE);
}

// spec: EXT-448
#[test]
fn ext_448_a_switched_off_add_on_has_no_list_and_its_text_is_a_note_name_again() {
    let mut w = W::new("search-off", "qsd");
    assert_eq!(crate::link_prefix::prefix_of("search-off").as_deref(), Some("qsd"));
    w.app.cfg.enabled_addons.clear();
    w.hl.frames(&mut w.app, 2);
    assert_eq!(crate::link_prefix::prefix_of("search-off"), None);
    w.type_text("[[qsd rack");
    w.until("qsd rack plan");
    assert!(w.asked().is_empty() && !w.painted("Fixture"));
}
