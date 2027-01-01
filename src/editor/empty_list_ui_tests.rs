//! A list of suggestions with no row holds no key (#1613): Enter does what it does without the list, the next list item or a new line,
//! and the list closes; Tab indents as without it. One test for each kind of list; `[[x ` and `[[d ` are beside their own tests.

use super::tests::{vault_for_tests, Harness};
use super::*;
use egui::Event;

const REL: &str = "Start here.md";

fn key(key: Key) -> Event {
    Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers: Modifiers::NONE }
}

struct Fx {
    ed: NoteEditor,
    h: Harness,
    v: Vault,
    _dir: test_dir::TestDir,
    text: String,
}

impl Fx {
    /// An editor with the keyboard on an empty note, `typed` put in and the lists settled.
    fn typed(tag: &str, typed: &str) -> Fx {
        let (v, dir) = vault_for_tests(tag);
        let mut ed = NoteEditor::new(egui::Id::unique(tag.to_string()));
        ed.request_focus = true;
        let h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        let mut fx = Fx { ed, h, v, _dir: dir, text: String::new() };
        fx.frame(vec![]);
        fx.frame(vec![Event::Text(typed.into())]);
        fx.frame(vec![]);
        assert_eq!(fx.text, typed);
        fx
    }

    fn frame(&mut self, events: Vec<Event>) {
        self.h.frame(&mut self.ed, &mut self.text, &self.v, Path::new(REL), events);
    }

    /// Enter makes `want` of the text, and no list is left open.
    fn enter_gives(&mut self, want: &str) {
        self.frame(vec![key(Key::Enter)]);
        assert_eq!(self.text, want);
        self.frame(vec![]);
        assert_eq!(self.text, want);
        assert!(!self.ed.assist.is_open() && !self.ed.picker_visible(), "the list is closed");
    }
}

// spec: EDIT-002
#[test]
fn edit_002_a_file_list_with_no_row_does_not_hold_enter_in_a_list_item_or_a_line() {
    let mut fx = Fx::typed("empty-files", "- see [!zzz");
    assert!(fx.ed.picker_visible() && fx.ed.assist.media.items.is_empty(), "open, with no match");
    fx.enter_gives("- see [!zzz\n- ");
    let mut fx = Fx::typed("empty-files-line", "see [[!zzz");
    assert!(fx.ed.picker_visible() && fx.ed.assist.media.items.is_empty());
    fx.enter_gives("see [[!zzz\n");
}

// spec: EDIT-002
#[test]
fn edit_002_a_file_list_with_no_row_leaves_tab_to_the_list_item() {
    let mut fx = Fx::typed("empty-files-tab", "- a\n- see [!zzz");
    assert!(fx.ed.picker_visible() && fx.ed.assist.media.items.is_empty());
    fx.frame(vec![key(Key::Tab)]);
    assert_eq!(fx.text, "- a\n    - see [!zzz");
}

// spec: EDIT-002
#[test]
fn edit_002_a_file_list_with_no_row_leaves_a_typed_tab_in_the_text() {
    // the keys of some desktops arrive as typed text
    let mut fx = Fx::typed("empty-files-typed", "see [!zzz");
    assert!(fx.ed.picker_visible() && fx.ed.assist.media.items.is_empty());
    fx.frame(vec![Event::Text("\t".into())]);
    fx.frame(vec![]);
    assert_eq!(fx.text, "see [!zzz\t");
}

// spec: EDIT-001, LINK-016
#[test]
fn edit_001_a_heading_list_with_no_row_does_not_hold_enter() {
    // (the lists of notes and of people always have the row that makes a new one)
    let mut fx = Fx::typed("empty-heading", "- see [[#zzzqq");
    assert!(fx.ed.assist.ac_items.is_empty(), "no match");
    fx.enter_gives("- see [[#zzzqq\n- ");
}

// spec: EDIT-120, EDIT-124, EDIT-169, EDIT-170, EDIT-500
#[test]
fn edit_120_tags_citations_callout_types_and_the_bang_menu_with_no_match_do_not_hold_enter() {
    // (`> [!zzzqq` is a quote line, which Enter goes on: EDIT-500)
    for (tag, typed, want) in [("empty-tag", "- see #zzzqq", "- see #zzzqq\n- "), ("empty-cite", "- see [@zzzqq", "- see [@zzzqq\n- "), ("empty-callout", "> [!zzzqq", "> [!zzzqq\n> "), ("empty-bang", "- !zzzqq", "- !zzzqq\n- ")] {
        let mut fx = Fx::typed(tag, typed);
        let a = &fx.ed.assist;
        assert!(!a.tags.active && !a.cites.active && !a.callouts.active && !a.bang.active, "{typed:?}: a list with no match has no row");
        fx.enter_gives(want);
    }
}

// spec: EDIT-295
#[test]
fn edit_295_the_placeholder_list_with_no_match_does_not_hold_enter() {
    let mut fx = Fx::typed("empty-template", "x");
    fx.ed.assist.template.set(Some(&fx._dir), crate::templates::aid);
    fx.frame(vec![Event::Text(" {{zzzqq".into())]);
    fx.frame(vec![]);
    assert!(fx.ed.assist.template.aid().is_some() && !fx.ed.assist.is_open(), "a list with no match is not shown");
    fx.enter_gives("x {{zzzqq\n");
}
