//! The settings of an add-on on its own page below Settings → Add-ons (EXT-089, EXT-048, EXT-232), driven through the whole window: the fields drawn with
//! their descriptions, a switch that is flipped and written to the settings file, a number that is moved into its range,
//! the reason of a schema that is refused, and the search finding a field. The add-ons are the fixture of
//! `extension::app::testkit`; `paper` has the manifest with the schema.

use super::addon_fields::{self, store};
use super::registry;
use crate::app::{Options, SettingsTab, ShaleApp};
use crate::config::text::to_toml_with;
use crate::extension::app::testkit::{paper_rows, with_settings, Fixture, PAPER_SETTINGS, PAPER_SETTINGS_REFUSED};
use crate::ui_test_support::Headless;
use eframe::egui::PointerButton;
use serde_json::json;

struct W {
    app: ShaleApp,
    hl: Headless,
    _dir: test_dir::TestDir,
    _fixture_dir: test_dir::TestDir,
}

impl W {
    fn new(tag: &str, f: Fixture) -> W {
        let dir = test_dir::TestDir::new(&format!("addon-fields-{tag}"));
        std::fs::write(dir.join("A.md"), "# A\n").unwrap();
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        let Fixture { app: addons, dir: fixture_dir, .. } = f;
        app.addons_app = addons;
        // (the page of an add-on that is switched off is read-only, EXT-233: these tests change fields)
        app.cfg.enabled_addons = vec!["paper".to_string()];
        let mut hl = Headless::new();
        hl.set_size(eframe::egui::Vec2::new(1500.0, 1600.0));
        hl.frames(&mut app, 4);
        app.open_settings(SettingsTab::addon("paper"));
        hl.frames(&mut app, 4);
        W { app, hl, _dir: dir, _fixture_dir: fixture_dir }
    }

    fn shows(&mut self, text: &str) -> bool {
        self.hl.frames(&mut self.app, 3);
        self.hl.text.iter().any(|(t, _)| t.contains(text))
    }

    fn click(&mut self, label: &str) {
        // the highest of the buttons with this label: the first row's "Remove" is the one meant
        let r = self.hl.labels(&mut self.app, label).into_iter().next().unwrap_or_else(|| panic!("no {label:?} on screen"));
        self.hl.click(&mut self.app, r.left_center() + eframe::egui::vec2(8.0, 0.0), PointerButton::Primary);
        self.hl.frames(&mut self.app, 3);
    }
}

// spec: EXT-089
#[test]
fn ext_089_the_page_draws_the_fields_of_a_section_with_their_descriptions() {
    let mut w = W::new("draw", with_settings("fields-draw", PAPER_SETTINGS));
    for text in
        ["Settings", "Settings of the paper add-on.", "Fetch documents", "Whether paper fetches documents.", "Sync minutes", "Minutes between two fetches.", "Folder", "The folder that paper reads.", "Mode", "How much paper fetches."]
    {
        assert!(w.shows(text), "{text:?} is on the page: {:?}", w.hl.text);
    }
    assert!(!w.shows("Settings of Zammad"), "a shipped helper has no manifest, so no section");
    for (t, _) in &w.hl.text {
        assert!(!t.to_lowercase().contains("extension"), "{t:?} says extension, the person's word is add-on (EXT-039)");
    }
}

// spec: EXT-089, EXT-048
#[test]
fn ext_089_a_switch_that_is_flipped_is_written_to_the_settings_file() {
    let mut w = W::new("switch", with_settings("fields-switch", PAPER_SETTINGS));
    assert!(w.app.cfg.addons.is_empty(), "nothing is written before a change");
    w.click("Fetch documents");
    assert_eq!(w.app.cfg.addons["paper"]["enabled"], json!(false), "the switch writes the setting");
    let text = to_toml_with(&w.app.cfg, &w.app.addons_app.settings.registry());
    assert!(text.lines().any(|l| l == "[addons.paper]") && text.lines().any(|l| l == "enabled = false"), "{text}");
    assert!(text.lines().any(|l| l == "sync_minutes = 15"), "the others are written with their defaults: {text}");
    w.click("Fetch documents");
    assert_eq!(w.app.cfg.addons["paper"]["enabled"], json!(true));
}

// spec: EXT-089, EXT-048
#[test]
fn ext_089_a_number_outside_its_range_is_moved_into_it() {
    let f = with_settings("fields-clamp", PAPER_SETTINGS);
    let section = f.app.settings.section("paper").unwrap().clone();
    let minutes = section.fields.iter().find(|x| x.name == "sync_minutes").unwrap();
    let mut addons = serde_json::Map::new();
    assert!(store(&mut addons, "paper", minutes, json!(500)));
    assert_eq!(addons["paper"]["sync_minutes"], json!(60), "above the range: the largest");
    assert!(store(&mut addons, "paper", minutes, json!(-3)));
    assert_eq!(addons["paper"]["sync_minutes"], json!(1), "below it: the smallest");
    assert!(!store(&mut addons, "paper", minutes, json!(0)), "the same value after moving is no change");
    assert!(store(&mut addons, "paper", minutes, json!("ten")), "a value of the wrong kind falls back to the default");
    assert_eq!(addons["paper"]["sync_minutes"], json!(15));
    // a value in the file that is out of range is drawn and written in range
    let mut w = W::new("clamp", f);
    w.app.cfg.addons.insert("paper".into(), json!({ "sync_minutes": 999, "mode": "turbo" }));
    assert!(w.shows("Sync minutes"));
    let text = to_toml_with(&w.app.cfg, &w.app.addons_app.settings.registry());
    assert!(text.lines().any(|l| l == "sync_minutes = 60") && text.lines().any(|l| l == "mode = \"fast\""), "{text}");
}

// spec: EXT-089, EXT-048
#[test]
fn ext_089_a_schema_that_is_refused_shows_the_reason_and_keeps_the_table() {
    let mut w = W::new("refused", with_settings("fields-refused", PAPER_SETTINGS_REFUSED));
    w.app.cfg.addons.insert("paper".into(), json!({ "ratio": 0.5 }));
    assert!(w.shows("The settings of Paper are not available: the property ratio has the type \"number\""), "{:?}", w.hl.text);
    assert!(w.shows("is kept as it is"));
    assert_eq!(w.app.cfg.addons["paper"], json!({ "ratio": 0.5 }));
    assert!(to_toml_with(&w.app.cfg, &w.app.addons_app.settings.registry()).lines().any(|l| l == "ratio = 0.5"));
}

// spec: EXT-089
#[test]
fn ext_089_the_search_finds_a_field_by_its_label_and_its_description_and_jumps_to_it() {
    let mut w = W::new("search", with_settings("fields-search", PAPER_SETTINGS));
    let keymap = crate::keys::Keymap::from_overrides_for(&w.app.cfg.keybindings, false);
    let extras = addon_fields::extras(&w.app.addons_app, &w.app.cfg.addons);
    assert_eq!(extras.len(), 4, "one row per field: {extras:?}");
    let ids = |q: &str| registry::search(q, &keymap, &extras).into_iter().filter(|h| h.id.starts_with("addons.paper.")).map(|h| h.id).collect::<Vec<_>>();
    assert_eq!(ids("fetch documents"), ["addons.paper.enabled"], "by label");
    assert_eq!(ids("sync minutes"), ["addons.paper.sync_minutes"]);
    assert_eq!(ids("between two fetches"), ["addons.paper.sync_minutes"], "by description");
    assert_eq!(ids("folder that paper reads"), ["addons.paper.folder"]);
    assert!(ids("zzzzz").is_empty());
    let hit = registry::search("how much paper", &keymap, &extras).into_iter().find(|h| h.id == "addons.paper.mode").expect("found by description");
    assert_eq!((hit.tab, hit.label.as_str()), (SettingsTab::addon("paper"), "Paper: Mode"));
    // picking it shows the tab and pulses a box around the field
    w.app.open_settings(SettingsTab::Vault);
    w.hl.frames(&mut w.app, 3);
    w.app.open_settings(SettingsTab::addon("paper"));
    super::anchor::start(w.hl.ctx(), &hit.id);
    w.hl.frames(&mut w.app, 3);
    let (pulsing, _) = super::anchor::active(w.hl.ctx()).expect("a jump is on");
    assert_eq!(pulsing, "addons.paper.mode");
}

// spec: EXT-038
// spec: EXT-111, EXT-114
#[test]
fn ext_111_the_folder_of_a_family_is_renamed_in_the_add_on_settings_and_a_refused_name_keeps_the_old_one() {
    use super::addons::{renamable, rename_family_folder};
    let manifest: shale_source_protocol::Manifest = serde_json::from_value(json!({
        "id": "zammad", "version": "1", "protocol": {"min": "1.0", "max": "1.1"},
        "note_layout": {"identity_keys": ["zammad-account", "zammad-id"]},
        "note_layouts": [
            {"family": "contact", "folder": "Zammad-Kontakte", "identity_keys": ["zammad-account", "zammad-user-id"]},
            {"family": "org", "folder": "Zammad-Orgs", "identity_keys": ["zammad-account", "zammad-org-id"]},
            {"family": "sub", "subfolder": "People", "identity_keys": ["zammad-account", "zammad-sub-id"]},
            {"family": "book", "folder": "Zammad-Buch", "identity_keys": ["zammad-account", "zammad-book-id"], "address_book": {"kind": "zammad", "name": "Zammad contacts"}}
        ]
    }))
    .unwrap();
    // only a family with a folder of its own below the addons folder has one to rename, and not an address book: its folder is the book's (EXT-114)
    assert_eq!(renamable(&manifest), [("contact".to_string(), "Zammad-Kontakte".to_string()), ("org".to_string(), "Zammad-Orgs".to_string())]);
    let mut addons: serde_json::Map<String, serde_json::Value> = serde_json::Map::new();
    assert_eq!(rename_family_folder(&mut addons, "zammad", &manifest, "contact", " Kontakte/Zammad "), Ok(true));
    assert_eq!(addons["zammad"]["folders"]["contact"], json!("Kontakte/Zammad"), "written as addons.<id>.folders.<family>");
    assert_eq!(crate::extension::services::folders::chosen(&addons, "zammad").get("contact").map(String::as_str), Some("Kontakte/Zammad"));
    assert_eq!(rename_family_folder(&mut addons, "zammad", &manifest, "contact", "Kontakte/Zammad"), Ok(false), "the same name changes nothing");
    // a refused name keeps the old one
    for (family, typed, says) in
        [("contact", "../out", "folder"), ("contact", "/abs", "folder"), ("contact", "  ", "empty"), ("contact", "zammad-orgs", "another family"), ("sub", "X", "no folder to rename"), ("org", "Kontakte/Zammad", "another family")]
    {
        let err = rename_family_folder(&mut addons, "zammad", &manifest, family, typed).unwrap_err();
        assert!(err.to_lowercase().contains(says), "{typed:?}: {err}");
    }
    assert_eq!(addons["zammad"]["folders"]["contact"], json!("Kontakte/Zammad"));
    assert!(addons["zammad"]["folders"].get("org").is_none() && addons["zammad"]["folders"].get("sub").is_none());
}

// spec: EXT-152
#[test]
fn ext_152_the_page_adds_and_removes_rows_refuses_a_duplicate_without_saving_it_and_the_search_finds_a_row() {
    let mut w = W::new("rows", with_settings("fields-rows", &paper_rows()));
    assert!(w.shows("Add a row") && w.shows("Row 1") && w.shows("Home folder") && w.shows("The folders paper reads."), "{:?}", w.hl.text);
    let saved = |w: &W| w.app.cfg.addons["paper"]["homes"].clone();
    // adding a row saves it, with the defaults of its fields
    w.click("Add a row");
    assert_eq!(saved(&w), json!([{ "home": "Team", "on": true }, { "home": "", "on": true }]));
    let text = to_toml_with(&w.app.cfg, &w.app.addons_app.settings.registry());
    assert!(text.contains("[[addons.paper.homes]]"), "an array of tables: {text}");
    let back: toml::Value = toml::from_str(&text).unwrap();
    assert_eq!(back["addons"]["paper"]["homes"].as_array().map(Vec::len), Some(2));
    // a third row with the same (empty) home is refused with a message on the row, and nothing is saved
    w.click("Add a row");
    assert!(w.shows("Row 3 has the same home folder as row 2"), "{:?}", w.hl.text);
    assert_eq!(saved(&w).as_array().map(Vec::len), Some(2), "nothing saved while the list is refused");
    // removing rows until the list is accepted saves it
    w.click("Remove");
    assert!(w.shows("Row 2 has the same home folder as row 1"), "{:?}", w.hl.text);
    assert_eq!(saved(&w).as_array().map(Vec::len), Some(2));
    w.click("Remove");
    assert_eq!(saved(&w), json!([{ "home": "", "on": true }]));
    assert!(!w.shows("has the same home folder"), "the message is gone");
    // the search finds the field of a row, labelled with its number
    let keymap = crate::keys::Keymap::from_overrides_for(&w.app.cfg.keybindings, false);
    let extras = addon_fields::extras(&w.app.addons_app, &w.app.cfg.addons);
    assert!(extras.iter().any(|e| e.id == "addons.paper.homes.1.home" && e.label.contains("row 1") && e.label.contains("Home folder")), "{extras:?}");
    let hits = registry::search("row 1 home folder", &keymap, &extras);
    assert!(hits.iter().any(|h| h.id == "addons.paper.homes.1.home"), "{:?}", hits.iter().map(|h| &h.id).collect::<Vec<_>>());
}

// spec: PICK-015, EXT-152
#[test]
fn pick_015_choose_next_to_a_vault_folder_of_a_row_fills_it_and_a_row_that_went_while_the_dialog_was_open_gets_no_answer() {
    let mut w = W::new("pick-rows", with_settings("fields-pick", &paper_rows()));
    std::fs::create_dir_all(w._dir.join("Docs").join("Sub")).unwrap();
    assert!(w.shows("Choose…"), "{:?}", w.hl.text);
    let saved = |w: &W| w.app.cfg.addons["paper"]["homes"].clone();
    // the button opens the dialog at the root (the typed Team is not there), and the answer fills the row; the field stays text
    w.click("Choose…");
    w.hl.frames(&mut w.app, 4);
    w.app.pick.vault_picker().expect("the dialog is open").selected = Some("Docs".into());
    w.click("Choose");
    w.hl.frames(&mut w.app, 4);
    assert_eq!(saved(&w), json!([{ "home": "Docs", "on": true }]));
    // an answer for a row that is not there any more (the key names list, row, field and folder) is not given to another row
    let stale = "vault-folder|addon-paper-homes|1|home|";
    crate::file_picker::vault::ask(w.hl.ctx(), stale, "", true);
    w.hl.frames(&mut w.app, 4);
    w.app.pick.vault_picker().expect("the dialog is open").selected = Some("Docs".into());
    w.click("Choose");
    w.hl.frames(&mut w.app, 4);
    assert_eq!(saved(&w), json!([{ "home": "Docs", "on": true }]), "no row 2: nothing changed");
}
