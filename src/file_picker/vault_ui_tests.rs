//! The picker for a folder of the vault (PICK-012 to PICK-014), driven through the headless window with real pointer and keyboard events.
//! The **Choose…** buttons that open it are tested where they are (`settings/addon_fields_ui_tests.rs`, `site_export/ui_tests.rs`, PICK-015).

use super::vault::{self, inside, start_rel, subfolders};
use super::{Answers, Host};
use crate::app::{Options, ShaleApp};
use crate::ui_test_support::{poll_until, Headless};
use eframe::egui::{self, Event, Key, Modifiers, PointerButton};
use std::path::PathBuf;
use std::sync::Arc;

struct W {
    app: ShaleApp,
    hl: Headless,
    base: test_dir::TestDir,
}

impl W {
    /// A window on a vault with the folders `Alpha/Inner/Deep`, `alpine`, `beta`, `Gamma`, a hidden folder and a note; `system`: the setting of the system's dialog.
    fn new(tag: &str, system: bool) -> W {
        let base = test_dir::TestDir::new_in(&crate::known_vaults::canonical(&std::env::temp_dir()), &format!("vault-picker-{tag}"));
        let vault = base.join("vault");
        for d in [PathBuf::from("Alpha").join("Inner").join("Deep"), "alpine".into(), "beta".into(), "Gamma".into(), ".hidden".into()] {
            std::fs::create_dir_all(vault.join(d)).unwrap();
        }
        std::fs::write(vault.join("note.md"), "# Note\n").unwrap();
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(vault), view: None, keys: None }, false);
        app.cfg.system_file_dialog = system;
        let mut hl = Headless::new();
        hl.settle(&mut app);
        hl.frames(&mut app, 2);
        W { app, hl, base }
    }

    fn root(&self) -> PathBuf {
        self.base.join("vault")
    }

    /// Ask as a **Choose…** button does and wait until the dialog is there.
    fn open(&mut self, start: &str, whole: bool) {
        vault::ask(self.hl.ctx(), "k", start, whole);
        self.hl.frames(&mut self.app, 4);
        assert!(self.app.pick.vault_picker().is_some(), "the dialog is open");
    }

    fn p(&mut self) -> &mut vault::VaultPicker {
        self.app.pick.vault_picker().expect("the dialog is open")
    }

    fn answer(&mut self) -> Option<String> {
        self.hl.frames(&mut self.app, 2);
        vault::take(self.hl.ctx(), "k")
    }

    fn painted(&self, text: &str) -> bool {
        self.hl.text.iter().any(|(t, _)| t.trim() == text)
    }

    fn all_text(&self) -> Vec<String> {
        self.hl.text.iter().map(|t| t.0.clone()).collect()
    }

    fn pos(&self, text: &str) -> egui::Pos2 {
        let p = self.hl.text.iter().rev().find(|(t, _)| t.trim() == text).map(|(_, p)| *p).unwrap_or_else(|| panic!("“{text}” is not on the screen: {:?}", self.all_text()));
        p + egui::vec2(12.0, 8.0)
    }

    fn click(&mut self, text: &str) {
        let p = self.pos(text);
        self.hl.click(&mut self.app, p, PointerButton::Primary);
    }

    /// Click a part of the path of the dialog: the texts of one row of the path are all painted at the row's start, so the part is found by its
    /// accessibility label, the lowest one (the folder of the same name in the file list behind the dialog is higher up).
    fn click_part(&mut self, name: &str) {
        let at = self.hl.labels(&mut self.app, name).pop().unwrap_or_else(|| panic!("no part {name:?} of the path"));
        self.hl.click(&mut self.app, at.center(), PointerButton::Primary);
    }

    /// Press and release twice at the text, a frame apart: a double-click.
    fn double_click(&mut self, text: &str) {
        let p = self.pos(text);
        self.hl.frame(&mut self.app, vec![Event::PointerMoved(p)]);
        for pressed in [true, false, true, false] {
            self.hl.frame(&mut self.app, vec![Headless::button(p, PointerButton::Primary, pressed)]);
        }
        self.hl.frames(&mut self.app, 3);
    }

    fn key_with(&mut self, key: Key, modifiers: Modifiers) {
        self.hl.frame(&mut self.app, vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }]);
        self.hl.frames(&mut self.app, 4);
    }

    fn key(&mut self, key: Key) {
        self.key_with(key, Modifiers::NONE);
    }

    fn type_text(&mut self, text: &str) {
        self.hl.frame(&mut self.app, vec![Event::Text(text.into())]);
        self.hl.frames(&mut self.app, 2);
    }
}

// spec: PICK-012
#[test]
fn pick_012_only_the_folders_of_the_vault_are_listed_not_hidden_ones_nor_links_and_the_start_is_the_typed_folder() {
    let w = W::new("list", false);
    let root = w.root();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&w.base, root.join("Out")).unwrap();
    assert_eq!(subfolders(&root, &PathBuf::new()), ["Alpha", "alpine", "beta", "Gamma"], "sorted without regard to case; no .hidden, .shale or link; no file");
    assert_eq!(subfolders(&root, &PathBuf::from("Alpha")), ["Inner"]);
    let inner = PathBuf::from("Alpha").join("Inner");
    assert_eq!(start_rel(&root, "Alpha/Inner"), inner, "the typed folder");
    assert_eq!(start_rel(&root, "Alpha\\Inner/"), inner, "either slash");
    assert_eq!(start_rel(&root, "Alpha/Nope/Deep"), PathBuf::from("Alpha"), "as far as it is there");
    for typed in ["../vault", ".shale", ".hidden", "", "nothing"] {
        assert_eq!(start_rel(&root, typed), PathBuf::new(), "{typed:?} starts at the root");
    }
}

// spec: PICK-012
#[test]
fn pick_012_an_answer_is_a_vault_path_and_a_folder_outside_the_vault_or_a_hidden_one_is_refused() {
    let w = W::new("inside", false);
    let root = w.root();
    assert_eq!(inside(&root, &root.join("Alpha").join("Inner")), Ok("Alpha/Inner".to_string()), "always /");
    assert_eq!(inside(&root, &root), Ok(String::new()), "the root is the whole vault");
    assert!(inside(&root, &w.base).is_err_and(|e| e.contains("outside the vault")));
    assert!(inside(&root, &root.join(".hidden")).is_err_and(|e| e.contains("hidden")));
    assert!(inside(&root, &root.join("..").join("vault").join(".shale")).is_err(), "a way round through .. is no way");
}

// spec: PICK-012, PICK-013
#[test]
fn pick_012_the_dialog_opens_at_the_typed_folder_shows_its_path_and_never_goes_above_the_root() {
    let mut w = W::new("start", false);
    w.open("Alpha/Inner", false);
    assert_eq!(w.p().rel, PathBuf::from("Alpha").join("Inner"));
    for part in ["Vault", "Alpha", "Inner"] {
        assert!(w.painted(part), "the path shows {part}: {:?}", w.all_text());
    }
    assert!(w.painted("📁  Deep"), "{:?}", w.all_text());
    w.key(Key::Backspace);
    w.key(Key::ArrowLeft);
    assert!(w.p().rel.as_os_str().is_empty(), "two steps out reach the root");
    w.key(Key::Backspace);
    w.key(Key::ArrowLeft);
    assert!(w.p().rel.as_os_str().is_empty(), "the root has nothing above it");
    assert_eq!(w.p().folders, ["Alpha", "alpine", "beta", "Gamma"]);
    w.key(Key::Escape);
}

// spec: PICK-013
#[test]
fn pick_013_the_arrows_home_end_and_the_page_keys_move_the_selection_and_it_is_scrolled_into_view() {
    let mut w = W::new("move", false);
    w.open("", true);
    assert_eq!(w.p().selected, None);
    let sel = |w: &mut W| w.p().selected.clone();
    w.key(Key::ArrowDown);
    assert_eq!(sel(&mut w).as_deref(), Some("Alpha"));
    w.key(Key::ArrowDown);
    assert_eq!(sel(&mut w).as_deref(), Some("alpine"));
    w.key(Key::End);
    assert_eq!(sel(&mut w).as_deref(), Some("Gamma"));
    w.key(Key::ArrowDown);
    assert_eq!(sel(&mut w).as_deref(), Some("Gamma"), "it stops at the last");
    w.key(Key::ArrowUp);
    assert_eq!(sel(&mut w).as_deref(), Some("beta"));
    w.key(Key::Home);
    assert_eq!(sel(&mut w).as_deref(), Some("Alpha"));
    w.key(Key::PageDown);
    assert_eq!(sel(&mut w).as_deref(), Some("Gamma"));
    w.key(Key::PageUp);
    assert_eq!(sel(&mut w).as_deref(), Some("Alpha"));
    assert!(!w.p().reveal, "the selection was brought into view and the wish is spent");
}

// spec: PICK-013
#[test]
fn pick_013_enter_and_right_go_in_backspace_and_left_go_up_and_the_folder_left_is_selected() {
    let mut w = W::new("inout", false);
    w.open("", true);
    w.key(Key::Home);
    w.key(Key::Enter);
    assert_eq!(w.p().rel, PathBuf::from("Alpha"));
    assert_eq!(w.p().selected, None, "a new folder has nothing selected");
    w.key(Key::ArrowDown);
    w.key(Key::ArrowRight);
    assert_eq!(w.p().rel, PathBuf::from("Alpha").join("Inner"));
    w.key(Key::Backspace);
    assert_eq!(w.p().rel, PathBuf::from("Alpha"));
    assert_eq!(w.p().selected.as_deref(), Some("Inner"), "the folder that was left is selected");
    w.key(Key::ArrowLeft);
    assert!(w.p().rel.as_os_str().is_empty());
    assert_eq!(w.p().selected.as_deref(), Some("Alpha"));
    assert!(w.answer().is_none(), "going about chooses nothing");
}

// spec: PICK-013
#[test]
fn pick_013_typing_narrows_the_folders_and_selects_the_first_and_ctrl_enter_chooses_the_selected_one() {
    let mut w = W::new("filter", false);
    w.open("", false);
    w.type_text("al");
    assert_eq!(w.p().filter, "al", "the filter field has the keyboard at once");
    assert_eq!(w.p().shown(), ["Alpha", "alpine"], "any case, anywhere in the name");
    assert_eq!(w.p().selected.as_deref(), Some("Alpha"));
    w.type_text("pi");
    assert_eq!(w.p().shown(), ["alpine"]);
    assert_eq!(w.p().selected.as_deref(), Some("alpine"), "a selection that is hidden gives way");
    assert!(w.painted("📁  alpine") && !w.painted("📁  beta"), "{:?}", w.all_text());
    // with text in the filter Backspace edits it, and does not go up
    w.key(Key::Backspace);
    assert_eq!(w.p().filter, "alp");
    w.key_with(Key::Enter, Modifiers::COMMAND);
    assert_eq!(w.answer().as_deref(), Some("alpine"));
    assert!(w.app.pick.vault_picker().is_none(), "the dialog is closed");
}

// spec: PICK-013
#[test]
fn pick_013_choose_takes_the_selected_or_the_shown_folder_and_the_root_only_with_the_whole_vault_choice() {
    let mut w = W::new("choose", false);
    w.open("Alpha", false);
    w.click("Choose");
    assert_eq!(w.answer().as_deref(), Some("Alpha"), "the shown folder when none is selected");
    w.open("", false);
    w.click("Choose");
    assert!(w.p().error.as_deref().is_some_and(|e| e.contains("Choose a folder")), "{:?}", w.p().error);
    assert!(!w.painted("Whole vault"), "this ask has no whole vault");
    w.key(Key::Home);
    w.click("Choose");
    assert_eq!(w.answer().as_deref(), Some("Alpha"), "the selected folder");
    w.open("beta", true);
    w.key(Key::ArrowLeft);
    assert!(w.painted("Whole vault"), "{:?}", w.all_text());
    w.click("Whole vault");
    assert_eq!(w.answer().as_deref(), Some(""), "empty is the whole vault");
}

// spec: PICK-013, PICK-009
#[test]
fn pick_013_escape_and_cancel_close_the_dialog_with_no_answer() {
    let mut w = W::new("cancel", false);
    w.open("", true);
    w.key(Key::Escape);
    assert!(w.app.pick.vault_picker().is_none());
    assert_eq!(w.answer(), None);
    w.open("", true);
    w.click("Cancel");
    assert!(w.app.pick.vault_picker().is_none());
    assert_eq!(w.answer(), None);
}

// spec: PICK-013
#[test]
fn pick_013_a_click_selects_a_double_click_goes_in_and_the_parts_of_the_path_go_there() {
    let mut w = W::new("mouse", false);
    w.open("", true);
    w.click("📁  Alpha");
    assert_eq!(w.p().selected.as_deref(), Some("Alpha"));
    assert!(w.p().rel.as_os_str().is_empty(), "one click only selects");
    w.double_click("📁  Alpha");
    assert_eq!(w.p().rel, PathBuf::from("Alpha"));
    w.double_click("📁  Inner");
    assert_eq!(w.p().rel, PathBuf::from("Alpha").join("Inner"));
    w.click_part("Alpha");
    assert_eq!(w.p().rel, PathBuf::from("Alpha"), "a part of the path goes there");
    w.click_part("Vault");
    assert!(w.p().rel.as_os_str().is_empty());
    // the look of a row that can be clicked: the hand
    let p = w.pos("📁  beta");
    w.hl.frame(&mut w.app, vec![Event::PointerMoved(p)]);
    w.hl.frames(&mut w.app, 2);
    assert_eq!(w.hl.cursor, egui::CursorIcon::PointingHand);
}

// spec: PICK-014
#[test]
fn pick_014_without_the_system_dialog_setting_there_is_no_button_for_it_and_with_it_there_is() {
    let mut w = W::new("sys-off", false);
    w.open("", true);
    assert!(!w.painted("System dialog…"), "{:?}", w.all_text());
    w.key(Key::Escape);
    w.app.cfg.system_file_dialog = true;
    w.open("", true);
    assert!(w.painted("System dialog…"), "{:?}", w.all_text());
}

// spec: PICK-014
#[test]
fn pick_014_a_folder_the_system_dialog_answers_outside_the_vault_is_refused_with_the_reason_and_the_dialog_stays() {
    let mut w = W::new("sys-out", true);
    let outside = w.base.join("elsewhere");
    std::fs::create_dir_all(&outside).unwrap();
    w.app.pick = Host::with_native(Arc::new(Answers(vec![outside])));
    // a frame puts the new host's hub where the asks look for it
    w.hl.frames(&mut w.app, 2);
    w.open("", true);
    w.click("System dialog…");
    poll_until("the refusal", || {
        w.hl.frame(&mut w.app, vec![]);
        w.p().error.is_some()
    });
    assert!(w.p().error.as_deref().is_some_and(|e| e.contains("outside the vault")), "{:?}", w.p().error);
    assert!(w.app.pick.vault_picker().is_some(), "the dialog stays open");
    assert_eq!(w.answer(), None, "nothing was chosen");
}

// spec: PICK-014
#[test]
fn pick_014_a_folder_the_system_dialog_answers_inside_the_vault_is_chosen_as_a_vault_path() {
    let mut w = W::new("sys-in", true);
    let inner = w.root().join("Alpha").join("Inner");
    w.app.pick = Host::with_native(Arc::new(Answers(vec![inner])));
    w.hl.frames(&mut w.app, 2);
    w.open("", false);
    w.click("System dialog…");
    poll_until("the answer", || {
        w.hl.frame(&mut w.app, vec![]);
        w.app.pick.vault_picker().is_none()
    });
    assert_eq!(w.answer().as_deref(), Some("Alpha/Inner"));
}
