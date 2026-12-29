//! Settings → Vault → Words for attendee lists (CFG-097), through the whole window with real clicks and typing: a damaged value stays
//! in the settings file until the field is edited, and a word that does not work is explained at the field.

use crate::app::{Options, SettingsTab, ShaleApp};
use crate::i18n::tr_args;
use crate::ui_test_support::Headless;
use eframe::egui::{Event, PointerButton, Vec2};
use serde_json::{json, Value};

const HINT: &str = "presence, anwesend";

struct W {
    app: ShaleApp,
    hl: Headless,
    dir: test_dir::TestDir,
}

impl W {
    fn new(tag: &str, stored: &str) -> W {
        let dir = test_dir::TestDir::new(&format!("attendee-words-{tag}"));
        std::fs::create_dir_all(dir.join(".shale")).unwrap();
        std::fs::write(dir.join(".shale/settings.json"), format!("{{\"attendee_words\": {stored}}}")).unwrap();
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        app.cfg.cursor_blink = false;
        let mut hl = Headless::new();
        hl.set_size(Vec2::new(1500.0, 5000.0));
        hl.frames(&mut app, 4);
        app.open_settings(SettingsTab::Vault);
        hl.frames(&mut app, 6);
        W { app, hl, dir }
    }

    fn words(&self) -> Value {
        self.app.vdata.settings.attendee_words.clone()
    }

    fn file(&self) -> String {
        std::fs::read_to_string(self.dir.join(".shale/settings.json")).unwrap()
    }

    fn shows(&self, text: &str) -> bool {
        self.hl.text.iter().any(|(t, _)| t == text)
    }

    /// Type `text` at the end of the field that shows `old`.
    fn type_into(&mut self, old: &str, text: &str) {
        let at = self.hl.text.iter().find(|(t, _)| t == old).unwrap_or_else(|| panic!("no {old:?} painted: {:?}", self.hl.text)).1;
        self.hl.click(&mut self.app, at + eframe::egui::vec2(6.0, 6.0), PointerButton::Primary);
        self.hl.frames(&mut self.app, 3);
        self.hl.frame(&mut self.app, vec![Event::Text(text.to_string())]);
        self.hl.frames(&mut self.app, 3);
    }
}

// spec: CFG-097
#[test]
fn cfg_097_a_damaged_value_stays_in_the_file_until_the_field_is_edited() {
    let mut w = W::new("damaged", "\"presence\"");
    assert_eq!(w.words(), json!("presence"), "looking at the field changes nothing");
    assert!(w.shows(HINT), "the field is empty: {:?}", w.hl.text);
    w.app.vdata.save().unwrap();
    assert!(w.file().contains("\"attendee_words\": \"presence\""), "{}", w.file());
    w.type_into(HINT, "anwesend");
    assert_eq!(w.words(), json!(["anwesend"]), "the person's edit replaces it");
    w.app.vdata.save().unwrap();
    assert!(w.file().contains("\"anwesend\"") && !w.file().contains("\"presence\""), "{}", w.file());
}

// spec: CFG-097
#[test]
fn cfg_097_a_word_that_does_not_work_is_explained_at_the_field() {
    let w = W::new("refused", "[\"ok\", \"note\", \"two words\", \"ok\"]");
    for (key, word) in [("attendee-words-taken", "note"), ("attendee-words-characters", "two words"), ("attendee-words-twice", "ok")] {
        let want = tr_args(key, &[("word", word)]);
        assert!(w.shows(&want), "{want}: {:?}", w.hl.text);
    }
    assert_eq!(w.words(), json!(["ok", "note", "two words", "ok"]), "nothing is written over");
}
