//! Ctrl+N asks the name and the folder in the palette box and makes the note (PAL-020 to PAL-023, PAL-025, PAL-027).

use crate::app::{Modal, Options, ShaleApp, View};
use crate::keys::Keymap;
use crate::ui_test_support::Headless;
use eframe::egui::{Event, Key, Modifiers};
use std::path::{Path, PathBuf};
use test_dir::TestDir;

const CTRL: Modifiers = Modifiers { alt: false, ctrl: true, shift: false, mac_cmd: false, command: true };
const NONE: Modifiers = Modifiers::NONE;

/// A window over a vault with `A.md`, `Notes/B.md` and `Notes/Sub/C.md`; `A.md` is open.
struct W {
    app: ShaleApp,
    hl: Headless,
    dir: TestDir,
}

impl W {
    fn new(tag: &str) -> W {
        let dir = TestDir::new(&format!("new-note-{tag}"));
        for (rel, text) in [("A.md", "# One\nbody\n"), ("Notes/B.md", "bee\n"), ("Notes/Sub/C.md", "sea\n")] {
            let path = dir.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        app.cfg.date_prefix_new_notes = false;
        app.cfg.cursor_blink = false;
        app.keymap = Keymap::from_overrides_for(&app.cfg.keybindings, false);
        app.open(Path::new("A.md"), false);
        let mut w = W { app, hl: Headless::new(), dir };
        w.hl.frames(&mut w.app, 4);
        w
    }

    fn press(&mut self, key: Key, modifiers: Modifiers) {
        self.hl.frame(&mut self.app, vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }]);
        self.hl.frames(&mut self.app, 3);
    }

    fn type_text(&mut self, text: &str) {
        self.hl.frame(&mut self.app, vec![Event::Text(text.to_string())]);
        self.hl.frames(&mut self.app, 3);
    }

    fn shows(&self, text: &str) -> bool {
        self.hl.text.iter().any(|(t, _)| t == text)
    }

    fn exists(&self, rel: &[&str]) -> bool {
        self.dir.join(rel.iter().collect::<PathBuf>()).is_file()
    }

    fn open_path(&self) -> Option<PathBuf> {
        self.app.current_path()
    }

    /// How many files of the vault are notes now.
    fn files(&self) -> usize {
        fn count(dir: &Path) -> usize {
            std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).map(|p| if p.is_dir() { count(&p) } else { 1 }).sum()
        }
        count(&self.dir)
    }
}

// spec: PAL-020
#[test]
fn pal_020_ctrl_n_asks_a_name_then_a_folder_and_creates_the_note() {
    let mut w = W::new("two-steps");
    w.press(Key::N, CTRL);
    assert!(matches!(w.app.modal, Some(Modal::Palette)), "Ctrl+N opens the palette box");
    assert!(w.shows("Name of the note"), "the first step asks the name: {:?}", w.hl.text);
    assert_eq!(w.files(), 3, "nothing is written before the last answer");
    w.type_text("Plan");
    w.press(Key::Enter, NONE);
    assert!(w.shows("Make it in"), "the second step asks the folder: {:?}", w.hl.text);
    assert_eq!(w.files(), 3);
    w.type_text("Sub");
    w.press(Key::Enter, NONE);
    assert!(w.app.modal.is_none() && !w.app.palette.is_open(), "the last answer closes the box");
    let made = Path::new("Notes").join("Sub").join("Plan.md");
    assert!(w.exists(&["Notes", "Sub", "Plan.md"]), "the note is made in the folder chosen");
    assert_eq!(w.open_path(), Some(made), "and opened in the focused pane");
    let id = w.app.tabbar.tabs[w.app.tabbar.active].editor.id;
    assert!(w.hl.ctx().memory(|m| m.has_focus(id)), "with the cursor in it");
}

// spec: PAL-020
#[test]
fn pal_020_esc_in_the_folder_step_creates_nothing() {
    let mut w = W::new("esc");
    w.press(Key::N, CTRL);
    w.type_text("Never");
    w.press(Key::Enter, NONE);
    assert!(w.shows("Make it in"));
    w.press(Key::Escape, NONE);
    assert!(w.app.modal.is_none() && !w.app.palette.is_open());
    assert_eq!(w.files(), 3, "no note was made");
    assert_eq!(w.open_path(), Some(PathBuf::from("A.md")), "and the open note is the same");
    // Esc in the name step as well
    w.press(Key::N, CTRL);
    w.press(Key::Escape, NONE);
    assert_eq!(w.files(), 3);
}

// spec: PAL-022
#[test]
fn pal_022_the_folder_starts_at_the_open_notes_folder_then_the_selection_then_the_root() {
    let mut w = W::new("start");
    let make = |w: &mut W| {
        w.press(Key::N, CTRL);
        w.press(Key::Enter, NONE);
        w.press(Key::Enter, NONE);
        assert!(w.app.modal.is_none());
        w.open_path().unwrap()
    };
    // a selected folder does not beat the open note
    w.app.open(&Path::new("Notes").join("B.md"), false);
    w.hl.frames(&mut w.app, 3);
    w.app.tree.sel = Some(Path::new("Notes").join("Sub"));
    assert_eq!(make(&mut w), Path::new("Notes").join("Untitled.md"), "the folder of the open note");
    // no note open: the selected folder
    w.app.show_view(View::Keymap, false);
    w.hl.frames(&mut w.app, 3);
    assert_eq!(w.open_path(), None);
    w.app.tree.sel = Some(Path::new("Notes").join("Sub"));
    assert_eq!(make(&mut w), Path::new("Notes").join("Sub").join("Untitled.md"), "the selected folder");
    // no note open and nothing selected: the root
    w.app.show_view(View::Keymap, false);
    w.hl.frames(&mut w.app, 3);
    w.app.tree.sel = None;
    assert_eq!(make(&mut w), PathBuf::from("Untitled.md"), "the vault root");
}

// spec: PAL-022
#[test]
fn pal_022_ctrl_n_enter_enter_makes_untitled_beside_the_open_note() {
    let mut w = W::new("enter-enter");
    w.app.open(&Path::new("Notes").join("B.md"), false);
    w.hl.frames(&mut w.app, 3);
    for expected in ["Untitled.md", "Untitled 1.md"] {
        w.press(Key::N, CTRL);
        w.press(Key::Enter, NONE);
        w.press(Key::Enter, NONE);
        assert!(w.exists(&["Notes", expected]), "{expected} is next to the open note");
    }
}

// spec: PAL-023
#[test]
fn pal_023_ctrl_n_again_while_the_flow_is_open_does_nothing() {
    let mut w = W::new("again");
    w.press(Key::N, CTRL);
    w.type_text("Half");
    for step in 0..2 {
        w.press(Key::N, CTRL);
        assert!(matches!(w.app.modal, Some(Modal::Palette)) && w.app.palette.is_open(), "still the flow (step {step})");
        assert_eq!(w.files(), 3, "no second flow made a note");
        if step == 0 {
            assert_eq!(w.app.palette.open.as_ref().unwrap().text, "Half", "and the field kept its text");
            w.press(Key::Enter, NONE);
            assert!(w.shows("Make it in"));
        }
    }
    // the keys of the editor, the file list and the quick switcher do not leak into the box
    for key in [Key::O, Key::W, Key::E] {
        w.press(key, CTRL);
        assert!(matches!(w.app.modal, Some(Modal::Palette)), "{key:?} left the flow");
    }
    assert_eq!(w.files(), 3);
    w.press(Key::Enter, NONE);
    assert!(w.exists(&["Half.md"]), "the flow ends where it was, with one note");
    assert_eq!(w.files(), 4);
}

// spec: PAL-027
#[test]
fn pal_027_new_untitled_still_makes_untitled_numbered() {
    let mut w = W::new("untitled");
    w.app.new_untitled(Path::new("Notes"));
    w.app.new_untitled(Path::new("Notes"));
    assert!(w.exists(&["Notes", "Untitled.md"]) && w.exists(&["Notes", "Untitled 1.md"]), "numbered like VAULT-010");
    assert_eq!(w.open_path(), Some(Path::new("Notes").join("Untitled 1.md")), "and the new note is open");
    // an empty name in the flow is the same
    w.press(Key::N, CTRL);
    w.press(Key::Enter, NONE);
    w.press(Key::Enter, NONE);
    assert!(w.exists(&["Notes", "Untitled 2.md"]), "the open note's folder");
}

// spec: PAL-025
#[test]
fn pal_025_the_file_lists_new_note_goes_through_create() {
    use std::sync::{Arc, Mutex};
    let mut w = W::new("file-list");
    let seen: Arc<Mutex<Vec<PathBuf>>> = Arc::default();
    let (mine, log) = (w.dir.to_path_buf(), seen.clone());
    crate::note_create::on_created(move |_, _, _, file| {
        if file.starts_with(&mine) {
            log.lock().unwrap().push(file.to_path_buf());
        }
        Ok(())
    });
    // the action the button and the context menu of the file list push (`panels::file_explorer`)
    w.app.actions.push(crate::app::Action::NewNote { folder: PathBuf::from("Notes") });
    w.hl.frames(&mut w.app, 3);
    let made = w.dir.join("Notes").join("Untitled.md");
    assert!(made.is_file(), "the note is made in the folder given");
    assert_eq!(seen.lock().unwrap().clone(), [made], "by note_create: its hook saw it");
}
