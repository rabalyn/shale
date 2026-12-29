//! Folding a callout in the whole window (EDIT-159, headless): the click on the title writes the other
//! fold mark into the note, as one undo step of its own, and a note that cannot be written folds in
//! the view only.

use super::callout_fold::NOT_SAVED;
use super::{Options, ShaleApp};
use crate::callout::Fold;
use crate::ui_test_support::{poll_until, Headless};
use eframe::egui::PointerButton;
use std::path::Path;

const NOTE: &str = "Callouts.md";
const TEXT: &str = "# Callouts\n\n> [!note]- Closed\n> hidden body\n\n> [!tip]+ Open\n> shown body\n";

struct W {
    app: ShaleApp,
    hl: Headless,
    root: test_dir::TestDir,
}

impl W {
    fn new(tag: &str, extra: &[(&str, &str)]) -> W {
        let root = test_dir::TestDir::new(&format!("callout-ui-{tag}"));
        std::fs::write(root.join(NOTE), TEXT).unwrap();
        for (name, text) in extra {
            std::fs::write(root.join(name), text).unwrap();
        }
        let app = ShaleApp::build(Options { screenshot: None, vault: Some(root.to_path_buf()), view: None, keys: None }, false);
        let mut w = W { app, hl: Headless::new_held(), root };
        w.hl.settle(&mut w.app);
        w.app.open(Path::new(NOTE), false);
        w.app.tabbar.tabs[w.app.tabbar.active].reading = true;
        w.hl.frames(&mut w.app, 4);
        w
    }

    fn text(&self) -> String {
        self.app.notes.get(Path::new(NOTE)).unwrap().text.clone()
    }

    fn file(&self) -> String {
        std::fs::read_to_string(self.root.join(NOTE)).unwrap()
    }

    fn shows(&self, text: &str) -> bool {
        self.hl.text.iter().any(|(t, _)| t == text)
    }

    /// Click the title with this label, and wait until the window is quiet.
    fn click(&mut self, label: &str) {
        let r = self.hl.find_label(&mut self.app, label);
        self.hl.click(&mut self.app, r.center(), PointerButton::Primary);
        self.hl.frames(&mut self.app, 4);
    }

    /// Undo the last step of the note, as its editor does.
    fn undo(&mut self) -> String {
        let mut text = self.text();
        assert!(self.app.undo.of(Path::new(NOTE)).undo(&mut text).is_some(), "a step to undo");
        text
    }

    fn toasted(&self) -> bool {
        self.app.toasts.iter().any(|(m, _)| m == NOT_SAVED)
    }
}

/// The note without the properties a save adds (`created:` and `modified:`, VAULT-045).
fn plain(text: &str) -> String {
    text.strip_prefix("---\n").and_then(|r| r.split_once("---\n")).map_or(text.to_string(), |(_, body)| body.to_string())
}

/// The number of characters in which two texts of the same length differ.
fn differ(a: &str, b: &str) -> usize {
    assert_eq!(a.len(), b.len(), "the same length");
    a.chars().zip(b.chars()).filter(|(x, y)| x != y).count()
}

// spec: EDIT-159
#[test]
fn edit_159_a_click_on_the_title_writes_the_other_mark_into_the_note_and_the_file() {
    let mut w = W::new("write", &[]);
    assert!(!w.shows("hidden body") && w.shows("shown body"));
    w.click("Closed");
    let now = w.text();
    assert_eq!(differ(&plain(&now), TEXT), 1, "one character");
    assert_eq!(plain(&now), TEXT.replacen("[!note]-", "[!note]+", 1));
    assert!(w.shows("hidden body"), "the box is open");
    poll_until("the note is saved", || w.file() == now);
    assert!(!w.app.notes.get(Path::new(NOTE)).unwrap().dirty);
    // and back
    w.click("Closed");
    assert_eq!(plain(&w.text()), TEXT);
    assert!(!w.shows("hidden body"));
    poll_until("the note is saved again", || w.file() == w.text());
}

// spec: EDIT-159
#[test]
fn edit_159_a_flip_is_one_undo_step_and_two_flips_are_two_steps() {
    let mut w = W::new("undo", &[]);
    w.click("Closed");
    w.click("Open");
    assert_eq!(plain(&w.text()), TEXT.replacen("[!note]-", "[!note]+", 1).replacen("[!tip]+", "[!tip]-", 1));
    let mut text = w.undo();
    assert_eq!(plain(&text), TEXT.replacen("[!note]-", "[!note]+", 1), "the last flip alone");
    assert!(w.app.undo.of(Path::new(NOTE)).undo(&mut text).is_some());
    assert_eq!(plain(&text), TEXT, "the first flip is a step of its own");
}

// spec: EDIT-159
#[test]
fn edit_159_nothing_is_written_when_the_note_is_opened_scrolled_or_left() {
    let mut w = W::new("quiet", &[]);
    w.hl.frames(&mut w.app, 20);
    assert!(!w.app.notes.get(Path::new(NOTE)).unwrap().dirty);
    assert_eq!(w.file(), TEXT);
    w.app.tabbar.tabs[w.app.tabbar.active].reading = false;
    w.hl.frames(&mut w.app, 4);
    w.app.tabbar.tabs[w.app.tabbar.active].reading = true;
    w.hl.frames(&mut w.app, 4);
    assert_eq!(w.text(), TEXT);
    assert_eq!(w.file(), TEXT);
}

// spec: EDIT-159
#[test]
fn edit_159_a_note_with_an_open_conflict_folds_in_the_view_and_writes_nothing() {
    let mut w = W::new("conflict", &[("Callouts (conflict 2026-11-21 1424).md", "# Other\n")]);
    w.click("Closed");
    assert!(w.shows("hidden body"), "the box opens in the view");
    assert!(w.toasted(), "and says that the mark was not saved");
    w.hl.frames(&mut w.app, 10);
    assert_eq!(w.text(), TEXT);
    assert_eq!(w.file(), TEXT);
    assert!(w.app.undo.of(Path::new(NOTE)).undo(&mut TEXT.to_string()).is_none(), "no step");
}

// spec: EDIT-159
#[test]
fn edit_159_a_note_that_could_not_be_read_is_never_written_and_a_stale_offset_changes_nothing() {
    let mut w = W::new("stale", &[]);
    let at = TEXT.find("note]-").unwrap() + 5;
    // the note changed since the view was drawn: the offset is not a mark any more
    w.app.fold_callout(Path::new(NOTE), at + 1, Fold::Open);
    assert_eq!(w.text(), TEXT);
    assert!(!w.toasted());
    w.app.notes.get_mut(Path::new(NOTE)).unwrap().unreadable = Some("no access".into());
    w.app.fold_callout(Path::new(NOTE), at, Fold::Open);
    assert_eq!(w.text(), TEXT);
    assert!(w.toasted());
    // writing the mark it already has changes nothing either
    w.app.notes.get_mut(Path::new(NOTE)).unwrap().unreadable = None;
    w.app.fold_callout(Path::new(NOTE), at, Fold::Closed);
    assert_eq!(w.text(), TEXT);
}
