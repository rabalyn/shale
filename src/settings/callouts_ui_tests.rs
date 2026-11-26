//! Settings → Vault → Callout types (EDIT-162), driven through the whole window with real clicks and
//! typing: a type is added, named, coloured and removed, the notes behind the dialog follow at once,
//! a bad entry says what is wrong, and the table is saved in the vault's settings file.

use super::callouts::free_name;
use crate::app::{Options, SettingsTab, ShaleApp};
use crate::callout::custom::{set, test_lock, CustomType};
use crate::callout::palette::tokens_of_hue;
use crate::ui_test_support::Headless;
use eframe::egui::{Color32, Event, Key, Modifiers, PointerButton};
use std::path::Path;

const NOTE: &str = "Welcome.md";

struct W {
    app: ShaleApp,
    hl: Headless,
    dir: test_dir::TestDir,
}

impl W {
    fn new(tag: &str, table: Vec<CustomType>) -> W {
        let dir = test_dir::TestDir::new(&format!("callout-settings-{tag}"));
        std::fs::write(dir.join(NOTE), "> [!idea] Mine\n> the body\n").unwrap();
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        app.cfg.cursor_blink = false;
        app.open(Path::new(NOTE), false);
        app.vdata.settings.callout_types = table;
        let mut hl = Headless::new();
        hl.set_size(eframe::egui::Vec2::new(1500.0, 1600.0));
        hl.frames(&mut app, 4);
        W { app, hl, dir }
    }

    fn open_settings(&mut self) {
        self.app.open_settings(SettingsTab::Vault);
        self.hl.frames(&mut self.app, 4);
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

    /// A click on the text painted as `text` (a field's content, the name of a combo box's choice).
    fn click_text(&mut self, text: &str) {
        self.hl.frames(&mut self.app, 2);
        let at = self.hl.text.iter().find(|(t, _)| t == text).unwrap_or_else(|| panic!("no {text:?} painted: {:?}", self.hl.text)).1;
        self.hl.click(&mut self.app, at + eframe::egui::vec2(6.0, 6.0), PointerButton::Primary);
        self.hl.frames(&mut self.app, 3);
    }

    /// Replace the text of the field that shows `old` with `new`.
    fn type_into(&mut self, old: &str, new: &str) {
        self.click_text(old);
        let all = Event::Key { key: Key::A, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::COMMAND };
        self.hl.frame(&mut self.app, vec![all]);
        self.hl.frame(&mut self.app, vec![Event::Text(new.to_string())]);
        self.hl.frames(&mut self.app, 3);
    }

    fn table(&self) -> &[CustomType] {
        &self.app.vdata.settings.callout_types
    }

    fn filled(&self, c: Color32) -> bool {
        self.hl.rects.iter().any(|(_, f)| *f == c)
    }
}

fn idea() -> CustomType {
    CustomType { name: "idea".into(), colour: "#e0a030".into(), icon: "tip".into(), aliases: vec!["lightbulb".into()] }
}

// spec: EDIT-162
#[test]
fn edit_162_add_a_type_name_and_colour_it_and_the_note_behind_follows_and_the_file_has_it() {
    let _g = test_lock();
    set(&[]);
    let mut w = W::new("add", vec![]);
    let note = tokens_of_hue(&crate::theme::palette(), crate::theme::palette().link);
    assert!(w.filled(note.tint), "an unknown word is drawn as a note before the type exists");
    w.open_settings();
    assert!(w.shows("Callout types") && w.shows("Add a type"));
    assert!(w.table().is_empty());
    w.click("Add a type");
    assert_eq!(w.table().len(), 1);
    assert_eq!((w.table()[0].name.as_str(), w.table()[0].icon.as_str(), w.table()[0].aliases.len()), ("type1", "note", 0));
    assert!(w.table()[0].colour.starts_with('#') && w.table()[0].colour.len() == 7, "the link colour as hex: {:?}", w.table()[0].colour);
    w.type_into("type1", "idea");
    w.type_into(&w.table()[0].colour.clone(), "#e0a030");
    assert_eq!((w.table()[0].name.as_str(), w.table()[0].colour.as_str()), ("idea", "#e0a030"));
    let want = tokens_of_hue(&crate::theme::palette(), Color32::from_rgb(0xe0, 0xa0, 0x30));
    assert!(w.filled(want.tint) && w.filled(want.bar), "the note behind the dialog draws the new type at once: {:?}", w.hl.rects);
    // the aliases are typed as words with commas and kept as a list
    w.type_into("aliases, separated by commas", "lightbulb, spark,");
    assert_eq!(w.table()[0].aliases, ["lightbulb", "spark"]);
    // saved with the vault settings (a test window does not write the user's config, so the vault file is saved here)
    w.app.vdata.save().unwrap();
    let file = std::fs::read_to_string(w.dir.join(".shale/settings.json")).unwrap();
    assert!(file.contains("\"callout_types\"") && file.contains("\"idea\"") && file.contains("#e0a030") && file.contains("\"spark\""), "{file}");
    set(&[]);
}

// spec: EDIT-162
#[test]
fn edit_162_a_bad_entry_says_what_is_wrong_and_a_removed_one_is_gone_from_the_note_and_the_file() {
    let _g = test_lock();
    let bad = CustomType { name: "warning".into(), colour: "orange".into(), icon: "rocket".into(), aliases: vec![] };
    let mut w = W::new("bad", vec![idea(), bad]);
    w.open_settings();
    assert!(w.shows("built-in type; the built-in one wins"), "{:?}", w.hl.text);
    assert!(w.shows("#rrggbb or #rgb") && w.shows("not the name of a shape"));
    let good = tokens_of_hue(&crate::theme::palette(), Color32::from_rgb(0xe0, 0xa0, 0x30));
    assert!(w.filled(good.tint), "the good entry works beside the bad one");
    // remove the first (the good one): its note is a note again; two rows have a Remove button, the first is the good one
    let removes: Vec<_> = {
        w.hl.frames(&mut w.app, 2);
        w.hl.text.iter().filter(|(t, _)| t == "Remove").map(|(_, p)| *p).collect()
    };
    assert_eq!(removes.len(), 2);
    let first = removes.iter().min_by(|a, b| a.y.total_cmp(&b.y)).unwrap();
    w.hl.click(&mut w.app, *first + eframe::egui::vec2(10.0, 8.0), PointerButton::Primary);
    w.hl.frames(&mut w.app, 4);
    assert_eq!(w.table().len(), 1);
    assert_eq!(w.table()[0].name, "warning");
    let note = tokens_of_hue(&crate::theme::palette(), crate::theme::palette().link);
    assert!(w.filled(note.tint) && !w.filled(good.tint), "the callout of the removed type is a note");
    w.app.vdata.save().unwrap();
    let file = std::fs::read_to_string(w.dir.join(".shale/settings.json")).unwrap();
    assert!(!file.contains("lightbulb") && file.contains("warning"), "{file}");
    set(&[]);
}

// spec: EDIT-162
#[test]
fn edit_162_a_new_type_gets_a_free_name() {
    let entry = |n: &str| CustomType { name: n.into(), ..CustomType::default() };
    assert_eq!(free_name(&[]), "type1");
    assert_eq!(free_name(&[entry("type1"), entry("TYPE2"), entry("idea")]), "type3");
}

// spec: EDIT-162
#[test]
fn edit_162_the_icon_list_opens_with_the_shapes_and_every_shape_of_it_is_accepted_by_the_checks() {
    let _g = test_lock();
    let mut w = W::new("icon", vec![idea()]);
    w.open_settings();
    assert!(!w.shows("abstract"), "the list is closed");
    w.click_text("tip");
    assert!(w.shows("abstract") && w.shows("warning") && w.shows("todo"), "the list of the shapes is open: {:?}", w.hl.text);
    // what the list offers is what the checks take: each name gives its shape
    assert_eq!(super::callouts::SHAPES.len(), 14);
    for (name, kind) in super::callouts::SHAPES {
        let c = crate::callout::custom::check(&[CustomType { name: "x".into(), colour: "#336699".into(), icon: name.into(), aliases: vec![] }]);
        assert_eq!(c.valid.len(), 1, "{name}: {:?}", c.problems);
        assert_eq!(c.valid[0].1.icon, kind, "{name}");
    }
    set(&[]);
}

// spec: EDIT-162
#[test]
fn edit_162_the_dialog_search_finds_the_table() {
    let hits = super::registry::search("callout", &crate::keys::Keymap::from_overrides_for(&Default::default(), false));
    assert!(hits.iter().any(|h| h.id == "vault.callout_types"));
}
