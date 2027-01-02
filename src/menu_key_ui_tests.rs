//! The menu key on the rows of the window (UX-002, rabalyn/shale#1787), driven with real key and pointer events.

use crate::app::{Modal, Options, ShaleApp};
use crate::keys::{Action, Binding};
use crate::panels::tree_row_id;
use crate::ui_test_support::Headless;
use eframe::egui::{accesskit, Event, Key, Modifiers, PointerButton, Popup};
use std::path::{Path, PathBuf};

struct W {
    app: ShaleApp,
    hl: Headless,
    dir: test_dir::TestDir,
}

impl W {
    fn new(tag: &str) -> W {
        let dir = test_dir::TestDir::new(&format!("menu-key-{tag}"));
        std::fs::create_dir_all(dir.join("Box")).unwrap();
        for (name, text) in [("Box/in.md", "in\n"), ("b.png", "b"), ("c.png", "c"), ("note.md", "note\n")] {
            crate::fsutil::write_atomic(&dir.join(name), text.as_bytes()).unwrap();
        }
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        let mut hl = Headless::new_held();
        hl.settle(&mut app);
        W { app, hl, dir }
    }

    fn frames(&mut self) {
        self.hl.frames(&mut self.app, 4);
    }

    fn key(&mut self, key: Key, modifiers: Modifiers) {
        for pressed in [true, false] {
            self.hl.frame(&mut self.app, vec![Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }]);
        }
        self.frames();
    }

    fn menu_key(&mut self) {
        self.key(Key::F10, Modifiers::SHIFT);
    }

    /// Take the keyboard into the file list (Ctrl+Shift+E), put its cursor on `rel` and press the menu key.
    fn menu_on(&mut self, rel: &str) {
        self.key(Key::E, Modifiers::COMMAND | Modifiers::SHIFT);
        self.app.tree.sel = Some(PathBuf::from(rel));
        self.menu_key();
    }

    fn focused(&mut self) -> String {
        self.hl.focused_label(&mut self.app)
    }

    fn choose(&mut self, label: &str) {
        self.hl.choose_entry(&mut self.app, label);
        self.frames();
    }

    fn open(&self) -> bool {
        Popup::is_any_open(self.hl.ctx())
    }

    fn rename_of(&self) -> Option<PathBuf> {
        match &self.app.modal {
            Some(Modal::Rename { rel, .. }) => Some(rel.clone()),
            _ => None,
        }
    }

    fn trash_of(&self) -> Option<PathBuf> {
        match &self.app.modal {
            Some(Modal::ConfirmTrash { rel }) => Some(rel.clone()),
            _ => None,
        }
    }

    /// A file that sorts before the others appears, as a sync would bring it.
    fn add_before(&mut self) {
        crate::fsutil::write_atomic(&self.dir.join("a0.png"), b"new").unwrap();
        self.app.vault.as_mut().unwrap().rescan();
        self.frames();
    }

    fn exists(&self, rel: &str) -> bool {
        self.dir.join(rel).exists()
    }

    fn click_dialog(&mut self, label: &str) {
        let at = self.hl.find_label_topmost(&mut self.app, label).center();
        self.hl.click(&mut self.app, at, PointerButton::Primary);
        self.frames();
    }
}

// spec: UX-003, UX-002
#[test]
fn ux_002_the_menu_key_opens_the_menu_of_the_row_and_esc_gives_the_keyboard_back() {
    let mut w = W::new("open");
    for binding in ["Shift+F10", "Menu"] {
        let key = Binding::parse(binding).unwrap().0[0].key;
        w.app.tree.sel = Some(PathBuf::from("Box"));
        w.key(key, if binding == "Menu" { Modifiers::NONE } else { Modifiers::SHIFT });
        assert!(w.open(), "{binding}");
        assert_eq!(w.focused(), "New note here", "the first entry of the menu of the folder");
        w.key(Key::ArrowDown, Modifiers::NONE);
        assert_eq!(w.focused(), "New drawing here");
        // the keys of the app wait while the menu is open
        w.key(Key::P, Modifiers::COMMAND);
        assert!(w.app.modal.is_none());
        w.key(Key::Escape, Modifiers::NONE);
        assert!(!w.open());
        assert_eq!(w.app.tree.sel, Some(PathBuf::from("Box")), "the cursor is on the row again");
        assert_eq!(w.hl.ctx().memory(|m| m.focused()), None);
    }
    // a row that Tab moved to gets the focus back
    let row = tree_row_id(Path::new("b.png"));
    w.hl.ctx().memory_mut(|m| m.request_focus(row));
    w.frames();
    w.menu_key();
    assert!(w.open());
    w.key(Key::Escape, Modifiers::NONE);
    assert_eq!(w.hl.ctx().memory(|m| m.focused()), Some(row));
}

// spec: UX-003, UX-002
#[test]
fn ux_002_rename_and_trash_of_a_folder_by_the_menu_key_act_on_that_folder() {
    let mut w = W::new("folder");
    w.menu_on("Box");
    w.choose("Rename…");
    assert_eq!(w.rename_of(), Some(PathBuf::from("Box")));
    assert!(w.exists("Box/in.md"), "nothing is changed before the person says so");
    w.app.modal = None;
    w.frames();
    w.menu_on("Box");
    w.choose("Move to trash");
    assert_eq!(w.trash_of(), Some(PathBuf::from("Box")), "the same question as by mouse");
    assert!(w.exists("Box/in.md"));
    w.click_dialog("Move to trash");
    w.app.finish_move_job();
    assert!(!w.exists("Box"), "the folder under the cursor went");
    assert!(w.exists("b.png") && w.exists("c.png") && w.exists("note.md"));
}

// spec: UX-003, UX-002
#[test]
fn ux_002_the_open_menu_stays_with_its_file_when_the_list_changes() {
    let mut w = W::new("changed");
    w.menu_on("c.png");
    w.add_before();
    assert!(w.open());
    w.choose("Move to trash");
    assert_eq!(w.trash_of(), Some(PathBuf::from("c.png")));
    w.click_dialog("Move to trash");
    w.app.finish_move_job();
    assert!(!w.exists("c.png"));
    assert!(w.exists("b.png") && w.exists("a0.png"));
    // renaming too, from a row that has the focus
    let mut w = W::new("changed-rename");
    w.hl.ctx().memory_mut(|m| m.request_focus(tree_row_id(Path::new("b.png"))));
    w.frames();
    w.menu_key();
    w.add_before();
    w.choose("Rename…");
    assert_eq!(w.rename_of(), Some(PathBuf::from("b.png")));
}

// spec: UX-003, UX-002
#[test]
fn ux_002_the_menu_of_the_right_click_stays_with_its_file_when_the_list_changes() {
    let mut w = W::new("mouse");
    let at = w.hl.ctx().read_response(tree_row_id(Path::new("c.png"))).expect("the row").rect.center();
    w.hl.click(&mut w.app, at, PointerButton::Secondary);
    w.frames();
    w.add_before();
    w.click_dialog("Move to trash");
    assert_eq!(w.trash_of(), Some(PathBuf::from("c.png")));
}

// spec: UX-003, UX-002
#[test]
fn ux_002_the_menu_of_a_row_closes_when_its_file_is_gone() {
    let mut w = W::new("gone");
    w.menu_on("c.png");
    std::fs::remove_file(w.dir.join("c.png")).unwrap();
    w.app.vault.as_mut().unwrap().rescan();
    w.frames();
    assert!(!w.open());
    w.key(Key::Enter, Modifiers::NONE);
    assert!(w.app.modal.is_none());
    assert!(w.exists("b.png"));
}

// spec: UX-003, KEY-001
#[test]
fn ux_002_a_letter_set_for_the_menu_key_does_nothing_outside_the_mail_view() {
    let mut w = W::new("letter");
    w.app.keymap.set(Action::MAIL_MENU, Binding::parse("Q").unwrap()).unwrap();
    w.key(Key::E, Modifiers::COMMAND | Modifiers::SHIFT);
    w.app.tree.sel = Some(PathBuf::from("Box"));
    w.key(Key::Q, Modifiers::NONE);
    assert!(!w.open());
    w.menu_key();
    assert!(!w.open(), "the key the person gave replaces the default ones");
}

// spec: UX-003, UX-002
#[test]
fn ux_002_the_menu_key_works_in_the_list_of_the_vault_menu() {
    let mut w = W::new("vaults");
    w.app.open_vault_menu();
    w.frames();
    w.menu_key();
    assert_eq!(w.focused(), "Rename");
    w.key(Key::Enter, Modifiers::NONE);
    assert!(matches!(&w.app.modal, Some(Modal::Vaults(m)) if matches!(**m, crate::vault_menu::VaultModal::Rename { .. })));
}

// spec: UX-003, LAY-006
#[test]
fn ux_002_the_menu_key_opens_the_menu_of_a_focused_ribbon_icon() {
    let mut w = W::new("icon");
    w.hl.ctx().enable_accesskit();
    let mut out = w.hl.frame(&mut w.app, vec![]);
    let tree = out.platform_output.accesskit_update.take().unwrap();
    let (node, _) = tree.nodes.iter().find(|(_, n)| n.label().is_some_and(|l| l.starts_with("Mail ("))).expect("the Mail icon");
    let request = accesskit::ActionRequest { action: accesskit::Action::Focus, target_tree: accesskit::TreeId::ROOT, target_node: *node, data: None };
    w.hl.frame(&mut w.app, vec![Event::AccessKitActionRequest(request)]);
    w.frames();
    w.menu_key();
    assert!(w.open(), "the menu of the icon");
    w.key(Key::Escape, Modifiers::NONE);
    assert!(w.focused().starts_with("Mail ("), "{}", w.focused());
}
