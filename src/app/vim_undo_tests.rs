//! Ctrl+Z, Ctrl+Y and Ctrl+Shift+Z in the text of a note walk the history of that note, with Vim-style editing too (EDIT-508, #1987), in the whole
//! window, headless.

use super::{Options, ShaleApp};
use crate::note_props::unstamped;
use crate::ui_test_support::Headless;
use crate::vim::Mode;
use eframe::egui::{Event, Key, Modifiers};
use std::path::Path;

const REDO: [(Key, Modifiers); 2] = [(Key::Y, Modifiers::COMMAND), (Key::Z, Modifiers::COMMAND.plus(Modifiers::SHIFT))];

struct W {
    app: ShaleApp,
    hl: Headless,
    dir: test_dir::TestDir,
}

impl W {
    /// A window with A open in the editor, which has the keyboard, and B closed.
    fn new(tag: &str, vim: bool, a: &str, b: &str) -> W {
        let dir = test_dir::TestDir::new(&format!("vim-undo-{tag}"));
        for (rel, text) in [("A.md", a), ("B.md", b)] {
            std::fs::write(dir.join(rel), text).unwrap();
        }
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        app.cfg.vim_mode = vim;
        let mut w = W { app, hl: Headless::new_held(), dir };
        w.hl.settle(&mut w.app);
        w.open("A.md");
        w
    }

    /// Open the note in the tab that is in front.
    fn open(&mut self, rel: &str) {
        self.app.open(Path::new(rel), false);
        self.app.focus_editor();
        self.hl.frames(&mut self.app, 5);
        let id = self.app.tabbar.tabs[self.app.tabbar.active].editor.id;
        assert!(self.hl.ctx().memory(|m| m.has_focus(id)), "the text of {rel} has the keyboard");
    }

    /// The cursor goes to the start of the note, as `gg` puts it: a note opened the first time has it at the end.
    fn cursor_at_start(&mut self) {
        self.app.tabbar.tabs[self.app.tabbar.active].editor.pending_cursor = Some(0);
        self.hl.frames(&mut self.app, 3);
    }

    fn type_text(&mut self, s: &str) {
        self.hl.frame(&mut self.app, vec![Event::Text(s.into())]);
        self.hl.frames(&mut self.app, 2);
    }

    fn undo(&mut self) {
        self.hl.tap(&mut self.app, Key::Z, Modifiers::COMMAND);
    }

    fn insert_mode(&self) -> bool {
        self.app.tabbar.tabs[self.app.tabbar.active].editor.vim.mode == Mode::Insert
    }

    fn text(&self, rel: &str) -> String {
        unstamped(&self.app.notes[Path::new(rel)].text)
    }

    fn file(&self, rel: &str) -> String {
        unstamped(&std::fs::read_to_string(self.dir.join(rel)).unwrap())
    }
}

// spec: EDIT-508
#[test]
fn edit_508_ctrl_z_after_going_to_another_note_in_the_same_tab_leaves_that_note_as_it_is() {
    for (tag, vim, insert) in [("normal", true, false), ("insert", true, true), ("plain", false, false)] {
        let mut w = W::new(tag, vim, "the text of A\n", "the text of B\n");
        w.open("B.md");
        if insert {
            w.type_text("i");
            assert!(w.insert_mode());
        }
        // the break: in `apply_requests` call `typing_history` only without vim, and in `follow_note` leave out `drop_undo_points`
        w.undo();
        for (key, modifiers) in REDO {
            w.hl.tap(&mut w.app, key, modifiers);
        }
        w.undo();
        for (rel, want) in [("A.md", "the text of A\n"), ("B.md", "the text of B\n")] {
            assert_eq!(w.file(rel), want, "{tag}: the file of {rel}");
        }
        assert_eq!(w.text("B.md"), "the text of B\n", "{tag}");
    }
}

// spec: EDIT-508
#[test]
fn edit_508_ctrl_z_in_insert_mode_takes_back_the_typing_and_u_and_redo_go_on_from_there() {
    let mut w = W::new("typing", true, "one\n", "b\n");
    w.cursor_at_start();
    w.type_text("i");
    w.type_text("first ");
    w.hl.tap(&mut w.app, Key::Escape, Modifiers::NONE);
    w.type_text("i");
    w.type_text("second ");
    let both = w.text("A.md");
    assert!(both.contains("first") && both.contains("second"), "{both:?}");
    // the break: in `apply_requests` call `typing_history` only without vim
    w.undo();
    let first = w.text("A.md");
    assert_eq!(first, "first one\n", "exactly the typing since `i`, which was no step yet");
    assert!(w.insert_mode(), "still in insert mode");
    for (key, modifiers) in REDO {
        w.hl.tap(&mut w.app, key, modifiers);
        assert_eq!(w.text("A.md"), both, "{key:?} brings it back");
        w.undo();
        assert_eq!(w.text("A.md"), first);
    }
    w.hl.tap(&mut w.app, Key::Escape, Modifiers::NONE);
    w.type_text("u");
    assert_eq!(w.text("A.md"), "one\n", "`u` takes the step before");
    w.hl.tap(&mut w.app, Key::R, Modifiers::COMMAND);
    assert_eq!(w.text("A.md"), first, "Ctrl+R gives it back");
    // and Ctrl+Z after a command of normal mode takes back that command
    w.type_text("dd");
    assert_ne!(w.text("A.md"), first);
    w.undo();
    assert_eq!(w.text("A.md"), first);
}

// spec: EDIT-508
#[test]
fn edit_508_ctrl_z_after_a_sync_changed_the_note_takes_back_that_change_and_nothing_else() {
    let mut w = W::new("reload", true, "one\ntwo\n", "b\n");
    let synced = "one\ntwo\nthree, from a sync\n";
    w.app.notes.get_mut(Path::new("A.md")).unwrap().text = synced.into();
    w.hl.frames(&mut w.app, 3);
    w.type_text("i");
    w.type_text("typed ");
    w.undo();
    assert_eq!(w.text("A.md"), synced, "the typing alone");
    // the change from outside is a step of its own (EDIT-021): it can be taken back and given again
    w.undo();
    assert_eq!(w.text("A.md"), "one\ntwo\n");
    w.hl.tap(&mut w.app, Key::Y, Modifiers::COMMAND);
    assert_eq!(w.text("A.md"), synced);
}

// spec: EDIT-508
#[test]
fn edit_508_ctrl_z_in_a_long_note_that_was_scrolled_leaves_every_line_where_it_is() {
    let long: String = (0..3000).map(|n| format!("line {n} of a long note\n\n")).collect();
    for vim in [true, false] {
        let mut w = W::new(&format!("long-{vim}"), vim, &long, "b\n");
        for (key, modifiers) in [(Key::End, Modifiers::COMMAND), (Key::Home, Modifiers::COMMAND)] {
            w.hl.tap(&mut w.app, key, modifiers);
            w.hl.frames(&mut w.app, 5);
            // the break: in `apply_requests` call `typing_history` only without vim, and in `place_box` never drop the undo points
            w.undo();
            assert!(w.text("A.md") == long, "vim: {vim}: the note changed by Ctrl+Z after {key:?}");
        }
    }
}

// spec: EDIT-511
#[test]
fn edit_511_ctrl_z_in_the_title_field_does_not_rename_the_note_to_the_one_shown_before() {
    let mut w = W::new("title", false, "the text of A\n", "the text of B\n");
    let title = |w: &W| eframe::egui::Id::unique(("title", w.app.tabbar.tabs[w.app.tabbar.active].id));
    let focus = |w: &mut W| {
        let id = title(w);
        w.hl.ctx().memory_mut(|m| m.request_focus(id));
        w.hl.frames(&mut w.app, 3);
        assert!(w.hl.ctx().memory(|m| m.has_focus(id)), "the title has the keyboard");
    };
    focus(&mut w);
    w.open("B.md");
    focus(&mut w);
    // the break: in `title_follows` leave out `forget_undo`
    w.undo();
    assert_eq!(w.app.tabbar.tabs[w.app.tabbar.active].title_buf, "B");
    w.hl.tap(&mut w.app, Key::Enter, Modifiers::NONE);
    w.hl.settle(&mut w.app);
    assert!(w.dir.join("A.md").exists() && w.dir.join("B.md").exists(), "both files keep their names");
    let mut names: Vec<_> = std::fs::read_dir(&w.dir).unwrap().map(|e| e.unwrap().file_name()).filter(|n| n.to_string_lossy().ends_with(".md")).collect();
    names.sort();
    assert_eq!(names, ["A.md", "B.md"]);
}

// spec: EDIT-508
#[test]
fn edit_508_after_ctrl_z_in_normal_mode_the_next_command_acts_on_the_line_that_came_back() {
    let mut w = W::new("cursor", true, "one\ntwo\nthree\n", "b\n");
    w.cursor_at_start();
    w.type_text("dd");
    assert_eq!(w.text("A.md"), "two\nthree\n");
    w.undo();
    assert_eq!(w.text("A.md"), "one\ntwo\nthree\n");
    // the break: in `typing_history` leave out the filter of the cursor, so it goes behind the text that came back
    w.type_text("dd");
    assert_eq!(w.text("A.md"), "two\nthree\n", "the same line, not the one below");
}

// spec: EDIT-508
#[test]
fn edit_508_a_half_typed_command_does_not_go_on_after_ctrl_z() {
    let mut w = W::new("pending", true, "one\ntwo\nthree\n", "b\n");
    w.cursor_at_start();
    w.type_text("dd");
    w.type_text("d");
    w.undo();
    // the break: in `typing_history` leave out `drop_pending`
    w.type_text("d");
    assert_eq!(w.text("A.md"), "one\ntwo\nthree\n", "one `d` is no command");
    w.type_text("d");
    assert_eq!(w.text("A.md"), "two\nthree\n", "two are");
}
