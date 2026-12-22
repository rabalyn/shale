//! Shale's shortcuts under a modal dialog (KEY-038), driven in the whole window with real key presses.

use crate::app::{Modal, Options, ShaleApp};
use crate::ui_test_support::Headless;
use eframe::egui::{Event, Key, Modifiers};
use std::path::{Path, PathBuf};

const NOTE: &str = "A.md";
const CTRL: Modifiers = Modifiers { alt: false, ctrl: true, shift: false, mac_cmd: false, command: true };
const CTRL_SHIFT: Modifiers = Modifiers { alt: false, ctrl: true, shift: true, mac_cmd: false, command: true };

struct W {
    app: ShaleApp,
    hl: Headless,
    dir: test_dir::TestDir,
}

impl W {
    fn new(tag: &str) -> W {
        let dir = test_dir::TestDir::new(&format!("modal-keys-{tag}"));
        std::fs::write(dir.join(NOTE), "# One\nbody\n# Two\nmore").unwrap();
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        app.cfg.date_prefix_new_notes = false;
        app.cfg.cursor_blink = false;
        app.keymap = crate::keys::Keymap::from_overrides_for(&app.cfg.keybindings, false);
        app.open(Path::new(NOTE), false);
        let mut w = W { app, hl: Headless::new_held(), dir };
        w.hl.frames(&mut w.app, 4);
        w
    }

    fn press(&mut self, key: Key, modifiers: Modifiers) {
        self.hl.frame(&mut self.app, vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }]);
        self.hl.frames(&mut self.app, 3);
    }

    fn tabs(&self) -> usize {
        self.app.tabbar.tabs.len()
    }

    fn notes_on_disk(&self) -> usize {
        std::fs::read_dir(&self.dir).unwrap().filter_map(|e| e.ok()).filter(|e| e.path().extension().is_some_and(|x| x == "md")).count()
    }
}

// spec: KEY-038
#[test]
fn key_038_a_global_key_does_nothing_under_a_modal_dialog_and_works_again_after_it() {
    let mut w = W::new("global");
    w.app.open_settings(crate::settings::SettingsTab::Vault);
    w.hl.frames(&mut w.app, 3);
    let (tabs, notes) = (w.tabs(), w.notes_on_disk());
    w.press(Key::N, CTRL);
    w.press(Key::W, CTRL);
    w.press(Key::E, CTRL);
    assert_eq!((w.tabs(), w.notes_on_disk()), (tabs, notes), "no new note, no closed tab");
    assert!(matches!(w.app.modal, Some(Modal::Settings { .. })), "the dialog stays");
    // Esc closes it, then the same key works
    w.press(Key::Escape, Modifiers::NONE);
    assert!(w.app.modal.is_none());
    // Ctrl+N asks the name and the folder in the palette box (PAL-020): Enter, Enter makes the note
    w.press(Key::N, CTRL);
    w.press(Key::Enter, Modifiers::NONE);
    w.press(Key::Enter, Modifiers::NONE);
    assert_eq!(w.notes_on_disk(), notes + 1);
}

// spec: KEY-038
#[test]
fn key_038_a_note_key_does_nothing_under_a_modal_dialog() {
    let mut w = W::new("note");
    w.app.focus_editor();
    w.hl.frames(&mut w.app, 3);
    let text = w.app.notes.get(Path::new(NOTE)).unwrap().text.clone();
    w.app.modal = Some(Modal::DataUsage);
    w.hl.frames(&mut w.app, 3);
    w.press(Key::B, CTRL);
    w.press(Key::K, CTRL_SHIFT);
    w.press(Key::B, Modifiers::ALT);
    assert_eq!(w.app.notes.get(Path::new(NOTE)).unwrap().text, text, "the editor's bold key changed nothing");
}

// spec: KEY-038, EDIT-147
#[test]
fn key_038_the_check_covers_every_modal_dialog() {
    use crate::app::Modal as M;
    let mut w = W::new("kinds");
    let rel = PathBuf::from(NOTE);
    let dialogs: Vec<(&str, M)> = vec![
        ("quick switcher", M::QuickSwitch { query: String::new(), sel: 0 }),
        ("headings", M::Headings { rel: rel.clone(), query: String::new(), sel: 0 }),
        ("rename", M::Rename { rel: rel.clone(), name: String::new(), error: None }),
        ("new folder", M::NewFolder { parent: PathBuf::new(), name: String::new() }),
        ("confirm trash", M::ConfirmTrash { rel: rel.clone() }),
        ("settings", M::Settings { vault_path: String::new(), tab: crate::settings::SettingsTab::Vault, keys: Box::default(), find: Box::default() }),
        ("data usage", M::DataUsage),
        ("history", M::History),
        ("changes", M::Changes),
        ("sync wizard", M::SyncWizard),
        ("tex setup", M::TexSetup),
        ("lift paste", M::LiftPaste { text: String::new() }),
        ("outside files", M::OutsideFiles { text: String::new() }),
        ("thesis question", M::Thesis(Box::new(crate::thesis_bar::dialogs::Dialog { rel: rel.clone(), at: 0..0, ask: crate::thesis_bar::dialogs::Ask::Cite { rows: vec![], query: String::new(), sel: 0 } }))),
        ("formula builder", M::Formula(Box::new(crate::formula_builder::FormulaBuilder::new(rel.clone(), crate::formula_builder::Place::at(crate::formula_builder::Target::Note, "", 0..0))))),
    ];
    assert!(!w.app.shortcuts_blocked(), "no dialog, no block");
    for (name, m) in dialogs {
        w.app.modal = Some(m);
        assert!(w.app.shortcuts_blocked(), "{name} blocks the shortcuts");
    }
    w.app.modal = None;
    assert!(!w.app.shortcuts_blocked());
}

// spec: EDIT-140
#[test]
fn edit_140_ctrl_f_ctrl_h_and_f3_do_nothing_under_a_modal_dialog() {
    let mut w = W::new("find-keys");
    w.hl.frames(&mut w.app, 3);
    w.app.modal = Some(Modal::DataUsage);
    w.hl.frames(&mut w.app, 3);
    for (key, mods) in [(Key::F, CTRL), (Key::H, CTRL), (Key::F3, Modifiers::NONE), (Key::F3, Modifiers::SHIFT)] {
        w.press(key, mods);
        let editor = &w.app.tabbar.tabs[w.app.tabbar.active].editor;
        assert!(!editor.find.open && !editor.find.replace_open, "{key:?} opened the bar under a dialog");
    }
    // the dialog is still there, and after it closes Ctrl+F works
    assert!(matches!(w.app.modal, Some(Modal::DataUsage)));
    w.press(Key::Escape, Modifiers::NONE);
    assert!(w.app.modal.is_none());
    w.app.focus_editor();
    w.hl.frames(&mut w.app, 3);
    w.press(Key::F, CTRL);
    assert!(w.app.tabbar.tabs[w.app.tabbar.active].editor.find.open);
}

const F1: Modifiers = Modifiers::NONE;

impl W {
    /// The guide is the small sample one, in the folder `data` of the test; its copy is the vault it opens.
    fn with_guide(&mut self) -> PathBuf {
        // the stored form, as the window holds the copy once it is open (DEV-049)
        let root = crate::known_vaults::canonical(&self.dir).join("data");
        self.app.guide = crate::userguide::Places { files: crate::userguide::tests::SAMPLE, root: Some(root.clone()) };
        root.join(format!("userguide-{}", env!("CARGO_PKG_VERSION")))
    }

    fn vault_root(&self) -> Option<PathBuf> {
        self.app.vault.as_ref().map(|v| v.root.clone())
    }

    fn settle_press(&mut self, key: Key, modifiers: Modifiers) {
        self.press(key, modifiers);
        self.hl.settle(&mut self.app);
        self.hl.frames(&mut self.app, 3);
    }
}

// spec: KEY-038, KEY-013
#[test]
fn key_038_f1_in_settings_closes_settings_and_opens_the_guide() {
    let mut w = W::new("f1-settings");
    let copy = w.with_guide();
    let vault = w.vault_root();
    w.app.open_settings(crate::settings::SettingsTab::Vault);
    w.hl.frames(&mut w.app, 3);
    assert!(matches!(w.app.modal, Some(Modal::Settings { .. })));
    w.settle_press(Key::F1, F1);
    assert!(w.app.modal.is_none(), "Settings is closed");
    assert_ne!(w.vault_root(), vault);
    assert_eq!(w.vault_root(), Some(copy), "the guide is the open vault");
    assert_eq!(w.app.guide_after_dialog, 0, "nothing waits any more");
}

// spec: KEY-038, KEY-013
#[test]
fn key_038_f1_closes_other_dialogs_and_opens_the_guide() {
    let rel = PathBuf::from(NOTE);
    let dialogs: Vec<(&str, Modal)> = vec![
        ("data usage", Modal::DataUsage),
        ("quick switcher", Modal::QuickSwitch { query: String::new(), sel: 0 }),
        ("rename", Modal::Rename { rel: rel.clone(), name: String::new(), error: None }),
        ("confirm trash", Modal::ConfirmTrash { rel }),
    ];
    for (i, (name, modal)) in dialogs.into_iter().enumerate() {
        let mut w = W::new(&format!("f1-other-{i}"));
        let copy = w.with_guide();
        w.app.modal = Some(modal);
        w.hl.frames(&mut w.app, 3);
        w.settle_press(Key::F1, F1);
        assert!(w.app.modal.is_none(), "{name}: the dialog is closed");
        assert_eq!(w.vault_root(), Some(copy), "{name}: the guide is open");
        assert_eq!(w.notes_on_disk(), 1, "{name}: the dialog did nothing else");
    }
}

// spec: KEY-038
#[test]
fn key_038_f1_while_a_key_is_recorded_is_the_key_and_opens_no_guide() {
    let mut w = W::new("f1-capture");
    w.with_guide();
    let vault = w.vault_root();
    w.app.open_settings(crate::settings::SettingsTab::Keybindings);
    w.hl.frames(&mut w.app, 3);
    // the change of an action has started: the keys belong to the recording
    w.app.keymap.recording = true;
    match &mut w.app.modal {
        Some(Modal::Settings { keys, .. }) => keys.recording = Some((crate::keys::Action::Save, Vec::new())),
        _ => panic!("Settings is not open"),
    }
    w.settle_press(Key::F1, F1);
    assert!(matches!(w.app.modal, Some(Modal::Settings { .. })), "the dialog stays");
    assert_eq!(w.vault_root(), vault, "no guide");
    assert_eq!(w.app.guide_after_dialog, 0);
    match &w.app.modal {
        Some(Modal::Settings { keys, .. }) => {
            let chords = keys.recording.as_ref().map(|(_, c)| c.len());
            assert_eq!(chords, Some(1), "F1 was recorded as the key to bind");
        }
        _ => unreachable!(),
    }
}

// spec: KEY-038, KEY-013
#[test]
fn key_038_a_rebound_guide_key_works_under_a_dialog_and_f1_does_not() {
    use crate::keys::{Action, Binding};
    let mut w = W::new("f1-rebound");
    let copy = w.with_guide();
    let vault = w.vault_root();
    w.app.keymap.set(Action::UserGuide, Binding::parse("Ctrl+Alt+U").unwrap()).unwrap();
    w.app.open_settings(crate::settings::SettingsTab::Vault);
    w.hl.frames(&mut w.app, 3);
    w.settle_press(Key::F1, F1);
    assert!(matches!(w.app.modal, Some(Modal::Settings { .. })), "F1 is not the key any more");
    assert_eq!(w.vault_root(), vault);
    w.settle_press(Key::U, Modifiers { alt: true, ctrl: true, shift: false, mac_cmd: false, command: true });
    assert!(w.app.modal.is_none(), "the dialog is closed");
    assert_eq!(w.vault_root(), Some(copy));
}

// spec: KEY-038
#[test]
fn key_038_f1_under_a_dialog_that_stays_open_does_not_open_the_guide_when_it_is_closed_later() {
    use eframe::egui::{Id, Popup, ViewportId};
    let mut w = W::new("f1-stays");
    w.with_guide();
    let vault = w.vault_root();
    w.app.modal = Some(Modal::DataUsage);
    w.hl.frames(&mut w.app, 3);
    // a popup over the dialog takes the Esc, so the dialog stays open
    Popup::open_id(w.hl.ctx(), Id::unique("stuck-popup"));
    let ev = |pressed| Event::Key { key: Key::F1, physical_key: None, pressed, repeat: false, modifiers: F1 };
    w.hl.frame(&mut w.app, vec![ev(true)]);
    assert!(matches!(w.app.modal, Some(Modal::DataUsage)), "the dialog stayed");
    assert!(w.app.guide_after_dialog > 0, "the guide waits for the dialog");
    // every frame that leaves the wait open asks for the next one, so the wait ends in a few frames and not when the window next draws
    for _ in 0..10 {
        let out = w.hl.frame(&mut w.app, vec![]);
        if w.app.guide_after_dialog > 0 {
            assert_eq!(out.viewport_output[&ViewportId::ROOT].repaint_delay, std::time::Duration::ZERO, "the wait asks for a frame");
        }
    }
    assert_eq!(w.app.guide_after_dialog, 0, "the wait is over");
    // the person closes the dialog by hand much later
    Popup::close_all(w.hl.ctx());
    w.hl.frames(&mut w.app, 2);
    w.press(Key::Escape, Modifiers::NONE);
    w.hl.settle(&mut w.app);
    w.hl.frames(&mut w.app, 3);
    assert!(w.app.modal.is_none(), "the dialog is closed");
    assert_eq!(w.vault_root(), vault, "the guide did not open");
}

// spec: KEY-038, KEY-001
#[test]
fn key_038_f1_closes_a_picker_when_the_close_key_of_lists_is_rebound() {
    use crate::keys::{Action, Binding};
    let mut w = W::new("f1-listclose");
    let copy = w.with_guide();
    w.app.keymap.set(Action::ListClose, Binding::parse("Ctrl+Q").unwrap()).unwrap();
    w.app.modal = Some(Modal::Picker(crate::picker::Picker::new(crate::picker::Source::FileNames)));
    w.hl.frames(&mut w.app, 3);
    w.settle_press(Key::F1, F1);
    assert!(w.app.modal.is_none(), "the picker is closed");
    assert_eq!(w.vault_root(), Some(copy), "the guide is open");
}

/// A capture window with text typed in it.
fn typed_capture() -> Modal {
    use crate::templates::capture::{Back, Dest, Window};
    let dest = Dest::NewNote { folder: PathBuf::new(), name: "Idea".to_string(), prefix: false };
    let mut window = Window::new("Todo".to_string(), dest, "start".to_string(), 0, Back { pane: 0, tab: 0, note: None, cursor: None });
    window.text.push_str(" typed-1509");
    Modal::Capture(Box::new(window))
}

// spec: KEY-038, DATA-036
#[test]
fn key_038_f1_does_not_close_a_dialog_that_holds_text_and_opens_no_guide() {
    let mut w = W::new("f1-held");
    w.with_guide();
    let vault = w.vault_root();
    w.app.modal = Some(typed_capture());
    w.hl.frames(&mut w.app, 3);
    w.settle_press(Key::F1, F1);
    // break: in `guide_key_under_dialog` (app.rs) take out the test `refuse_for_dialog`
    assert!(matches!(&w.app.modal, Some(Modal::Capture(c)) if c.text == "start typed-1509"), "the window and its text stay");
    assert_eq!(w.vault_root(), vault, "no guide");
    assert_eq!(w.app.guide_after_dialog, 0, "nothing waits for the dialog to go");
    assert_eq!(w.app.toasts.iter().filter(|(t, _)| t.contains("another dialog was not opened")).count(), 1, "{:?}", w.app.toasts);
    // the key is used up: closing the dialog by hand opens nothing
    w.press(Key::Escape, Modifiers::NONE);
    w.hl.settle(&mut w.app);
    assert_eq!(w.vault_root(), vault);
}

// spec: KEY-038, DATA-036
#[test]
fn key_038_f1_closes_a_capture_window_that_is_as_it_opened_and_opens_the_guide() {
    use crate::templates::capture::{Back, Dest, Window};
    let mut w = W::new("f1-untouched");
    let copy = w.with_guide();
    let dest = Dest::NewNote { folder: PathBuf::new(), name: "Idea".to_string(), prefix: false };
    w.app.modal = Some(Modal::Capture(Box::new(Window::new("Todo".to_string(), dest, "start".to_string(), 0, Back { pane: 0, tab: 0, note: None, cursor: None }))));
    w.hl.frames(&mut w.app, 3);
    w.settle_press(Key::F1, F1);
    assert!(w.app.modal.is_none());
    assert_eq!(w.vault_root(), Some(copy));
}
