//! EXT-144 in the whole window, headless (DEV-012): the Import dialog shows a button for the importer of an installed add-on, the button opens the
//! importer's own dialog, and the importer of an add-on that is switched off is marked off, says why, and does not open.

use super::drops_tests::W;
use super::Modal;
use crate::extension::app::testkit::{linux, quick, VERSION};
use crate::extension::app::{AddonsApp, Env};
use crate::extension::package::installer::{installer, Kind};
use crate::extension::package::store::Store;
use crate::importers::testkit::{FakeLaunchers, MANIFEST};
use crate::settings::SettingsTab;
use crate::ui_test_support::Headless;
use eframe::egui::{PointerButton, Pos2};
use std::sync::Arc;
use test_dir::TestDir;

/// The window with the made-up add-on `wiki` (one importer) installed.
fn window_with_the_add_on(tag: &str, dir: &TestDir) -> W {
    window_with_manifest(tag, dir, MANIFEST)
}

/// The same with the manifest `manifest` for `wiki`.
fn window_with_manifest(tag: &str, dir: &TestDir, manifest: &str) -> W {
    let (data, shipped) = (dir.join("data"), dir.join("shipped"));
    std::fs::create_dir_all(&data).unwrap();
    std::fs::create_dir_all(&shipped).unwrap();
    std::fs::write(shipped.join(linux().helper_name("wiki")), b"#!/bin/sh\n").unwrap();
    std::fs::write(shipped.join("shale-source-wiki.toml"), manifest).unwrap();
    let mut w = W::new(tag);
    w.hl.set_size(eframe::egui::Vec2::new(1500.0, 3000.0));
    let launchers = FakeLaunchers { script: Arc::default(), made: Arc::default() };
    w.app.addons_app = AddonsApp::new(Env {
        installer: installer(Kind::InApp, Store::new(data.clone()), linux(), VERSION, shipped),
        launchers: Box::new(launchers),
        allow_experimental: true,
        timing: quick(),
        data_root: data,
        index_save_every: std::time::Duration::ZERO,
    });
    w
}

/// Open the Import dialog (what the sidebar's Import does) and draw it.
fn open_import_dialog(w: &mut W) {
    w.app.modal = Some(Modal::Import(Box::new(crate::import::dialog::ImportDialog::new(vec![], vec![], String::new(), String::new(), None, false))));
    w.frames(3);
}

/// The middle of the importer button of the Import dialog, as the last frame drew it.
fn button(w: &W) -> Pos2 {
    w.dialog().rects.iter().find(|(k, _)| k == "importer-wiki/import").map(|(_, r)| r.center()).expect("the dialog drew the importer's button")
}

/// Whether Settings is open on the page of add-on `id`.
fn on_the_page_of(w: &W, id: &str) -> bool {
    matches!(&w.app.modal, Some(Modal::Settings { tab: SettingsTab::Addon(k), .. }) if k.id() == id)
}

/// Whether the last frame drew `text` (a part of a line is enough).
fn shows(w: &mut W, text: &str) -> bool {
    w.frames(2);
    w.hl.text.iter().any(|(t, _)| t.contains(text))
}

/// The middle of the button or label `label`, as the last frame drew it.
fn at(w: &mut W, label: &str) -> Pos2 {
    w.hl.labels(&mut w.app, label).first().unwrap_or_else(|| panic!("no {label:?} on screen")).center()
}

// spec: EXT-144, EXT-244
#[test]
fn ext_144_the_import_dialog_shows_the_importer_button_and_it_opens_the_importers_page() {
    let dir = TestDir::new("importer-ui-on");
    let mut w = window_with_the_add_on("importer-ui-on", &dir);
    w.app.cfg.enabled_addons = vec!["wiki".into()];
    assert_eq!(w.app.importer_entries(), [("wiki/import".to_string(), "Import a wiki…".to_string(), None)]);
    open_import_dialog(&mut w);
    let at = button(&w);
    w.hl.click(&mut w.app, at, PointerButton::Primary);
    w.frames(3);
    // Settings took the place of the Import dialog, on the page of the importer's add-on, which draws its form
    assert!(on_the_page_of(&w, "wiki"), "the page of the add-on is open");
    assert!(!w.dialog_open());
    let form = w.app.importers.dialog("wiki/import").expect("the page draws the importer's form");
    assert_eq!(form.importer.key(), "wiki/import");
    assert!(form.folder.is_empty() && form.source.is_empty() && !form.is_running());
}

// spec: EXT-144, EXT-244
#[test]
fn ext_144_the_button_of_an_importer_of_a_switched_off_add_on_says_why_and_does_not_open_it() {
    let dir = TestDir::new("importer-ui-off");
    let mut w = window_with_the_add_on("importer-ui-off", &dir);
    assert!(w.app.cfg.enabled_addons.is_empty());
    let entries = w.app.importer_entries();
    assert_eq!(entries.len(), 1);
    assert!(entries[0].2.as_deref().is_some_and(|why| why.contains("is switched off") && why.contains("Settings → Add-ons")), "{entries:?}");
    open_import_dialog(&mut w);
    let at = button(&w);
    w.hl.click(&mut w.app, at, PointerButton::Primary);
    w.frames(3);
    assert!(w.dialog_open(), "the button of an add-on that is off does nothing");
    assert!(w.app.importers.dialog("wiki/import").is_none());
}

// spec: EXT-244
#[test]
fn ext_244_an_importer_without_a_link_keeps_its_button_which_opens_its_page_at_the_import_section_and_no_dialog_of_its_own() {
    let dir = TestDir::new("importer-ui-section");
    let mut w = window_with_the_add_on("importer-ui-section", &dir);
    w.app.cfg.enabled_addons = vec!["wiki".into()];
    open_import_dialog(&mut w);
    assert!(w.dialog().rects.iter().any(|(k, _)| k == "importer-wiki/import"), "the importer's button is in the Import dialog");
    // the button, as the person presses it: the dialog that holds the button is taken out first, so its page takes the dialog's place (#1519: `open_importer`
    // called while the Import dialog is open is refused like any other dialog)
    let at = button(&w);
    w.hl.click(&mut w.app, at, PointerButton::Primary);
    w.frames(3);
    assert!(on_the_page_of(&w, "wiki"));
    assert!(w.app.modal.as_ref().is_some_and(|m| matches!(m, Modal::Settings { .. })), "the only dialog is Settings: the importer has none of its own");
    assert!(!w.app.open_importer("nothing/here"), "a name that is no importer opens nothing");
    // the section of the importer is the one the anchor names
    assert_eq!(w.app.importers_of("wiki").iter().map(|i| i.section()).collect::<Vec<_>>(), ["importer.import"]);
}

/// The manifest of `wiki` with a link in the Import dialog that opens the importer's section (EXT-244).
fn with_the_link() -> String {
    format!("{MANIFEST}[[links]]\nplace = \"dialog.import\"\nlabel = \"Wiki import…\"\nsection = \"importer.import\"\n")
}

// spec: EXT-244
#[test]
fn ext_244_the_import_dialog_with_a_link_shows_it_in_the_row_more_ways_to_import_and_no_button_or_form_of_the_importer() {
    let dir = TestDir::new("importer-ui-link");
    let mut w = window_with_manifest("importer-ui-link", &dir, &with_the_link());
    w.app.cfg.enabled_addons = vec!["wiki".into()];
    assert!(w.app.importer_entries().is_empty(), "the importer of an add-on with a link has no button of its own");
    open_import_dialog(&mut w);
    assert!(shows(&mut w, "More ways to import") && shows(&mut w, "Wiki import…"), "the row and the link: {:?}", w.hl.text);
    assert!(!w.dialog().rects.iter().any(|(k, _)| k.starts_with("importer-")), "no importer button");
    assert!(!shows(&mut w, "Import a wiki…") && !shows(&mut w, "Into a new folder"), "no importer text or form in the dialog");
    // a click opens the add-on's page at the import section, not a dialog
    let link = at(&mut w, "Wiki import…");
    w.hl.click(&mut w.app, link, PointerButton::Primary);
    w.frames(3);
    assert!(on_the_page_of(&w, "wiki") && !w.dialog_open(), "Settings took the place of the dialog");
}

// spec: EXT-244, EXT-242
#[test]
fn ext_244_the_link_of_an_add_on_that_is_off_is_still_the_doorway_and_its_page_says_to_switch_it_on() {
    let dir = TestDir::new("importer-ui-link-off");
    let mut w = window_with_manifest("importer-ui-link-off", &dir, &with_the_link());
    assert!(w.app.cfg.enabled_addons.is_empty() && w.app.importer_entries().is_empty(), "no button, off or on: the link stands for it");
    open_import_dialog(&mut w);
    assert!(shows(&mut w, "Wiki import…"), "the link is drawn dimmed, not missing");
    let link = at(&mut w, "Wiki import…");
    w.hl.click(&mut w.app, link, PointerButton::Primary);
    w.frames(3);
    assert!(on_the_page_of(&w, "wiki"));
    assert!(shows(&mut w, "is switched off"), "the note of EXT-187");
}

// spec: EXT-244
#[test]
fn ext_244_a_dialog_with_no_link_and_no_importer_has_no_row_more_ways_to_import() {
    let dir = TestDir::new("importer-ui-none");
    let bare = MANIFEST.split("[[importers]]").next().unwrap().to_string();
    let mut w = window_with_manifest("importer-ui-none", &dir, &bare);
    w.app.cfg.enabled_addons = vec!["wiki".into()];
    assert!(w.app.importer_entries().is_empty());
    open_import_dialog(&mut w);
    assert!(!shows(&mut w, "More ways to import"), "{:?}", w.hl.text);
}

// spec: EXT-243
#[test]
fn ext_243_the_page_of_the_add_on_shows_the_form_the_manifest_declares() {
    let dir = TestDir::new("importer-page-form");
    let mut w = window_with_the_add_on("importer-page-form", &dir);
    w.app.cfg.enabled_addons = vec!["wiki".into()];
    assert!(w.app.open_importer("wiki/import"));
    w.frames(4);
    for label in ["Read from", "Into a new folder", "Choose folder…", "Choose file…", "Import a wiki…", "Cancel"] {
        assert!(!w.hl.labels(&mut w.app, label).is_empty(), "the page shows {label:?}");
    }
    // a folder that exists is refused as typed, before anything starts
    let (source, existing) = (dir.to_string_lossy().into_owned(), "Sub".to_string());
    let form = w.app.importers.dialog_mut("wiki/import").unwrap();
    (form.source, form.folder) = (source, existing);
    w.frames(2);
    let import = at(&mut w, "Import a wiki…");
    w.hl.click(&mut w.app, import, PointerButton::Primary);
    w.frames(3);
    let form = w.app.importers.dialog("wiki/import").unwrap();
    assert!(!form.is_running() && form.error.as_deref().is_some_and(|e| e.contains("in the vault already")), "{:?}", form.error);
    assert!(shows(&mut w, "in the vault already"), "the refusal is in words on the page");
    // Cancel clears the form
    let cancel = at(&mut w, "Cancel");
    w.hl.click(&mut w.app, cancel, PointerButton::Primary);
    w.frames(3);
    let form = w.app.importers.dialog("wiki/import").unwrap();
    assert!(form.source.is_empty() && form.folder.is_empty() && form.error.is_none());
}

// spec: EXT-243, EXT-233
#[test]
fn ext_243_a_switched_off_add_on_shows_the_note_and_the_form_does_nothing() {
    let dir = TestDir::new("importer-page-off");
    let mut w = window_with_the_add_on("importer-page-off", &dir);
    assert!(w.app.open_importer("wiki/import"), "the page opens: it says how to switch the add-on on");
    w.frames(4);
    assert!(on_the_page_of(&w, "wiki"));
    assert!(shows(&mut w, "is switched off"), "the note of EXT-233");
    let (source, new) = (dir.to_string_lossy().into_owned(), "Fresh".to_string());
    let form = w.app.importers.dialog_mut("wiki/import").unwrap();
    (form.source, form.folder) = (source, new);
    w.frames(2);
    let import = at(&mut w, "Import a wiki…");
    w.hl.click(&mut w.app, import, PointerButton::Primary);
    w.frames(3);
    let form = w.app.importers.dialog("wiki/import").unwrap();
    assert!(!form.is_running() && form.error.is_none() && form.done.is_none(), "Import is off while the add-on is");
}

// spec: EXT-243
#[test]
fn ext_243_without_an_open_vault_the_section_says_so_and_import_is_off() {
    let dir = TestDir::new("importer-page-no-vault");
    let mut w = window_with_the_add_on("importer-page-no-vault", &dir);
    w.app.cfg.enabled_addons = vec!["wiki".into()];
    *w.app.vault = None;
    assert!(w.app.open_importer("wiki/import"));
    w.frames(4);
    assert!(shows(&mut w, "Open a vault first"));
    let (source, new) = (dir.to_string_lossy().into_owned(), "Fresh".to_string());
    let form = w.app.importers.dialog_mut("wiki/import").unwrap();
    (form.source, form.folder) = (source, new);
    w.frames(2);
    let import = at(&mut w, "Import a wiki…");
    w.hl.click(&mut w.app, import, PointerButton::Primary);
    w.frames(3);
    let form = w.app.importers.dialog("wiki/import").unwrap();
    assert!(!form.is_running() && form.error.is_none(), "Import is off without a vault");
}

// spec: EXT-243
#[test]
fn ext_243_no_add_on_is_named_in_the_code_that_draws_the_page() {
    let needle = ["doku", "wiki"].concat();
    for (file, text) in [("app/importer.rs", include_str!("importer.rs")), ("importers/dialog.rs", include_str!("../importers/dialog.rs")), ("settings/addon_page.rs", include_str!("../settings/addon_page.rs"))] {
        assert!(!text.to_lowercase().contains(&needle), "{file} names an add-on");
    }
}

/// The page of the importer open over the sidebar search, and the place of its field "Into a new folder".
fn importer_over_the_search(tag: &str, dir: &TestDir) -> (W, eframe::egui::Rect) {
    let mut w = window_with_the_add_on(tag, dir);
    w.app.cfg.enabled_addons = vec!["wiki".into()];
    w.app.side.left = super::LeftPanel::Search;
    w.app.search.focus = true;
    w.frames(3);
    let search = eframe::egui::Id::unique("search-input");
    assert!(w.hl.ctx().memory(|m| m.has_focus(search)), "the search box takes the keyboard once, when its panel opens");
    assert!(w.app.open_importer("wiki/import"));
    w.frames(3);
    // (a plain label has its text as the accessibility value, not as its label: `labels` looks at both)
    let label = *w.hl.labels(&mut w.app, "Into a new folder").first().expect("the page draws the label of the field");
    let field = w.hl.text_boxes(&mut w.app).into_iter().find(|b| b.min.y > label.min.y).expect("the field under the label");
    (w, field)
}

// spec: NAV-080, EXT-243
#[test]
fn nav_080_a_click_into_a_field_of_a_dialog_keeps_the_keyboard_there_with_the_search_open() {
    let dir = TestDir::new("importer-focus-type");
    let (mut w, field) = importer_over_the_search("importer-focus-type", &dir);
    let search = eframe::egui::Id::unique("search-input");
    w.hl.click(&mut w.app, field.center(), PointerButton::Primary);
    w.hl.frame(&mut w.app, vec![eframe::egui::Event::Text("Wiki import".into())]);
    w.frames(5);
    let open = w.app.importers.dialog("wiki/import").expect("the importer's form is drawn");
    assert_eq!(open.folder, "Wiki import", "the text landed in the field of the page");
    assert_eq!(w.app.search.query, "", "…and not in the search box");
    assert!(!w.hl.ctx().memory(|m| m.has_focus(search)), "the search box did not take the keyboard back");
    // a paste (Ctrl+V reaches the window as this event) goes into the same field
    w.hl.frame(&mut w.app, vec![eframe::egui::Event::Paste(" 2".into())]);
    w.frames(5);
    let open = w.app.importers.dialog("wiki/import").expect("the importer's form is drawn");
    assert_eq!(open.folder, "Wiki import 2", "the paste landed in the field of the page");
    assert_eq!(w.app.search.query, "");
}

/// Click at `p` with `b`, frame by frame, and collect the viewport commands that the frames asked the window system for.
fn click_commands(w: &mut W, p: Pos2, b: PointerButton) -> Vec<eframe::egui::ViewportCommand> {
    let mut commands = vec![];
    for events in [vec![eframe::egui::Event::PointerMoved(p)], vec![Headless::button(p, b, true)], vec![Headless::button(p, b, false)], vec![], vec![], vec![]] {
        let out = w.hl.frame(&mut w.app, events);
        commands.extend(out.viewport_output.values().flat_map(|v| v.commands.iter().cloned()));
    }
    commands
}

/// Right-click the field and click the entry of its menu; the viewport commands of that click.
fn menu_entry(w: &mut W, field: eframe::egui::Rect, entry: &str) -> Vec<eframe::egui::ViewportCommand> {
    click_commands(w, field.center(), PointerButton::Secondary);
    let at = entry_of_the_menu(w, field, entry);
    click_commands(w, at, PointerButton::Primary)
}

/// The middle of the entry of the menu that opened at the field: the one nearest to it (the window has other widgets with the same words).
fn entry_of_the_menu(w: &mut W, field: eframe::egui::Rect, entry: &str) -> Pos2 {
    let near = |r: &eframe::egui::Rect| r.center().distance(field.center());
    w.hl.labels(&mut w.app, entry).iter().min_by(|a, b| near(a).total_cmp(&near(b))).unwrap_or_else(|| panic!("no {entry:?} in the menu")).center()
}

fn dialog_field(w: &W) -> String {
    w.app.importers.dialog("wiki/import").expect("the importer's form is drawn").folder.clone()
}

// spec: NAV-080, NAV-081
#[test]
fn nav_080_a_right_click_on_a_field_of_a_dialog_opens_the_menu_and_paste_goes_into_the_field() {
    use eframe::egui::ViewportCommand;
    let dir = TestDir::new("importer-focus-right");
    let (mut w, field) = importer_over_the_search("importer-focus-right", &dir);
    let search = eframe::egui::Id::unique("search-input");
    // the entry asks the window system to paste and gives the field the keyboard (the window system answers with an
    // `Event::Paste` for the focused field; the headless window has none, so the event is fed here as the backend would)
    let commands = menu_entry(&mut w, field, "Paste");
    assert!(commands.iter().any(|c| matches!(c, ViewportCommand::RequestPaste)), "Paste asks for the clipboard: {commands:?}");
    let focused = w.hl.ctx().memory(|m| m.focused());
    assert!(focused.is_some() && focused != Some(search), "the field has the keyboard, not the search box");
    w.hl.frame(&mut w.app, vec![eframe::egui::Event::Paste("Pasted".into())]);
    w.frames(5);
    assert_eq!(dialog_field(&w), "Pasted", "the pasted text landed in the field of the page");
    assert_eq!(w.app.search.query, "", "…and not in the search box");
    // Select all, then Copy and Cut work on the selection
    let commands = menu_entry(&mut w, field, "Select all");
    assert!(commands.is_empty(), "Select all needs no clipboard: {commands:?}");
    let id = w.hl.ctx().memory(|m| m.focused()).expect("the field keeps the keyboard");
    let range = eframe::egui::text_edit::TextEditState::load(w.hl.ctx(), id).and_then(|s| s.cursor.char_range()).expect("a selection");
    assert_eq!((range.secondary.index.0.min(range.primary.index.0), range.secondary.index.0.max(range.primary.index.0)), (0, 6), "all of the text is selected");
    let commands = menu_entry(&mut w, field, "Copy");
    assert!(commands.iter().any(|c| matches!(c, ViewportCommand::RequestCopy)), "{commands:?}");
    let commands = menu_entry(&mut w, field, "Cut");
    assert!(commands.iter().any(|c| matches!(c, ViewportCommand::RequestCut)), "{commands:?}");
    assert_eq!(w.app.search.query, "");
}

// spec: NAV-080, NAV-081
#[test]
fn nav_080_a_right_click_without_a_selection_leaves_cut_and_copy_off() {
    let dir = TestDir::new("importer-menu-off");
    let (mut w, field) = importer_over_the_search("importer-menu-off", &dir);
    click_commands(&mut w, field.center(), PointerButton::Secondary);
    let cut = entry_of_the_menu(&mut w, field, "Cut");
    let commands = click_commands(&mut w, cut, PointerButton::Primary);
    assert!(commands.is_empty(), "an empty field has nothing to cut: {commands:?}");
    assert_eq!(w.app.search.query, "");
}
