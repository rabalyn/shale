//! Places and texts that the editor keeps from one frame to the next, when the note is another one by then: the undo points of the text box
//! (EDIT-508, #1987) and what was asked for the next frame (EDIT-509, #1986).

use super::tests::{vault_for_tests, Harness};
use super::*;
use egui::Event;

struct Rig {
    h: Harness,
    ed: NoteEditor,
    v: Vault,
    _d: test_dir::TestDir,
}

impl Rig {
    fn new(tag: &str, vim: bool) -> Rig {
        let (v, d) = vault_for_tests(tag);
        let mut ed = NoteEditor::new(egui::Id::unique(tag.to_string()));
        ed.vim_enabled = vim;
        ed.request_focus = true;
        Rig { h: Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] }, ed, v, _d: d }
    }

    fn frame(&mut self, rel: &str, text: &mut String, events: Vec<Event>) -> Option<EditorAction> {
        self.h.frame(&mut self.ed, text, &self.v, Path::new(rel), events).1
    }
}

/// Whether the text box of the editor could go back from `now` to another text with the undo points of its own.
fn has_points(ctx: &egui::Context, ed: &NoteEditor, now: &str) -> bool {
    let Some(state) = egui::text_edit::TextEditState::load(ctx, ed.id) else { return false };
    let (mut undoer, mut at) = (state.undoer(), (CCursorRange::one(CCursor::new(0)), now.to_string()));
    while let Some(before) = undoer.undo(&at).cloned() {
        if before.1 != now {
            return true;
        }
        at = before;
    }
    false
}

// spec: EDIT-508
#[test]
fn edit_508_the_undo_points_of_a_text_box_go_with_the_note_and_with_a_change_from_outside() {
    for vim in [true, false] {
        let mut r = Rig::new(&format!("undo-points-{vim}"), vim);
        let (mut a, mut b) = ("the text of A\n".to_string(), "the text of B\n".to_string());
        for _ in 0..3 {
            r.frame("A.md", &mut a, vec![]);
        }
        // the box has seen nothing but A: its points are for A's text
        assert!(has_points(&r.h.ctx, &r.ed, "another text"), "vim: {vim}: the box keeps points while the note stays");
        // the break: in `follow_note` leave out `drop_undo_points`
        for _ in 0..3 {
            r.frame("B.md", &mut b, vec![]);
            assert!(!has_points(&r.h.ctx, &r.ed, &b), "vim: {vim}: no point of A is left");
        }
        b.push_str("from a sync\n");
        for _ in 0..3 {
            r.frame("B.md", &mut b, vec![]);
            assert!(!has_points(&r.h.ctx, &r.ed, &b), "vim: {vim}: no point of the text before the sync is left");
        }
    }
}

// spec: EDIT-508
#[test]
fn edit_508_the_undo_points_of_a_text_box_go_when_either_end_of_its_part_of_the_note_moves() {
    let ctx = egui::Context::default();
    let mut ed = NoteEditor::new(egui::Id::unique("undo-part"));
    let part = |end: usize| Base { byte: 0, char: 0, line: 0, end };
    ed.place_box(&ctx, Base::WHOLE, usize::MAX, 0);
    ed.sel().record_before(&ctx, "the whole note");
    ed.place_box(&ctx, Base::WHOLE, usize::MAX, 0);
    assert!(has_points(&ctx, &ed, "other"), "the same part: they stay");
    // the break: in `place_box` leave out the comparison of `tail`
    ed.place_box(&ctx, part(5), 5, 9);
    assert!(!has_points(&ctx, &ed, "other"), "the part ends elsewhere, and starts where it did");
}

const STAMP: &str = "---\ncreated: 2026-01-01\n---\n";

// spec: EDIT-509
#[test]
fn edit_509_a_dropped_link_follows_the_properties_a_save_adds_and_goes_nowhere_in_a_changed_note() {
    let mut r = Rig::new("drop-stale", false);
    let mut text = "first\nsecond\n".to_string();
    r.frame("A.md", &mut text, vec![]);
    r.ed.insert_links(Path::new("A.md"), Some(6), "[[Plan]]".into());
    text.insert_str(0, STAMP);
    // the break: in `apply_links` take the char index in `text` as it is now
    r.frame("A.md", &mut text, vec![]);
    assert_eq!(text, format!("{STAMP}first\n[[Plan]]second\n"));
    r.ed.insert_links(Path::new("A.md"), Some(40), "[[Plan]]".into());
    text.push_str("more\n");
    let now = text.clone();
    let said = r.frame("A.md", &mut text, vec![]);
    assert_eq!(text, now);
    assert!(matches!(said, Some(EditorAction::Say(why)) if why == crate::i18n::tr("insert-changed")));
}

// spec: EDIT-509
#[test]
fn edit_509_a_link_for_the_cursor_goes_into_no_other_note() {
    let mut r = Rig::new("link-other-note", false);
    let (mut a, mut b) = ("the text of A\n".to_string(), "the text of B\n".to_string());
    r.frame("A.md", &mut a, vec![]);
    r.ed.insert_links(Path::new("A.md"), None, "[[Plan]]".into());
    // the break: in `apply_requests` leave out the comparison of the note
    r.frame("B.md", &mut b, vec![]);
    assert_eq!(b, "the text of B\n");
}

// spec: EDIT-509
#[test]
fn edit_509_a_template_replaces_only_what_it_was_started_on() {
    let seen = "first\nsecond\n";
    // only the properties changed: the selection it replaces is found behind them
    let mut r = Rig::new("template-stale", false);
    let mut text = seen.to_string();
    r.frame("A.md", &mut text, vec![]);
    r.ed.insert_template((Path::new("A.md"), seen), 6..12, "other".into(), 5);
    text.insert_str(0, STAMP);
    // the break: in `apply_template` use `replace` as it is
    r.frame("A.md", &mut text, vec![]);
    assert_eq!(text, format!("{STAMP}first\nother\n"));
    // the properties are to be replaced and are others now, or the text changed: nothing is written, and it says so
    for (front, before, after) in [(Some((0, "---\na: 1\n---\n".to_string())), STAMP, ""), (None, "", "more\n")] {
        let mut text = seen.to_string();
        let mut r = Rig::new("template-refused", false);
        r.frame("A.md", &mut text, vec![]);
        match front {
            Some(front) => r.ed.insert_template_merged((Path::new("A.md"), seen), 6..12, "other".into(), 5, front),
            None => r.ed.insert_template((Path::new("A.md"), seen), 6..12, "other".into(), 5),
        }
        text = format!("{before}{text}{after}");
        let now = text.clone();
        let said = r.frame("A.md", &mut text, vec![]);
        assert_eq!(text, now);
        assert!(matches!(said, Some(EditorAction::Say(why)) if why == crate::i18n::tr("insert-changed")));
    }
}
