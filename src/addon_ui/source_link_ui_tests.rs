//! "Open in <add-on>" through the whole window (EXT-125, ZAM-126, #1108): a made-up source whose tickets have the address in `url`. The
//! add-on's name is its id with a capital, so the link says "Open in Uisrc…".

#![cfg(test)]

use crate::addon_ui::tests::{tree_path, TAIL, W};
use crate::app::{Action, View};
use crate::config::PropertiesView;
use crate::keys::{Action as KeyAction, Binding};
use eframe::egui::{Event, Key as KeyCode, Modifiers, PointerButton};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const URL: &str = "https://zammad.example/#ticket/zoom/4711";

/// The made-up source: tickets named by `acc` and `tid`, the address in `url`, and a tree view.
fn tail() -> String {
    format!(
        "{TAIL}\n[note_layout]\nidentity_keys = [\"acc\", \"tid\"]\nowned_keys = [\"acc\", \"tid\", \"grp\", \"made\", \"st\", \"ty\", \"url\"]\nsource_url_key = \"url\"\n\
         block_info = \"zammad-article\"\nperson_heading = \"## My notes\"\n\
         [note_layout.view]\ngroup_key = \"grp\"\ngroup_separator = \"::\"\ndate_key = \"made\"\nstate_key = \"st\"\nstate_type_key = \"ty\"\nheader_keys = [\"st\"]\n"
    )
}

fn ticket(tid: u32, url: &str, title: &str) -> String {
    format!("---\nacc: Work\ntid: {tid}\ngrp: Hardware::Printers\nmade: 2026-11-12T12:00:00Z\nst: open\nty: open\nurl: {url}\n---\n# {title}\n\nThe printer is stuck.\n")
}

fn window(tag: &str, id: &'static str) -> W {
    let notes = [
        (tree_path("jam.md"), ticket(1, URL, "Paper jam")),
        (tree_path("bad.md"), ticket(2, "javascript:alert(1)", "Broken link")),
        // a note of no family that has a `url` of its own: it is nobody's ticket
        (PathBuf::from("plain.md"), "---\nurl: https://example.org/\n---\n# Plain\n\nJust a note.\n".to_string()),
    ];
    let mut w = W::with_notes(tag, id, &tail(), &notes.iter().map(|(p, t)| (p.to_str().unwrap(), t.as_str())).collect::<Vec<_>>());
    w.app.cfg.addons.insert(id.into(), json!({"accounts": [{"id": "Work", "name": "Support", "folder": "Tickets"}]}));
    w
}

fn label(id: &str) -> String {
    format!("Open in {}", crate::extension::app::page::name_of(id))
}

/// A pretend browser that notes what it was asked to open.
fn browser() -> (crate::opener::BrowserGuard, Arc<Mutex<Vec<String>>>) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&seen);
    (crate::opener::install_test_browser(Box::new(move |url| sink.lock().unwrap().push(url.to_string()))), seen)
}

fn open_note(w: &mut W, rel: &Path, reading: bool) {
    w.app.actions.push(Action::Open { rel: rel.to_path_buf(), new_tab: true });
    w.hl.frames(&mut w.app, 4);
    assert_eq!(w.active(), View::Note(rel.to_path_buf()));
    let active = w.app.tabbar.active;
    w.app.tabbar.tabs[active].reading = reading;
    w.hl.frames(&mut w.app, 3);
}

/// A click on the text `text`, which is a link or a menu entry that has no accessibility label of its own.
fn click_text(w: &mut W, text: &str) {
    w.hl.frames(&mut w.app, 2);
    let p = w.hl.text.iter().find(|(t, _)| t == text).map(|(_, p)| *p).unwrap_or_else(|| panic!("{text:?} is not drawn: {:?}", w.hl.text));
    w.hl.click(&mut w.app, p + eframe::egui::Vec2::new(8.0, 6.0), PointerButton::Primary);
}

fn y_of(w: &W, text: &str) -> f32 {
    w.hl.text.iter().find(|(t, _)| t.contains(text)).map(|(_, p)| p.y).unwrap_or_else(|| panic!("{text:?} is not drawn: {:?}", w.hl.text))
}

// spec: EXT-125
#[test]
fn ext_125_the_link_is_at_the_top_of_the_note_in_both_views_and_opens_the_address() {
    let (_guard, opened) = browser();
    let mut w = window("srclink", "uisrcone");
    let jam = tree_path("jam.md");
    let text = std::fs::read_to_string(w.vault_dir().join(&jam)).unwrap();
    let link = label("uisrcone");
    for reading in [false, true] {
        open_note(&mut w, &jam, reading);
        // whatever the properties look like, the link is there, above the text of the note and below its title
        for view in PropertiesView::ALL {
            w.app.cfg.properties_in_editor = view;
            w.app.cfg.properties_in_reader = view;
            assert!(w.shows(&link), "{reading} {view:?}: {:?}", w.hl.text);
            assert!(w.shows("The printer is stuck."), "{reading} {view:?}: the text is drawn too");
            assert!(y_of(&w, &link) < y_of(&w, "The printer is stuck."), "{reading} {view:?}: the link is above the text");
        }
        // a click opens the address, exactly as written, with its `#`
        opened.lock().unwrap().clear();
        click_text(&mut w, &link);
        assert_eq!(*opened.lock().unwrap(), [URL], "{reading}");
    }
    // nothing was written into the note, and the click did not touch it
    assert_eq!(std::fs::read_to_string(w.vault_dir().join(&jam)).unwrap(), text);
    assert_eq!(w.app.notes.get(&jam).map(|d| (d.text.as_str(), d.dirty)), Some((text.as_str(), false)), "the text is the file's text and nobody changed it");
    // the link is read once for the note, not for every frame
    let before = w.app.addon_ui.source.parsed;
    w.hl.frames(&mut w.app, 10);
    assert_eq!(w.app.addon_ui.source.parsed, before, "the cache holds while the note and the add-ons stay");
}

// spec: EXT-125
#[test]
fn ext_125_a_note_of_no_family_a_switched_off_add_on_and_a_bad_address_show_no_link() {
    let (_guard, opened) = browser();
    let mut w = window("srcnone", "uisrctwo");
    let link = label("uisrctwo");
    // a note that has a `url` but is nobody's ticket, and a ticket whose address is no web address
    for rel in [PathBuf::from("plain.md"), tree_path("bad.md")] {
        for reading in [false, true] {
            open_note(&mut w, &rel, reading);
            assert!(!w.shows(&link), "{rel:?} {reading}: {:?}", w.hl.text);
        }
    }
    assert!(opened.lock().unwrap().is_empty());
    // the ticket has it while the add-on is on, and not when it is off; on again it is back
    let jam = tree_path("jam.md");
    open_note(&mut w, &jam, false);
    assert!(w.shows(&link));
    w.app.cfg.enabled_addons.clear();
    w.hl.frames(&mut w.app, 4);
    assert!(!w.shows(&link), "the add-on is off: {:?}", w.hl.text);
    w.app.cfg.enabled_addons = vec!["uisrctwo".to_string()];
    w.hl.frames(&mut w.app, 4);
    assert!(w.shows(&link), "and on again");
    // a change of the address in the note is followed
    let changed = ticket(1, "https://zammad.example/#ticket/zoom/1", "Paper jam");
    std::fs::write(w.vault_dir().join(&jam), changed).unwrap();
    w.app.actions.push(Action::Rescan);
    w.hl.frames(&mut w.app, 6);
    opened.lock().unwrap().clear();
    click_text(&mut w, &link);
    assert_eq!(*opened.lock().unwrap(), ["https://zammad.example/#ticket/zoom/1"]);
}

// spec: EXT-125
#[test]
fn ext_125_the_pane_and_the_tree_menu_open_the_address_of_the_item() {
    let (_guard, opened) = browser();
    let mut w = window("srcpane", "uisrcthree");
    let link = label("uisrcthree");
    w.open_view("ticket");
    w.click("Hardware");
    w.click("Printers");
    assert!(w.shows("Paper jam") && w.shows("Broken link"), "{:?}", w.hl.text);
    assert!(w.shows("Choose a ticket to read it here."), "no item is chosen, so the pane has no button");
    // the right-click menu of an item: Open ticket as note, and Open in <add-on> when the item has an address
    let p = w.hl.find_label(&mut w.app, "Paper jam").center();
    w.hl.click(&mut w.app, p, PointerButton::Secondary);
    assert!(w.shows("Open ticket as note") && w.shows(&link), "{:?}", w.hl.text);
    click_text(&mut w, &link);
    assert_eq!(*opened.lock().unwrap(), [URL]);
    // an item whose address is no web address has the first entry only
    let p = w.hl.find_label(&mut w.app, "Broken link").center();
    w.hl.click(&mut w.app, p, PointerButton::Secondary);
    assert!(w.shows("Open ticket as note") && !w.shows(&link), "{:?}", w.hl.text);
    w.click("Open ticket as note");
    assert_eq!(w.active(), View::Note(tree_path("bad.md")));
    // the button of the pane, beside Open ticket as note
    let i = w.app.tabbar.tabs.iter().position(|t| matches!(t.view, View::Source(_))).expect("the view's tab");
    w.app.tabbar.active = i;
    w.hl.frames(&mut w.app, 3);
    w.click("Paper jam");
    assert!(w.shows("Open ticket as note") && w.shows(&link), "{:?}", w.hl.text);
    opened.lock().unwrap().clear();
    click_text(&mut w, &link);
    assert_eq!(*opened.lock().unwrap(), [URL]);
    // an item without a usable address has no button, only the one that opens it as a note
    w.click("Broken link");
    assert!(w.shows("Open ticket as note") && !w.shows(&link), "{:?}", w.hl.text);
}

// spec: EXT-125
#[test]
fn ext_125_the_command_opens_the_address_of_the_open_note_and_says_so_for_another() {
    let (_guard, opened) = browser();
    let mut w = window("srccmd", "uisrcfour");
    // an action of the key registry with no default key, which is definable like the buttons of a note
    let def = crate::keys::defs().find(|d| d.id == "note.open_source").expect("note.open_source is a definable action");
    assert_eq!((def.action, def.scope), (KeyAction::NoteOpenSource, crate::keys::Scope::NoteView));
    assert!(crate::keys::Keymap::for_os(false).bindings(def.action).is_empty() && crate::keys::Keymap::for_os(true).bindings(def.action).is_empty(), "no default key");
    w.app.keymap.set(KeyAction::NoteOpenSource, Binding::parse("Alt+Z").unwrap()).unwrap();
    let chord = |w: &mut W| {
        let m = Modifiers::ALT;
        w.hl.frame(&mut w.app, vec![Event::ModifiersChanged(m), Event::Key { key: KeyCode::Z, physical_key: None, pressed: true, repeat: false, modifiers: m }, Event::Text("z".into())]);
        w.hl.frame(&mut w.app, vec![Event::ModifiersChanged(Modifiers::NONE)]);
        w.hl.frames(&mut w.app, 3);
    };
    open_note(&mut w, &tree_path("jam.md"), false);
    chord(&mut w);
    assert_eq!(*opened.lock().unwrap(), [URL], "the key opens the ticket");
    opened.lock().unwrap().clear();
    // the reading view too
    open_note(&mut w, &tree_path("jam.md"), true);
    chord(&mut w);
    assert_eq!(*opened.lock().unwrap(), [URL]);
    opened.lock().unwrap().clear();
    // another note: a short message, nothing is opened
    for rel in [PathBuf::from("plain.md"), tree_path("bad.md")] {
        open_note(&mut w, &rel, false);
        chord(&mut w);
        assert!(opened.lock().unwrap().is_empty(), "{rel:?}");
        assert!(w.shows("This note has no address in its source"), "{rel:?}: {:?}", w.hl.text);
    }
    // the same through the method the key calls, on a view that is no note
    w.open_view("ticket");
    w.app.open_note_source();
    assert!(opened.lock().unwrap().is_empty());
}
