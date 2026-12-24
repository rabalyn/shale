//! The list of a link source opened at a place (EXT-444): the text is untouched until the pick, which is one step of undo, a selection is the label and is replaced, and a
//! text that changed meanwhile gets nothing written. The registry is one per process: each test uses an owner and a prefix of its own.

use super::tests::{vault_for_tests, Harness};
use super::*;
use crate::link_prefix::{self, Listing, Row, Source};
use egui::Event;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

const REL: &str = "Start here.md";
const URL: &str = "https://git.example.test/ada/shale/issues/12";
const BEFORE: &str = "alpha beta gamma";

/// One row; the heading says what it was asked for.
#[derive(Default)]
struct Echo {
    asked: AtomicUsize,
}

impl Source for Echo {
    fn list(&self, typed: &str) -> Listing {
        self.asked.fetch_add(1, Ordering::Relaxed);
        let row = Row { label: "the row".into(), detail: String::new(), link: link_prefix::markdown_link("shale#12", URL), download: None };
        Listing { header: format!("Asked for <{typed}>"), rows: vec![row], hint: None }
    }

    fn revision(&self) -> u64 {
        0
    }
}

/// An editor with the keyboard, its text and the history that lasts from frame to frame.
struct Rig {
    ed: NoteEditor,
    h: Harness,
    v: Vault,
    _d: test_dir::TestDir,
    text: String,
    undo: crate::undo::Histories,
    source: Arc<Echo>,
}

impl Rig {
    fn new(tag: &str, prefix: &str, selection: (usize, usize)) -> Rig {
        let (v, d) = vault_for_tests(tag);
        let source = Arc::<Echo>::default();
        link_prefix::register(tag, link_prefix::Shown { name: "Echo", icon: "test" }, prefix, None, source.clone());
        let mut ed = NoteEditor::new(egui::Id::unique(tag.to_string()));
        ed.request_focus = true;
        let h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        let mut b = Rig { ed, h, v, _d: d, text: BEFORE.to_string(), undo: Default::default(), source };
        b.frame(vec![]);
        b.frame(vec![]);
        b.ed.set_selection(&b.h.ctx, CCursorRange::two(CCursor::new(selection.0), CCursor::new(selection.1)));
        b.frame(vec![]);
        b
    }

    fn frame(&mut self, events: Vec<Event>) -> Option<EditorAction> {
        self.h.time += 0.05;
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 700.0))), time: Some(self.h.time), events, ..Default::default() };
        let (ed, text, v, undo) = (&mut self.ed, &mut self.text, &self.v, &mut self.undo);
        let mut action = None;
        let mut out = self.h.ctx.run_ui(raw, |ui| {
            crate::overlay::begin_frame(ui.ctx());
            egui::CentralPanel::default().show(ui, |ui| {
                action = ed.show(ui, text, v, Note { rel: Path::new(REL), undo }, &EditorFonts::uniform(15.0), false).1;
            });
        });
        out.textures_delta.clear();
        action
    }

    fn open(&mut self, owner: &str) {
        self.ed.open_link_list(owner);
        for _ in 0..3 {
            self.frame(vec![]);
        }
    }

    fn press(&mut self, key: Key, modifiers: Modifiers) -> Option<EditorAction> {
        self.frame(vec![Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers }])
    }

    fn open_list(&self) -> bool {
        self.ed.assist.ext.open && self.ed.assist.is_open()
    }
}

// spec: EXT-444
#[test]
fn ext_444_the_list_at_a_place_changes_nothing_until_the_pick_and_one_undo_takes_it_back() {
    let mut b = Rig::new("lpat-a", "tqka", (6, 10));
    b.open("lpat-a");
    assert!(b.open_list(), "the list is open without the prefix having been typed");
    assert_eq!(b.ed.assist.ext.listing.header, "Asked for <beta>", "the selection is searched for first");
    assert_eq!(b.text, BEFORE, "nothing is written before the pick");
    assert_eq!(b.source.asked.load(Ordering::Relaxed), 1, "asked once for the text, not in every frame");
    b.press(Key::Enter, Modifiers::NONE);
    assert_eq!(b.text, format!("alpha {} gamma", link_prefix::markdown_link("beta", URL)), "the selection is the label and is replaced");
    b.frame(vec![]);
    b.frame(vec![]);
    assert!(!b.ed.assist.is_open(), "closed after the pick");
    b.press(Key::Z, Modifiers::COMMAND);
    b.frame(vec![]);
    assert_eq!(b.text, BEFORE, "one step of undo");
    link_prefix::unregister("lpat-a");
}

// spec: EXT-444
#[test]
fn ext_444_without_a_selection_the_link_of_the_row_is_written_at_the_caret_and_esc_writes_nothing() {
    let mut b = Rig::new("lpat-b", "tqkb", (5, 5));
    b.open("lpat-b");
    b.press(Key::Escape, Modifiers::NONE);
    b.frame(vec![]);
    assert!(!b.ed.assist.is_open(), "Esc closes it");
    assert_eq!(b.text, BEFORE);
    b.open("lpat-b");
    b.press(Key::Enter, Modifiers::NONE);
    assert_eq!(b.text, format!("alpha{} beta gamma", link_prefix::markdown_link("shale#12", URL)));
    link_prefix::unregister("lpat-b");
}

// spec: EXT-444
#[test]
fn ext_444_a_text_that_changed_at_the_place_gets_nothing_written_and_the_person_is_told() {
    let mut b = Rig::new("lpat-c", "tqkc", (6, 10));
    b.open("lpat-c");
    b.text = "alpha BETA gamma".to_string();
    let action = b.press(Key::Enter, Modifiers::NONE);
    assert!(matches!(action, Some(EditorAction::Say(_))), "the person is told");
    assert_eq!(b.text, "alpha BETA gamma", "nothing was written");
    link_prefix::unregister("lpat-c");
}

// spec: EXT-446
#[test]
fn ext_446_after_the_prefix_changed_the_new_one_opens_the_list_and_the_old_one_does_not() {
    let mut b = Rig::new("lpat-d", "tqkd", (16, 16));
    link_prefix::register("lpat-d", link_prefix::Shown { name: "Echo", icon: "test" }, "tqkd", Some("tqke"), b.source.clone());
    b.frame(vec![Event::Text(" [[tqkd x".into())]);
    b.frame(vec![]);
    assert!(!b.ed.assist.ext.open, "the old prefix opens nothing");
    b.text = BEFORE.to_string();
    b.ed.set_selection(&b.h.ctx, CCursorRange::one(CCursor::new(16)));
    b.frame(vec![]);
    b.frame(vec![Event::Text(" [[tqke x".into())]);
    b.frame(vec![]);
    assert!(b.open_list(), "the new one does");
    link_prefix::unregister("lpat-d");
}

// spec: EDIT-330
#[test]
fn edit_330_the_list_of_notes_writes_nothing_until_the_pick_and_one_undo_takes_it_back() {
    let mut b = Rig::new("lpat-n", "tqkn", (5, 5));
    let steps = b.undo.of(Path::new(REL)).steps();
    b.open(crate::link_assist::NOTES);
    assert!(b.open_list(), "the list is open without [[ having been typed");
    assert_eq!(b.text, BEFORE);
    b.press(Key::Escape, Modifiers::NONE);
    b.frame(vec![]);
    assert!(!b.ed.assist.is_open(), "Esc closes it");
    assert_eq!((b.text.as_str(), b.undo.of(Path::new(REL)).steps()), (BEFORE, steps), "and leaves text and undo as they were");
    b.open(crate::link_assist::NOTES);
    let first = b.ed.assist.ext.listing.rows[0].link.clone();
    b.press(Key::Enter, Modifiers::NONE);
    assert_eq!(b.text, format!("alpha[[{first}]] beta gamma"));
    b.frame(vec![]);
    b.press(Key::Z, Modifiers::COMMAND);
    b.frame(vec![]);
    assert_eq!(b.text, BEFORE, "one step of undo");
    link_prefix::unregister("lpat-n");
}

// spec: EDIT-330, NBX-015
#[test]
fn edit_330_selected_words_become_the_words_of_the_link_and_cannot_end_it() {
    for (words, label) in [("a]b", "a)b"), ("a|b", "a¦b"), ("a\nb", "a b"), ("a[[b", "a((b")] {
        let mut b = Rig::new("lpat-l", "tqkl", (0, 0));
        b.text = format!("x {words} y");
        b.frame(vec![]);
        b.ed.set_selection(&b.h.ctx, CCursorRange::two(CCursor::new(2), CCursor::new(2 + words.chars().count())));
        b.frame(vec![]);
        b.open(crate::link_assist::NOTES);
        // whatever the words match, the first row is picked; with no match it is the row that makes a note of that name
        let Some(name) = b.ed.assist.ext.listing.rows.first().map(|r| r.link.clone()) else {
            panic!("no row for {words:?}");
        };
        b.press(Key::Enter, Modifiers::NONE);
        assert_eq!(b.text, format!("x [[{name}|{label}]] y"), "{words:?}");
        let links = markdown::find_links(&b.text);
        assert_eq!(links.len(), 1, "{:?}", b.text);
        assert_eq!(links[0].alias.as_deref(), Some(label));
    }
    link_prefix::unregister("lpat-l");
}

// spec: EDIT-330
#[test]
fn edit_330_in_a_line_of_a_table_the_bar_of_the_link_does_not_end_the_cell() {
    let mut b = Rig::new("lpat-t", "tqkt", (0, 0));
    b.text = "| a | b |\n|---|---|\n| Welcome | 2 |\n".to_string();
    b.frame(vec![]);
    let at = b.text.find("Welcome").expect("the cell");
    b.ed.set_selection(&b.h.ctx, CCursorRange::two(CCursor::new(at), CCursor::new(at + 7)));
    b.frame(vec![]);
    b.open(crate::link_assist::NOTES);
    b.press(Key::Enter, Modifiers::NONE);
    let row = b.text.lines().nth(2).expect("the row");
    assert_eq!(crate::table::split_cells(row).len(), 2, "{:?}", b.text);
    assert!(row.contains("\\|Welcome]]"), "{:?}", b.text);
    link_prefix::unregister("lpat-t");
}

/// Keeps what it was asked for; `server`: it says that its rows come from a server (EXT-435).
#[derive(Default)]
struct Typed {
    asked: std::sync::Mutex<String>,
    server: bool,
}

impl Source for Typed {
    fn list(&self, typed: &str) -> Listing {
        *self.asked.lock().unwrap() = typed.to_string();
        let row = Row { label: "the row".into(), detail: String::new(), link: link_prefix::markdown_link("A1|22/224", URL), download: None };
        Listing { header: "Typed".into(), rows: vec![row], hint: None }
    }

    fn revision(&self) -> u64 {
        0
    }

    fn asks_server(&self) -> bool {
        self.server
    }
}

/// An editor whose text is `before` with the caret at its end, with a [`Typed`] source behind `prefix`.
fn typing(tag: &str, prefix: &str, before: &str, server: bool) -> (Rig, Arc<Typed>) {
    let mut b = Rig::new(tag, "unused", (0, 0));
    let source = Arc::new(Typed { server, ..Default::default() });
    link_prefix::register(tag, link_prefix::Shown { name: "Typed", icon: "test" }, prefix, None, source.clone());
    b.text = before.to_string();
    b.frame(vec![]);
    let end = before.chars().count();
    b.ed.set_selection(&b.h.ctx, CCursorRange::one(CCursor::new(end)));
    b.frame(vec![]);
    (b, source)
}

impl Rig {
    /// One letter a frame, as a person types.
    fn type_in(&mut self, what: &str) {
        for c in what.chars() {
            self.frame(vec![Event::Text(c.to_string())]);
        }
        self.frame(vec![]);
    }
}

// spec: EXT-522
// spec: EXT-444
#[test]
fn ext_444_a_stamp_of_the_front_matter_while_the_list_is_open_moves_the_place_with_the_text() {
    // the autosave adds the front matter to a note without one, and changes the `modified:` of a note with one
    let stamped = "---\ncreated: 2026-12-24T06:34:47+00:00\nmodified: 2026-12-24T06:34:47+00:00\n---\n";
    let older = "---\nmodified: 2026-01-01T00:00:00+00:00\n---\n";
    for (n, head) in ["", older].into_iter().enumerate() {
        let tag = format!("lpat-stamp-{n}");
        let mut b = Rig::new(&tag, ["tqkc", "tqkd"][n], (6, 10));
        b.text = format!("{head}{BEFORE}");
        b.frame(vec![]);
        b.ed.set_selection(&b.h.ctx, CCursorRange::two(CCursor::new(head.len() + 6), CCursor::new(head.len() + 10)));
        b.frame(vec![]);
        b.open(&tag);
        assert_eq!(b.ed.assist.ext.listing.header, "Asked for <beta>", "the list was opened on the selection");
        b.text = format!("{stamped}{BEFORE}");
        b.frame(vec![]);
        let action = b.press(Key::Enter, Modifiers::NONE);
        assert!(action.is_none(), "no message");
        assert_eq!(b.text, format!("{stamped}alpha {} gamma", link_prefix::markdown_link("beta", URL)));
        link_prefix::unregister(&tag);
    }
}

// spec: EXT-444
#[test]
fn ext_444_a_body_that_changed_under_a_new_front_matter_gets_nothing_written() {
    let mut b = Rig::new("lpat-stamp-other", "tqke", (6, 10));
    b.open("lpat-stamp-other");
    let other = "---\nmodified: x\n---\nalpha BETA gamma";
    b.text = other.to_string();
    b.frame(vec![]);
    let action = b.press(Key::Enter, Modifiers::NONE);
    assert!(matches!(action, Some(EditorAction::Say(_))));
    assert_eq!(b.text, other);
    link_prefix::unregister("lpat-stamp-other");
}

#[test]
fn ext_522_a_typed_bar_is_part_of_the_name_and_the_row_keeps_its_cells() {
    // (the text before the typed piece, the text after the pick's place)
    let places = [("paragraph", "see ", "", "|"), ("cell", "| a | b |\n|---|---|\n| x | ", "", "\\|"), ("header", "| a | b |\n|---|---|\n| 1 | 2 |\n\n| c | ", "\n|---|---|\n", "\\|"), ("quote", "> | a |\n> |---|\n> | ", " |\n", "\\|")];
    for (n, (name, before, after, bar)) in places.into_iter().enumerate() {
        for (typed_bar, server) in [("|", n % 2 == 0), ("\\|", n % 2 == 1)] {
            let tag = format!("ext522-{name}-{}{}", typed_bar.len(), server);
            let prefix = format!("tqt{}{}", ["a", "b", "c", "d"][n], ["a", "b"][typed_bar.len() - 1]);
            let (mut b, source) = typing(&tag, &prefix, before, server);
            b.text.push_str(after);
            b.type_in(&format!("[[{prefix} A1{typed_bar}22"));
            // (nothing is reformatted while it is typed: the row is not touched before the pick)
            assert_eq!(b.text, format!("{before}[[{prefix} A1{typed_bar}22{after}"), "{name} {typed_bar}");
            assert!(b.open_list(), "{name} {typed_bar}: {:?}", b.text);
            // (outside a table the text is searched as it is typed)
            let searched = if name == "paragraph" { format!("A1{typed_bar}22") } else { "A1|22".to_string() };
            assert_eq!(source.asked.lock().unwrap().as_str(), searched, "{name} {typed_bar}");
            b.press(Key::Enter, Modifiers::NONE);
            let link = format!("[A1{bar}22/224]({URL})");
            assert_eq!(b.text, format!("{before}{link}{after}"), "{name} {typed_bar}");
            link_prefix::unregister(&tag);
        }
    }
}

// spec: EXT-522
#[test]
fn ext_522_a_note_link_with_an_alias_has_no_list_and_a_typed_bar_is_one_undo_step_away() {
    let (mut b, _) = typing("ext522n", "tqkn", "", false);
    for typed in ["[[note|words", " [[tqkn|", " [[tqknx a|b"] {
        b.type_in(typed);
        assert!(!b.ed.assist.is_open(), "{typed:?}: {:?}", b.text);
    }
    b.type_in(" [[tqkn A1|");
    assert!(b.open_list());
    b.press(Key::Escape, Modifiers::NONE);
    b.type_in("22");
    assert!(!b.ed.assist.is_open(), "Esc holds while typing on");
    b.type_in(" [[tqkn A1|22");
    let before = b.text.clone();
    // (typing since the last step is one step with what follows it: cut here, so that the step is the pick alone)
    b.undo.of(Path::new(REL)).checkpoint(&before);
    b.press(Key::Enter, Modifiers::NONE);
    assert_eq!(b.text, before.strip_suffix("[[tqkn A1|22").unwrap().to_string() + &*link_prefix::markdown_link("A1|22/224", URL));
    b.frame(vec![]);
    b.press(Key::Z, Modifiers::COMMAND);
    b.frame(vec![]);
    assert_eq!(b.text, before, "one step of undo");
    link_prefix::unregister("ext522n");
}
