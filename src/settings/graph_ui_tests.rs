//! Settings → Graph (LINK-065, LINK-066), driven through the whole window: the colour of each note type with its reset, the numbers of the
//! graph, the way in from the graph, and the search over the settings.

use super::registry;
use crate::app::{Modal, Options, SettingsTab, ShaleApp};
use crate::note_types::colours::{chosen, set_chosen};
use crate::ui_test_support::Headless;
use eframe::egui::{PointerButton, Vec2};

struct W {
    app: ShaleApp,
    hl: Headless,
    _dir: test_dir::TestDir,
}

impl W {
    fn new(tag: &str) -> W {
        let dir = test_dir::TestDir::new(&format!("graph-settings-{tag}"));
        std::fs::write(dir.join("Welcome.md"), "# Welcome\n").unwrap();
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        let mut hl = Headless::new();
        hl.set_size(Vec2::new(1500.0, 1600.0));
        hl.frames(&mut app, 4);
        W { app, hl, _dir: dir }
    }

    fn open(&mut self) {
        self.app.open_settings(SettingsTab::Graph);
        self.hl.frames(&mut self.app, 4);
    }

    fn shows(&mut self, text: &str) -> bool {
        self.hl.frames(&mut self.app, 2);
        self.hl.text.iter().any(|(t, _)| t == text)
    }
}

// spec: LINK-065
#[test]
fn link_065_the_graph_tab_lists_every_type_with_its_colour_and_a_reset_that_brings_back_the_scheme() {
    let mut w = W::new("tab");
    assert!(SettingsTab::ALL.contains(&SettingsTab::Graph) && SettingsTab::Graph.label() == "Graph");
    w.open();
    assert!(w.shows("Colours of the note types"));
    for name in ["Notes", "Drawings", "Boards", "Persons", "Mails", "Missing notes", "Other"] {
        assert!(w.shows(name), "{name} has a row: {:?}", w.hl.text);
    }
    assert!(w.app.cfg.note_type_colours.is_empty(), "nothing is chosen until the person chooses");
    // a colour chosen for the first type (Notes): its Reset is the first one that works
    assert!(set_chosen(&mut w.app.cfg.note_type_colours, "note", Some([1, 2, 3])));
    w.hl.frames(&mut w.app, 3);
    let reset = w.hl.find_label_topmost(&mut w.app, "Reset");
    w.hl.click(&mut w.app, reset.center(), PointerButton::Primary);
    w.hl.frames(&mut w.app, 3);
    assert_eq!(chosen(&w.app.cfg.note_type_colours, "note"), None, "Reset brings the colour of the scheme back");
}

// spec: LINK-065
#[test]
fn link_065_the_graph_can_open_settings_on_the_colours_and_a_box_pulses_around_them() {
    let mut w = W::new("open");
    let ctx = w.hl.ctx().clone();
    w.app.open_graph_settings(&ctx);
    w.hl.frames(&mut w.app, 3);
    assert!(matches!(&w.app.modal, Some(Modal::Settings { tab: SettingsTab::Graph, .. })), "Settings is open on the Graph tab");
    assert_eq!(super::anchor::active(&ctx).map(|(id, _)| id).as_deref(), Some("graph.colours"));
}

// spec: LINK-065
#[test]
fn link_065_a_type_of_an_add_on_that_is_off_is_not_listed_and_its_chosen_colour_is_kept() {
    let mut w = W::new("addon");
    assert!(set_chosen(&mut w.app.cfg.note_type_colours, "zammad/ticket", Some([9, 8, 7])));
    w.open();
    assert!(!w.shows("Tickets"), "no add-on is on: no type of one");
    assert_eq!(chosen(&w.app.cfg.note_type_colours, "zammad/ticket"), Some([9, 8, 7]), "kept for when the add-on comes back");
    assert!(w.app.note_type_registry().get("zammad/ticket").is_none());
}

// spec: LINK-066
#[test]
fn link_066_the_numbers_of_the_graph_are_settings_of_the_vault_kept_inside_their_ranges() {
    let mut w = W::new("numbers");
    w.app.vdata.settings.graph_filter.limit_over = 5000;
    w.app.vdata.settings.graph_filter.top = 0;
    w.open();
    assert!(w.shows("Limit the links of a busy note") && w.shows("Notes in the list of the most linked"));
    let f = &w.app.vdata.settings.graph_filter;
    assert_eq!((f.limit_over, f.top), (1000, 1), "a number outside its range is brought into it");
    assert!(f.years_off.is_empty() && f.months_off.is_empty(), "the filter itself is not touched");
}

// spec: LINK-066
#[test]
fn link_066_the_settings_search_finds_the_graph_section_by_its_name_and_by_what_is_in_it() {
    let w = W::new("search");
    let found = |q: &str| registry::search(q, &w.app.keymap, &[]).into_iter().find(|h| h.id.starts_with("graph.")).map(|h| (h.id, h.tab));
    assert_eq!(found("colours of the note types"), Some(("graph.colours".to_string(), SettingsTab::Graph)));
    assert_eq!(found("colour blind palette").map(|f| f.0).as_deref(), Some("graph.colours"));
    assert_eq!(found("busy note").map(|f| f.0).as_deref(), Some("graph.limit"));
    assert_eq!(found("most linked").map(|f| f.0).as_deref(), Some("graph.top"));
    assert!(registry::entry("graph.colours").is_some_and(|e| !e.help().is_empty()), "the file describes the colours (CFG-009)");
}
