//! The colours of the kinds of cable on Settings → Drawings and in an open drawing (CFG-101), driven through the whole window.

use super::drawings_ui_tests::W;
use super::{registry, SettingsTab};
use crate::config::text::to_toml;
use crate::config::Config;
use crate::draw_editor::Document;
use crate::shapes::{cable_palette, hue_places, palettes_made, HueGroup, HUE_DEFAULTS};
use eframe::egui::{Event, Key, Modifiers};
use std::path::Path;

const PLAIN: &str = "Without coloured cables";
const OWN: &str = "Each cable in its own colour";
const KIND: &str = "One hue per kind of wiring";
const OWN_COLOUR: &str = "Own colour…";
const RESET: &str = "Reset colours";
const NONE: &str = "All colours are the default ones.";
const ALIKE: &str = "Picture and Network look alike.";

fn page(tag: &str) -> W {
    W::new(tag, "", SettingsTab::Drawings)
}

impl W {
    fn key(&mut self, key: Key) {
        for pressed in [true, false] {
            self.hl.frame(&mut self.app, vec![Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE }]);
        }
        self.hl.frames(&mut self.app, 2);
    }

    fn select_all(&mut self) {
        let modifiers = Modifiers::COMMAND;
        self.hl.frame(&mut self.app, vec![Event::Key { key: Key::A, physical_key: None, pressed: true, repeat: false, modifiers }]);
        self.hl.frames(&mut self.app, 1);
    }

    fn type_text(&mut self, text: &str) {
        self.hl.frame(&mut self.app, vec![Event::Text(text.into())]);
        self.hl.frames(&mut self.app, 2);
    }

    /// Tab until the widget with this text has the keyboard; at most 300 steps.
    fn tab_to(&mut self, text: &str) {
        for _ in 0..300 {
            self.key(Key::Tab);
            if self.hl.focused_text(&mut self.app) == text {
                return;
            }
        }
        panic!("Tab never reaches {text:?}");
    }

    fn hue(&self, id: &str) -> Option<String> {
        self.app.cfg.interface.cable_hue(id).map(str::to_string)
    }
}

// spec: CFG-101
#[test]
fn cfg_101_an_older_settings_file_opens_the_same_in_all_four_ways() {
    for (on, by_kind, way) in [(false, false, PLAIN), (false, true, PLAIN), (true, false, OWN), (true, true, KIND)] {
        let (cfg, _) = Config::parse_text(&format!("cable_colours = {on}\ncable_colours_by_kind = {by_kind}\n")).unwrap();
        assert_eq!((cfg.interface.cable_colours, cfg.interface.cable_colours_by_kind), (on, by_kind));
        assert!(!to_toml(&cfg).contains("cable_hues"), "{way}");
        let mut w = page("cfg099-old");
        w.app.cfg.interface = cfg.interface;
        w.hl.frames(&mut w.app, 3);
        assert_eq!((w.app.cfg.interface.cable_colours, w.app.cfg.interface.cable_colours_by_kind), (on, by_kind), "the page changes nothing");
        // "without colours" keeps which way was used last
        w.click(PLAIN);
        assert_eq!((w.app.cfg.interface.cable_colours, w.app.cfg.interface.cable_colours_by_kind), (false, by_kind));
        w.click(KIND);
        assert_eq!((w.app.cfg.interface.cable_colours, w.app.cfg.interface.cable_colours_by_kind), (true, true));
        w.click(OWN);
        assert_eq!((w.app.cfg.interface.cable_colours, w.app.cfg.interface.cable_colours_by_kind), (true, false));
    }
}

// spec: CFG-101, CFG-009
#[test]
fn cfg_101_what_is_not_known_of_the_colours_stays_in_the_file() {
    let text = "[cable_hues]\npicture = \"#010203\"\nnetwork = \"pink\"\nusb = 7\npower = [1, 2]\nfuture = \"red\"\n";
    let (mut cfg, _) = Config::parse_text(text).unwrap();
    let written = |cfg: &Config| Config::parse_text(&to_toml(cfg)).unwrap().0.interface.cable_hues;
    assert_eq!(written(&cfg), cfg.interface.cable_hues);
    assert_eq!(written(&cfg).as_object().unwrap().len(), 5, "{}", to_toml(&cfg));
    cfg.interface.set_cable_hue("picture", None);
    cfg.interface.set_cable_hue("audio", Some("cyan".into()));
    let kept = written(&cfg);
    assert_eq!(kept, serde_json::json!({"network": "pink", "usb": 7, "power": [1, 2], "future": "red", "audio": "cyan"}));
    // a key that is no table stays until a colour is chosen
    let (mut cfg, _) = Config::parse_text("cable_hues = 5\n").unwrap();
    cfg.interface.set_cable_hue("audio", None);
    assert_eq!(written(&cfg), serde_json::json!(5));
}

// spec: CFG-101
#[test]
fn cfg_101_the_default_file_has_no_key_for_the_colours() {
    let mut cfg = Config::default();
    assert!(!to_toml(&cfg).contains("cable_hues"));
    cfg.interface.set_cable_hue("usb", Some("red".into()));
    assert!(to_toml(&cfg).contains("[cable_hues]"));
    cfg.interface.set_cable_hue("usb", None);
    assert!(!to_toml(&cfg).contains("cable_hues"));
}

// spec: CFG-101, UX-002
#[test]
fn cfg_101_the_colours_are_chosen_with_the_keyboard_alone() {
    let mut w = page("cfg099-keys");
    w.tab_to(KIND);
    w.key(Key::Space);
    assert!(w.app.cfg.interface.cable_colours && w.app.cfg.interface.cable_colours_by_kind);
    // a name from the box of the first group
    w.tab_to("Red");
    w.key(Key::Space);
    w.tab_to("Blue");
    w.key(Key::Space);
    assert_eq!(w.hue("picture").as_deref(), Some("blue"));
    assert_eq!(w.hl.focused_text(&mut w.app), "Blue", "the list is closed and its box has the keyboard again");
    // an own colour, typed into its field
    w.key(Key::Space);
    w.tab_to(OWN_COLOUR);
    w.key(Key::Space);
    assert_eq!(w.hue("picture").as_deref(), Some("#2060e0"));
    w.tab_to("#2060e0");
    w.select_all();
    w.type_text("#12");
    assert_eq!(w.hue("picture").as_deref(), Some("#2060e0"), "half typed");
    w.key(Key::Tab);
    assert_eq!(w.hue("picture").as_deref(), Some("#2060e0"), "what is no colour changes nothing");
    w.tab_to("#2060e0");
    w.select_all();
    w.type_text("AA0011");
    w.key(Key::Escape);
    assert_eq!(w.hue("picture").as_deref(), Some("#2060e0"), "Esc takes it back");
    assert!(w.app.modal.is_some(), "and leaves Settings open");
    w.tab_to("#2060e0");
    w.select_all();
    w.type_text("AA0011");
    w.key(Key::Enter);
    assert_eq!(w.hue("picture").as_deref(), Some("#aa0011"));
    w.tab_to(RESET);
    w.key(Key::Space);
    assert_eq!(w.hue("picture"), None);
}

// spec: CFG-101
#[test]
fn cfg_101_reset_takes_the_chosen_colours_out_and_is_greyed_without_any() {
    let mut w = page("cfg099-reset");
    assert!(w.shows(NONE), "the reason is on the page: {:?}", w.hl.text);
    w.click(RESET);
    assert!(w.app.cfg.interface.cable_hues.is_null(), "greyed: nothing happens");
    w.app.cfg.interface.set_cable_hue("usb", Some("red".into()));
    w.app.cfg.interface.set_cable_hue("future", Some("red".into()));
    w.app.cfg.interface.set_cable_hue("power", Some("new-name".into()));
    assert!(!w.shows(NONE));
    w.click(RESET);
    assert_eq!(w.app.cfg.interface.cable_hues, serde_json::json!({"future": "red", "power": "new-name"}));
}

// spec: CFG-101
#[test]
fn cfg_101_two_colours_that_look_alike_are_named_and_the_defaults_are_not() {
    let mut w = page("cfg099-alike");
    assert!(!w.hl.text.iter().any(|(t, _)| t.ends_with("look alike.")), "{:?}", w.hl.text);
    w.app.cfg.interface.set_cable_hue("network", Some("red".into()));
    assert!(w.shows(ALIKE), "{:?}", w.hl.text);
}

// spec: CFG-101
#[test]
fn cfg_101_the_palette_is_worked_out_only_when_a_colour_changes() {
    let mut w = page("cfg099-count");
    w.hl.frames(&mut w.app, 3);
    let made = palettes_made();
    w.hl.frames(&mut w.app, 6);
    assert_eq!(palettes_made(), made);
    w.app.cfg.interface.set_cable_hue("usb", Some("cyan".into()));
    w.hl.frames(&mut w.app, 6);
    assert_eq!(palettes_made(), made + 1);
}

// spec: CFG-101, DRAW-056
#[test]
fn cfg_101_an_open_drawing_takes_a_new_colour_at_once_and_its_file_stays() {
    const REL: &str = "D.excalidraw";
    let (built, hdmi, _) = crate::drawing::two_kinds();
    let text = built.file_text().unwrap();
    let mut w = W::new("cfg099-open", "", SettingsTab::Vault);
    w.app.modal = None;
    let file = w.app.vault.as_ref().expect("a vault is open").root.join(REL);
    crate::fsutil::write_atomic(&file, text.as_bytes()).unwrap();
    (w.app.cfg.interface.cable_colours, w.app.cfg.interface.cable_colours_by_kind) = (true, true);
    w.app.rescan();
    w.app.open(Path::new(REL), false);
    w.hl.frames(&mut w.app, 6);
    let picture = |w: &W| w.app.drawings[Path::new(REL)].scene.cable_colours[&hdmi];
    let shades = |bases: &[[u8; 3]; 9]| cable_palette(bases)[hue_places(HueGroup::Picture)].to_vec();
    assert!(shades(&HUE_DEFAULTS).contains(&picture(&w)));
    let kept = |w: &W| {
        let d = &w.app.drawings[Path::new(REL)];
        (std::fs::read(&file).unwrap(), d.file_text().unwrap(), d.dirty, Document::history(d))
    };
    let before = kept(&w);
    // the drawing with its legend is looked at without working the colours out again
    let made = palettes_made();
    w.hl.frames(&mut w.app, 6);
    assert_eq!(palettes_made(), made);
    for (text, rgb) in [("blue", HUE_DEFAULTS[4]), ("#10c040", [16, 192, 64])] {
        w.app.cfg.interface.set_cable_hue("picture", Some(text.into()));
        w.hl.frames(&mut w.app, 3);
        let mut bases = HUE_DEFAULTS;
        bases[HueGroup::Picture as usize] = rgb;
        assert!(shades(&bases).contains(&picture(&w)), "{text}");
        assert_eq!(kept(&w), before, "{text}");
    }
}

// spec: CFG-101, CFG-072
#[test]
fn cfg_101_the_search_finds_the_colours_of_the_cables() {
    let keymap = crate::keys::Keymap::from_overrides_for(&Default::default(), false);
    for words in ["cable colour", "cable color", "fibre colour"] {
        let hits = registry::search(words, &keymap, &[]);
        let hit = hits.iter().find(|h| h.id == "drawings.cable_hues").unwrap_or_else(|| panic!("{words:?}: {hits:?}"));
        assert_eq!(hit.tab, SettingsTab::Drawings);
    }
}
