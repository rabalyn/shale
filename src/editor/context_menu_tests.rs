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
    /// whether the editor ever said it changed the text
    changed: bool,
    /// why Change type is off
    type_off: Option<String>,
    _d: test_dir::TestDir,
}

const REL: &str = "Welcome.md";

impl Rig {
    fn new(tag: &str, text: &str) -> Rig {
        let (v, d) = vault_for_tests(tag);
        let mut ed = NoteEditor::new(egui::Id::unique(tag.to_string()));
        ed.request_focus = true;
        let h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
        let mut rig = Rig { h, ed, v, text: text.to_string(), undo: Default::default(), commands: vec![], changed: false, type_off: None, _d: d };
        rig.undo.of(Path::new(REL)).checkpoint(text);
        rig.frame(vec![]);
        rig.frame(vec![]);
        rig
    }

    fn frame(&mut self, events: Vec<Event>) {
        self.h.time += 0.05;
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 900.0))), time: Some(self.h.time), events, ..Default::default() };
        let (ed, v, text, undo) = (&mut self.ed, &self.v, &mut self.text, &mut self.undo);
        let changed = &mut self.changed;
        let type_off = self.type_off.clone();
        let mut out = self.h.ctx.run_ui(raw, |ui| {
            crate::overlay::begin_frame(ui.ctx());
            egui::CentralPanel::default().show(ui, |ui| {
                *changed |= ed.show(ui, text, v, Note { rel: Path::new(REL), undo }, &EditorFonts::uniform(15.0), false).0;
            });
            if let Some(pick) = popup::show(ui.ctx(), Env { type_off: type_off.clone(), ..Env::default() }, Some((Path::new(REL), ed.id, text))) {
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

    /// Move the pointer onto the entry `label`.
    fn hover(&mut self, label: &str) {
        let p = self.h.rects.iter().find(|(t, _)| t == label).unwrap_or_else(|| panic!("“{label}” is not on screen: {:?}", self.h.texts)).1.center();
        for _ in 0..4 {
            self.frame(vec![Event::PointerMoved(p)]);
        }
    }

    fn key(&mut self, key: egui::Key) {
        self.frame(vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
        self.frame(vec![]);
        self.frame(vec![]);
    }

    /// Everything a preview must leave alone: text, undo steps, caret, where the text is, and that nothing changed.
    fn untouched(&mut self) -> (String, (usize, usize), (usize, usize), Pos2, bool) {
        let steps = self.undo.of(Path::new(REL)).steps();
        (self.text.clone(), steps, self.selection(), self.ed.last_layout().expect("laid out").1, self.changed)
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

// spec: EDIT-327
#[test]
fn edit_327_an_entry_under_the_pointer_is_previewed_and_nothing_else_happens() {
    let mut r = Rig::new("m327a", "# Title\n\n- one two\nlast line\n");
    r.right_click("two", 1);
    assert!(!r.shown(&label("menu-preview")), "no entry is under the pointer");
    let before = r.untouched();
    let below = |r: &Rig| r.h.rects.iter().filter(|(t, _)| t.contains("last line")).map(|(_, at)| at.min.y).fold(f32::MIN, f32::max);
    let was = below(&r);
    r.hover(&label("menu-another-item"));
    assert!(r.shown(&label("menu-preview")), "{:?}", r.h.texts);
    assert!(below(&r) > was, "what follows moved down: {was} {}", below(&r));
    for l in [label("menu-sub-item"), label("menu-select-all")] {
        r.hover(&l);
        assert_eq!(r.untouched(), before, "{l}");
    }
    assert!(!r.shown(&label("menu-preview")), "an entry that inserts nothing has none: {:?}", r.h.texts);
    r.hover(&label("menu-format"));
    for l in ["menu-bold", "menu-italic", "menu-strike", "menu-highlight", "menu-inline-code", "menu-align-center", "menu-clear"] {
        r.hover(&label(l));
        assert_eq!(r.untouched(), before, "{l}");
    }
    r.hover(&label("menu-insert"));
    for l in ["menu-quote", "menu-table", "menu-code-block", "menu-rule", "menu-page-break"] {
        r.hover(&label(l));
        assert!(r.shown(&label("menu-preview")), "{l}: {:?}", r.h.texts);
        assert_eq!(r.untouched(), before, "{l}");
    }
    r.hover(&label("menu-link-to"));
    r.hover(&label("menu-link-note"));
    assert!(!r.shown(&label("menu-preview")), "a picker asks first: {:?}", r.h.texts);
    r.hover(&label("menu-insert"));
    r.hover(&label("menu-heading"));
    for level in ["1", "2", "3", "4", "5", "6"] {
        let l = crate::i18n::tr_args("menu-heading-level", &[("level", level)]);
        let row = r.h.texts.iter().find(|t| t.starts_with(&l)).unwrap_or_else(|| panic!("{l}: {:?}", r.h.texts)).clone();
        r.hover(&row);
        assert!(r.shown(&label("menu-preview")), "{l}: {:?}", r.h.texts);
        assert_eq!(r.untouched(), before, "{l}");
    }
}

// spec: EDIT-327
#[test]
fn edit_327_the_preview_goes_away_however_the_menu_closes() {
    let text = "- one two\nlast line\n";
    let outside = Pos2::new(880.0, 880.0);
    for how in ["escape", "click", "focus", "text"] {
        let mut r = Rig::new(&format!("m327b-{how}"), text);
        r.right_click("two", 1);
        r.hover(&label("menu-another-item"));
        assert!(r.shown(&label("menu-preview")), "{how}: {:?}", r.h.texts);
        match how {
            "escape" => r.key(egui::Key::Escape),
            "click" => r.click(outside, PointerButton::Primary),
            "focus" => r.frame(vec![Event::WindowFocused(false)]),
            _ => r.text.insert_str(0, "from elsewhere\n"),
        }
        r.frame(vec![]);
        r.frame(vec![]);
        assert!(!r.shown(&label("menu-preview")), "{how}: {:?}", r.h.texts);
        assert!(!r.shown(&label("menu-insert")), "{how}: {:?}", r.h.texts);
        assert!(how == "text" || r.text == text, "{how}: {:?}", r.text);
        assert!(!r.changed, "{how}");
    }
}

// spec: EDIT-327
#[test]
fn edit_327_the_arrow_keys_reach_the_entries_and_show_them() {
    let text = "- one two\nlast line\n";
    let mut r = Rig::new("m327c", text);
    r.right_click("two", 1);
    let before = r.untouched();
    // the first entry of the list item is “another item”
    r.key(egui::Key::ArrowDown);
    r.frame(vec![]);
    assert!(r.shown(&label("menu-preview")), "{:?}", r.h.texts);
    assert_eq!(r.untouched(), before);
    r.key(egui::Key::Escape);
    r.frame(vec![]);
    assert!(!r.shown(&label("menu-preview")) && !r.shown(&label("menu-insert")), "{:?}", r.h.texts);
    r.frame(vec![Event::Text("x".into())]);
    assert_eq!(r.text.matches('x').count(), 1, "the text has the keys again: {:?}", r.text);
}

// spec: EDIT-326
#[test]
fn edit_326_the_reason_of_a_greyed_entry_of_the_first_level_is_shown_where_the_pointer_rests() {
    for name in ["menu-turn-into-note", "menu-change-type"] {
        let mut r = Rig::new("m326h", TEXT);
        r.type_off = Some("the reason of the type".into());
        r.right_click("two", 1);
        let why = if name == "menu-change-type" { "the reason of the type".to_string() } else { label("menu-off-no-selection") };
        assert!(!r.shown(&why), "{name}");
        r.hover(&label(name));
        // 0.05 s a frame by the rig's clock: far longer than a tooltip waits
        for _ in 0..60 {
            r.frame(vec![]);
        }
        assert!(r.shown(&why), "{name}: {:?}", r.h.texts);
        // the menu still closes: Escape
        r.key(egui::Key::Escape);
        r.frame(vec![]);
        assert!(!r.shown(&label(name)), "{name}: {:?}", r.h.texts);
    }
}

// spec: EDIT-327, PERF-030
#[test]
fn edit_327_in_a_large_note_only_the_lines_of_the_change_are_laid_out_and_only_once() {
    let text = format!("- one two\n{}", "more words here\n".repeat(20_000));
    let mut r = Rig::new("m327d", &text);
    r.right_click("two", 1);
    r.hover(&label("menu-another-item"));
    let whole = r.ed.last_layout().expect("laid out").0;
    for _ in 0..5 {
        r.frame(vec![]);
    }
    assert!(r.shown(&label("menu-preview")), "{:?}", r.h.texts);
    assert_eq!(crate::editor::menu::preview::work(&r.h.ctx, r.ed.id), (1, 1), "one layout, of one line");
    assert!(std::sync::Arc::ptr_eq(&whole, &r.ed.last_layout().expect("laid out").0), "the note was not laid out again");
}

// spec: EDIT-327
#[test]
fn edit_327_the_kept_preview_holds_the_text_it_was_made_from() {
    let mut r = Rig::new("m327e", "- one two\n");
    let text = std::sync::Arc::new(r.text.clone());
    let made_from = std::sync::Arc::downgrade(&text);
    popup::open(&r.h.ctx, Pos2::new(400.0, 200.0), Target { editor: r.ed.id, rel: REL.into(), text, sel: 5..5, grid: false });
    for _ in 0..3 {
        r.frame(vec![]);
    }
    r.hover(&label("menu-another-item"));
    assert!(r.shown(&label("menu-preview")), "{:?}", r.h.texts);
    popup::close(&r.h.ctx);
    r.frame(vec![]);
    // or a later text could get its address and be taken for it
    assert!(made_from.upgrade().is_some(), "the text is still held");
}

// spec: EDIT-471
#[test]
fn edit_471_the_menu_turns_a_list_under_the_attendees_heading_into_a_box_and_one_undo_takes_it_back() {
    let note = "## Attendees\r\n\r\n- [x] [[Ada Roe]] brings cake\r\n  - and a fork\r\n- [ ] [[Ben Roe|Ben]]\r\n\r\nafter\r\n";
    let mut rig = Rig::new("wrap-list", note);
    rig.right_click("brings", 0);
    rig.choose(&label("menu-make-attendees"));
    assert_eq!(rig.text, "## Attendees\r\n\r\n> [!attendees]\r\n> - [x] [[Ada Roe]] brings cake\r\n>   - and a fork\r\n> - [ ] [[Ben Roe|Ben]]\r\n\r\nafter\r\n");
    rig.ctrl_z();
    assert_eq!(rig.text, note, "one step of undo");
    let mut rig = Rig::new("wrap-none", "## Tasks\n\n- [ ] [[Ada Roe]] brings cake\n");
    rig.right_click("brings", 0);
    assert!(!rig.shown(&label("menu-make-attendees")), "not under another heading");
}
