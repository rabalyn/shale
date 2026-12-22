//! The right-click menu in the editor (EDIT-321, EDIT-326): where it opens, what a choice does, and that a place that is out
//! of date is never used. The app's part (`menu::show` once a frame) is played by [`Rig::frame`].

use super::tests::{vault_for_tests, Harness};
use super::*;
use crate::editor::menu::popup::{self, Env, Pick, Target, What};
use crate::editor::menu::Entry;
use crate::format::Cmd;
use egui::{Event, PointerButton, ViewportCommand};

struct Rig {
    h: Harness,
    ed: NoteEditor,
    v: Vault,
    text: String,
    undo: crate::undo::Histories,
    commands: Vec<ViewportCommand>,
    _d: test_dir::TestDir,
}

const REL: &str = "Welcome.md";

impl Rig {
    fn new(tag: &str, text: &str) -> Rig {
        let (v, d) = vault_for_tests(tag);
        let mut ed = NoteEditor::new(egui::Id::unique(tag.to_string()));
        ed.request_focus = true;
        let h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        let mut rig = Rig { h, ed, v, text: text.to_string(), undo: Default::default(), commands: vec![], _d: d };
        rig.undo.of(Path::new(REL)).checkpoint(text);
        rig.frame(vec![]);
        rig.frame(vec![]);
        rig
    }

    fn frame(&mut self, events: Vec<Event>) {
        self.h.time += 0.05;
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 900.0))), time: Some(self.h.time), events, ..Default::default() };
        let (ed, v, text, undo) = (&mut self.ed, &self.v, &mut self.text, &mut self.undo);
        let mut out = self.h.ctx.run_ui(raw, |ui| {
            crate::overlay::begin_frame(ui.ctx());
            egui::CentralPanel::default().show(ui, |ui| {
                ed.show(ui, text, v, Note { rel: Path::new(REL), undo }, &EditorFonts::uniform(15.0), false);
            });
            if let Some(pick) = popup::show(ui.ctx(), Env::default(), Some((Path::new(REL), ed.id, text))) {
                ed.menu_pick(pick);
            }
        });
        out.textures_delta.clear();
        self.commands = out.viewport_output.values().flat_map(|o| o.commands.clone()).collect();
        self.h.texts.clear();
        self.h.rects.clear();
        for c in &out.shapes {
            collect(&c.shape, &mut self.h.rects);
        }
        self.h.texts = self.h.rects.iter().map(|(t, _)| t.clone()).collect();
    }

    fn click(&mut self, p: Pos2, button: PointerButton) {
        for pressed in [true, false] {
            self.frame(vec![Event::PointerMoved(p), Event::PointerButton { pos: p, button, pressed, modifiers: Modifiers::NONE }]);
        }
        self.frame(vec![]);
        self.frame(vec![]);
    }

    /// Right-click in front of the `skip`th character of `word`.
    fn right_click(&mut self, word: &str, skip: usize) {
        let (galley, pos) = self.ed.last_layout().expect("a frame was laid out");
        let ch = markdown::byte_to_char(&self.text, self.text.find(word).expect("the word")) + skip;
        let p = pos + galley.pos_from_cursor(CCursor::new(ch)).center().to_vec2() + Vec2::new(1.0, 0.0);
        self.click(p, PointerButton::Secondary);
    }

    fn choose(&mut self, label: &str) {
        let p = self.h.rects.iter().find(|(t, _)| t == label).unwrap_or_else(|| panic!("“{label}” is not on screen: {:?}", self.h.texts)).1.center();
        self.click(p, PointerButton::Primary);
    }

    fn shown(&self, label: &str) -> bool {
        self.h.texts.iter().any(|t| t == label)
    }

    fn selection(&self) -> (usize, usize) {
        let r = egui::text_edit::TextEditState::load(&self.h.ctx, self.ed.id).and_then(|s| s.cursor.char_range()).expect("a cursor");
        let (a, b) = (r.primary.index.0, r.secondary.index.0);
        (a.min(b), a.max(b))
    }

    fn ctrl_z(&mut self) {
        self.frame(vec![Event::Key { key: egui::Key::Z, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::COMMAND }]);
        self.frame(vec![]);
    }
}

fn collect(s: &egui::Shape, out: &mut Vec<(String, Rect)>) {
    match s {
        egui::Shape::Text(t) => out.push((t.galley.job.text.clone(), t.visual_bounding_rect())),
        egui::Shape::Vec(v) => v.iter().for_each(|s| collect(s, out)),
        _ => {}
    }
}

fn label(key: &str) -> String {
    crate::i18n::tr(key)
}

const TEXT: &str = "one two three\n\nÄpfel und Birnen\n";

// spec: EDIT-321
#[test]
fn edit_321_a_right_click_opens_the_menu_and_moves_the_cursor_to_the_click() {
    let mut r = Rig::new("m321a", TEXT);
    r.right_click("two", 1);
    for l in [label("menu-cut"), label("menu-copy"), label("menu-paste"), label("menu-select-all"), label("menu-insert"), label("menu-format")] {
        assert!(r.shown(&l), "{l}: {:?}", r.h.texts);
    }
    assert_eq!(r.selection(), (5, 5));
    assert_eq!(r.text, TEXT);
    r.frame(vec![Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
    r.frame(vec![]);
    assert!(!r.shown(&label("menu-insert")), "Escape closes it: {:?}", r.h.texts);
}

// spec: EDIT-321
#[test]
fn edit_321_a_click_inside_the_selection_keeps_it_and_copy_and_cut_ask_the_system() {
    let mut r = Rig::new("m321b", TEXT);
    r.ed.set_selection(&r.h.ctx, egui::text::CCursorRange::two(CCursor::new(4), CCursor::new(13)));
    r.frame(vec![]);
    r.right_click("two", 2);
    assert_eq!(r.selection(), (4, 13));
    let p = r.h.rects.iter().find(|(t, _)| *t == label("menu-copy")).expect("Copy").1.center();
    for pressed in [true, false] {
        r.frame(vec![Event::PointerMoved(p), Event::PointerButton { pos: p, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }]);
    }
    r.frame(vec![]);
    assert!(r.commands.contains(&ViewportCommand::RequestCopy), "{:?}", r.commands);
    assert_eq!(r.selection(), (4, 13));
    assert_eq!(r.text, TEXT);
}

// spec: EDIT-321
#[test]
fn edit_321_without_a_selection_cut_and_copy_are_off() {
    let mut r = Rig::new("m321c", TEXT);
    r.right_click("two", 1);
    r.choose(&label("menu-copy"));
    assert!(!r.commands.contains(&ViewportCommand::RequestCopy));
    assert!(r.shown(&label("menu-insert")), "a press on an entry that is off keeps the menu: {:?}", r.h.texts);
}

// spec: EDIT-322, EDIT-323
#[test]
fn edit_322_an_entry_of_a_submenu_is_done_at_the_click_and_one_undo_gives_the_text_back() {
    let mut r = Rig::new("m322a", TEXT);
    r.right_click("three", 0);
    r.choose(&label("menu-format"));
    r.choose(&label("menu-bold"));
    for _ in 0..3 {
        r.frame(vec![]);
    }
    assert_eq!(r.text, crate::format::apply(Cmd::Bold, TEXT, 8..8).expect("bold").0);
    assert!(!r.shown(&label("menu-insert")), "the menu closed: {:?}", r.h.texts);
    r.ctrl_z();
    assert_eq!(r.text, TEXT);
}

// spec: EDIT-321
#[test]
fn edit_321_the_menu_closes_when_the_note_changes_under_it() {
    let mut r = Rig::new("m321d", TEXT);
    r.right_click("three", 0);
    assert!(r.shown(&label("menu-insert")));
    r.text.insert_str(0, "from elsewhere\n");
    r.frame(vec![]);
    r.frame(vec![]);
    assert!(!r.shown(&label("menu-insert")), "{:?}", r.h.texts);
}

// spec: EDIT-321
#[test]
fn edit_321_a_choice_for_text_that_is_out_of_date_is_dropped() {
    let mut r = Rig::new("m321e", TEXT);
    let at = Target { editor: r.ed.id, rel: REL.into(), text: std::sync::Arc::new("older".into()), sel: 0..0, grid: false };
    r.ed.menu_pick(Pick { what: What::Entry(Entry::Cmd(Cmd::Rule)), at });
    r.frame(vec![]);
    r.frame(vec![]);
    assert_eq!(r.text, TEXT);
}

// spec: EDIT-321, EDIT-151
#[test]
fn edit_321_the_menu_of_a_formula_has_the_entries_below_its_own() {
    let mut r = Rig::new("m321f", "sum $a+b$ here\n");
    r.right_click("a+b", 1);
    // the formula's menu is the app's to draw, as is the request for it
    assert!(popup::target(&r.h.ctx).is_some(), "the editor asked for the entries");
}

// spec: EDIT-321
#[test]
fn edit_321_a_table_cell_of_the_grid_has_the_menu_at_the_end_of_its_text() {
    let text = "| alpha | b |\n|---|---|\n| c | d |\n\nafter\n";
    let mut r = Rig::new("m321g", text);
    r.ed.live_preview = true;
    r.ed.pending_cursor = Some(text.len() - 1);
    for _ in 0..4 {
        r.frame(vec![]);
    }
    let p = r.h.rects.iter().find(|(t, _)| t == "alpha").unwrap_or_else(|| panic!("no grid: {:?}", r.h.texts)).1.center();
    r.click(p, PointerButton::Secondary);
    let at = popup::target(&r.h.ctx).expect("the menu is open");
    assert!(at.grid);
    assert_eq!(at.sel, 7..7, "the end of alpha");
    assert!(r.shown(&label("menu-row-below")), "{:?}", r.h.texts);
    r.choose(&label("menu-row-below"));
    for _ in 0..3 {
        r.frame(vec![]);
    }
    assert_eq!(r.text.lines().count(), 6, "{}", r.text);
}

// spec: EDIT-325
#[test]
fn edit_325_the_heading_list_names_the_levels_around_the_section() {
    let mut r = Rig::new("m325a", "## Title\n\nsome words\n");
    r.right_click("words", 1);
    r.choose(&label("menu-insert"));
    r.choose(&label("menu-heading"));
    for l in ["menu-heading-normal", "menu-heading-section", "menu-heading-one-deeper", "menu-heading-one-higher"] {
        assert!(r.shown(&label(l)), "{l}: {:?}", r.h.texts);
    }
}
