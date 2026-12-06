//! Settings → Vault → Media folder (CFG-091, VAULT-053, VAULT-054), driven through the whole window with real clicks and
//! typing: the folder is typed and checked, the year and month folders are ticked, a change says it moves nothing, and an
//! Obsidian vault's attachment folder is offered.

use crate::app::{Options, SettingsTab, ShaleApp};
use crate::ui_test_support::Headless;
use eframe::egui::{Event, Key, Modifiers, PointerButton};
use std::path::Path;

struct W {
    app: ShaleApp,
    hl: Headless,
    dir: test_dir::TestDir,
}

impl W {
    fn new(tag: &str, files: &[(&str, &str)]) -> W {
        let dir = test_dir::TestDir::new(&format!("media-folder-settings-{tag}"));
        std::fs::write(dir.join("Welcome.md"), "# Welcome\n").unwrap();
        for (name, text) in files {
            let p = dir.join(name);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        app.cfg.cursor_blink = false;
        app.open(Path::new("Welcome.md"), false);
        let mut hl = Headless::new();
        hl.set_size(eframe::egui::Vec2::new(1500.0, 1800.0));
        hl.frames(&mut app, 4);
        app.open_settings(SettingsTab::Vault);
        hl.frames(&mut app, 4);
        W { app, hl, dir }
    }

    fn shows(&mut self, text: &str) -> bool {
        self.hl.frames(&mut self.app, 3);
        self.hl.text.iter().any(|(t, _)| t.contains(text))
    }

    fn click(&mut self, label: &str) {
        let r = self.hl.find_label(&mut self.app, label);
        self.hl.click(&mut self.app, r.center(), PointerButton::Primary);
        self.hl.frames(&mut self.app, 3);
    }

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
}

// spec: CFG-091, VAULT-053
#[test]
fn cfg_091_the_default_is_shown_and_a_typed_folder_is_kept_and_saved_with_the_vault() {
    let mut w = W::new("typed", &[]);
    assert!(w.shows("Media folder") && w.shows("A change moves nothing"), "{:?}", w.hl.text);
    assert_eq!((w.app.vdata.settings.media.dir.as_str(), w.app.vdata.settings.media.dated), ("z_media", true));
    assert!(!w.shows("Obsidian keeps its attachments"), "a vault that is no Obsidian vault has no suggestion");
    w.type_into("z_media", "Attachments/Pics");
    assert_eq!(w.app.vdata.settings.media.dir, "Attachments/Pics");
    w.click("Year and month folders (Folder/2026/11/)");
    assert!(!w.app.vdata.settings.media.dated);
    // saved with the vault settings (a test window does not write the user's config, so the vault file is saved here)
    w.app.vdata.save().unwrap();
    let file = std::fs::read_to_string(w.dir.join(".shale/settings.json")).unwrap();
    assert!(file.contains("\"media\"") && file.contains("Attachments/Pics") && file.contains("\"dated\": false"), "{file}");
    assert_eq!(crate::media::MediaFolder::load(&w.dir), crate::media::MediaFolder { dir: "Attachments/Pics".into(), dated: false }, "the writers read the same file");
}

// spec: CFG-091, VAULT-053
#[test]
fn cfg_091_a_bad_folder_says_what_is_wrong_and_the_folder_in_use_stays() {
    let mut w = W::new("bad", &[]);
    w.type_into("z_media", "../outside");
    assert!(w.shows("The path may not have . or .. in it") && w.shows("The folder in use stays z_media"), "{:?}", w.hl.text);
    assert_eq!(w.app.vdata.settings.media.dir, "z_media");
    w.type_into("../outside", ".shale");
    assert!(w.shows("starts with a dot"), "{:?}", w.hl.text);
    assert_eq!(w.app.vdata.settings.media.dir, "z_media");
    w.type_into(".shale", "CON");
    assert!(w.shows("reserved name on Windows"), "{:?}", w.hl.text);
    assert!(w.app.vdata.settings.media.is_default());
}

// spec: VAULT-054, CFG-091
#[test]
fn vault_054_an_obsidian_attachment_folder_is_offered_and_taken_without_year_and_month_folders() {
    let mut w = W::new("obsidian", &[(".obsidian/app.json", r#"{"attachmentFolderPath": "Anhänge/"}"#)]);
    assert!(w.shows("Obsidian keeps its attachments in Anhänge"), "{:?}", w.hl.text);
    w.click("Use this folder");
    assert_eq!((w.app.vdata.settings.media.dir.as_str(), w.app.vdata.settings.media.dated), ("Anhänge", false));
    assert!(!w.shows("Obsidian keeps its attachments"), "nothing to offer once it is the setting");
}

// spec: VAULT-054
#[test]
fn vault_054_the_special_values_of_obsidian_are_not_offered() {
    for (tag, value) in [("root", "/"), ("note", "./"), ("sub", "./sub")] {
        let mut w = W::new(tag, &[(".obsidian/app.json", &format!(r#"{{"attachmentFolderPath": "{value}"}}"#))]);
        assert!(w.shows("Media folder"), "{tag}");
        assert!(!w.shows("Obsidian keeps its attachments"), "{value:?}: {:?}", w.hl.text);
    }
}
