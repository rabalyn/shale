//! The page "Web clipper" below Settings → Add-ons (EXT-237, #1093), driven through the whole window: where it is listed, what is on it and what stays on Import,
//! that the clip target and the Import dialog setting work there, that the search finds them there, and that no text names the old place.

use super::{addon_tabs, clipper_page, registry, SettingsTab};
use crate::app::{Modal, Options, ShaleApp};
use crate::extension::app::testkit::{with_manifest, Fixture};
use crate::ui_test_support::Headless;
use eframe::egui::{self, PointerButton};
use std::path::{Path, PathBuf};

struct W {
    app: ShaleApp,
    hl: Headless,
    dir: test_dir::TestDir,
    _fixture_dir: test_dir::TestDir,
}

impl W {
    /// A window on a vault (known to Shale, so it is the clip vault) with the add-ons of `f`, and Settings on `tab`.
    fn new(tag: &str, f: Fixture, tab: SettingsTab) -> W {
        let dir = test_dir::TestDir::new(&format!("clipper-page-{tag}"));
        std::fs::write(dir.join("A.md"), "# A\n").unwrap();
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        let Fixture { app: addons, dir: fixture_dir, .. } = f;
        app.addons_app = addons;
        app.cfg.vaults.add(&dir);
        let mut hl = Headless::new();
        hl.set_size(egui::Vec2::new(1500.0, 3000.0));
        hl.frames(&mut app, 4);
        app.open_settings(tab);
        hl.frames(&mut app, 4);
        W { app, hl, dir, _fixture_dir: fixture_dir }
    }

    fn shows(&mut self, text: &str) -> bool {
        self.hl.frames(&mut self.app, 3);
        self.hl.text.iter().any(|(t, _)| t.contains(text))
    }

    /// The place of the leftmost thing with this label (the tab, before the page's own text).
    fn tab(&mut self, label: &str) -> egui::Rect {
        self.hl.labels(&mut self.app, label).into_iter().min_by(|a, b| a.min.x.total_cmp(&b.min.x)).unwrap_or_else(|| panic!("no {label:?}: {:?}", self.hl.text))
    }

    fn click_box(&mut self, label: &str) {
        let r = self.hl.labels(&mut self.app, label).into_iter().next().unwrap_or_else(|| panic!("no {label:?} on screen"));
        self.hl.click(&mut self.app, r.left_center() + egui::vec2(8.0, 0.0), PointerButton::Primary);
        self.hl.frames(&mut self.app, 3);
    }

    fn current(&self) -> Option<SettingsTab> {
        match &self.app.modal {
            Some(Modal::Settings { tab, .. }) => Some(*tab),
            _ => None,
        }
    }
}

fn clipper_tab() -> SettingsTab {
    SettingsTab::Addon(clipper_page::key())
}

fn fixture(tag: &str) -> Fixture {
    with_manifest(tag, "paper", "name = \"Aardvark\"", "")
}

// spec: EXT-237
#[test]
fn ext_237_the_page_is_listed_indented_below_add_ons_in_alphabetical_order_and_the_add_ons_page_does_not_list_it() {
    let mut w = W::new("listed", fixture("clipper-237-list"), SettingsTab::Addons);
    let pages = addon_tabs::list(&w.app.addons_app, &w.app.cfg.enabled_addons);
    assert_eq!(pages.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Aardvark", "Excalidraw", "Feeds", "Mail", "Paperless", "Publishing", "Sync", "Web clipper", "zammad"], "by name, without regard to case");
    let (addons, aard, clipper, zam, notifications) = (w.tab("Add-ons"), w.tab("Aardvark"), w.tab("Web clipper"), w.tab("zammad"), w.tab("Notifications"));
    assert!(addons.min.y < aard.min.y && aard.min.y < clipper.min.y && clipper.min.y < zam.min.y && zam.min.y < notifications.min.y, "{addons:?} {aard:?} {clipper:?} {zam:?}");
    assert!(clipper.min.x > addons.min.x, "indented like the pages of the add-ons: {clipper:?} {addons:?}");
    // the Add-ons page lists the add-ons and not the clipper (it is no add-on)
    assert!(!w.shows("Open the page of Web clipper"), "no row for the clipper: {:?}", w.hl.text);
    assert!(!w.hl.text.iter().any(|(t, _)| t.contains("Clip vault")), "{:?}", w.hl.text);
    // a click on the tab shows the page
    w.hl.click(&mut w.app, clipper.center(), PointerButton::Primary);
    w.hl.frames(&mut w.app, 3);
    assert_eq!(w.current(), Some(clipper_tab()));
}

// spec: EXT-237
#[test]
fn ext_237_both_sections_are_on_the_page_with_the_extension_and_not_on_import_which_keeps_the_word_and_signature_settings() {
    let mut w = W::new("sections", fixture("clipper-237-sections"), clipper_tab());
    for text in ["Browser extension", "Clip vault", "Clip folder", "Show the Import dialog", "Browsers for the web clipper", "Firefox", "settings page of the extension"] {
        assert!(w.shows(text), "{text:?} is on the page: {:?}", w.hl.text);
    }
    assert!(!w.shows("Import Word files as notes"), "{:?}", w.hl.text);
    w.app.open_settings(SettingsTab::Import);
    for text in ["Import Word files as notes (needs pandoc)", "Skip signatures", "Leave out quoted mails", "Header list in the note body", "Files from outside the vault"] {
        assert!(w.shows(text), "{text:?} stays on Import: {:?}", w.hl.text);
    }
    for text in ["Clip vault", "Clip folder", "Show the Import dialog", "Browsers for the web clipper"] {
        assert!(!w.shows(text), "{text:?} is not on Import any more: {:?}", w.hl.text);
    }
}

// spec: EXT-237, CLIP-057, CLIP-071
#[test]
fn ext_237_the_clip_target_and_the_import_dialog_setting_work_on_the_page_and_keep_their_keys() {
    let mut w = W::new("target", fixture("clipper-237-target"), clipper_tab());
    assert!(w.shows("Clip vault") && w.shows("Clip folder"));
    let known = w.app.cfg.vaults.clone();
    assert_eq!(w.app.cfg.clipper.vault_path(&known).map(|v| crate::known_vaults::canonical(&v)), Some(crate::known_vaults::canonical(&w.dir)), "the vault opened is the clip vault");
    assert!(w.app.vdata.settings.clipper.show(), "on until answered");
    w.click_box("Show the Import dialog");
    assert_eq!(w.app.vdata.settings.clipper.show_import_dialog, Some(false), "the per-vault key of CLIP-071 is written as before");
    w.click_box("Show the Import dialog");
    assert_eq!(w.app.vdata.settings.clipper.show_import_dialog, Some(true));
    // drawing the page changes no stored setting (EXT-236)
    assert_eq!(w.app.cfg.clipper.folder(), crate::clip::DEFAULT_FOLDER);
}

// spec: EXT-237, EXT-234
#[test]
fn ext_237_the_search_finds_the_settings_on_the_page_and_shows_it_and_the_ids_stay() {
    let mut w = W::new("search", fixture("clipper-237-search"), SettingsTab::Vault);
    let keymap = crate::keys::Keymap::from_overrides_for(&w.app.cfg.keybindings, false);
    let extras = clipper_page::extras();
    let hit = registry::search("show the import dialog", &keymap, &extras).into_iter().find(|h| h.id == "import.clip_dialog").expect("found");
    assert_eq!(hit.tab, clipper_tab(), "the result names the page");
    assert!(registry::search("clip vault", &keymap, &extras).iter().any(|h| h.id == "import.clip_target" && h.tab == clipper_tab()));
    assert!(registry::search("vivaldi", &keymap, &extras).iter().any(|h| h.id == "import.clip_browsers" && h.tab == clipper_tab()));
    assert!(registry::search("saved web pages go", &keymap, &extras).iter().any(|h| h.id == "import.clip_target"), "the description of the key finds the target");
    // the rows are no longer on the Import tab, the others are
    assert!(registry::entry("import.clip_dialog").is_none() && registry::entry("import.libraries").is_some_and(|e| e.tab == SettingsTab::Import));
    // picking the result shows the page and pulses the setting
    w.app.open_settings(hit.tab);
    super::anchor::start(w.hl.ctx(), &hit.id);
    w.hl.frames(&mut w.app, 3);
    assert_eq!(super::anchor::active(w.hl.ctx()).map(|a| a.0).as_deref(), Some("import.clip_dialog"));
    assert!(w.shows("Show the Import dialog"));
}

/// Every file below `dir` with one of the extensions, with its text.
fn files(dir: &Path, exts: &[&str], out: &mut Vec<(PathBuf, String)>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            if p.file_name().is_some_and(|n| n == "vendor" || n == "node_modules") {
                continue;
            }
            files(&p, exts, out);
        } else if p.extension().is_some_and(|x| exts.iter().any(|w| x == *w)) {
            if let Ok(text) = std::fs::read_to_string(&p) {
                out.push((p, text));
            }
        }
    }
}

// spec: EXT-237
#[test]
fn ext_237_no_text_of_the_extension_or_of_shale_names_settings_import_for_the_clipper() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let extension_dir = root.join("extension");
    let mut found = Vec::new();
    files(&extension_dir, &["js", "html"], &mut found);
    let extension = found.len();
    files(&root.join("src"), &["rs"], &mut found);
    assert!(extension >= 3, "the extension is read");
    let old = "Settings → Import";
    let mut bad = Vec::new();
    for (path, text) in &found {
        if path.ends_with("clipper_page_ui_tests.rs") {
            continue;
        }
        let in_extension = path.starts_with(&extension_dir);
        for (n, line) in text.lines().enumerate() {
            let words = line.to_lowercase();
            let about_clipper = in_extension || words.contains("clipper") || words.contains("web clip") || words.contains("browser");
            if line.contains(old) && about_clipper && !line.trim_start().starts_with("//") {
                bad.push(format!("{}:{}", path.display(), n + 1));
            }
        }
    }
    assert!(bad.is_empty(), "these lines still send the clipper to Settings → Import: {bad:?}");
    // and the words that replace it are in the two places that name the page to a person
    let has = |file: &str, text: &str| std::fs::read_to_string(root.join(file)).unwrap().contains(text);
    assert!(has("extension/background.js", "Settings → Web clipper") && has("src/app/clip_dialog.rs", "Settings → Web clipper"));
}
