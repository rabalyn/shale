//! The forge view in the whole window (FRG-296 to FRG-301): the ribbon icon, the star by mouse and by key, and the idle frame.

use super::*;
use crate::app::{Options, ShaleApp};
use crate::config::testing::TestConfig;
use crate::forge::testkit::Silent;
use crate::forge::ADDON;
use crate::forge::{ForgeRef, ItemKind};
use crate::sidebar::Item;
use crate::ui_test_support::Headless;
use eframe::egui::{Event, Key, Modifiers, PointerButton, Vec2};
use serde_json::json;

/// A window with one forge account, its settings in a file of the test's own and a source that never answers.
struct W {
    app: ShaleApp,
    hl: Headless,
    _dir: test_dir::TestDir,
    _t: TestConfig,
}

impl Drop for W {
    fn drop(&mut self) {
        // what the first frames started in the background (the tag words, the person colours) writes into the vault: waited for before the folder goes
        if !std::thread::panicking() {
            self.hl.settle(&mut self.app);
        }
    }
}

impl W {
    fn new(tag: &str) -> W {
        let t = TestConfig::new(tag);
        let dir = test_dir::TestDir::new(&format!("forge-view-{tag}"));
        std::fs::write(dir.join("A.md"), "# A\n").unwrap();
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        app.persist_config = true;
        app.cfg.addons.insert(ADDON.into(), json!({"accounts": [{"id": "a1", "name": "Home", "url": "https://forge.example.test", "kind": "forgejo", "repos": ["o/a", "o/b"]}]}));
        app.save_config();
        app.settings_file_baseline();
        app.forge.set_source(Box::new(Silent { log: Default::default(), extra: Default::default() }));
        let mut hl = Headless::new_held();
        hl.set_size(Vec2::new(1500.0, 900.0));
        let mut w = W { app, hl, _dir: dir, _t: t };
        w.hl.frames(&mut w.app, 4);
        w
    }

    fn click(&mut self, key: &str) {
        let at = self.app.forge.rects.iter().rev().find(|r| r.0 == key).unwrap_or_else(|| panic!("no {key}: {:?}", self.app.forge.rects)).1.center();
        self.hl.click(&mut self.app, at, PointerButton::Primary);
    }

    fn key(&mut self, key: Key) {
        let down = |pressed| Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers: Modifiers::NONE };
        self.hl.frame(&mut self.app, vec![down(true), down(false)]);
        self.hl.frames(&mut self.app, 3);
    }

    fn favourites(&self) -> Vec<String> {
        self.app.forge.account("a1").unwrap().entry.repos.clone()
    }
}

// spec: FRG-298, FRG-297, FRG-294
#[test]
fn frg_298_the_star_in_the_window_takes_a_favourite_off_by_mouse_and_the_star_key_does_by_keyboard() {
    let mut w = W::new("star");
    w.app.show_view(View::forge(None), true);
    w.hl.frames(&mut w.app, 3);
    w.click("forge:star:f/a1/o/a");
    assert_eq!(w.favourites(), ["o/b"]);
    w.click("forge:tree:f/a1/o/b");
    w.key(Key::S);
    assert_eq!(w.favourites(), [""; 0], "the key does what the star does");
    assert!(w.app.toasts.iter().all(|(t, _)| !t.contains("was not changed")), "{:?}", w.app.toasts);
}

// spec: FRG-315, FRG-297
#[test]
fn frg_315_the_star_key_works_in_the_tree_of_the_second_pane() {
    // the break: look for the focus on `tree_id(0)` in `forge_tree_keys`
    let mut w = W::new("two-panes");
    w.app.show_view(View::forge(None), true);
    w.hl.frames(&mut w.app, 3);
    w.app.split_right();
    w.hl.frames(&mut w.app, 3);
    // (the rectangles kept are those of the view drawn last: the second pane's)
    w.click("forge:tree:f/a1/o/b");
    w.key(Key::S);
    assert_eq!(w.favourites(), ["o/a"]);
}

// spec: KEY-091, KEY-092, FRG-297
// the break: in `poll_with` take the `if passed` block out: the "s" behind "/" takes the favourite off
#[test]
fn key_092_a_letter_behind_slash_is_for_the_filter_and_not_the_star_key() {
    let mut w = W::new("typed-slash");
    // a list is shown, so there is a filter that "/" opens
    w.app.show_view(View::forge(Some(ForgeRef::new("a1", "o/b", ItemKind::Issue))), true);
    w.hl.frames(&mut w.app, 3);
    w.click("forge:tree:f/a1/o/b");
    let mut events = Vec::new();
    for (key, text) in [(Key::Slash, "/"), (Key::S, "s")] {
        let ev = |pressed| Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers: Modifiers::NONE };
        events.extend([ev(true), Event::Text(text.to_string()), ev(false)]);
    }
    w.hl.frame(&mut w.app, events);
    w.hl.frames(&mut w.app, 3);
    assert_eq!(w.favourites(), ["o/a", "o/b"]);
    assert!(w.hl.ctx().text_edit_focused(), "the filter has the keyboard");
}

// spec: FRG-301, EXT-417
#[test]
fn frg_301_the_forges_icon_is_not_drawn_while_the_add_on_is_not_in_use_and_opens_the_view_when_it_is() {
    let mut w = W::new("icon");
    let drawn = |w: &W| w.app.side.ribbon_icons.iter().any(|(i, _)| *i == Item::FORGE);
    assert!(!drawn(&w), "an account in the settings is not enough: the add-on is not installed");
    assert!(!w.app.cfg.forge_icon_placed);
    // the demo window has the add-on in use
    w.app.forge.demo = true;
    w.hl.frames(&mut w.app, 3);
    assert!(drawn(&w) && w.app.cfg.forge_icon_placed, "brought to the ribbon the first time");
    let at = w.app.side.ribbon_icons.iter().find(|(i, _)| *i == Item::FORGE).unwrap().1.center();
    w.hl.click(&mut w.app, at, PointerButton::Primary);
    assert!(w.app.tabbar.tabs[w.app.tabbar.active].view.is_forge(), "a click opens the view");
    // a vault that does not use the add-on: the icon keeps its place in the ribbon and is not drawn
    w.app.forge.demo = false;
    w.hl.frames(&mut w.app, 3);
    assert!(!drawn(&w) && w.app.side.layout.on_left(Item::FORGE));
    w.app.forge.demo = true;
    w.hl.frames(&mut w.app, 3);
    assert!(drawn(&w));
    // a person who takes it off does not get it back
    w.app.side.layout.hide(Item::FORGE, crate::sidebar::Side::Left);
    w.hl.frames(&mut w.app, 3);
    assert!(!drawn(&w));
}
