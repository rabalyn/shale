//! EXT-144 in the whole window, headless (DEV-012): the Import dialog shows a button for the importer of an installed add-on, the button opens the
//! importer's own dialog, and the importer of an add-on that is switched off is marked off, says why, and does not open.

use super::drops_tests::W;
use super::importer::open_dialog_of;
use super::Modal;
use crate::extension::app::testkit::{linux, quick, VERSION};
use crate::extension::app::{AddonsApp, Env};
use crate::extension::package::installer::{installer, Kind};
use crate::extension::package::store::Store;
use crate::importers::testkit::{FakeLaunchers, MANIFEST};
use crate::ui_test_support::Headless;
use eframe::egui::{PointerButton, Pos2};
use std::sync::Arc;
use test_dir::TestDir;

/// The window with the made-up add-on `wiki` (one importer) installed.
fn window_with_the_add_on(tag: &str, dir: &TestDir) -> W {
    let (data, shipped) = (dir.join("data"), dir.join("shipped"));
    std::fs::create_dir_all(&data).unwrap();
    std::fs::create_dir_all(&shipped).unwrap();
    std::fs::write(shipped.join(linux().helper_name("wiki")), b"#!/bin/sh\n").unwrap();
    std::fs::write(shipped.join("shale-source-wiki.toml"), MANIFEST).unwrap();
    let mut w = W::new(tag);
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

// spec: EXT-144
#[test]
fn ext_144_the_import_dialog_shows_the_importer_button_and_it_opens_the_importers_dialog() {
    let dir = TestDir::new("importer-ui-on");
    let mut w = window_with_the_add_on("importer-ui-on", &dir);
    w.app.cfg.enabled_addons = vec!["wiki".into()];
    assert_eq!(w.app.importer_entries(), [("wiki/import".to_string(), "Import a wiki…".to_string(), None)]);
    open_import_dialog(&mut w);
    let at = button(&w);
    w.hl.click(&mut w.app, at, PointerButton::Primary);
    w.frames(3);
    // the importer's dialog took the place of the Import dialog, with the importer of the manifest
    let open = w.app.modal.as_ref().and_then(open_dialog_of).expect("the importer's dialog is open");
    assert_eq!(open.importer.key(), "wiki/import");
    assert!(open.folder.is_empty() && open.source.is_empty() && !open.is_running());
    assert!(!w.dialog_open());
}

// spec: EXT-144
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
    // asking the window to open it all the same does not open it either, and says why
    assert!(w.app.open_importer("wiki/import"));
    assert!(w.app.modal.as_ref().and_then(open_dialog_of).is_none());
    // switched on, it opens
    w.app.cfg.enabled_addons = vec!["wiki".into()];
    assert!(w.app.open_importer("wiki/import"));
    assert!(w.app.modal.as_ref().and_then(open_dialog_of).is_some());
}

/// The importer's dialog open over the sidebar search, and the place of its field "Into a new folder of the vault".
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
    let label = *w.hl.labels(&mut w.app, "Into a new folder of the vault").first().expect("the dialog draws the label of the field");
    let field = w.hl.text_boxes(&mut w.app).into_iter().find(|b| b.min.y > label.min.y).expect("the field under the label");
    (w, field)
}

// spec: NAV-080
#[test]
fn nav_080_a_click_into_a_field_of_a_dialog_keeps_the_keyboard_there_with_the_search_open() {
    let dir = TestDir::new("importer-focus-type");
    let (mut w, field) = importer_over_the_search("importer-focus-type", &dir);
    let search = eframe::egui::Id::unique("search-input");
    w.hl.click(&mut w.app, field.center(), PointerButton::Primary);
    w.hl.frame(&mut w.app, vec![eframe::egui::Event::Text("Wiki import".into())]);
    w.frames(5);
    let open = w.app.modal.as_ref().and_then(open_dialog_of).expect("the importer's dialog is open");
    assert_eq!(open.folder, "Wiki import", "the text landed in the field of the dialog");
    assert_eq!(w.app.search.query, "", "…and not in the search box");
    assert!(!w.hl.ctx().memory(|m| m.has_focus(search)), "the search box did not take the keyboard back");
    // a paste (Ctrl+V reaches the window as this event) goes into the same field
    w.hl.frame(&mut w.app, vec![eframe::egui::Event::Paste(" 2".into())]);
    w.frames(5);
    let open = w.app.modal.as_ref().and_then(open_dialog_of).expect("the importer's dialog is open");
    assert_eq!(open.folder, "Wiki import 2", "the paste landed in the field of the dialog");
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
    w.app.modal.as_ref().and_then(open_dialog_of).expect("the importer's dialog is open").folder.clone()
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
    assert_eq!(dialog_field(&w), "Pasted", "the pasted text landed in the field of the dialog");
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
