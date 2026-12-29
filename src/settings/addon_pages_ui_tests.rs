//! The page of each add-on below Settings → Add-ons (EXT-230 to EXT-236, #1093), driven through the whole window: the tab list with a dimmed, indented page per
//! add-on, the Add-ons page that only lists them, the sections of a page, the page of an add-on that is off or not installed, the search, the openers and the
//! stored settings. The add-ons are the fixture of `extension::app::testkit`: `paper` is downloaded (its manifest has what a test adds), `zammad` ships.

use super::addon_tabs::{self, ordered, PageEntry, PageState};
use super::{addon_fields, addon_page, registry, SettingsTab};
use crate::app::{Modal, Options, ShaleApp};
use crate::config::text::to_toml_with;
use crate::extension::accounts::{model, Account};
use crate::extension::app::testkit::{paper_sink, with_manifest, with_settings, Fixture, PAPER_ACCOUNTS, PAPER_SETTINGS, PAPER_SETTINGS_REFUSED};
use crate::ui_test_support::Headless;
use eframe::egui::{self, Color32, PointerButton, Pos2};
use serde_json::json;

struct W {
    app: ShaleApp,
    hl: Headless,
    _dir: test_dir::TestDir,
    _fixture_dir: test_dir::TestDir,
}

impl W {
    /// A window on a vault with the add-ons of `f`, `enabled` of them switched on, and Settings on `tab`.
    fn new(tag: &str, f: Fixture, enabled: &[&str], tab: SettingsTab) -> W {
        let dir = test_dir::TestDir::new(&format!("addon-pages-{tag}"));
        std::fs::write(dir.join("A.md"), "# A\n").unwrap();
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        let Fixture { app: addons, dir: fixture_dir, .. } = f;
        app.addons_app = addons;
        app.cfg.enabled_addons = enabled.iter().map(|s| s.to_string()).collect();
        let mut hl = Headless::new();
        hl.set_size(eframe::egui::Vec2::new(1500.0, 3000.0));
        hl.frames(&mut app, 4);
        app.open_settings(tab);
        hl.frames(&mut app, 4);
        W { app, hl, _dir: dir, _fixture_dir: fixture_dir }
    }

    fn shows(&mut self, text: &str) -> bool {
        self.hl.frames(&mut self.app, 3);
        self.hl.text.iter().any(|(t, _)| t.contains(text))
    }

    fn click(&mut self, label: &str) {
        let r = self.hl.labels(&mut self.app, label).into_iter().next().unwrap_or_else(|| panic!("no {label:?} on screen"));
        self.hl.click(&mut self.app, r.left_center() + egui::vec2(8.0, 0.0), PointerButton::Primary);
        self.hl.frames(&mut self.app, 3);
    }

    /// The place of the tab of the list that is called `label`: the leftmost thing with this label.
    fn tab(&mut self, label: &str) -> egui::Rect {
        self.hl.labels(&mut self.app, label).into_iter().min_by(|a, b| a.min.x.total_cmp(&b.min.x)).unwrap_or_else(|| panic!("no tab {label:?}: {:?}", self.hl.text))
    }

    /// The tab the dialog is on.
    fn current(&self) -> Option<SettingsTab> {
        match &self.app.modal {
            Some(Modal::Settings { tab, .. }) => Some(*tab),
            _ => None,
        }
    }

    /// The colour the tab list paints `label` in (the leftmost text with it).
    fn tab_color(&mut self, label: &str) -> Color32 {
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
        found.into_iter().min_by(|a, b| a.0.x.total_cmp(&b.0.x)).unwrap_or_else(|| panic!("no tab {label:?} painted")).1
    }
}

fn entry(id: &str, name: &str) -> PageEntry {
    PageEntry { id: id.to_string(), name: name.to_string(), state: PageState::On }
}

/// The tail of a manifest with settings, an account form and a sink, as the page of an add-on shows all of them.
fn everything() -> String {
    format!("{PAPER_SETTINGS}{PAPER_ACCOUNTS}{}", paper_sink())
}

// spec: EXT-230
#[test]
fn ext_230_the_pages_are_in_the_order_of_the_names_without_case_a_missing_name_is_the_id_and_equal_names_go_by_id() {
    let listed = ordered(vec![entry("zeta", "zeta"), entry("b", "Beta"), entry("Alpha", "Alpha"), entry("a", "beta"), entry("mid", "Mid")]);
    let ids: Vec<&str> = listed.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, ["Alpha", "a", "b", "mid", "zeta"], "case ignored, then the id: {listed:?}");
    // the list of an installed set: a manifest without a name shows the id as written, with the state of the switch; the page of the web clipper is among them (EXT-237)
    let f = with_manifest("pages-model", "paper", "name = \"Aardvark\"", "");
    let enabled = vec!["paper".to_string()];
    let pages = addon_tabs::list(&f.app, &enabled);
    assert_eq!(
        pages.iter().map(|p| (p.id.as_str(), p.name.as_str(), p.state)).collect::<Vec<_>>(),
        [
            ("paper", "Aardvark", PageState::On),
            ("shale.excalidraw", "Excalidraw", PageState::On),
            ("shale.feeds", "Feeds", PageState::On),
            ("shale.mail", "Mail", PageState::On),
            ("shale.paperless", "Paperless", PageState::On),
            ("shale.publishing", "Publishing", PageState::On),
            ("shale.sync", "Sync", PageState::On),
            ("shale.web-clipper", "Web clipper", PageState::On),
            ("zammad", "zammad", PageState::Off)
        ]
    );
    // a page is one tab per id: two keys of one id are the same tab, whatever the name
    assert_eq!(SettingsTab::Addon(addon_tabs::AddonKey::named("paper", "A")), SettingsTab::Addon(addon_tabs::AddonKey::named("paper", "B")));
    assert_ne!(SettingsTab::addon("paper"), SettingsTab::addon("zammad"));
}

// spec: EXT-230, IMM-011, NBX-010
#[test]
fn ext_230_the_tab_list_has_an_indented_page_for_each_add_on_directly_below_add_ons_and_the_fixed_tabs_stay() {
    let f = with_manifest("pages-list", "paper", "name = \"Aardvark\"", "");
    let mut w = W::new("list", f, &["paper"], SettingsTab::Addons);
    let (addons, aard, zam) = (w.tab("Add-ons"), w.tab("Aardvark"), w.tab("zammad"));
    let (notifications, vim, editor) = (w.tab("Notifications"), w.tab("Vim"), w.tab("Editor"));
    assert!(addons.min.y < aard.min.y && aard.min.y < zam.min.y && zam.min.y < notifications.min.y, "the pages stand between Add-ons and Notifications, by name: {addons:?} {aard:?} {zam:?} {notifications:?}");
    assert!(aard.min.x > addons.min.x && zam.min.x > addons.min.x, "indented like Vim: {aard:?} {zam:?} {addons:?}");
    assert!(vim.min.x > editor.min.x && (notifications.min.x - addons.min.x).abs() < 0.5, "the fixed tabs are where they were");
    // clicking a page shows it
    w.click("zammad");
    assert!(matches!(w.current(), Some(SettingsTab::Addon(k)) if k.id() == "zammad"), "{:?}", w.current());
}

// spec: EXT-231, IMM-011, NBX-010
#[test]
fn ext_231_the_add_ons_page_lists_the_add_on_with_its_switch_and_a_link_and_none_of_its_fields_or_accounts() {
    let mut w = W::new("add-ons", with_settings("pages-231", &everything()), &["paper"], SettingsTab::Addons);
    for text in ["paper 1.2.0", "From: downloaded", "It may:", "In this vault:", "Open the page of paper", "on its own page below Add-ons"] {
        assert!(w.shows(text), "{text:?} is on the Add-ons page: {:?}", w.hl.text);
    }
    for text in ["Fetch documents", "Sync minutes", "Accounts of Paper", "Add account", "Test sink", "Settings of the paper add-on."] {
        assert!(!w.shows(text), "{text:?} is not on the Add-ons page any more: {:?}", w.hl.text);
    }
    // the link jumps to the page, which has them
    w.click("Open the page of paper");
    assert!(matches!(w.current(), Some(SettingsTab::Addon(k)) if k.id() == "paper"));
    assert!(w.shows("Fetch documents") && w.shows("Accounts of Paper") && w.shows("Add account"), "{:?}", w.hl.text);
}

// spec: EXT-232, IMM-011, NBX-010
#[test]
fn ext_232_the_page_has_its_sections_in_order_from_the_manifest_and_a_changed_field_is_written_as_before() {
    let mut w = W::new("sections", with_settings("pages-232", &everything()), &["paper"], SettingsTab::addon("paper"));
    for text in ["Version 1.2.0", "Switch and permissions:", "Settings of the paper add-on.", "Fetch documents", "Accounts of Paper", "Test sink", "Push notes of this vault"] {
        assert!(w.shows(text), "{text:?} is on the page: {:?}", w.hl.text);
    }
    let y = |w: &W, text: &str| w.hl.text.iter().find(|(t, _)| t.contains(text)).map(|(_, p)| p.y).unwrap_or_else(|| panic!("{text:?} is not painted"));
    let (status, settings, accounts, sink) = (y(&w, "Version 1.2.0"), y(&w, "Fetch documents"), y(&w, "Accounts of Paper"), y(&w, "Test sink"));
    assert!(status < settings && settings < accounts && accounts < sink, "status, settings, accounts, sink: {status} {settings} {accounts} {sink}");
    // the way back to the switch
    w.click("Settings → Add-ons");
    assert_eq!(w.current(), Some(SettingsTab::Addons));
    // a field changed on the page is written to [addons.<id>] as before (EXT-236)
    w.app.open_settings(SettingsTab::addon("paper"));
    w.click("Fetch documents");
    assert_eq!(w.app.cfg.addons["paper"]["enabled"], json!(false));
    // an add-on with nothing to configure still has its page, and says so
    let mut w = W::new("nothing", with_settings("pages-232-none", ""), &["zammad"], SettingsTab::addon("zammad"));
    assert!(w.shows("zammad has no settings.") && w.shows("Version "), "{:?}", w.hl.text);
}

// spec: EXT-232
#[test]
fn ext_232_a_refused_schema_shows_its_reason_on_the_page_and_not_on_the_add_ons_page() {
    let mut w = W::new("refused", with_settings("pages-232-refused", PAPER_SETTINGS_REFUSED), &["paper"], SettingsTab::addon("paper"));
    assert!(w.shows("The settings of Paper are not available:"), "{:?}", w.hl.text);
    w.app.open_settings(SettingsTab::Addons);
    assert!(!w.shows("are not available"), "{:?}", w.hl.text);
}

// spec: EXT-233
#[test]
fn ext_233_a_switched_off_add_on_is_dimmed_shows_the_enable_note_and_its_fields_read_only_and_switching_on_makes_them_editable() {
    let mut w = W::new("off", with_settings("pages-233", PAPER_SETTINGS), &["zammad"], SettingsTab::addon("paper"));
    assert_ne!(w.tab_color("paper"), w.tab_color("zammad"), "the tab of the add-on that is off is dimmed, the other is not");
    for text in ["paper is switched off.", "Click here to enable paper", "Fetch documents", "Sync minutes"] {
        assert!(w.shows(text), "{text:?}: {:?}", w.hl.text);
    }
    // read-only: a click on the switch of a field changes nothing
    w.click("Fetch documents");
    assert!(w.app.cfg.addons.is_empty(), "{:?}", w.app.cfg.addons);
    // the button of the note switches it on: the tab is undimmed and the fields are editable
    w.click("Click here to enable paper");
    assert_eq!(w.app.cfg.enabled_addons, ["paper".to_string(), "zammad".to_string()]);
    assert_eq!(w.tab_color("paper"), w.tab_color("Notifications"), "undimmed: the colour of an ordinary tab");
    assert!(!w.shows("is switched off."), "{:?}", w.hl.text);
    w.click("Fetch documents");
    assert_eq!(w.app.cfg.addons["paper"]["enabled"], json!(false));
}

// spec: EXT-233
#[test]
fn ext_233_an_add_on_of_the_index_only_is_listed_dimmed_and_its_page_says_to_install_it_with_no_fields() {
    let mut f = with_settings("pages-233-index", PAPER_SETTINGS);
    f.app.offer("ghost", "Ghost");
    let mut w = W::new("index", f, &["paper"], SettingsTab::addon("ghost"));
    assert_ne!(w.tab_color("Ghost"), w.tab_color("Notifications"), "dimmed");
    for text in ["Ghost is not installed.", "Click here to install Ghost"] {
        assert!(w.shows(text), "{text:?}: {:?}", w.hl.text);
    }
    assert!(!w.shows("Fetch documents"), "no fields: the manifest is not known");
    // the button is there and off: installing from the signed list is not built yet (EXT-027)
    assert!(w.app.cfg.enabled_addons == ["paper".to_string()] && !w.app.addons_app.is_installed("ghost"));
}

// spec: EXT-234
#[test]
fn ext_234_the_search_finds_the_fields_of_a_page_by_label_and_description_names_the_page_also_when_the_add_on_is_off() {
    let f = with_settings("pages-234", &everything());
    let mut w = W::new("search", f, &[], SettingsTab::Vault);
    let keymap = crate::keys::Keymap::from_overrides_for(&w.app.cfg.keybindings, false);
    let mut extras = addon_fields::extras(&w.app.addons_app, &w.app.cfg.addons);
    extras.extend(super::sink_fields::extras(&w.app.addons_app, &w.app.vdata.settings));
    extras.extend(addon_page::extras(&w.app.addons_app, &w.app.cfg.enabled_addons));
    let find = |q: &str| registry::search(q, &keymap, &extras);
    // by label, in an add-on that is switched off, and the result names the add-on's page
    let hit = find("fetch documents").into_iter().find(|h| h.id == "addons.paper.enabled").expect("found while the add-on is off");
    assert_eq!(hit.tab, SettingsTab::addon("paper"));
    // by description, by the name of the add-on, by a label of the account form and by the sink
    assert!(find("minutes between").iter().any(|h| h.id == "addons.paper.sync_minutes"));
    assert!(find("paper").iter().any(|h| h.id == "addon-page.paper.status" && h.tab == SettingsTab::addon("paper")), "the name finds the page");
    assert!(find("queries").iter().any(|h| h.id == "addon-accounts.paper" && h.tab == SettingsTab::addon("paper")));
    assert!(find("test sink").iter().any(|h| h.id == "sinks.paper.push" && h.tab == SettingsTab::addon("paper")));
    // picking it shows the page and starts the pulse on the field
    w.app.open_settings(hit.tab);
    super::anchor::start(w.hl.ctx(), &hit.id);
    w.hl.frames(&mut w.app, 3);
    assert_eq!(super::anchor::active(w.hl.ctx()).map(|a| a.0).as_deref(), Some("addons.paper.enabled"));
    assert!(w.shows("Fetch documents"), "the dimmed page is shown");
}

// spec: EXT-234
#[test]
fn ext_234_a_name_of_the_index_finds_its_page_a_refused_schema_has_no_fields_to_find() {
    let mut f = with_settings("pages-234-index", PAPER_SETTINGS_REFUSED);
    f.app.offer("ghost", "Ghost");
    let w = W::new("search-index", f, &["paper"], SettingsTab::Vault);
    let keymap = crate::keys::Keymap::from_overrides_for(&w.app.cfg.keybindings, false);
    let mut extras = addon_fields::extras(&w.app.addons_app, &w.app.cfg.addons);
    extras.extend(addon_page::extras(&w.app.addons_app, &w.app.cfg.enabled_addons));
    assert!(registry::search("ghost", &keymap, &extras).iter().any(|h| h.id == "addon-page.ghost.status" && h.tab == SettingsTab::addon("ghost")));
    assert!(addon_fields::extras(&w.app.addons_app, &w.app.cfg.addons).is_empty(), "a field that is not drawn is never found");
    assert!(registry::search("fraction", &keymap, &extras).is_empty());
}

// spec: EXT-235
#[test]
fn ext_235_open_addon_page_lands_on_the_page_and_on_the_section_and_an_id_that_is_not_installed_lands_on_the_add_ons_page_with_a_line() {
    let mut w = W::new("open", with_settings("pages-235", &everything()), &["paper"], SettingsTab::Vault);
    w.app.open_addon_page("paper", None);
    w.hl.frames(&mut w.app, 3);
    assert!(matches!(w.current(), Some(SettingsTab::Addon(k)) if k.id() == "paper"));
    w.app.open_addon_page("paper", Some("accounts"));
    w.hl.frames(&mut w.app, 3);
    assert!(matches!(w.current(), Some(SettingsTab::Addon(k)) if k.id() == "paper"));
    assert_eq!(super::anchor::active(w.hl.ctx()).map(|a| a.0).as_deref(), Some("addon-page.paper.accounts"), "the section pulses");
    // the template hint of the menu is one of the openers: its action names the add-on
    w.app.open_settings(SettingsTab::Vault);
    w.app.actions.push(crate::app::Action::SetUpTemplateAddon("paper".to_string()));
    w.hl.frames(&mut w.app, 3);
    assert!(matches!(w.current(), Some(SettingsTab::Addon(k)) if k.id() == "paper"), "the hint lands on the page: {:?}", w.current());
    // an id that is not installed: the Add-ons page and the plain line, no failure
    w.app.open_addon_page("gone-away", None);
    assert!(w.shows("Gone away is not installed"), "{:?}", w.hl.text);
    assert_eq!(w.current(), Some(SettingsTab::Addons));
    // moving off the Add-ons page takes the line with it
    w.app.open_settings(SettingsTab::Editor);
    w.hl.frames(&mut w.app, 3);
    w.app.open_settings(SettingsTab::Addons);
    assert!(!w.shows("Gone away is not installed"), "{:?}", w.hl.text);
}

// spec: EXT-235
#[test]
fn ext_235_the_page_settings_was_last_on_falls_back_to_the_add_ons_page_when_the_add_on_is_gone() {
    let mut w = W::new("last", with_settings("pages-235-last", PAPER_SETTINGS), &["paper"], SettingsTab::addon("paper"));
    w.hl.frames(&mut w.app, 3);
    let last = super::last_tab(w.hl.ctx());
    assert_eq!(last, SettingsTab::addon("paper"), "remembered by its id");
    // the add-on is removed while Settings is closed
    w.app.modal = None;
    let other = with_manifest("pages-235-other", "other", "", "");
    w.app.addons_app = other.app;
    w.app.open_settings(last);
    w.hl.frames(&mut w.app, 3);
    assert_eq!(w.current(), Some(SettingsTab::Addons), "quietly the Add-ons page");
    // (the fixed tabs open as before)
    w.app.open_settings(SettingsTab::Editor);
    w.hl.frames(&mut w.app, 3);
    assert_eq!(w.current(), Some(SettingsTab::Editor));
    drop(other.dir);
}

// spec: EXT-236
#[test]
fn ext_236_drawing_the_pages_changes_no_stored_setting_and_the_ids_of_the_settings_stay() {
    let mut w = W::new("stored", with_settings("pages-236", &everything()), &["paper"], SettingsTab::Vault);
    w.app.cfg.addons.insert("paper".into(), json!({ "sync_minutes": 30, "mode": "full" }));
    let schema = w.app.addons_app.manifest("paper").and_then(|m| m.account_schema).expect("the manifest has an account form");
    let mut account = Account::new(&schema);
    account.id = "Docs".into();
    account.name = "Docs".into();
    account.url = "https://paper.example.com".into();
    model::upsert(&mut w.app.cfg.addons, "paper", account);
    let sections = w.app.addons_app.settings.registry();
    let before = to_toml_with(&w.app.cfg, &sections);
    assert!(before.contains("[addons.paper]") && before.contains("[[addons.paper.accounts]]"), "{before}");
    // every page is drawn, nothing is edited, nothing is written
    for tab in [SettingsTab::Addons, SettingsTab::addon("paper"), SettingsTab::addon("zammad"), SettingsTab::Addon(crate::settings::addon_tabs::PUBLISHING)] {
        w.app.open_settings(tab);
        w.hl.frames(&mut w.app, 4);
    }
    assert_eq!(to_toml_with(&w.app.cfg, &sections), before, "no migration, no write");
    // a file from before is read and written back unchanged
    let (read, _) = crate::config::Config::parse_text(&before).expect("the file reads");
    assert_eq!(to_toml_with(&read, &sections), before);
    // the ids of the settings keep their `<group>.<name>`: the rows of the table, and the anchors of the fields
    assert!(registry::entry("addons.list").is_some_and(|e| e.tab == SettingsTab::Addons) && registry::entry("addons.needs").is_some());
    let extras = addon_fields::extras(&w.app.addons_app, &w.app.cfg.addons);
    assert!(extras.iter().any(|e| e.id == "addons.paper.sync_minutes" && e.tab == SettingsTab::addon("paper")));
    assert!(super::sink_fields::extras(&w.app.addons_app, &w.app.vdata.settings).iter().any(|e| e.id == "sinks.paper.push"));
}

// spec: EXT-240
#[test]
fn ext_240_the_status_lists_the_links_that_were_refused_with_their_reason_the_first_eight_and_a_count() {
    let tail: String = (0..10).map(|n| format!("\n[[links]]\nplace = \"nowhere.{n}\"\nlabel = \"Bad{n}\"\n")).collect();
    let mut w = W::new("p240", with_manifest("pages-240", "paper", "", &tail), &["paper"], SettingsTab::addon("paper"));
    assert!(w.shows("Links not shown:"), "{:?}", w.hl.text);
    assert!(w.shows("Bad0: the place \"nowhere.0\" is not one this Shale has"), "{:?}", w.hl.text);
    assert!(w.shows("Bad7:") && !w.shows("Bad8:"), "the first eight: {:?}", w.hl.text);
    assert!(w.shows("and 2 more"), "{:?}", w.hl.text);
    assert!(w.shows("Switch and permissions:"), "the add-on's page is there all the same");
    // an add-on whose links are all fine shows no such list
    let mut ok = W::new("p240-ok", with_manifest("pages-240-ok", "paper", "", "\n[[links]]\nplace = \"view.chat\"\nlabel = \"Fine\"\n"), &["paper"], SettingsTab::addon("paper"));
    assert!(ok.shows("Switch and permissions:") && !ok.shows("Links not shown"), "{:?}", ok.hl.text);
}

const ENGINE: &str = "\n[[engines]]\nid = \"typst\"\nname = \"Typst\"\noutput = \"pdf\"\naccepts = \"typst\"\nlimits = { wall_seconds = 60, max_pages = 2000, max_bytes = 536870912 }\n";

// spec: EXT-221
#[test]
fn ext_221_the_page_of_an_add_on_with_an_engine_shows_the_engine_disabled_with_the_reason_when_its_helper_does_not_speak_engines() {
    // (the helper of the fixture says hello without the protocol feature `engines`)
    let mut w = W::new("engine", with_manifest("pages-engine", "paper", "name = \"Paper\"", ENGINE), &["paper"], SettingsTab::addon("paper"));
    crate::ui_test_support::poll_until("the check of the engine has ended", || w.shows("Typst is disabled"));
    assert!(w.shows("do not fit") && w.shows("Check Typst"), "the reason of EXT-030 and the button to ask again: {:?}", w.hl.text);
    // an add-on that is switched off is not asked: its page says it is off, the engine has no line
    let mut off = W::new("engine-off", with_manifest("pages-engine-off", "paper", "name = \"Paper\"", ENGINE), &[], SettingsTab::addon("paper"));
    assert!(off.shows("Paper is switched off") && !off.shows("Typst is disabled") && !off.shows("Check Typst"), "{:?}", off.hl.text);
}

// spec: BOOK-033
#[test]
fn book_033_open_setting_lands_on_the_tab_of_the_entry_and_pulses_its_row() {
    let mut w = W::new("open-setting", with_settings("pages-book-033", &everything()), &["paper"], SettingsTab::Vault);
    w.app.open_setting(crate::pdf::export_dialog::NUMBER_HEADINGS_SETTING);
    w.hl.frames(&mut w.app, 3);
    assert_eq!(w.current(), Some(SettingsTab::Editor));
    assert_eq!(super::anchor::active(w.hl.ctx()).map(|a| a.0).as_deref(), Some("editor.numbered_headings"), "the row pulses");
}

// spec: BOOK-033
#[test]
fn book_033_the_link_of_the_line_in_the_dialog_of_a_board_opens_settings_at_the_setting() {
    let mut w = W::new("board-link", with_settings("pages-book-033-board", &everything()), &[], SettingsTab::Vault);
    w.app.cfg.numbered_headings = false;
    w.app.modal = None;
    // the dialog of a board is made at another place than the others (`open_export_board_dialog`) and shown by the same frame as theirs
    std::fs::write(w._dir.join("Sprint.md"), "---\ntype: board\nauthor: Ada\n---\n# Sprint\n\n## Todo\nquery: status:todo\n").unwrap();
    w.app.vault.as_mut().unwrap().rescan();
    w.app.open_export_dialog(std::path::Path::new("Sprint.md"));
    w.hl.frames(&mut w.app, 4);
    assert!(matches!(&w.app.modal, Some(Modal::Export(d)) if d.book.as_ref().is_some_and(|b| b.board)), "the dialog of the board is open");
    // the dialog is centred and sizes itself over a few frames, so every control moves for a while: wait until none has moved for several frames
    let (mut last, mut still) = (None, 0);
    for _ in 0..400 {
        w.hl.frames(&mut w.app, 1);
        let now = match &w.app.modal {
            Some(Modal::Export(d)) if d.book.as_ref().is_none_or(|b| b.can_export()) => Some(d.rects.clone()),
            _ => None,
        };
        still = if now.is_some() && now == last { still + 1 } else { 0 };
        if still >= 8 {
            break;
        }
        last = now;
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let link_rect = |w: &W| match &w.app.modal {
        Some(Modal::Export(d)) => d.rects.iter().find(|r| r.0 == "numbering-setting").map(|r| r.1).unwrap_or_else(|| panic!("no link in the dialog: {:?}", d.rects.iter().map(|r| &r.0).collect::<Vec<_>>())),
        _ => panic!("the export dialog is not open"),
    };
    // the pointer over the link first, then the click where the link is
    let at = link_rect(&w).center();
    w.hl.frame(&mut w.app, vec![eframe::egui::Event::PointerMoved(at)]);
    w.hl.frames(&mut w.app, 3);
    let link = link_rect(&w);
    w.hl.click(&mut w.app, link.center(), PointerButton::Primary);
    w.hl.frames(&mut w.app, 4);
    let state = match &w.app.modal {
        Some(Modal::Export(d)) => format!("the export dialog is still open, asked {:?}", d.open_setting_asked),
        Some(_) => "another dialog".to_string(),
        None => "no dialog".to_string(),
    };
    assert_eq!(w.current(), Some(SettingsTab::Editor), "Settings at the Editor tab: {state}");
    assert_eq!(super::anchor::active(w.hl.ctx()).map(|a| a.0).as_deref(), Some("editor.numbered_headings"));
}

/// The labels of the built-in pages with words each of them showed while it was a tab of its own.
const BUILT_IN_SHOWS: [(addon_tabs::AddonKey, &[&str], &str); 5] = [
    (addon_tabs::SYNC, &["Git sync"], "sync."),
    (addon_tabs::PUBLISHING, &["Publish this vault as a website"], "publishing."),
    (addon_tabs::MAIL, &["Mail accounts…", "Fetch new mail every"], "mail."),
    (addon_tabs::FEEDS, &["Feed accounts…", "Look for new posts every", "Post search index"], "social."),
    (addon_tabs::PAPERLESS, &["Address"], "paperless."),
];

// spec: EXT-453
#[test]
fn ext_453_no_add_on_that_ships_with_shale_has_a_top_level_tab_too() {
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("crates");
    let mut add_ons = Vec::new();
    for entry in std::fs::read_dir(crates).expect("the crates") {
        let manifest = entry.expect("a crate").path().join("manifest.toml");
        let Ok(text) = std::fs::read_to_string(&manifest) else { continue };
        let table: toml::Table = text.parse().unwrap_or_else(|e| panic!("{}: {e}", manifest.display()));
        for key in ["id", "name"] {
            add_ons.extend(table.get(key).and_then(|v| v.as_str()).map(str::to_lowercase));
        }
    }
    assert!(add_ons.iter().any(|a| a == "matrix") && add_ons.iter().any(|a| a == "latex"), "the manifests were read: {add_ons:?}");
    for tab in SettingsTab::ALL {
        let label = tab.label().to_lowercase();
        // Calendar is the calendars of every kind, not the CalDAV add-on (#1587)
        assert!(label == "calendar" || !add_ons.contains(&label), "{label:?} is a tab at the top and an add-on");
    }
    let mut labels: Vec<&str> = SettingsTab::ALL.iter().map(|t| t.label()).chain(addon_tabs::BUILT_IN.iter().map(|k| SettingsTab::Addon(*k).label())).collect();
    let all = labels.len();
    labels.sort_unstable();
    labels.dedup();
    assert_eq!(labels.len(), all, "a page is listed once: {labels:?}");
}

// spec: EXT-454
#[test]
fn ext_454_the_built_in_services_have_pages_below_add_ons_that_are_never_dimmed_and_the_add_ons_page_does_not_list_them() {
    let f = with_manifest("pages-454-list", "paper", "name = \"Aardvark\"", "");
    let mut w = W::new("p454-list", f, &[], SettingsTab::Addons);
    let ids: Vec<String> = addon_tabs::list(&w.app.addons_app, &w.app.cfg.enabled_addons).into_iter().filter(|p| addon_tabs::is_host(&p.id)).map(|p| p.id).collect();
    assert_eq!(ids, ["shale.excalidraw", "shale.feeds", "shale.mail", "shale.paperless", "shale.publishing", "shale.sync", "shale.web-clipper"], "by name");
    let (addons, notifications) = (w.tab("Add-ons"), w.tab("Notifications"));
    let plain = w.tab_color("Vault");
    for name in ["Excalidraw", "Feeds", "Mail", "Paperless", "Publishing", "Sync"] {
        let tab = w.tab(name);
        assert!(tab.min.y > addons.min.y && tab.max.y < notifications.max.y && tab.min.x > addons.min.x, "{name} stands indented below Add-ons: {tab:?}");
        assert_eq!(w.tab_color(name), plain, "{name} is not dimmed");
        assert!(!w.shows(&format!("Open the page of {name}")), "{name} is no add-on of the Add-ons page");
    }
    assert!(w.shows("also hold services built into Shale"), "{:?}", w.hl.text);
}

// spec: EXT-454, EXT-236
#[test]
fn ext_454_each_built_in_page_shows_what_its_tab_showed_and_the_search_finds_it() {
    let mut w = W::new("p454-pages", with_manifest("pages-454", "paper", "", ""), &[], SettingsTab::Vault);
    let sections = w.app.addons_app.settings.registry();
    let before = to_toml_with(&w.app.cfg, &sections);
    for (key, words, ids) in BUILT_IN_SHOWS {
        let tab = SettingsTab::Addon(key);
        w.app.open_settings(tab);
        for text in words {
            assert!(w.shows(text), "{tab:?}: {text:?} in {:?}", w.hl.text);
        }
        assert_eq!(w.current(), Some(tab));
        // the page Settings was last on is the same page, not the Add-ons page as for an add-on that is gone
        let last = super::last_tab(w.hl.ctx());
        w.app.modal = None;
        w.app.open_settings(last);
        w.hl.frames(&mut w.app, 3);
        assert_eq!(w.current(), Some(tab), "remembered");
        let rows: Vec<&registry::Entry> = registry::ENTRIES.iter().filter(|e| e.id.starts_with(ids)).collect();
        assert!(!rows.is_empty() && rows.iter().all(|e| e.tab == tab), "the rows of {ids} are on {tab:?}");
    }
    assert_eq!(to_toml_with(&w.app.cfg, &sections), before, "drawing the pages writes no setting");
    let keymap = crate::keys::Keymap::from_overrides_for(&Default::default(), false);
    let found = registry::search("history of versions", &keymap, &[]);
    assert!(found.iter().any(|h| h.tab == SettingsTab::Addon(addon_tabs::SYNC)), "the history of the vault is found on Sync");
}

// spec: EXT-232, CAL-047
#[test]
fn ext_232_what_were_the_matrix_and_latex_tabs_and_the_caldav_addresses_are_on_the_add_ons_pages_once() {
    let f = crate::extension::app::testkit::first_party("pages-232-first");
    let mut w = W::new("first-party", f, &["matrix", "latex"], SettingsTab::Calendar);
    w.app.cfg.calendars.push(crate::calendar::store::CalendarSource {
        id: "c".into(),
        name: "Work".into(),
        color: "#336699".into(),
        enabled: true,
        sync_minutes: 15,
        kind: crate::calendar::store::SourceKind::Caldav { url: "https://dav.example.com/".into(), username: "ada".into(), password: Default::default() },
    });
    assert!(w.shows("Calendars…") && !w.shows("Your other addresses"), "{:?}", w.hl.text);
    for (key, words) in [(addon_tabs::MATRIX, &["Send a message with", "Add demo account"][..]), (addon_tabs::LATEX, &["Which TeX is used"][..]), (addon_tabs::CALDAV, &["Your other addresses"][..])] {
        w.app.open_settings(SettingsTab::Addon(key));
        w.hl.frames(&mut w.app, 4);
        for text in words {
            assert!(w.shows(text), "{key:?}: {text:?} in {:?}", w.hl.text);
            let painted = w.hl.text.iter().filter(|(t, _)| t == text).count();
            assert!(painted <= 1, "{key:?}: {text:?} is there once");
        }
    }
}

// spec: EXT-233, EXT-236
#[test]
fn ext_236_a_switched_off_add_on_keeps_the_stored_values_of_what_moved_to_its_page() {
    let f = crate::extension::app::testkit::first_party("pages-236-off");
    let mut w = W::new("moved-off", f, &[], SettingsTab::Vault);
    w.app.cfg.chat_accounts = vec![crate::chat::fake::entry()];
    w.app.cfg.calendar.calendar_own_addresses.insert("ada@dav.example.com".into(), vec!["team@example.com".into()]);
    w.app.cfg.tex.repository = "https://mirror.example.com/texlive".into();
    let sections = w.app.addons_app.settings.registry();
    let before = to_toml_with(&w.app.cfg, &sections);
    for key in [addon_tabs::MATRIX, addon_tabs::LATEX, addon_tabs::CALDAV] {
        w.app.open_settings(SettingsTab::Addon(key));
        w.hl.frames(&mut w.app, 4);
        assert_eq!(w.current(), Some(SettingsTab::Addon(key)), "the page of an add-on that is off stays");
    }
    assert_eq!(to_toml_with(&w.app.cfg, &sections), before);
    let (read, _) = crate::config::Config::parse_text(&before).expect("the file reads");
    assert_eq!(to_toml_with(&read, &sections), before);
}

// spec: EXT-235, EXT-234
#[test]
fn ext_235_the_openers_of_the_former_tabs_open_the_add_on_page_and_say_so_when_there_is_none() {
    let f = crate::extension::app::testkit::first_party("pages-235-open");
    let mut w = W::new("openers", f, &["matrix"], SettingsTab::Vault);
    w.app.modal = None;
    w.app.chat_ask(crate::chat::view::Ask::Accounts);
    w.hl.frames(&mut w.app, 3);
    assert_eq!(w.current(), Some(SettingsTab::Addon(addon_tabs::MATRIX)));
    // a build without the add-on
    let mut none = W::new("openers-none", with_manifest("pages-235-none", "paper", "", ""), &[], SettingsTab::Vault);
    none.app.modal = None;
    none.app.chat_ask(crate::chat::view::Ask::Accounts);
    assert!(none.shows("is not installed"), "{:?}", none.hl.text);
    assert_eq!(none.current(), Some(SettingsTab::Addons));
    // and the search finds no setting of a page that is not listed
    let keymap = crate::keys::Keymap::from_overrides_for(&Default::default(), false);
    assert!(registry::search("demo account", &keymap, &[]).iter().any(|h| h.tab == SettingsTab::Addon(addon_tabs::MATRIX)), "the row exists");
    for (app, listed) in [(&mut w, true), (&mut none, false)] {
        app.app.open_settings(SettingsTab::Vault);
        app.hl.frames(&mut app.app, 3);
        app.app.open_setting("chat.accounts");
        app.hl.frames(&mut app.app, 3);
        assert_eq!(app.current() == Some(SettingsTab::Addon(addon_tabs::MATRIX)), listed);
    }
}

// spec: EXT-235
#[test]
fn ext_235_no_text_names_a_tab_that_moved_below_add_ons() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut folders = vec![root.join("src"), root.join("i18n"), root.join("crates"), root.join("docs").join("userguide")];
    let old: Vec<String> = ["→", "->"].iter().flat_map(|arrow| ["Sync", "Publishing", "Mail", "Feeds", "Matrix", "Chat", "Paperless", "LaTeX"].iter().map(move |tab| format!("Settings {arrow} {tab}"))).collect();
    let mut wrong = Vec::new();
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).expect("a folder of the repository") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                folders.push(path);
            } else if let Ok(text) = std::fs::read_to_string(&path) {
                // (this test writes the old words itself)
                if !path.ends_with("addon_pages_ui_tests.rs") {
                    wrong.extend(old.iter().filter(|o| text.contains(o.as_str())).map(|o| format!("{}: {o}", path.display())));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

// spec: EXT-234
#[test]
fn ext_234_the_search_field_finds_no_setting_of_a_page_that_is_not_listed() {
    let with = crate::extension::app::testkit::first_party("pages-234-listed");
    let without = with_manifest("pages-234-unlisted", "paper", "", "");
    for (tag, fixture, listed) in [("field-listed", with, true), ("field-unlisted", without, false)] {
        let mut w = W::new(tag, fixture, &[], SettingsTab::Vault);
        let key = |pressed, key, modifiers| eframe::egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers };
        for event in [key(true, egui::Key::F, egui::Modifiers::COMMAND), key(false, egui::Key::F, egui::Modifiers::COMMAND), eframe::egui::Event::Text("matrix element rooms demo".to_string())] {
            w.hl.frame(&mut w.app, vec![event]);
            w.hl.frames(&mut w.app, 2);
        }
        assert_eq!(w.shows("Matrix accounts and saving chats"), listed, "{tag}: {:?}", w.hl.text);
    }
}
