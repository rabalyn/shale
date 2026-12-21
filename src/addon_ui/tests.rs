//! What the host draws for an add-on, through the whole window (EXT-017, EXT-012, EXT-013, EXT-059, EXT-090, EXT-094): a fake add-on
//! (`extension::app::testkit`, an in-process source) has a manifest with families, actions, a compose form and a sign-in flow, and an
//! index that was written before the window started. Each test takes an add-on id of its own: what a wired add-on registers is kept
//! by its id for the whole run, and the tests of a process run side by side (DEV-052).

#![cfg(test)]

use super::register::{Facets, Registered, OPEN, PANEL, SIGN_IN};
use super::sign_in::open_dialog;
use super::view::{open_action, ViewRef};
use crate::app::{Action, Options, RightPanel, ShaleApp, View};
use crate::extension::app::testkit::{with_manifest, Fixture, Script};
use crate::extension::launch::work_dir;
use crate::extension::services::index::{Index, ItemRef};
use crate::extension::services::sign_in::View as Step;
use crate::modal_sources::ModalSource;
use crate::open_sources::OpenOp;
use crate::panel_sources::PanelSource;
use crate::registry::{Key, Payload};
use crate::search_sources::AddonSearch;
use crate::sidebar::Item as SidebarItem;
use crate::ui_test_support::{poll_until, Headless};
use crate::vault_state::SavedTab;
use crate::view_sources::ViewSource;
use eframe::egui::{Event, Key as KeyCode, Modifiers, PointerButton, Vec2};
use serde_json::{json, Value};
use shale_source_protocol::{Changes, Envelope, Family, FieldKind, Item as Entry, Person};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::time::Duration;
use test_dir::TestDir;

const HEAD: &str = "families = [\"ticket\", \"hologram\"]";

/// Actions, a compose form, and a panel: what the manifest of the fake add-on declares.
pub(super) const TAIL: &str = r#"compose = true
[[actions]]
id = "panel"
label = "Panel"
[[actions]]
id = "compose"
label = "New ticket"
[actions.params_schema.properties.subject]
type = "string"
title = "Subject"
[[actions]]
id = "close"
label = "Close ticket"
applies_to = { family = "ticket" }
[actions.params_schema]
required = ["note"]
[actions.params_schema.properties.note]
type = "string"
title = "Note"
[[actions]]
id = "delete"
label = "Delete ticket"
destructive = true
undoable = true
applies_to = { family = "ticket" }
"#;

fn entry(id: &str, family: Family, title: &str) -> Entry {
    Entry {
        id: id.into(),
        collection: "queue".into(),
        family,
        envelope: Envelope { title: title.into(), authors: vec![Person { name: Some("Ann".into()), address: None }], tags: vec!["it".into()], snippet: "It does not print".into(), flags: vec!["open".into()], ..Envelope::default() },
        body: None,
        attachments: vec![],
        payload: None,
    }
}

/// The index file the add-on starts with: two tickets and an item of a family nobody knows.
fn seed(f: &Fixture, id: &str) {
    let mut index = Index::new();
    index.apply(&Changes {
        account: "a".into(),
        collection: "queue".into(),
        upserts: vec![entry("t1", Family::Ticket, "Printer broken"), entry("t2", Family::Ticket, "Lunch order"), entry("h1", Family::Other("hologram".into()), "Odd item")],
        ..Changes::default()
    });
    let dir = work_dir(&f.data, id);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("index.json"), index.to_bytes().unwrap()).unwrap();
}

pub(super) struct W {
    pub(super) app: ShaleApp,
    pub(super) hl: Headless,
    script: Arc<Script>,
    id: &'static str,
    _dirs: (TestDir, TestDir),
}

impl W {
    fn new(tag: &str, id: &'static str) -> W {
        W::with_notes(tag, id, TAIL, &[])
    }

    /// The add-on with `tail` as the end of its manifest, and the notes `notes` (vault-relative path, text) in the vault.
    pub(super) fn with_notes(tag: &str, id: &'static str, tail: &str, notes: &[(&str, &str)]) -> W {
        W::with_notes_watched(tag, id, tail, notes, false)
    }

    /// [`W::with_notes`]; `watched`: the system watches the vault from the start, as for a window, so the poll of 3 s on the real clock
    /// is not due (a test that moves the clock of the scheduler, `Headless::run_asked`, needs that).
    pub(super) fn with_notes_watched(tag: &str, id: &'static str, tail: &str, notes: &[(&str, &str)], watched: bool) -> W {
        let f = with_manifest(tag, id, HEAD, tail);
        seed(&f, id);
        let vault = TestDir::new(&format!("addon-ui-{tag}"));
        std::fs::write(vault.join("A.md"), "# A\n").unwrap();
        for (rel, text) in notes {
            let path = vault.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(vault.to_path_buf()), view: None, keys: None }, false);
        let Fixture { app: addons, dir, script, .. } = f;
        app.addons_app = addons;
        app.cfg.enabled_addons = vec![id.to_string()];
        if watched {
            app.watch_vault_by_system();
        }
        let mut hl = Headless::new_held();
        hl.set_size(Vec2::new(1500.0, 900.0));
        hl.frames(&mut app, 4);
        W { app, hl, script, id, _dirs: (dir, vault) }
    }

    /// The folder of the vault.
    pub(super) fn vault_dir(&self) -> &std::path::Path {
        &self._dirs.1
    }

    pub(super) fn key(&self, name: &str) -> Key {
        Key::new(self.id, name).unwrap()
    }

    pub(super) fn source(&self, name: &str) -> ViewSource {
        ViewSource::of_key(&self.key(name)).expect("the view is registered")
    }

    pub(super) fn open_view(&mut self, name: &str) {
        let view = View::source(self.source(name), Payload::new(ViewRef::default()));
        self.app.actions.push(Action::ShowViewInNewTab(view));
        self.hl.frames(&mut self.app, 3);
    }

    pub(super) fn shows(&mut self, text: &str) -> bool {
        self.hl.frames(&mut self.app, 3);
        self.hl.text.iter().any(|(t, _)| t.contains(text))
    }

    pub(super) fn click(&mut self, label: &str) {
        let r = self.hl.find_label(&mut self.app, label);
        self.hl.click(&mut self.app, r.center(), PointerButton::Primary);
        self.hl.frames(&mut self.app, 3);
    }

    /// Frames until `done` holds.
    fn until(&mut self, what: &str, done: impl Fn(&W) -> bool) {
        poll_until(what, || {
            self.hl.frame(&mut self.app, vec![]);
            done(self)
        });
    }

    /// The `invoke`s the add-on got for an action.
    fn invoked(&self, action: &str) -> Vec<Value> {
        self.script.seen("invoke").into_iter().filter(|p| p["action"] == action).collect()
    }

    /// The view of the active tab.
    pub(super) fn active(&self) -> View {
        self.app.tabbar.tabs[self.app.tabbar.active].view.clone()
    }

    fn open_item(&self, name: &str, id: &str) -> View {
        View::source(self.source(name), Payload::new(ViewRef { open: Some(ItemRef { account: "a".into(), collection: "queue".into(), id: id.into() }), note: None }))
    }
}

// spec: EXT-090, EXT-091
#[test]
fn ext_090_an_add_on_registers_its_views_panel_open_action_and_dialog_and_takes_them_back() {
    let mut w = W::new("reg", "uiregone");
    for name in ["ticket", "hologram"] {
        assert!(ViewSource::of_key(&w.key(name)).is_some(), "{name}");
    }
    let (panel, open, dialog) = (PanelSource::of_key(&w.key(PANEL)), OpenOp::of_key(&w.key(OPEN)), ModalSource::of_key(&w.key(SIGN_IN)));
    assert!(panel.is_some() && open.is_some() && dialog.is_some(), "the panel, the open action and the sign-in dialog of an add-on that declares them");
    let icon = SidebarItem::Panel(RightPanel::Source(panel.unwrap()));
    assert!(w.app.side.layout.on_right(icon), "its panel icon is in the right sidebar");
    assert_eq!(ViewSource::of_key(ViewSource::CALENDAR.key()), Some(ViewSource::CALENDAR), "the built-in views are where they were");
    // switched off: gone from the registries and from the sidebar; a handle made earlier still gives its entry
    let ticket = w.source("ticket");
    w.app.cfg.enabled_addons.clear();
    w.hl.frames(&mut w.app, 3);
    assert!(ViewSource::of_key(&w.key("ticket")).is_none() && ViewSource::of_key(&w.key("hologram")).is_none());
    assert!(PanelSource::of_key(&w.key(PANEL)).is_none() && !crate::panel_sources::registered().contains(&panel.unwrap()));
    assert!(OpenOp::of_key(&w.key(OPEN)).is_none() && ModalSource::of_key(&w.key(SIGN_IN)).is_none());
    assert!(!w.app.side.layout.on_right(icon), "and its panel icon");
    assert_eq!(ticket.key(), &w.key("ticket"));
    // switched on again: the places it had
    w.app.cfg.enabled_addons = vec![w.id.to_string()];
    w.hl.frames(&mut w.app, 3);
    assert_eq!(ViewSource::of_key(&w.key("ticket")), Some(ticket));
    assert_eq!(PanelSource::of_key(&w.key(PANEL)), panel);
    assert!(w.app.side.layout.on_right(icon));
}

// spec: EXT-090
#[test]
fn ext_090_a_family_with_no_name_for_a_key_has_no_view_and_a_registration_is_not_made_twice() {
    let mut reg = Registered::default();
    let facets = Facets { families: ["document".to_string(), "Bad Name!".to_string()].into_iter().collect(), panel: false, sign_in: false };
    reg.sync("uiregtwo", &facets);
    reg.sync("uiregtwo", &facets);
    assert_eq!(reg.views().len(), 1, "one view for the family whose name is a part of a key");
    assert!(reg.panel().is_none() && reg.open_op().is_some());
    reg.detach();
    assert!(reg.views().is_empty() && reg.open_op().is_none() && ViewSource::of_key(&Key::new("uiregtwo", "document").unwrap()).is_none());
}

// spec: EXT-017
#[test]
fn ext_017_a_family_view_lists_the_items_of_the_index_and_opens_a_detail() {
    let mut w = W::new("view", "uiviewone");
    w.open_view("ticket");
    assert!(w.shows("Printer broken") && w.shows("Lunch order"), "{:?}", w.hl.text);
    assert!(!w.shows("Odd item"), "another family is in its own view");
    assert!(!w.shows("Flags"), "no detail until an item is chosen");
    // choosing an item shows it in the same tab, so that Back returns to the list
    w.click("Printer broken");
    assert_eq!(w.active(), w.open_item("ticket", "t1"));
    assert!(w.shows("Flags") && w.shows("Close ticket"), "the detail, and the actions of the manifest for a ticket: {:?}", w.hl.text);
    // the filter narrows the list
    let key = w.key("ticket").to_string();
    w.app.addon_ui.filters.insert(key.clone(), "lunch".into());
    assert!(w.shows("Lunch order") && !w.shows("Nothing matches the filter."));
    w.app.addon_ui.filters.insert(key, "zzz".into());
    assert!(w.shows("Nothing matches the filter."));
    // an unknown family still gets the generic list and detail, and no action that is for tickets
    w.open_view("hologram");
    assert!(w.shows("Odd item") && !w.shows("No items yet."));
    w.click("Odd item");
    assert!(w.shows("Flags") && !w.shows("Close ticket"), "{:?}", w.hl.text);
}

// spec: EXT-119
#[test]
fn ext_119_opening_a_row_opens_the_note_and_the_filter_filters_by_title() {
    let tail = format!("{TAIL}\n[note_layout]\nidentity_keys = [\"acc\", \"tid\"]\nowned_keys = [\"acc\", \"tid\"]\n");
    let note = |tid: u32, title: &str| format!("---\nacc: Work\ntid: {tid}\n---\n# {title}\n");
    let (jam, lunch) = (std::path::Path::new(crate::addons::DEFAULT_FOLDER).join("Tickets/2026/11/jam.md"), std::path::Path::new(crate::addons::DEFAULT_FOLDER).join("Tickets/2026/10/lunch.md"));
    let notes = [(jam.to_str().unwrap(), note(1, "Paper jam")), (lunch.to_str().unwrap(), note(2, "Lunch menu"))];
    let mut w = W::with_notes("notes", "uinotesone", &tail, &notes.iter().map(|(p, t)| (*p, t.as_str())).collect::<Vec<_>>());
    w.app.cfg.addons.insert("uinotesone".into(), json!({"accounts": [{"id": "Work", "name": "Support", "folder": "Tickets"}]}));
    w.open_view("ticket");
    assert!(w.shows("Paper jam") && w.shows("Lunch menu") && w.shows("Support · 2026/11"), "{:?}", w.hl.text);
    assert!(!w.shows("Printer broken"), "the notes are listed, not the host index: {:?}", w.hl.text);
    // the filter narrows the list by title
    let key = w.key("ticket").to_string();
    w.app.addon_ui.filters.insert(key.clone(), "lunch".into());
    assert!(w.shows("Lunch menu") && !w.shows("Paper jam"));
    w.app.addon_ui.filters.insert(key.clone(), "zzz".into());
    assert!(w.shows("Nothing matches the filter."));
    w.app.addon_ui.filters.insert(key, String::new());
    // a click opens the note in a tab of its own: the view stays
    let view = w.active();
    assert!(w.shows("Paper jam"));
    w.click("Paper jam");
    assert_eq!(w.active(), View::Note(jam));
    assert!(w.app.tabbar.tabs.iter().any(|t| t.view == view), "the list stays open");
}

/// The made-up source with a tree view over its notes: `acc` and `tid` name a note, `grp` is the group (`A::B`), `made` the date, `st` the
/// state and `ty` its type.
pub(super) fn viewed_tail() -> String {
    format!(
        "{TAIL}\n[note_layout]\nidentity_keys = [\"acc\", \"tid\"]\nowned_keys = [\"acc\", \"tid\", \"grp\", \"made\", \"st\", \"ty\"]\n\
         [note_layout.view]\ngroup_key = \"grp\"\ngroup_separator = \"::\"\ndate_key = \"made\"\nstate_key = \"st\"\nstate_type_key = \"ty\"\n"
    )
}

pub(super) fn tree_note(tid: u32, grp: &str, made: &str, st: &str, ty: &str, title: &str) -> String {
    format!("---\nacc: Work\ntid: {tid}\ngrp: {grp}\nmade: {made}\nst: {st}\nty: {ty}\n---\n# {title}\n")
}

pub(super) fn tree_path(name: &str) -> std::path::PathBuf {
    std::path::Path::new(crate::addons::DEFAULT_FOLDER).join("Tickets").join(name)
}

/// A window with the tree view of five notes: three in Hardware::Printers (two years), one in Facilities, one without group or date.
pub(super) fn tree_window(tag: &str, id: &'static str) -> W {
    let notes = [
        (tree_path("jam.md"), tree_note(1, "Hardware::Printers", "2026-11-12T12:00:00Z", "open", "open", "Paper jam")),
        (tree_path("toner.md"), tree_note(2, "Hardware::Printers", "2026-11-03T12:00:00Z", "waiting", "pending", "Toner")),
        (tree_path("scanner.md"), tree_note(3, "Hardware::Printers", "2025-06-10T12:00:00Z", "done", "closed", "Old scanner")),
        (tree_path("lunch.md"), tree_note(4, "Facilities", "2026-10-10T12:00:00Z", "open", "open", "Lunch menu")),
        (tree_path("odd.md"), tree_note(5, "", "soon", "?", "", "Odd one")),
    ];
    let mut w = W::with_notes(tag, id, &viewed_tail(), &notes.iter().map(|(p, t)| (p.to_str().unwrap(), t.as_str())).collect::<Vec<_>>());
    w.app.cfg.addons.insert(id.into(), json!({"accounts": [{"id": "Work", "name": "Support", "folder": "Tickets"}]}));
    w.open_view("ticket");
    w
}

impl W {
    pub(super) fn press(&mut self, key: KeyCode) {
        let event = |pressed| Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers: Modifiers::NONE };
        self.hl.frame(&mut self.app, vec![event(true), event(false)]);
        self.hl.frames(&mut self.app, 2);
    }
}

// spec: EXT-122
#[test]
fn ext_122_a_family_with_a_view_is_drawn_as_a_tree_with_counts_ages_and_folds() {
    let _now = crate::time::pin_now(crate::time::parse_fake_now("2026-12-07T12:00:00").unwrap());
    let mut w = tree_window("tree", "uitreeone");
    // the account is open, the groups are closed; the counts are open/total
    assert!(w.shows("Support") && w.shows("2/5"), "{:?}", w.hl.text);
    assert!(w.shows("Hardware") && w.shows("Facilities") && w.shows("No group") && w.shows("1/3") && w.shows("1/1"), "{:?}", w.hl.text);
    assert!(!w.shows("Paper jam") && !w.shows("Printers"), "a group is closed until it is opened: {:?}", w.hl.text);
    // opening a group shows its subgroup, opening that its newest year and month
    w.click("Hardware");
    assert!(w.shows("Printers"));
    w.click("Printers");
    assert!(w.shows("2026") && w.shows("November") && w.shows("Paper jam") && w.shows("Toner") && w.shows("2025"), "{:?}", w.hl.text);
    assert!(!w.shows("Old scanner") && !w.shows("June"), "only the newest year and its newest month are open");
    // the age since the date, and the state
    assert!(w.shows("25 d") && w.shows("1 mo") && w.shows("waiting"), "{:?}", w.hl.text);
    // what the person chose is in the vault's state
    let key = w.key("ticket").to_string();
    assert_eq!(w.app.vdata.state.tree_folds.get(&key).map(Vec::len), Some(2));
    // the folds survive the state being written and read again
    let bytes = crate::vault_state::to_bytes(&w.app.vdata.state);
    let (back, _) = crate::vault_state::parse::<crate::vault_state::VaultState>(&bytes).unwrap();
    assert_eq!(back.tree_folds, w.app.vdata.state.tree_folds);
    w.app.addon_ui.trees.clear();
    w.app.vdata.state.tree_folds = back.tree_folds;
    assert!(w.shows("Paper jam"), "the groups stay open: {:?}", w.hl.text);
    // a click on an open branch folds it
    w.click("Hardware");
    assert!(!w.shows("Paper jam") && w.shows("Facilities"));
}

// spec: EXT-122
#[test]
fn ext_122_the_keys_walk_the_tree_and_enter_and_a_click_choose_the_item() {
    let _now = crate::time::pin_now(crate::time::parse_fake_now("2026-12-07T12:00:00").unwrap());
    let mut w = tree_window("treekeys", "uitreetwo");
    w.click("Hardware");
    w.click("Printers"); // the tree has the focus now, Printers is selected
    for _ in 0..3 {
        w.press(KeyCode::ArrowDown); // 2026, November, Paper jam
    }
    let shown = |w: &W, name: &str| match w.active() {
        View::Source(s) => s.state.get::<ViewRef>().and_then(|r| r.note.clone()) == Some(tree_path(name)),
        _ => false,
    };
    assert!(!shown(&w, "jam.md"), "the keys that walk choose nothing");
    w.press(KeyCode::Enter);
    assert!(shown(&w, "jam.md"), "Enter shows the note of the item in the pane (EXT-123)");
    assert!(!w.app.tabbar.tabs.iter().any(|t| t.view == View::Note(tree_path("jam.md"))), "and opens no tab");
    let c = w.hl.find_label(&mut w.app, "Toner");
    w.hl.click(&mut w.app, c.center(), PointerButton::Primary);
    assert!(shown(&w, "toner.md"), "a click on an item shows its note");
}

// spec: EXT-122
#[test]
fn ext_122_the_filter_box_filters_by_title_and_opens_the_tree_along_the_matches() {
    let _now = crate::time::pin_now(crate::time::parse_fake_now("2026-12-07T12:00:00").unwrap());
    let mut w = tree_window("treewords", "uitreethree");
    let key = w.key("ticket").to_string();
    w.app.addon_ui.filters.insert(key.clone(), "scanner".into());
    assert!(w.shows("Old scanner") && w.shows("2025") && w.shows("June") && w.shows("Hardware"), "{:?}", w.hl.text);
    assert!(w.shows("0/1"), "the counts are those of the matches: {:?}", w.hl.text);
    assert!(!w.shows("Lunch menu") && !w.shows("Toner"));
    assert!(w.app.vdata.state.tree_folds.is_empty(), "the words fold nothing");
    w.app.addon_ui.filters.insert(key.clone(), "zzz".into());
    assert!(w.shows("Nothing matches the filter."));
    w.app.addon_ui.filters.insert(key, String::new());
    assert!(w.shows("Hardware") && !w.shows("Old scanner"));
}

// spec: EXT-122
#[test]
fn ext_122_a_tree_without_notes_keeps_the_text_of_the_list() {
    let tail = viewed_tail();
    let mut w = W::with_notes("treeempty", "uitreefour", &tail, &[]);
    w.app.cfg.addons.insert("uitreefour".into(), json!({"accounts": [{"id": "Work", "name": "Support", "folder": "Tickets"}]}));
    w.open_view("ticket");
    assert!(w.shows("No tickets yet."), "{:?}", w.hl.text);
}

// spec: EXT-017, EXT-090
#[test]
fn ext_017_a_search_hit_and_a_notification_open_the_item_in_the_view_of_its_family() {
    let mut w = W::new("open", "uiopenone");
    let handle = w.app.addons_app.index("uiopenone").expect("wired");
    let hits = handle.run("printer", 10);
    let op = OpenOp::of_key(&w.key(OPEN)).expect("registered");
    assert_eq!(hits.len(), 1);
    assert!(hits[0].action.is_open_source(op), "a pick opens the item");
    w.app.actions.push(hits[0].action.clone());
    w.hl.frames(&mut w.app, 3);
    assert_eq!(w.active(), w.open_item("ticket", "t1"));
    assert!(w.shows("Flags"));
    // a notification names the item by account, collection and id (EXT-051)
    let named = open_action("uiopenone", &json!({"account": "a", "collection": "queue", "item": "h1"})).expect("an open action");
    assert!(named.is_open_source(op));
    w.app.actions.push(named);
    w.hl.frames(&mut w.app, 3);
    assert_eq!(w.active(), w.open_item("hologram", "h1"), "an item of an unknown family opens in the generic view");
    assert!(open_action("uiopenone", &json!({"account": "a"})).is_none() && open_action("uiopennone", &json!({"account": "a", "collection": "queue", "item": "t1"})).is_none());
    // an item that is gone is said, and nothing opens
    let before = w.active();
    w.app.actions.push(open_action("uiopenone", &json!({"account": "a", "collection": "queue", "item": "gone"})).unwrap());
    w.hl.frames(&mut w.app, 3);
    assert_eq!(w.active(), before);
}

fn queue_panel() -> Value {
    json!({"id": "queue", "title": "Queue", "nodes": [
        {"node": "text", "text": "Open tickets"},
        {"node": "list", "id": "tickets", "items": [{"id": "7", "label": "Seven"}]},
        {"node": "field", "id": "note", "label": "Note", "kind": "text"},
        {"node": "button", "id": "go", "label": "Go", "action": "refresh"}
    ]})
}

// spec: EXT-017, EXT-090
#[test]
fn ext_017_a_panel_is_drawn_in_the_right_sidebar_and_a_button_and_a_choice_send_their_message() {
    let mut w = W::new("panel", "uipanelone");
    w.script.answer("panel", vec![queue_panel()]);
    let panel = PanelSource::of_key(&w.key(PANEL)).expect("registered");
    assert!(w.app.side.layout.show_panel(RightPanel::Source(panel)), "its icon is in a view of the right sidebar");
    w.app.cfg.show_right = true;
    let id = w.id;
    w.until("the panel", |w| w.app.addon_ui.panels.get(id).is_some_and(|p| p.state.is_some()));
    assert!(w.shows("Open tickets") && w.shows("Seven") && w.shows("Go"), "{:?}", w.hl.text);
    assert_eq!(w.invoked("panel").len(), 1, "asked for once");
    // a press sends the button's action with the values of the fields
    w.app.addon_ui.panels.get_mut(id).unwrap().state.as_mut().unwrap().set("note", "hello").unwrap();
    w.click("Go");
    w.until("the press", |w| !w.invoked("refresh").is_empty());
    assert_eq!(w.invoked("refresh")[0]["params"], json!({"panel": "queue", "values": {"note": "hello"}}));
    // a choice in a list tells the add-on
    w.click("Seven");
    w.until("the choice", |w| !w.invoked("panel_select").is_empty());
    let chosen = &w.invoked("panel_select")[0];
    assert_eq!((chosen["items"].clone(), chosen["params"].clone()), (json!(["7"]), json!({"panel": "queue", "list": "tickets"})));
    assert_eq!(w.invoked("panel").len(), 1, "an answer that is no panel leaves the panel as it is");
}

// spec: EXT-013, EXT-059
#[test]
fn ext_059_an_actions_form_refuses_a_bad_value_and_sends_a_good_one_with_the_item() {
    let mut w = W::new("form", "uiformone");
    w.open_view("ticket");
    w.click("Printer broken");
    assert!(w.shows("Close ticket") && w.shows("Delete ticket"));
    w.click("Close ticket");
    assert!(w.shows("Note *"), "the form is drawn from the schema: {:?}", w.hl.text);
    w.click("Send");
    assert_eq!(w.app.addon_ui.form().unwrap().problems, ["Note is required"]);
    assert!(w.shows("Note is required") && w.invoked("close").is_empty(), "refused in words, and the add-on was not called");
    w.app.addon_ui.action.as_mut().unwrap().values.insert("note".into(), json!("fixed"));
    w.click("Send");
    w.until("the invoke", |w| !w.invoked("close").is_empty());
    let sent = &w.invoked("close")[0];
    assert_eq!((sent["account"].clone(), sent["items"].clone(), sent["params"].clone()), (json!("a"), json!(["t1"]), json!({"note": "fixed"})));
    assert!(w.app.addon_ui.form().is_none());
}

// spec: EXT-013
#[test]
fn ext_013_a_compose_form_is_drawn_from_the_schema_and_sends_no_item() {
    let mut w = W::new("compose", "uicomposeone");
    w.open_view("ticket");
    w.click("New");
    assert!(w.shows("Subject"), "{:?}", w.hl.text);
    w.app.addon_ui.action.as_mut().unwrap().values.insert("subject".into(), json!("  Hello  "));
    w.click("Send");
    w.until("the invoke", |w| !w.invoked("compose").is_empty());
    let sent = &w.invoked("compose")[0];
    assert_eq!((sent["items"].clone(), sent["params"].clone()), (json!([]), json!({"subject": "Hello"})), "no item, and the text without the spaces around it");
}

// spec: EXT-059
#[test]
fn ext_059_a_destructive_action_asks_first_and_an_undoable_one_offers_undo() {
    let mut w = W::new("undo", "uiundoone");
    w.script.answer("delete", vec![json!({"undo": "tok-1"})]);
    w.open_view("ticket");
    w.click("Printer broken");
    // the host asks; the add-on is not called before the yes
    w.click("Delete ticket");
    assert_eq!(w.app.addon_ui.form().and_then(|f| f.confirm.clone()).as_deref(), Some("Delete ticket 1 item? You can undo this."));
    assert!(w.shows("Yes") && w.invoked("delete").is_empty());
    w.click("No");
    assert!(w.app.addon_ui.form().is_none() && w.invoked("delete").is_empty(), "No sends nothing");
    w.click("Delete ticket");
    w.click("Yes");
    w.until("the invoke", |w| !w.invoked("delete").is_empty());
    let id = w.id;
    w.until("the undo token", |w| w.app.addon_ui.undo.get(id).and_then(|u| u.next_label()).is_some());
    assert!(w.shows("Undo Delete ticket"), "{:?}", w.hl.text);
    // Undo invokes the action undo with the token the add-on gave
    w.click("Undo Delete ticket");
    w.until("the undo", |w| !w.invoked("undo").is_empty());
    assert_eq!(w.invoked("undo")[0]["params"], json!({"token": "tok-1"}));
    w.until("the answer", |w| !w.app.addon_ui.busy());
    assert!(!w.shows("Undo Delete ticket"), "nothing left to undo");
}

fn input_step() -> Value {
    json!({"step": "input", "fields": [
        {"id": "user", "label": "User", "kind": "text", "required": true},
        {"id": "password", "label": "Password", "kind": "password", "required": true}
    ]})
}

// spec: EXT-012, EXT-056, EXT-094
#[test]
fn ext_094_the_sign_in_dialog_walks_the_steps_and_a_password_never_reaches_the_add_on() {
    let mut w = W::new("signin", "uisignone");
    w.script.answer("sign_in", vec![input_step(), json!({"step": "show_code", "code": "AB12", "hint": "on your phone"}), json!({"step": "done"})]);
    let ctx = w.hl.ctx().clone();
    w.app.addon_sign_in(&ctx, "uisignone", "acct1");
    assert!(w.app.modal.is_some(), "the dialog is open while the add-on is asked for its first step");
    poll_until("the input step", || {
        w.hl.frame(&mut w.app, vec![]);
        open_dialog(&mut w.app.modal).is_some_and(|d| matches!(d.view(), Some(Step::Form(_))))
    });
    let Some(Step::Form(fields)) = open_dialog(&mut w.app.modal).and_then(|d| d.view()) else { unreachable!("the form") };
    assert_eq!(fields.iter().map(|f| (f.id.as_str(), f.kind.clone())).collect::<Vec<_>>(), [("user", FieldKind::Text), ("password", FieldKind::Password)]);
    assert!(w.shows("User *") && w.shows("Password *"), "{:?}", w.hl.text);
    // nothing typed: refused in words, the add-on is not called again
    w.click("Continue");
    assert!(w.shows("User is required"), "{:?}", w.hl.text);
    assert_eq!(w.invoked("sign_in").len(), 1);
    {
        let d = open_dialog(&mut w.app.modal).unwrap();
        d.typed.insert("user".into(), "ann".into());
        d.typed.insert("password".into(), "hunter2-secret".into());
    }
    w.click("Continue");
    poll_until("the code step", || {
        w.hl.frame(&mut w.app, vec![]);
        open_dialog(&mut w.app.modal).is_some_and(|d| matches!(d.view(), Some(Step::Code { .. })))
    });
    assert!(w.shows("AB12") && w.shows("on your phone"));
    // the password is in the keyring; the add-on was told only that it is stored
    let sent = w.invoked("sign_in");
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[1]["params"], json!({"values": {"user": "ann", "password": {"stored": true}}, "confirmed": true}));
    let everything = serde_json::to_string(&w.script.seen("invoke")).unwrap();
    assert!(!everything.contains("hunter2-secret"), "a password never reaches the add-on: {everything}");
    assert_eq!(crate::secrets::addon_secret("uisignone", "acct1", "password").unwrap().expose(), "hunter2-secret");
    // the code is confirmed, and the add-on says it is done
    w.click("Continue");
    poll_until("done", || {
        w.hl.frame(&mut w.app, vec![]);
        open_dialog(&mut w.app.modal).is_some_and(|d| matches!(d.view(), Some(Step::Done)))
    });
    assert!(w.shows("You are signed in."));
    w.click("Close");
    assert!(w.app.modal.is_none());
}

// spec: EXT-012, EXT-056
#[test]
fn ext_012_a_failed_step_is_shown_with_its_reason_and_a_dialog_that_cannot_start_says_why() {
    let mut w = W::new("signfail", "uisignfail");
    w.script.answer("sign_in", vec![json!({"step": "failed", "reason": "the server said no"})]);
    let ctx = w.hl.ctx().clone();
    w.app.addon_sign_in(&ctx, "uisignfail", "acct1");
    poll_until("the failed step", || {
        w.hl.frame(&mut w.app, vec![]);
        open_dialog(&mut w.app.modal).is_some_and(|d| matches!(d.view(), Some(Step::Failed(_))))
    });
    assert!(w.shows("the server said no"));
    w.click("Close");
    assert!(w.app.modal.is_none());
    // an add-on that is not switched on has no dialog
    w.app.cfg.enabled_addons.clear();
    w.hl.frames(&mut w.app, 3);
    w.app.addon_sign_in(&ctx, "uisignfail", "acct1");
    assert!(w.app.modal.is_none() && w.app.toasts.iter().any(|(t, _)| t.contains("no sign-in")), "{:?}", w.app.toasts);
}

fn get(port: u16, target: &str) -> u16 {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    write!(s, "GET {target} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n").unwrap();
    let mut raw = String::new();
    let _ = s.read_to_string(&mut raw);
    raw.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0)
}

fn query(url: &str, name: &str) -> String {
    let start = url.find(&format!("{name}=")).expect("the parameter is in the address") + name.len() + 1;
    url[start..].chars().take_while(|c| *c != '&').collect::<String>().replace("%3A", ":").replace("%2F", "/")
}

// spec: EXT-012, EXT-056, EXT-094
#[test]
fn ext_056_a_browser_step_is_opened_by_the_host_and_its_code_is_kept_not_sent() {
    let mut w = W::new("signbrowser", "uisignweb");
    let step = json!({"step": "open_url_and_wait", "url": "https://idp.example.org/auth?redirect_uri={redirect_uri}&state={state}"});
    w.script.answer("sign_in", vec![step, json!({"step": "done"})]);
    // the pretend browser answers at once with the code, as the browser does after the person said yes
    let _browser = crate::opener::install_test_browser(Box::new(|url| {
        let (redirect, state) = (query(url, "redirect_uri"), query(url, "state"));
        let port: u16 = redirect.trim_start_matches("http://127.0.0.1:").trim_end_matches('/').parse().unwrap();
        std::thread::spawn(move || get(port, &format!("/?code=browser-code-094&state={state}")));
    }));
    let ctx = w.hl.ctx().clone();
    w.app.addon_sign_in(&ctx, "uisignweb", "acct2");
    poll_until("done", || {
        w.hl.frame(&mut w.app, vec![]);
        open_dialog(&mut w.app.modal).is_some_and(|d| matches!(d.view(), Some(Step::Done)) || d.failure().is_some())
    });
    assert_eq!(open_dialog(&mut w.app.modal).and_then(|d| d.failure().map(str::to_string)), None);
    let sent = w.invoked("sign_in");
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[1]["params"]["values"]["code"], json!({"stored": true}));
    assert!(!serde_json::to_string(&w.script.seen("invoke")).unwrap().contains("browser-code-094"), "the code never reaches the add-on");
    assert_eq!(crate::secrets::addon_secret("uisignweb", "acct2", "code").unwrap().expose(), "browser-code-094");
}

// spec: EXT-090, EXT-046, EXT-050
#[test]
fn ext_090_switching_the_add_on_off_removes_the_view_and_keeps_a_saved_tab() {
    let mut w = W::new("off", "uioffone");
    w.open_view("ticket");
    let key = w.key("ticket");
    let saved = |w: &W| w.app.saved_panes().iter().flat_map(|p| p.tabs.iter()).any(|t| t.view_key().as_ref() == Some(&key));
    assert!(saved(&w), "the tab of the view is saved by its key");
    w.app.cfg.enabled_addons.clear();
    w.hl.frames(&mut w.app, 3);
    assert!(ViewSource::of_key(&key).is_none(), "the view is not registered any more");
    assert!(w.shows("is switched off"), "the tab says so: {:?}", w.hl.text);
    assert!(saved(&w), "the tab stays and is saved as it was");
    // a saved tab of the view is not brought back while the add-on is off (and the vault says which add-on it needs), and is when it is on
    let st = SavedTab::of_source(&key);
    let kind = st.view.clone().unwrap();
    assert!(!w.app.restore_view_tab(&kind, &st, true));
    assert!(w.app.addons_app.missing_views.contains("uioffone"));
    w.app.cfg.enabled_addons = vec!["uioffone".to_string()];
    w.hl.frames(&mut w.app, 3);
    assert!(w.app.restore_view_tab(&kind, &st, true), "the add-on is on: its view opens");
    assert!(w.shows("Printer broken"));
}

// spec: FRG-213, EXT-017, EXT-090
#[test]
fn ext_090_an_add_on_has_a_window_of_its_own_when_shale_has_a_built_in_view_named_like_it() {
    use crate::addon_ui::register::has_window;
    assert!(has_window("forge") && has_window("calendar") && has_window("chat"));
    assert!(!has_window("zammad") && !has_window("matrix") && !has_window("") && !has_window("a/b"), "no add-on of the others, and no name that is no key");
}
