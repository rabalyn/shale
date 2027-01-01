//! Settings → Drawings and the pages that lead to it (CFG-098), driven through the whole window.

use super::{addon_tabs, registry, SettingsTab};
use crate::app::{Modal, Options, ShaleApp};
use crate::config::text::to_toml_with;
use crate::config::Config;
use crate::extension::app::testkit::{with_manifest, Fixture};
use crate::ui_test_support::Headless;
use eframe::egui::{self, PointerButton};

const DARK: &str = "Dark drawing canvas";
const CANVAS: &str = "Convert Obsidian canvases to editable drawings when opening them (instead of asking)";
const CABLES: &str = "How a drawing opens";
const OWN: &str = "Each cable in its own colour";
const TINTS: &str = "Signal way tints in drawings";
const BUTTON: &str = "Drawing settings";

pub(super) struct W {
    pub(super) app: ShaleApp,
    pub(super) hl: Headless,
    _dir: test_dir::TestDir,
    _fixture_dir: test_dir::TestDir,
}

impl W {
    /// A window on an empty vault with the add-on `paper`, whose manifest has `tail` added, and Settings on `tab`.
    pub(super) fn new(tag: &str, tail: &str, tab: SettingsTab) -> W {
        let dir = test_dir::TestDir::new(&format!("drawings-settings-{tag}"));
        std::fs::write(dir.join("A.md"), "# A\n").unwrap();
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        let Fixture { app: addons, dir: fixture_dir, .. } = with_manifest(tag, "paper", "", tail);
        app.addons_app = addons;
        app.cfg.enabled_addons = vec!["paper".to_string()];
        let mut hl = Headless::new();
        hl.set_size(egui::Vec2::new(1500.0, 3000.0));
        hl.frames(&mut app, 4);
        app.open_settings(tab);
        hl.frames(&mut app, 4);
        W { app, hl, _dir: dir, _fixture_dir: fixture_dir }
    }

    pub(super) fn open(&mut self, tab: SettingsTab) {
        self.app.open_settings(tab);
        self.hl.frames(&mut self.app, 4);
    }

    pub(super) fn shows(&mut self, text: &str) -> bool {
        self.hl.frames(&mut self.app, 3);
        self.hl.text.iter().any(|(t, _)| t == text)
    }

    pub(super) fn click(&mut self, label: &str) {
        let r = self.hl.labels(&mut self.app, label).into_iter().next().unwrap_or_else(|| panic!("no {label:?} on screen"));
        self.hl.click(&mut self.app, r.center(), PointerButton::Primary);
        self.hl.frames(&mut self.app, 3);
    }

    fn current(&self) -> Option<SettingsTab> {
        match &self.app.modal {
            Some(Modal::Settings { tab, .. }) => Some(*tab),
            _ => None,
        }
    }

    pub(super) fn written(&self) -> String {
        to_toml_with(&self.app.cfg, &self.app.addons_app.settings.registry())
    }
}

// spec: CFG-098
#[test]
fn cfg_098_the_settings_of_drawings_are_on_their_page_and_the_search_finds_them() {
    let keymap = crate::keys::Keymap::from_overrides_for(&Default::default(), false);
    for (words, id) in [("dark drawing canvas", "appearance.dark_canvas"), ("convert obsidian canvases", "editor.auto_convert_canvas"), ("coloured cables", "editor.cable_colours"), ("signal way tints", "appearance.signal_tints")] {
        let hits = registry::search(words, &keymap, &[]);
        let hit = hits.iter().find(|h| h.id == id).unwrap_or_else(|| panic!("{words:?} finds {id}"));
        assert_eq!(hit.tab, SettingsTab::Drawings, "{words:?}");
    }
    let mut w = W::new("cfg098-page", "", SettingsTab::Drawings);
    for text in [DARK, CANVAS, CABLES, TINTS] {
        assert!(w.shows(text), "{text:?} on Drawings: {:?}", w.hl.text);
    }
    for tab in [SettingsTab::Appearance, SettingsTab::Editor] {
        w.open(tab);
        assert!(![DARK, CANVAS, CABLES, TINTS].iter().any(|t| w.shows(t)), "{tab:?}: {:?}", w.hl.text);
    }
    // the settings are changed on the new page
    w.open(SettingsTab::Drawings);
    let before = (w.app.cfg.interface.dark_canvas, w.app.cfg.auto_convert_canvas);
    w.click(DARK);
    w.click(CANVAS);
    assert_eq!((w.app.cfg.interface.dark_canvas, w.app.cfg.auto_convert_canvas), (!before.0, !before.1));
    let before = (w.app.cfg.interface.cable_colours, w.app.cfg.interface.signal_tints);
    w.click(OWN);
    w.click(TINTS);
    assert_eq!((w.app.cfg.interface.cable_colours, w.app.cfg.interface.signal_tints), (!before.0, !before.1));
}

// spec: CFG-098
#[test]
fn cfg_098_an_older_settings_file_reads_the_same() {
    let (cfg, _) = Config::parse_text("dark_canvas = false\nauto_convert_canvas = true\n").unwrap();
    assert!(!cfg.interface.dark_canvas && cfg.auto_convert_canvas);
}

// spec: CFG-098, EXT-454
#[test]
fn cfg_098_the_excalidraw_page_stands_below_add_ons_and_leads_to_drawings() {
    let page = SettingsTab::Addon(addon_tabs::EXCALIDRAW);
    let mut w = W::new("cfg098-excalidraw", "", SettingsTab::Vault);
    let pages = addon_tabs::list(&w.app.addons_app, &w.app.cfg.enabled_addons);
    let names: Vec<&str> = pages.iter().map(|p| p.name.as_str()).collect();
    let at = names.iter().position(|n| *n == "Excalidraw").expect("the page is listed");
    assert!(at == 0 || names[at - 1].to_lowercase().as_str() < "excalidraw", "in the alphabet: {names:?}");
    assert!(names[at + 1].to_lowercase().as_str() > "excalidraw", "in the alphabet: {names:?}");
    w.open(page);
    assert!(w.shows("Shale opens and edits .excalidraw and .excalidraw.md files."), "{:?}", w.hl.text);
    let before = w.written();
    w.click(BUTTON);
    assert_eq!(w.current(), Some(SettingsTab::Drawings));
    assert_eq!(w.written(), before, "the page changes no setting");
}

// spec: CFG-098
#[test]
fn cfg_098_the_page_of_an_add_on_with_file_formats_leads_to_drawings() {
    let formats = "\n[[file_formats]]\nid = \"dia\"\nname = \"Dia\"\nkind = \"diagram\"\nsuffixes = [\".dia\"]\nlimits = { max_bytes = 1048576, max_pages = 10, max_items = 100 }\n";
    let mut w = W::new("cfg098-formats", formats, SettingsTab::addon("paper"));
    let manifest = w.app.addons_app.manifest("paper").expect("the manifest reads");
    assert_eq!(manifest.file_formats.len(), 1, "the manifest declares a format");
    w.click(BUTTON);
    assert_eq!(w.current(), Some(SettingsTab::Drawings));
    // an add-on without file formats has no such button
    let mut w = W::new("cfg098-no-formats", "", SettingsTab::addon("paper"));
    assert!(!w.shows(BUTTON), "{:?}", w.hl.text);
}
