//! The find bar (EDIT-135, EDIT-136, EDIT-137, KEY-054) driven in the whole window with real keys and clicks.

use crate::app::{Modal, Options, ShaleApp};
use crate::find_bar::FindBar;
use crate::ui_test_support::Headless;
use eframe::egui::{self, text::CCursor, text::CCursorRange, Event, Key, Modifiers};
use std::path::Path;

const NOTE: &str = "Start here.md";
const CTRL: Modifiers = Modifiers { alt: false, ctrl: true, shift: false, mac_cmd: false, command: true };

pub(crate) struct Fx {
    pub(crate) app: ShaleApp,
    pub(crate) hl: Headless,
    _dir: test_dir::TestDir,
    /// Holds the sync tree lock, so the autosave stamps nothing into the buffer in the middle of a test.
    _tree: Option<crate::git::TreeGuard>,
}

impl Fx {
    pub(crate) fn new(tag: &str, text: &str) -> Fx {
        let dir = test_dir::TestDir::new(&format!("findbar-{tag}"));
        crate::userguide::write_demo_vault(&dir).unwrap();
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        app.keymap = crate::keys::Keymap::from_overrides_for(&app.cfg.keybindings, false);
        // the two actions that move the keyboard one place have no default key since KEY-075: these tests bind Ctrl+H / Ctrl+L, as a person can
        app.keymap.set(crate::keys::Action::FocusSidebar, crate::keys::Binding::parse("Ctrl+H").unwrap()).unwrap();
        app.keymap.set(crate::keys::Action::FocusEditor, crate::keys::Binding::parse("Ctrl+L").unwrap()).unwrap();
        app.cfg.cursor_blink = false;
        app.open(Path::new(NOTE), false);
        let mut hl = Headless::new();
        hl.frames(&mut app, 4);
        app.notes.get_mut(Path::new(NOTE)).unwrap().text = (text.to_string()).into();
        hl.frames(&mut app, 3);
        let _tree = app.sync.tree.try_hold().expect("a new window has the tree lock free");
        Fx { app, hl, _dir: dir, _tree: Some(_tree) }
    }

    pub(crate) fn frames(&mut self, n: usize) {
        self.hl.frames(&mut self.app, n);
    }

    pub(crate) fn text(&self) -> String {
        self.app.notes.get(Path::new(NOTE)).unwrap().text.clone()
    }

    pub(crate) fn editor(&self) -> &crate::editor::NoteEditor {
        &self.app.tabbar.tabs[self.app.tabbar.active].editor
    }

    pub(crate) fn bar(&self) -> &FindBar {
        &self.editor().find
    }

    pub(crate) fn editor_id(&self) -> egui::Id {
        self.editor().id
    }

    pub(crate) fn press(&mut self, key: Key, modifiers: Modifiers) {
        for pressed in [true, false] {
            self.hl.frame(&mut self.app, vec![Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }]);
        }
        self.frames(2);
    }

    pub(crate) fn type_text(&mut self, s: &str) {
        self.hl.frame(&mut self.app, vec![Event::Text(s.to_string())]);
        self.frames(3);
    }

    /// The text box has the keyboard with this selection (chars).
    pub(crate) fn select(&mut self, from: usize, to: usize) {
        let id = self.editor_id();
        self.app.tabbar.tabs[self.app.tabbar.active].editor.request_focus = true;
        self.frames(3);
        let mut st = egui::text_edit::TextEditState::load(self.hl.ctx(), id).unwrap_or_default();
        st.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(from), CCursor::new(to))));
        st.store(self.hl.ctx(), id);
        self.frames(2);
    }

    /// The selected text of the editor.
    pub(crate) fn selected(&self) -> String {
        let r = egui::text_edit::TextEditState::load(self.hl.ctx(), self.editor_id()).and_then(|st| st.cursor.char_range()).unwrap();
        let (a, b) = (r.primary.index.0.min(r.secondary.index.0), r.primary.index.0.max(r.secondary.index.0));
        self.text().chars().skip(a).take(b - a).collect()
    }

    pub(crate) fn cursor(&self) -> usize {
        egui::text_edit::TextEditState::load(self.hl.ctx(), self.editor_id()).and_then(|st| st.cursor.char_range()).map_or(0, |r| r.primary.index.0)
    }

    pub(crate) fn field_has_focus(&self) -> bool {
        let id = crate::find_bar::field_id(self.editor_id());
        self.hl.ctx().memory(|m| m.has_focus(id))
    }

    pub(crate) fn text_has_focus(&self) -> bool {
        self.hl.ctx().memory(|m| m.has_focus(self.editor_id()))
    }

    /// Ctrl+F (F3 with vim-lite, where Ctrl+F is a page down in normal mode, KEY-081) and then these characters.
    pub(crate) fn find(&mut self, needle: &str) {
        self.open_bar();
        self.type_text(needle);
    }

    /// Open the bar with its key: Ctrl+F, or F3 (no search yet) in vim-lite's normal mode, where Ctrl+F pages (KEY-081).
    pub(crate) fn open_bar(&mut self) {
        if self.app.cfg.vim_mode {
            self.press(Key::F3, Modifiers::NONE);
        } else {
            self.press(Key::F, CTRL);
        }
    }

    pub(crate) fn scroll(&self) -> f32 {
        self.app.tabbar.tabs[self.app.tabbar.active].place.scroll.unwrap_or(0.0)
    }

    pub(crate) fn current_text(&self) -> Option<String> {
        let r = self.bar().current_range()?;
        Some(self.text()[r].to_string())
    }
}

/// The painted rectangles that have this fill.
fn rects_with(fx: &Fx, fill: egui::Color32) -> usize {
    fx.hl.rects.iter().filter(|(_, c)| *c == fill).count()
}

// spec: EDIT-135
#[test]
fn edit_135_ctrl_f_opens_the_bar_with_the_one_line_selection_as_its_text() {
    let mut fx = Fx::new("open", "one two three\nfour two five\n");
    assert!(!fx.bar().open, "closed at first");
    fx.select(4, 7);
    fx.press(Key::F, CTRL);
    assert!(fx.bar().open);
    assert_eq!(fx.bar().text, "two", "the selection became the text of the field");
    assert!(fx.field_has_focus(), "the field has the keyboard");
    assert_eq!(fx.bar().matches().len(), 2, "searched at once");
    fx.type_text("x");
    assert_eq!(fx.bar().text, "x", "typing replaced the selected text");
}

// spec: EDIT-135
#[test]
fn edit_135_a_multi_line_selection_or_none_keeps_the_last_text() {
    let mut fx = Fx::new("keeps", "one two three\nfour two five\n");
    fx.find("two");
    fx.press(Key::Escape, Modifiers::NONE);
    assert!(!fx.bar().open);
    fx.select(0, 17);
    fx.press(Key::F, CTRL);
    assert_eq!(fx.bar().text, "two", "a selection of several lines does not replace it");
    fx.press(Key::Escape, Modifiers::NONE);
    fx.select(2, 2);
    fx.press(Key::F, CTRL);
    assert_eq!(fx.bar().text, "two", "no selection keeps it");
    assert!(fx.field_has_focus());
}

// spec: EDIT-135
#[test]
fn edit_135_enter_and_shift_enter_and_f3_walk_the_matches_and_wrap() {
    let mut fx = Fx::new("walk", "a1 a2 a3\n");
    fx.select(0, 0);
    fx.find("a");
    assert_eq!(fx.bar().current, Some(0), "the first match from the cursor");
    fx.press(Key::Enter, Modifiers::NONE);
    assert_eq!(fx.bar().current, Some(1));
    fx.press(Key::Enter, Modifiers::NONE);
    fx.press(Key::Enter, Modifiers::NONE);
    assert_eq!(fx.bar().current, Some(0), "after the last, the first");
    fx.press(Key::Enter, Modifiers::SHIFT);
    assert_eq!(fx.bar().current, Some(2), "before the first, the last");
    assert!(fx.field_has_focus(), "the keyboard stays in the field");
    fx.press(Key::F3, Modifiers::NONE);
    assert_eq!(fx.bar().current, Some(0), "F3 goes on, with wrapping");
    fx.press(Key::F3, Modifiers::SHIFT);
    assert_eq!(fx.bar().current, Some(2), "Shift+F3 goes back");
    assert_eq!(fx.bar().current_range(), Some(6..7));
    assert_eq!(fx.cursor(), 6, "the match is where the text box's cursor is");
}

// spec: EDIT-135
#[test]
fn edit_135_typing_finds_the_first_match_from_the_cursor_and_scrolls_to_it() {
    let mut text = String::new();
    for i in 0..300 {
        text.push_str(&format!("line {i}\n"));
    }
    text.push_str("the needle is here\n");
    let mut fx = Fx::new("scroll", &text);
    fx.select(0, 0);
    assert_eq!(fx.scroll(), 0.0);
    fx.find("needle");
    assert_eq!(fx.current_text().as_deref(), Some("needle"), "found for the keys typed");
    assert!(fx.scroll() > 100.0, "scrolled to the match: {}", fx.scroll());
    assert_eq!(fx.cursor(), 0, "the selection of the text box is not moved until Enter");
    assert!(fx.field_has_focus());
}

// spec: EDIT-135
#[test]
fn edit_135_esc_closes_the_bar_and_leaves_the_cursor_on_the_match() {
    let mut fx = Fx::new("esc", "one two three two\n");
    fx.select(0, 0);
    fx.find("two");
    fx.press(Key::Enter, Modifiers::NONE);
    assert_eq!(fx.bar().current_range(), Some(14..17));
    fx.press(Key::Escape, Modifiers::NONE);
    assert!(!fx.bar().open, "closed");
    assert!(fx.text_has_focus() && !fx.field_has_focus(), "the keyboard is back in the text");
    assert_eq!(fx.selected(), "two");
    assert_eq!(fx.cursor(), 17, "the end of the second match is the moving end of the selection");
    assert_eq!(fx.bar().text, "two", "the last search is kept");
    // reopened it shows the last search
    fx.press(Key::F, CTRL);
    assert!(fx.bar().open && fx.bar().text == "two");
    // no match: the cursor stays where it was
    fx.type_text("zzz");
    fx.select(5, 5);
    fx.press(Key::F, CTRL);
    fx.press(Key::Escape, Modifiers::NONE);
    assert_eq!(fx.cursor(), 5);
}

// spec: EDIT-135
#[test]
fn edit_135_with_vim_lite_esc_puts_the_cursor_on_the_start_of_the_match() {
    let mut fx = Fx::new("vim", "one two three\n");
    fx.app.cfg.vim_mode = true;
    fx.frames(3);
    fx.select(0, 0);
    fx.open_bar();
    fx.type_text("three");
    fx.press(Key::Escape, Modifiers::NONE);
    fx.frames(3);
    assert!(!fx.bar().open);
    assert_eq!(fx.editor().vim.cursor, 8, "in normal mode on the first character of the match");
    assert_eq!(fx.editor().vim.mode, crate::vim::Mode::Normal);
}

// spec: EDIT-135
#[test]
fn edit_135_a_match_in_a_fold_unfolds_it() {
    let mut text = String::from("# Top\nvisible\n\n## Deep\nthe hidden word\n\n## Next\nend\n");
    text.push_str("more\n");
    let mut fx = Fx::new("fold", &text);
    fx.select(0, 0);
    // fold all: Ctrl+K Ctrl+0
    fx.press(Key::K, CTRL);
    fx.press(Key::Num0, CTRL);
    fx.frames(3);
    // the rows of the laid-out text: a folded line has a row of no height
    let hidden = |fx: &Fx| fx.editor().last_layout().unwrap().0.rows.get(4).is_some_and(|r| r.row.size.y < 1.0);
    assert!(hidden(&fx), "the fold hides the line");
    fx.press(Key::F, CTRL);
    fx.type_text("hidden");
    fx.press(Key::Enter, Modifiers::NONE);
    fx.frames(3);
    assert!(!hidden(&fx), "the match opened the fold it is in");
    assert_eq!(fx.bar().matches().len(), 1);
}

// spec: EDIT-135
#[test]
fn edit_135_two_panes_have_two_bars_and_the_key_goes_to_the_focused_one() {
    let mut fx = Fx::new("panes", "alpha beta\n");
    fx.app.open_in_split_right(crate::app::View::Note(Path::new("Editor.md").to_path_buf()));
    fx.frames(4);
    fx.app.focus_pane_keyboard(0);
    fx.frames(3);
    fx.press(Key::F, CTRL);
    fx.type_text("beta");
    assert!(fx.app.pane_bar(0).tabs[fx.app.pane_bar(0).active].editor.find.open);
    assert!(!fx.app.pane_bar(1).tabs[fx.app.pane_bar(1).active].editor.find.open, "the other pane has no bar");
    fx.app.focus_pane_keyboard(1);
    fx.frames(3);
    fx.press(Key::F, CTRL);
    fx.type_text("zz");
    let (a, b) = (fx.app.pane_bar(0), fx.app.pane_bar(1));
    assert_eq!(a.tabs[a.active].editor.find.text, "beta", "the first bar is as it was");
    assert_eq!(b.tabs[b.active].editor.find.text, "zz");
}

// spec: EDIT-135
#[test]
fn edit_135_ctrl_f_in_an_open_bar_selects_its_field() {
    let mut fx = Fx::new("again", "one two\n");
    fx.find("one");
    fx.select(4, 4);
    assert!(!fx.field_has_focus());
    fx.press(Key::F, CTRL);
    assert!(fx.field_has_focus(), "the field has the keyboard again");
    fx.type_text("two");
    assert_eq!(fx.bar().text, "two", "its text was selected, so typing replaced it");
}

// spec: EDIT-135
#[test]
fn edit_135_empty_find_and_replace_fields_keep_their_full_width_and_clear_the_buttons() {
    let mut fx = Fx::new("empty-width", "one two\n");
    fx.select(0, 0);
    fx.press(Key::H, CTRL);
    fx.frames(2);
    assert!(fx.bar().open && fx.bar().replace_open && fx.bar().text.is_empty() && fx.bar().replace_text.is_empty());
    // the bar sits above the note's own text box: its two fields are the first two text boxes
    let empty = fx.hl.text_boxes(&mut fx.app);
    let (find, replace) = (empty[0], empty[1]);
    // the "Aa" of the bar is the one on the row of the Find field (other things on screen may carry the same label)
    let aa = fx.hl.labels(&mut fx.app, "Aa").into_iter().find(|r| (r.center().y - find.center().y).abs() < find.height()).unwrap_or_else(|| panic!("no Aa button on the row of the Find field {find:?}"));
    assert!(find.max.x <= aa.min.x, "the empty Find field {find:?} does not reach under the Aa button {aa:?}");
    assert!(find.width() >= 200.0, "the empty Find field has its full width, not {}", find.width());
    assert!(replace.width() >= 200.0, "the empty Replace field has its full width, not {}", replace.width());
    // with text in both, the fields are what they were
    fx.type_text("one");
    fx.app.tabbar.tabs[fx.app.tabbar.active].editor.find.replace_text = "1".into();
    fx.frames(2);
    let full = fx.hl.text_boxes(&mut fx.app);
    assert_eq!(empty[0], full[0], "the Find field is the same with and without text");
    assert_eq!(empty[1].width(), full[1].width(), "the Replace field is the same with and without text");
}

/// The cursor of a field of the bar, in chars.
fn field_cursor(fx: &Fx, id: egui::Id) -> usize {
    egui::text_edit::TextEditState::load(fx.hl.ctx(), id).and_then(|st| st.cursor.char_range()).map_or(0, |r| r.primary.index.0)
}

/// Left, Left, Right in the field that has the keyboard, which holds "abcd" with the cursor at its end: the cursor goes 3, 2, 3.
fn arrows_move(fx: &mut Fx, id: egui::Id, what: &str) {
    assert_eq!(field_cursor(fx, id), 4, "{what}: the cursor is at the end of the text");
    for want in [3, 2] {
        fx.press(Key::ArrowLeft, Modifiers::NONE);
        assert_eq!(field_cursor(fx, id), want, "{what}: Left moves the cursor");
    }
    fx.press(Key::ArrowRight, Modifiers::NONE);
    assert_eq!(field_cursor(fx, id), 3, "{what}: Right moves the cursor");
    assert!(fx.hl.ctx().memory(|m| m.has_focus(id)), "{what}: the field keeps the keyboard");
}

// spec: EDIT-307
#[test]
fn edit_307_left_and_right_move_the_cursor_in_both_fields_in_the_editor_and_the_reading_view_with_and_without_vim() {
    for vim in [false, true] {
        for reading in [false, true] {
            let what = format!("vim {vim}, reading view {reading}");
            let mut fx = Fx::new(&format!("arrows-{vim}-{reading}"), "one two\n");
            fx.app.cfg.vim_mode = vim;
            fx.frames(3);
            if reading {
                fx.press(Key::E, CTRL);
                fx.frames(3);
            }
            fx.open_bar();
            fx.type_text("abcd");
            assert_eq!(fx.bar().text, "abcd", "{what}");
            let id = crate::find_bar::field_id(fx.editor_id());
            arrows_move(&mut fx, id, &format!("{what}, Find"));
            if !reading {
                // the replace row (EDIT-139) is in the editor only
                fx.press(Key::H, CTRL);
                assert!(fx.bar().replace_open && fx.replace_has_focus(), "{what}: the Replace field has the keyboard");
                fx.type_text("abcd");
                assert_eq!(fx.bar().replace_text, "abcd", "{what}");
                let id = crate::find_bar::replace_id(fx.editor_id());
                arrows_move(&mut fx, id, &format!("{what}, Replace"));
            }
        }
    }
}

// spec: EDIT-136
#[test]
fn edit_136_the_count_says_3_of_12_and_no_matches_and_the_pattern_error() {
    let mut fx = Fx::new("count", &"ab ".repeat(12));
    fx.select(0, 0);
    fx.find("ab");
    fx.press(Key::Enter, Modifiers::NONE);
    fx.press(Key::Enter, Modifiers::NONE);
    assert!(fx.hl.text.iter().any(|(t, _)| t == "3 of 12"), "{:?}", fx.hl.text.iter().map(|(t, _)| t.clone()).collect::<Vec<_>>());
    fx.type_text("q");
    assert!(fx.hl.text.iter().any(|(t, _)| t == "No matches"));
    fx.press(Key::Backspace, Modifiers::NONE);
    fx.press(Key::Backspace, Modifiers::NONE);
    fx.press(Key::Backspace, Modifiers::NONE);
    assert!(!fx.hl.text.iter().any(|(t, _)| t.contains("of 12") || t == "No matches"), "nothing while the field is empty");
    // a pattern that does not compile
    let label = fx.hl.find_label(&mut fx.app, ".*");
    fx.hl.click(&mut fx.app, label.center(), egui::PointerButton::Primary);
    fx.frames(2);
    fx.press(Key::F, CTRL);
    fx.type_text("(");
    assert!(fx.hl.text.iter().any(|(t, _)| t.starts_with("Invalid pattern: ")), "{:?}", fx.hl.text.iter().map(|(t, _)| t.clone()).collect::<Vec<_>>());
    assert!(fx.bar().matches().is_empty());
}

// spec: EDIT-136
#[test]
fn edit_136_every_match_is_drawn_and_the_current_one_stronger_in_both_themes() {
    let mut fx = Fx::new("paint", "cat dog cat bird cat\n");
    fx.select(0, 0);
    fx.find("cat");
    let p = crate::theme::palette();
    assert_eq!(rects_with(&fx, p.find_match_bg), 2, "two matches behind the text");
    assert_eq!(rects_with(&fx, p.find_current_bg), 1, "and the current one stronger");
    assert!(p.find_current_bg.a() > p.find_match_bg.a());
    for (name, p) in crate::themes::Themes::load(None).list.into_iter().map(|t| (t.name, t.palette)) {
        assert!(p.find_current_bg.a() > p.find_match_bg.a(), "{name}: the current match is stronger");
        assert!(p.find_match_bg.a() > 0, "{name}: matches are visible");
    }
}

// spec: EDIT-136
#[test]
fn edit_136_an_edit_while_the_bar_is_open_updates_matches_and_count() {
    let mut fx = Fx::new("edit", "cat dog\n");
    fx.select(0, 0);
    fx.find("cat");
    assert_eq!(fx.bar().matches().len(), 1);
    fx.app.notes.get_mut(Path::new(NOTE)).unwrap().text = ("cat dog cat cat\n".to_string()).into();
    fx.frames(3);
    assert_eq!(fx.bar().matches().len(), 3, "searched again");
    assert!(fx.bar().current.is_some());
    fx.app.notes.get_mut(Path::new(NOTE)).unwrap().text = ("dog\n".to_string()).into();
    fx.frames(3);
    assert!(fx.bar().matches().is_empty());
    assert!(fx.hl.text.iter().any(|(t, _)| t == "No matches"));
}

// spec: EDIT-136
#[test]
fn edit_136_matches_in_a_table_grid_and_in_hidden_lines_follow_what_is_shown() {
    let mut fx = Fx::new("table", "start\n\n| a | b |\n|---|---|\n| cat | dog |\n\nafter cat\n");
    fx.app.cfg.live_preview = true;
    fx.select(0, 0);
    fx.find("cat");
    assert_eq!(fx.bar().matches().len(), 2, "the match in the table is counted");
    let p = crate::theme::palette();
    assert_eq!(rects_with(&fx, p.find_match_bg) + rects_with(&fx, p.find_current_bg), 1, "and not painted over the grid, only the one in the text");
}

// spec: EDIT-136
#[test]
fn edit_136_only_the_visible_matches_are_laid_out() {
    let text = "cat\n".repeat(2000);
    let mut fx = Fx::new("visible", &text);
    fx.select(0, 0);
    fx.find("cat");
    assert_eq!(fx.bar().matches().len(), 2000);
    let painted = rects_with(&fx, crate::theme::palette().find_match_bg) + rects_with(&fx, crate::theme::palette().find_current_bg);
    assert!(painted > 0 && painted < 100, "{painted} shapes for 2000 matches");
}

// spec: EDIT-137
#[test]
fn edit_137_match_case_whole_word_and_regex_change_the_matches_at_once() {
    let mut fx = Fx::new("options", "Cat cat concat cat9\n");
    fx.select(0, 0);
    fx.find("cat");
    assert_eq!(fx.bar().matches().len(), 4);
    let click = |fx: &mut Fx, label: &str| {
        let r = fx.hl.find_label(&mut fx.app, label);
        fx.hl.click(&mut fx.app, r.center(), egui::PointerButton::Primary);
        fx.frames(3);
    };
    click(&mut fx, "Aa");
    assert_eq!(fx.bar().matches().len(), 3, "match case");
    click(&mut fx, "ab");
    assert_eq!(fx.bar().matches().len(), 1, "whole word");
    click(&mut fx, "Aa");
    click(&mut fx, "ab");
    click(&mut fx, ".*");
    fx.press(Key::F, CTRL);
    fx.type_text("c.t\\d$");
    assert_eq!(fx.bar().matches().len(), 1, "regular expression");
}

// spec: EDIT-137
#[test]
fn edit_137_the_options_are_shared_by_every_tab_and_not_stored() {
    let mut fx = Fx::new("shared", "Cat cat\n");
    fx.select(0, 0);
    fx.find("cat");
    let r = fx.hl.find_label(&mut fx.app, "Aa");
    fx.hl.click(&mut fx.app, r.center(), egui::PointerButton::Primary);
    fx.frames(3);
    assert!(crate::find_bar::Options::get(fx.hl.ctx()).match_case);
    // another tab has the option too
    fx.app.open(Path::new("Editor.md"), true);
    fx.frames(4);
    assert!(crate::find_bar::Options::get(fx.hl.ctx()).match_case, "one setting of the app");
    assert!(!serde_json::to_string(&fx.app.cfg).unwrap().contains("match_case"), "and nothing stored");
}

// spec: KEY-054
#[test]
fn key_054_ctrl_f_opens_the_bar_in_the_editor_and_f3_after_esc_goes_on() {
    let mut fx = Fx::new("keys", "x a x a x\n");
    fx.select(0, 0);
    fx.find("a");
    fx.press(Key::Escape, Modifiers::NONE);
    assert!(!fx.bar().open);
    assert_eq!(fx.selected(), "a");
    fx.press(Key::F3, Modifiers::NONE);
    assert!(fx.bar().open, "F3 with a remembered search opens the bar");
    assert_eq!(fx.bar().current_range(), Some(6..7), "and goes to the next match");
    assert!(!fx.field_has_focus(), "the keyboard stays in the text");
    fx.press(Key::F3, Modifiers::SHIFT);
    assert_eq!(fx.bar().current_range(), Some(2..3));
    fx.press(Key::Escape, Modifiers::NONE);
    // with no search F3 opens the bar and gives its field the keyboard
    let mut fx = Fx::new("keys2", "x a\n");
    fx.press(Key::F3, Modifiers::NONE);
    assert!(fx.bar().open && fx.field_has_focus());
}

// spec: EDIT-140
#[test]
fn edit_140_typing_in_the_bar_does_not_reach_vim_leader_alt_keys_or_the_note() {
    let mut fx = Fx::new("typing", "one two\n");
    fx.app.cfg.vim_mode = true;
    fx.frames(3);
    fx.select(0, 0);
    fx.open_bar();
    fx.type_text("dd w  ff");
    assert_eq!(fx.bar().text, "dd w  ff", "the text, the spaces and the vim keys went into the field");
    fx.press(Key::B, Modifiers::ALT);
    assert_eq!(fx.text(), "one two\n", "nothing happened to the note, not even an Alt key");
    assert!(fx.field_has_focus());
}

// spec: EDIT-140
#[test]
fn edit_140_a_click_in_the_text_keeps_the_bar_open_and_esc_closes_it() {
    let mut fx = Fx::new("click", "alpha beta\n");
    fx.select(0, 0);
    fx.find("beta");
    let (_, at) = fx.hl.text.iter().find(|(t, _)| t.starts_with("alpha")).cloned().unwrap();
    fx.hl.click(&mut fx.app, at + egui::vec2(6.0, 8.0), egui::PointerButton::Primary);
    fx.frames(3);
    assert!(fx.bar().open, "the bar stays open");
    assert!(fx.text_has_focus() && !fx.field_has_focus(), "the text has the keyboard");
    assert_eq!(fx.bar().matches().len(), 1, "and still highlights");
    fx.press(Key::Escape, Modifiers::NONE);
    assert!(fx.bar().open, "Esc in the text does not close it");
    fx.press(Key::F, CTRL);
    fx.press(Key::Escape, Modifiers::NONE);
    assert!(!fx.bar().open);
}

// spec: EDIT-140
#[test]
fn edit_140_a_bar_behind_a_dialog_is_unchanged_when_it_closes() {
    let mut fx = Fx::new("modal", "a b a\n");
    fx.select(0, 0);
    fx.find("a");
    let before = (fx.bar().text.clone(), fx.bar().current);
    fx.app.modal = Some(Modal::DataUsage);
    fx.frames(3);
    fx.press(Key::Enter, Modifiers::NONE);
    fx.press(Key::F3, Modifiers::NONE);
    fx.press(Key::F, CTRL);
    assert_eq!((fx.bar().text.clone(), fx.bar().current), before, "nothing moved under the dialog");
    fx.app.modal = None;
    fx.frames(3);
    assert!(fx.bar().open);
    assert_eq!((fx.bar().text.clone(), fx.bar().current), before);
}

impl Fx {
    pub(crate) fn replace_has_focus(&self) -> bool {
        let id = crate::find_bar::replace_id(self.editor_id());
        self.hl.ctx().memory(|m| m.has_focus(id))
    }

    /// Ctrl+F, the needle, Ctrl+H, the replacement.
    fn find_and_replace_with(&mut self, needle: &str, with: &str) {
        self.find(needle);
        self.press(Key::H, CTRL);
        self.type_text(with);
    }

    pub(crate) fn click_label(&mut self, label: &str) {
        let r = self.hl.find_label(&mut self.app, label);
        self.hl.click(&mut self.app, r.center(), egui::PointerButton::Primary);
        self.frames(3);
    }

    fn set_regex(&mut self) {
        self.click_label(".*");
    }

    fn sidebar_has_keyboard(&self) -> bool {
        self.app.tree.sel.is_some() || self.app.search.sel.is_some()
    }
}

// spec: EDIT-139
#[test]
fn edit_139_ctrl_h_opens_the_replace_row_and_focuses_the_field_that_needs_text() {
    let mut fx = Fx::new("h-open", "one two three\n");
    fx.select(0, 0);
    fx.press(Key::H, CTRL);
    assert!(fx.bar().open && fx.bar().replace_open, "the bar with its second row");
    assert!(fx.field_has_focus() && !fx.replace_has_focus(), "no text yet: the Find field gets the keyboard");
    assert!(!fx.sidebar_has_keyboard());
    assert_eq!(fx.text(), "one two three\n", "Ctrl+H deleted no character");
    assert!(fx.hl.text.iter().any(|(t, _)| t == "Replace all"), "the buttons are there");
    // a selection of one line is the Find text, and the Replace field gets the keyboard
    fx.press(Key::Escape, Modifiers::NONE);
    assert!(!fx.bar().open && !fx.bar().replace_open);
    fx.select(4, 7);
    fx.press(Key::H, CTRL);
    assert_eq!(fx.bar().text, "two");
    assert!(fx.replace_has_focus() && !fx.field_has_focus(), "text in Find: the Replace field gets the keyboard");
    // the last search is text enough
    fx.press(Key::Escape, Modifiers::NONE);
    fx.select(0, 0);
    fx.press(Key::H, CTRL);
    assert!(fx.replace_has_focus());
}

// spec: EDIT-139
#[test]
fn edit_139_a_second_ctrl_h_stays_in_the_replace_field_and_never_focuses_the_sidebar() {
    let mut fx = Fx::new("h-twice", "one two\n");
    fx.select(0, 0);
    fx.find_and_replace_with("one", "uno");
    assert!(fx.replace_has_focus());
    assert_eq!(fx.bar().replace_text, "uno");
    fx.press(Key::H, CTRL);
    assert!(fx.replace_has_focus() && !fx.sidebar_has_keyboard(), "a second Ctrl+H stays");
    fx.press(Key::H, CTRL);
    assert!(fx.replace_has_focus() && !fx.sidebar_has_keyboard());
    fx.type_text("x");
    assert_eq!(fx.bar().replace_text, "x", "it selected the field's text");
    assert_eq!(fx.text(), "one two\n");
    // from the Find field Ctrl+H goes to the Replace field
    fx.press(Key::F, CTRL);
    assert!(fx.field_has_focus());
    fx.press(Key::H, CTRL);
    assert!(fx.replace_has_focus());
}

// spec: EDIT-139
#[test]
fn edit_139_replace_changes_the_current_match_and_moves_on_without_looping() {
    let mut fx = Fx::new("one", "a a a\n");
    fx.select(0, 0);
    fx.find_and_replace_with("a", "aa");
    fx.press(Key::Enter, Modifiers::NONE);
    assert_eq!(fx.text(), "aa a a\n");
    assert_eq!(fx.bar().current_range(), Some(3..4), "the next match after the replacement, not the replaced text");
    assert_eq!(fx.cursor(), 3, "selected in the text");
    assert!(fx.replace_has_focus(), "the keyboard stays in the Replace field for the next Enter");
    fx.click_label("Replace");
    assert_eq!(fx.text(), "aa aa a\n");
    fx.press(Key::H, CTRL);
    fx.press(Key::Enter, Modifiers::NONE);
    assert_eq!(fx.text(), "aa aa aa\n");
    assert_eq!(fx.bar().current_range(), Some(0..1), "wraps to the first match");
    // no current match: nothing to do
    fx.press(Key::F, CTRL);
    fx.type_text("zzz");
    let before = fx.text();
    fx.press(Key::H, CTRL);
    fx.press(Key::Enter, Modifiers::NONE);
    assert_eq!(fx.text(), before);
}

// spec: EDIT-139
#[test]
fn edit_139_replace_all_is_one_undo_step_with_ctrl_z_and_with_u() {
    let mut fx = Fx::new("all", "a b a b a\n");
    fx.select(3, 3);
    fx.find_and_replace_with("a", "xx");
    fx.press(Key::Enter, CTRL);
    assert_eq!(fx.text(), "xx b xx b xx\n");
    assert!(fx.hl.text.iter().any(|(t, _)| t == "Replaced 3 matches"), "{:?}", fx.hl.text.iter().map(|(t, _)| t.clone()).collect::<Vec<_>>());
    assert!(fx.text_has_focus(), "the keyboard is back in the text, where Ctrl+Z works");
    fx.press(Key::Z, CTRL);
    assert_eq!(fx.text(), "a b a b a\n", "one step brings back the whole text");
    // the same with vim-lite's u
    let mut fx = Fx::new("all-vim", "a b a b a\n");
    fx.app.cfg.vim_mode = true;
    fx.frames(3);
    fx.select(0, 0);
    fx.find_and_replace_with("a", "xx");
    fx.click_label("Replace all");
    assert_eq!(fx.text(), "xx b xx b xx\n");
    fx.press(Key::Escape, Modifiers::NONE);
    fx.type_text("u");
    assert_eq!(fx.text(), "a b a b a\n");
    // "Replaced 1 match" is singular; no matches: a message and no step
    let mut fx = Fx::new("all-none", "a b\n");
    fx.select(0, 0);
    fx.find_and_replace_with("a", "x");
    fx.click_label("Replace all");
    assert!(fx.hl.text.iter().any(|(t, _)| t == "Replaced 1 match"));
    fx.press(Key::F, CTRL);
    fx.type_text("zzz");
    fx.click_label("Replace all");
    assert!(fx.hl.text.iter().any(|(t, _)| t == "No matches"));
    assert_eq!(fx.text(), "x b\n");
}

// spec: EDIT-139
#[test]
fn edit_139_a_single_replace_is_a_step_of_its_own() {
    let mut fx = Fx::new("step", "a b a\n");
    fx.select(0, 0);
    fx.find_and_replace_with("a", "x");
    fx.press(Key::Enter, Modifiers::NONE);
    fx.press(Key::Enter, Modifiers::NONE);
    assert_eq!(fx.text(), "x b x\n");
    // back in the text: each Ctrl+Z takes back one replacement
    fx.select(0, 0);
    fx.press(Key::Z, CTRL);
    assert_eq!(fx.text(), "x b a\n");
    fx.press(Key::Z, CTRL);
    assert_eq!(fx.text(), "a b a\n");
}

// spec: EDIT-139
#[test]
fn edit_139_regex_groups_numbered_and_named_and_dollar_dollar() {
    let mut fx = Fx::new("groups", "John Smith\nAnn Lee\n");
    fx.select(0, 0);
    fx.press(Key::F, CTRL);
    fx.set_regex();
    fx.press(Key::F, CTRL);
    fx.type_text("(\\w+) (?P<last>\\w+)");
    fx.press(Key::H, CTRL);
    fx.type_text("${last}, $1 costs $$5");
    fx.press(Key::Enter, CTRL);
    assert_eq!(fx.text(), "Smith, John costs $5\nLee, Ann costs $5\n");
}

// spec: EDIT-139
#[test]
fn edit_139_regex_whole_match_and_backslash_n_t_become_text_and_plain_mode_stays_literal() {
    let mut fx = Fx::new("escapes", "ab cd\n");
    fx.select(0, 0);
    fx.press(Key::F, CTRL);
    fx.set_regex();
    fx.press(Key::F, CTRL);
    fx.type_text("ab");
    fx.press(Key::H, CTRL);
    fx.type_text("[$&]\\n\\t$0\\\\");
    fx.press(Key::Enter, CTRL);
    assert_eq!(fx.text(), "[ab]\n\tab\\ cd\n");
    // plain mode: no expansion at all
    let mut fx = Fx::new("plain", "ab cd\n");
    fx.select(0, 0);
    fx.find_and_replace_with("ab", "[$&]\\n$1");
    fx.press(Key::Enter, CTRL);
    assert_eq!(fx.text(), "[$&]\\n$1 cd\n");
    // a note with CRLF gets CRLF for \n
    let mut fx = Fx::new("crlf", "ab\r\ncd\r\n");
    fx.select(0, 0);
    fx.press(Key::F, CTRL);
    fx.set_regex();
    fx.press(Key::F, CTRL);
    fx.type_text("ab");
    fx.press(Key::H, CTRL);
    fx.type_text("x\\ny");
    fx.press(Key::Enter, CTRL);
    assert_eq!(fx.text(), "x\r\ny\r\ncd\r\n");
}

// spec: EDIT-139
#[test]
fn edit_139_a_literal_replacement_keeps_its_dollar_signs() {
    let mut fx = Fx::new("dollar", "price\n");
    fx.select(0, 0);
    fx.find_and_replace_with("price", "$5 and ${x} and \\q");
    fx.press(Key::Enter, CTRL);
    assert_eq!(fx.text(), "$5 and ${x} and \\q\n");
}

// spec: EDIT-139, EDIT-137
#[test]
fn edit_139_replace_all_stays_inside_the_range() {
    let mut fx = Fx::new("range", "a\na\na\na\n");
    fx.select(2, 5);
    fx.find("a");
    fx.click_label("[ ]");
    assert_eq!(fx.bar().within, Some(2..5));
    fx.press(Key::H, CTRL);
    fx.type_text("b");
    fx.press(Key::Enter, CTRL);
    assert_eq!(fx.text(), "a\nb\nb\na\n", "only inside the range");
    assert_eq!(fx.bar().within, Some(2..5), "the range grew and shrank with the edits: same size here");
}

// spec: EDIT-139
#[test]
fn edit_139_the_reading_view_the_preview_and_a_read_only_note_have_no_replace() {
    let mut fx = Fx::new("readonly", "one two\n");
    fx.select(0, 0);
    fx.find_and_replace_with("one", "x");
    // the note turns read-only (it could not be read): no bar, no row
    fx.app.notes.get_mut(Path::new(NOTE)).unwrap().unreadable = Some("test".into());
    fx.frames(3);
    assert!(!fx.hl.text.iter().any(|(t, _)| t == "Replace all"), "no replace row on a note that cannot be changed");
    fx.press(Key::H, CTRL);
    assert!(fx.sidebar_has_keyboard(), "Ctrl+H is focus_sidebar again");
    assert_eq!(fx.text(), "one two\n");
}

// spec: EDIT-139
#[test]
fn edit_139_ctrl_h_in_the_reading_view_is_focus_sidebar() {
    let mut fx = Fx::new("reading-h", "one two\n");
    fx.select(0, 0);
    fx.press(Key::E, CTRL);
    assert!(fx.app.tabbar.tabs[fx.app.tabbar.active].reading);
    fx.press(Key::H, CTRL);
    assert!(fx.sidebar_has_keyboard(), "the reading view has no replace");
    assert!(!fx.bar().replace_open && !fx.bar().open);
}

// spec: EDIT-137
#[test]
fn edit_137_in_selection_is_greyed_out_without_a_multi_line_selection() {
    let mut fx = Fx::new("range-grey", "one\ntwo\nthree\n");
    fx.select(0, 2);
    fx.find("o");
    let r = fx.hl.find_label(&mut fx.app, "[ ]");
    fx.hl.click(&mut fx.app, r.center(), egui::PointerButton::Primary);
    fx.frames(3);
    assert_eq!(fx.bar().within, None, "a selection inside one line: the button is disabled");
    fx.select(0, 6);
    fx.press(Key::F, CTRL);
    fx.click_label("[ ]");
    assert_eq!(fx.bar().within, Some(0..6), "the selection of two lines is the range");
    // a selection made afterwards does not change it
    fx.select(4, 13);
    assert_eq!(fx.bar().within, Some(0..6));
    // off and on again takes the new one
    fx.click_label("[ ]");
    assert_eq!(fx.bar().within, None);
    fx.select(4, 13);
    fx.click_label("[ ]");
    assert_eq!(fx.bar().within, Some(4..13));
    // closing the bar drops it
    fx.press(Key::F, CTRL);
    fx.press(Key::Escape, Modifiers::NONE);
    assert_eq!(fx.bar().within, None);
}

// spec: EDIT-137
#[test]
fn edit_137_in_selection_keeps_count_stepping_and_matches_inside_the_range() {
    let mut fx = Fx::new("range-count", "a\na\na\na\na\n");
    fx.select(2, 7);
    fx.find("a");
    assert_eq!(fx.bar().matches().len(), 5);
    fx.click_label("[ ]");
    assert_eq!(fx.bar().matches(), &[2..3, 4..5, 6..7]);
    fx.press(Key::F, CTRL);
    fx.press(Key::Enter, Modifiers::NONE);
    fx.press(Key::Enter, Modifiers::NONE);
    fx.press(Key::Enter, Modifiers::NONE);
    fx.press(Key::Enter, Modifiers::NONE);
    assert!(fx.bar().current.is_some_and(|i| i < 3), "stepping stays inside and wraps");
    assert!(fx.hl.text.iter().any(|(t, _)| t.ends_with(" of 3")), "the count is of the range");
    let p = crate::theme::palette();
    assert_eq!(rects_with(&fx, p.find_match_bg) + rects_with(&fx, p.find_current_bg), 3, "only the matches inside are drawn");
}

// spec: EDIT-137
#[test]
fn edit_137_the_range_follows_edits_before_inside_and_across_its_edge() {
    use crate::find_bar::FindBar;
    let follow = |old: &str, new: &str, range: std::ops::Range<usize>| {
        let mut bar = FindBar::default();
        bar.set_within(Some(range), old);
        bar.follow_edits(new);
        bar.within
    };
    // 0123456789: the range is 3..7 ("3456")
    let old = "0123456789";
    assert_eq!(follow(old, "xx0123456789", 3..7), Some(5..9), "an edit before it shifts it");
    assert_eq!(follow(old, "0123456789xx", 3..7), Some(3..7), "an edit after it leaves it");
    assert_eq!(follow(old, "01234XX56789", 3..7), Some(3..9), "an edit inside grows it");
    assert_eq!(follow(old, "01256789", 3..7), Some(3..5), "a deletion inside shrinks it");
    assert_eq!(follow(old, "01Y56789", 3..7), Some(3..7 - 2), "a replacement across the start cuts it");
    assert_eq!(follow(old, "012345Z9", 3..7), Some(3..6), "a replacement across the end cuts it");
    assert_eq!(follow(old, "0Z9", 3..7), None, "an edit over all of it ends it");
    assert_eq!(follow("a\u{e4}b\u{e4}c", "a\u{e4}Xb\u{e4}c", 1..6), Some(1..7), "on character boundaries");
    // in the app: typing before the range moves it, so the same words stay inside
    let mut fx = Fx::new("range-follow", "x\nfoo\nfoo\ny\n");
    fx.select(2, 10);
    fx.find("foo");
    fx.click_label("[ ]");
    assert_eq!(fx.bar().matches().len(), 2);
    fx.app.notes.get_mut(Path::new(NOTE)).unwrap().text = ("XXX\nx\nfoo\nfoo\ny\n".to_string()).into();
    fx.frames(3);
    assert_eq!(fx.bar().within, Some(6..14));
    assert_eq!(fx.bar().matches().len(), 2);
}

// spec: EDIT-137
#[test]
fn edit_137_a_change_from_outside_switches_the_range_off() {
    let mut fx = Fx::new("range-outside", "a\na\na\n");
    fx.select(0, 3);
    fx.find("a");
    fx.click_label("[ ]");
    assert!(fx.bar().within.is_some());
    fx.app.notes.get_mut(Path::new(NOTE)).unwrap().reload_dropping_edits("a\na\na\nnew\n".to_string(), None);
    fx.frames(3);
    assert_eq!(fx.bar().within, None);
    assert_eq!(fx.bar().matches().len(), 3, "searching the whole note again");
}

// spec: EDIT-140
#[test]
fn edit_140_replace_keys_do_not_reach_the_note_or_the_sidebar_from_the_bar() {
    let mut fx = Fx::new("replace-keys", "one two\n");
    fx.app.cfg.vim_mode = true;
    fx.frames(3);
    fx.select(0, 0);
    fx.press(Key::H, CTRL);
    fx.type_text("dd w  ff");
    assert_eq!(fx.bar().text, "dd w  ff");
    fx.press(Key::H, CTRL);
    fx.type_text("dd w  ff");
    assert_eq!(fx.bar().replace_text, "dd w  ff");
    fx.press(Key::B, Modifiers::ALT);
    assert_eq!(fx.text(), "one two\n");
    assert!(fx.replace_has_focus());
    // Tab goes to the next control of the bar
    fx.press(Key::Tab, Modifiers::NONE);
    assert!(!fx.replace_has_focus());
}
