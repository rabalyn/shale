//! The links of the add-ons drawn at the host's places (EXT-239 to EXT-242, #1240), driven through the whole window: each place draws its links while its
//! surface is open, a click opens the add-on's page at the link's section, an add-on that is off or only in the index shows a dimmed link that leads to
//! its page with the note of EXT-187. The add-ons are the fixture of `extension::app::testkit`: `paper` is downloaded and its manifest has the links.

use super::SettingsTab;
use crate::app::{Modal, Options, ShaleApp, View};
use crate::extension::app::testkit::{with_manifest, Fixture};
use crate::ui_test_support::Headless;
use eframe::egui::{self, Color32, PointerButton, Pos2};
use shale_source_protocol::{read_links, Place};

/// One link of `paper` in each place, the one of the Import page and the one of the Add-ons page at a section.
const LINKS: &str = "\n[[links]]\nplace = \"settings.import\"\nlabel = \"Paper import\"\nsection = \"status\"\n[[links]]\nplace = \"dialog.import\"\nlabel = \"Paper in the dialog\"\nsection = \"status\"\n[[links]]\nplace = \"dialog.new-note\"\nlabel = \"Paper note\"\n[[links]]\nplace = \"view.chat\"\nlabel = \"Paper chat\"\n[[links]]\nplace = \"settings.addons\"\nlabel = \"Paper accounts\"\nsection = \"status\"\n";

struct W {
    app: ShaleApp,
    hl: Headless,
    _dir: test_dir::TestDir,
    _fixture_dir: test_dir::TestDir,
}

impl W {
    /// A window on a vault with the add-ons of `f`, `enabled` of them switched on.
    fn new(tag: &str, f: Fixture, enabled: &[&str]) -> W {
        let dir = test_dir::TestDir::new(&format!("addon-links-{tag}"));
        std::fs::write(dir.join("A.md"), "# A\n").unwrap();
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        let Fixture { app: addons, dir: fixture_dir, .. } = f;
        app.addons_app = addons;
        app.cfg.enabled_addons = enabled.iter().map(|s| s.to_string()).collect();
        let mut hl = Headless::new();
        hl.set_size(eframe::egui::Vec2::new(1500.0, 3000.0));
        hl.frames(&mut app, 4);
        W { app, hl, _dir: dir, _fixture_dir: fixture_dir }
    }

    /// A window whose `paper` has the links of every place, named Aardvark.
    fn paper(tag: &str, enabled: &[&str]) -> W {
        W::new(tag, with_manifest(&format!("links-ui-{tag}"), "paper", "name = \"Aardvark\"", LINKS), enabled)
    }

    fn shows(&mut self, text: &str) -> bool {
        self.hl.frames(&mut self.app, 3);
        self.hl.text.iter().any(|(t, _)| t.contains(text))
    }

    fn click(&mut self, label: &str) {
        let r = self.hl.labels(&mut self.app, label).into_iter().next().unwrap_or_else(|| panic!("no {label:?} on screen: {:?}", self.hl.text));
        self.hl.click(&mut self.app, r.left_center() + egui::vec2(8.0, 0.0), PointerButton::Primary);
        self.hl.frames(&mut self.app, 3);
    }

    /// Whether Settings is on the page of add-on `id`.
    fn on_the_page_of(&self, id: &str) -> bool {
        matches!(&self.app.modal, Some(Modal::Settings { tab: SettingsTab::Addon(k), .. }) if k.id() == id)
    }

    /// The colour `label` is painted in (the leftmost text with it), and where.
    fn colour(&mut self, label: &str) -> (Pos2, Color32) {
        fn walk(shape: &egui::Shape, label: &str, out: &mut Vec<(Pos2, Color32)>) {
            match shape {
                egui::Shape::Text(t) if t.galley.text() == label => out.extend(t.galley.job.sections.first().map(|s| (t.pos, s.format.color))),
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, label, out)),
                _ => {}
            }
        }
        let out = self.hl.frame(&mut self.app, vec![]);
        let mut found = Vec::new();
        out.shapes.iter().for_each(|c| walk(&c.shape, label, &mut found));
        found.into_iter().min_by(|a, b| a.0.x.total_cmp(&b.0.x)).unwrap_or_else(|| panic!("no {label:?} painted"))
    }

    fn open_import_dialog(&mut self) {
        self.app.modal = Some(Modal::Import(Box::new(crate::import::dialog::ImportDialog::new(vec![], vec![], String::new(), String::new(), None, false))));
        self.hl.frames(&mut self.app, 3);
    }
}

// spec: EXT-239
#[test]
fn ext_239_each_place_draws_its_links_only_while_its_surface_is_open() {
    let mut w = W::paper("places", &["paper"]);
    for text in ["Paper import", "Paper in the dialog", "Paper chat", "Paper accounts"] {
        assert!(!w.shows(text), "{text:?} is not drawn while no surface of its place is open");
    }
    w.app.open_settings(SettingsTab::Import);
    assert!(w.shows("More ways to import") && w.shows("Paper import"), "settings.import: {:?}", w.hl.text);
    assert!(!w.shows("Paper in the dialog") && !w.shows("Paper chat"), "a place draws only its own links");
    w.app.open_settings(SettingsTab::Addons);
    assert!(w.shows("Paper accounts"), "settings.addons, in the row of the add-on: {:?}", w.hl.text);
    w.open_import_dialog();
    assert!(w.shows("More ways to import") && w.shows("Paper in the dialog"), "dialog.import: {:?}", w.hl.text);
    w.app.modal = None;
    w.app.show_view(View::chat(None), true);
    assert!(w.shows("Paper chat"), "view.chat: {:?}", w.hl.text);
    // (dialog.new-note is drawn by the menu of the file list, `link_row::tests::ext_239_the_new_note_menu_*`: it gets this list)
    let labels: Vec<String> = w.app.addon_links(Place::DialogNewNote).items.into_iter().map(|i| i.label).collect();
    assert_eq!(labels, ["Paper note"]);
}

// spec: EXT-241
#[test]
fn ext_241_a_click_on_a_link_opens_the_page_of_its_add_on_at_the_section_in_every_place() {
    let mut w = W::paper("click", &["paper"]);
    w.app.open_settings(SettingsTab::Import);
    w.hl.frames(&mut w.app, 3);
    w.click("Paper import");
    assert!(w.on_the_page_of("paper"), "the Import page's link opens the page");
    assert_eq!(super::anchor::active(w.hl.ctx()).map(|a| a.0).as_deref(), Some("addon-page.paper.status"), "at its section");
    // the Import dialog's link (the dialog gives way to Settings, as the importer's button did)
    w.app.modal = None;
    w.open_import_dialog();
    w.click("Paper in the dialog");
    assert!(w.on_the_page_of("paper"), "{:?}", w.app.modal.as_ref().map(|_| "a dialog"));
    // the chat view's link
    w.app.modal = None;
    w.app.show_view(View::chat(None), true);
    w.hl.frames(&mut w.app, 3);
    w.click("Paper chat");
    assert!(w.on_the_page_of("paper"));
    // the link in the row of the add-on on the Add-ons page
    w.app.open_settings(SettingsTab::Addons);
    w.hl.frames(&mut w.app, 3);
    w.click("Paper accounts");
    assert!(w.on_the_page_of("paper"));
    assert_eq!(super::anchor::active(w.hl.ctx()).map(|a| a.0).as_deref(), Some("addon-page.paper.status"));
}

// spec: EXT-241
#[test]
fn ext_241_the_links_of_two_add_ons_are_in_the_order_of_their_names_and_an_add_on_that_is_removed_takes_its_link_with_it() {
    let mut f = with_manifest("links-ui-order", "paper", "name = \"Mid\"", LINKS);
    let one = |label: &str| read_links(&[serde_json::json!({"place": "settings.import", "label": label})], None).accepted;
    f.app.offer_with_links("zeta", "Zeta", one("Zeta import"));
    f.app.offer_with_links("alpha", "Alpha", one("Alpha import"));
    let program = f.data.join("shale").join("addon-programs").join("paper");
    let mut w = W::new("order", f, &["paper"]);
    w.app.open_settings(SettingsTab::Import);
    w.hl.frames(&mut w.app, 3);
    let x = |w: &mut W, label: &str| w.colour(label).0.x;
    let (alpha, mid, zeta) = (x(&mut w, "Alpha import"), x(&mut w, "Paper import"), x(&mut w, "Zeta import"));
    assert!(alpha < mid && mid < zeta, "by the name of the add-on: {alpha} {mid} {zeta}");
    // the links are read again as the add-ons change: the add-on is removed while the window runs and its link goes (EXT-241)
    std::fs::remove_dir_all(&program).unwrap();
    w.app.addons_app.installer_changed();
    assert!(!w.shows("Paper import"), "no add-on, no link: {:?}", w.hl.text);
    assert!(w.shows("Alpha import") && w.shows("Zeta import"), "the links of the index stay");
}

// spec: EXT-242
#[test]
fn ext_242_a_link_of_an_add_on_that_is_off_is_dimmed_and_leads_to_its_page_with_the_note_to_enable_it() {
    let mut w = W::paper("off", &["paper"]);
    w.app.open_settings(SettingsTab::Import);
    w.hl.frames(&mut w.app, 3);
    let weak = w.hl.ctx().global_style().visuals.weak_text_color();
    let on = w.colour("Paper import").1;
    assert_ne!(on, weak, "a link of an add-on that is on has the colour of a link");
    w.app.cfg.enabled_addons.clear();
    w.hl.frames(&mut w.app, 2);
    assert_eq!(w.colour("Paper import").1, weak, "the link of an add-on that is off is dimmed");
    assert!(w.shows("Paper import"), "and still drawn, never silently missing");
    w.click("Paper import");
    assert!(w.on_the_page_of("paper"));
    assert!(w.shows("Aardvark is switched off.") && w.shows("Click here to enable Aardvark"), "the note of EXT-187 with \"enable\": {:?}", w.hl.text);
}

// spec: EXT-242
#[test]
fn ext_242_a_link_of_an_add_on_of_the_index_only_is_dimmed_and_leads_to_its_page_with_the_note_to_install_it() {
    let mut f = with_manifest("links-ui-index", "paper", "", "");
    f.app.offer_with_links("ghost", "Ghost", read_links(&[serde_json::json!({"place": "settings.import", "label": "Ghost import"}), serde_json::json!({"place": "on.the.moon", "label": "Far away"})], None).accepted);
    let mut w = W::new("index", f, &["paper"]);
    w.app.open_settings(SettingsTab::Import);
    w.hl.frames(&mut w.app, 3);
    assert_eq!(w.colour("Ghost import").1, w.hl.ctx().global_style().visuals.weak_text_color(), "dimmed");
    assert!(!w.shows("Far away"), "an entry of an unknown place was ignored");
    w.click("Ghost import");
    assert!(w.on_the_page_of("ghost"));
    assert!(w.shows("Ghost is not installed.") && w.shows("Click here to install Ghost"), "{:?}", w.hl.text);
}

// spec: EXT-240
#[test]
fn ext_240_a_place_draws_eight_links_and_the_line_and_n_more_opens_settings_add_ons() {
    let many: Vec<serde_json::Value> = (1..=10).map(|n| serde_json::json!({"place": "settings.import", "label": format!("Extra {n:02}")})).collect();
    let mut f = with_manifest("links-ui-more", "paper", "", "");
    f.app.offer_with_links("ghost", "Ghost", read_links(&many, None).accepted);
    let mut w = W::new("more", f, &["paper"]);
    w.app.open_settings(SettingsTab::Import);
    assert!(w.shows("Extra 01") && w.shows("Extra 04"), "the entries of one add-on are cut at four a place (EXT-240): {:?}", w.hl.text);
    assert!(!w.shows("Extra 05") && !w.shows("and 1 more"), "four is all an add-on gets in a place; the rest was refused with its reason");
    // eight of two add-ons are drawn and the rest is counted
    let mut f = with_manifest("links-ui-more2", "paper", "", "");
    let four = |p: &str| (1..=4).map(|n| serde_json::json!({"place": "settings.import", "label": format!("{p} {n}")})).collect::<Vec<_>>();
    for (id, name) in [("a1", "A1"), ("b2", "B2"), ("c3", "C3")] {
        f.app.offer_with_links(id, name, read_links(&four(name), None).accepted);
    }
    let mut w = W::new("more2", f, &["paper"]);
    w.app.open_settings(SettingsTab::Import);
    assert!(w.shows("B2 4") && !w.shows("C3 1"), "eight links are drawn: {:?}", w.hl.text);
    assert!(w.shows("and 4 more…"), "{:?}", w.hl.text);
    w.click("and 4 more…");
    let tab = match &w.app.modal {
        Some(Modal::Settings { tab, .. }) => Some(*tab),
        _ => None,
    };
    assert_eq!(tab, Some(SettingsTab::Addons));
}
