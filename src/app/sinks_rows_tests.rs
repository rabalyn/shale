//! A list of rows in the settings of a sink (EXT-152), driven through the whole window on the page of the add-on below Settings → Add-ons: the test sink is the `paper` add-on of
//! the add-on fixtures with a sink whose settings are a list of home folders; no real add-on is involved.

use crate::app::{Options, SettingsTab, ShaleApp};
use crate::extension::app::testkit::{paper_sink, with_settings};
use crate::settings::{registry, sink_fields};
use crate::sinks::settings::{self, SinkSettings};
use crate::ui_test_support::Headless;
use eframe::egui::PointerButton;
use serde_json::{json, Value};

struct W {
    app: ShaleApp,
    hl: Headless,
    _dir: test_dir::TestDir,
    _fixture_dir: test_dir::TestDir,
}

impl W {
    fn new(tag: &str) -> W {
        let dir = test_dir::TestDir::new(&format!("sinks-rows-{tag}"));
        std::fs::write(dir.join("A.md"), "# A\n").unwrap();
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        let crate::extension::app::testkit::Fixture { app: addons, dir: fixture_dir, .. } = with_settings(&format!("sinks-rows-{tag}"), &paper_sink());
        app.addons_app = addons;
        app.cfg.enabled_addons.push("paper".to_string());
        settings::write(&mut app.vdata.settings, "paper", "push", &SinkSettings { enabled: true, ..SinkSettings::default() });
        app.open_settings(SettingsTab::addon("paper"));
        let mut hl = Headless::new();
        hl.set_size(eframe::egui::Vec2::new(1500.0, 3000.0));
        hl.settle(&mut app);
        hl.frames(&mut app, 3);
        W { app, hl, _dir: dir, _fixture_dir: fixture_dir }
    }

    fn shows(&mut self, text: &str) -> bool {
        self.hl.frames(&mut self.app, 3);
        self.hl.text.iter().any(|(t, _)| t.contains(text))
    }

    fn click(&mut self, label: &str) {
        // the highest of the buttons with this label: the first row's "Remove" is the one meant
        let r = self.hl.labels(&mut self.app, label).into_iter().next().unwrap_or_else(|| panic!("no {label:?} on screen"));
        self.hl.click(&mut self.app, r.center(), PointerButton::Primary);
        self.hl.frames(&mut self.app, 3);
    }

    /// The list of homes the vault holds for the sink.
    fn saved(&self) -> Value {
        settings::read(&self.app.vdata.settings, "paper", "push").values.get("homes").cloned().unwrap_or(Value::Null)
    }
}

// spec: EXT-152
#[test]
fn ext_152_the_sink_section_adds_and_removes_rows_refuses_a_duplicate_home_and_the_search_finds_a_row() {
    let mut w = W::new("rows");
    assert!(w.shows("Test sink") && w.shows("Add a row") && w.shows("Remove") && w.shows("Row 1") && w.shows("The folders paper reads."), "{:?}", w.hl.text);
    assert_eq!(w.saved(), Value::Null, "nothing is written before the first change: the default list is drawn");
    // adding a row saves the list, the default row and the new one
    w.click("Add a row");
    assert_eq!(w.saved(), json!([{ "home": "Team", "on": true }, { "home": "", "on": true }]));
    // a second empty home is refused with a message on its row, and nothing is saved
    w.click("Add a row");
    assert!(w.shows("Row 3 has the same home folder as row 2"), "{:?}", w.hl.text);
    assert_eq!(w.saved().as_array().map(Vec::len), Some(2));
    // the search finds the field of a row by its number
    let extras = sink_fields::extras(&w.app.addons_app, &w.app.vdata.settings);
    let id = "sinks.paper.push.homes.1.home";
    assert!(extras.iter().any(|e| e.id == id && e.label.contains("row 1") && e.tab == SettingsTab::addon("paper")), "{extras:?}");
    let hits = registry::search("row 1 home folder", &w.app.keymap, &extras);
    assert!(hits.iter().any(|h| h.id == id), "{:?}", hits.iter().map(|h| &h.id).collect::<Vec<_>>());
    // removing the duplicate row saves the accepted list
    w.click("Remove");
    w.click("Remove");
    assert_eq!(w.saved(), json!([{ "home": "", "on": true }]));
    assert!(!w.shows("has the same home folder"));
}

// spec: EXT-140
#[test]
fn ext_140_a_check_that_ended_without_an_answer_is_told_and_the_button_works_again() {
    let mut w = W::new("lost-check");
    let key = "paper/push".to_string();
    w.app.addons_app.sinks.checking.push((key.clone(), crate::busy::Job::without_an_answer()));
    assert!(w.shows("the check stopped unexpectedly"), "{:?}", w.hl.text);
    assert!(!w.app.addons_app.sinks.checking(&key) && !w.shows("Checking the connection"), "nothing runs any more");
    w.app.addons_app.sinks.checked.clear();
    w.click("Check the connection");
    let sinks = &w.app.addons_app.sinks;
    assert!(sinks.checking(&key) || sinks.checked.contains_key(&key), "the button starts the next check");
}
