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

    fn ctrl_z(&mut self, rel: &str, text: &mut String) {
        self.frame(rel, text, vec![Event::Key { key: Key::Z, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::COMMAND }]);
        self.frame(rel, text, vec![]);
    }
}

// spec: EDIT-508
#[test]
fn edit_508_ctrl_z_with_vim_puts_no_text_of_another_note_into_this_one() {
    let mut r = Rig::new("undo-other-note", true);
    let (mut a, mut b) = ("the text of A\n".to_string(), "the text of B\n".to_string());
    for _ in 0..3 {
        r.frame("A.md", &mut a, vec![]);
    }
    assert!(r.h.ctx.memory(|m| m.has_focus(r.ed.id)), "the text has the keyboard");
    for _ in 0..3 {
        r.frame("B.md", &mut b, vec![]);
    }
    // the break: in `follow_note` leave out the `drop_undo_points` behind `is_another`
    r.ctrl_z("B.md", &mut b);
    assert_eq!((a.as_str(), b.as_str()), ("the text of A\n", "the text of B\n"));
}

// spec: EDIT-508
#[test]
fn edit_508_ctrl_z_with_vim_does_not_take_back_what_another_program_wrote_and_still_takes_back_typing() {
    let mut r = Rig::new("undo-reload", true);
    let mut text = "one\ntwo\n".to_string();
    for _ in 0..3 {
        r.frame("A.md", &mut text, vec![]);
    }
    text = "one\ntwo\nthree, from a sync\n".to_string();
    for _ in 0..3 {
        r.frame("A.md", &mut text, vec![]);
    }
    r.ctrl_z("A.md", &mut text);
    assert_eq!(text, "one\ntwo\nthree, from a sync\n");
    // typing in insert mode is still undone
    r.frame("A.md", &mut text, vec![Event::Text("i".into())]);
    r.frame("A.md", &mut text, vec![Event::Text("typed ".into())]);
    assert!(text.contains("typed "), "{text:?}");
    r.ctrl_z("A.md", &mut text);
    assert_eq!(text, "one\ntwo\nthree, from a sync\n");
}

// spec: EDIT-508
#[test]
fn edit_508_the_undo_points_of_a_text_box_go_when_either_end_of_its_part_of_the_note_moves() {
    let ctx = egui::Context::default();
    let mut ed = NoteEditor::new(egui::Id::unique("undo-part"));
    let part = |end: usize| Base { byte: 0, char: 0, line: 0, end };
    let has_points = |ed: &NoteEditor| egui::text_edit::TextEditState::load(&ctx, ed.id).unwrap().undoer().has_undo(&(CCursorRange::one(CCursor::new(0)), "other".to_string()));
    ed.place_box(&ctx, Base::WHOLE, usize::MAX, 0);
    ed.sel().record_before(&ctx, "the whole note");
    ed.place_box(&ctx, Base::WHOLE, usize::MAX, 0);
    assert!(has_points(&ed), "the same part: they stay");
    // the break: in `place_box` leave out the comparison of `tail`
    ed.place_box(&ctx, part(5), 5, 9);
    assert!(!has_points(&ed), "the part ends elsewhere, and starts where it did");
}

const STAMP: &str = "---\ncreated: 2026-01-01\n---\n";

// spec: EDIT-509
#[test]
fn edit_509_a_dropped_link_follows_the_properties_a_save_adds_and_goes_nowhere_in_a_changed_note() {
    let mut r = Rig::new("drop-stale", false);
    let mut text = "first\nsecond\n".to_string();
    r.frame("A.md", &mut text, vec![]);
    r.ed.insert_links(Some(6), "[[Plan]]".into());
    text.insert_str(0, STAMP);
    // the break: in `apply_links` take the char index in `text` as it is now
    r.frame("A.md", &mut text, vec![]);
    assert_eq!(text, format!("{STAMP}first\n[[Plan]]second\n"));
    r.ed.insert_links(Some(40), "[[Plan]]".into());
    text.push_str("more\n");
    let now = text.clone();
    let said = r.frame("A.md", &mut text, vec![]);
    assert_eq!(text, now);
    assert!(matches!(said, Some(EditorAction::Say(why)) if why == crate::i18n::tr("insert-changed")));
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
