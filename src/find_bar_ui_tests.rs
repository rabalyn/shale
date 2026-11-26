//! The find bar (EDIT-135, EDIT-136, EDIT-137, KEY-054) driven in the whole window with real keys and clicks.

use crate::app::{Modal, Options, ShaleApp};
use crate::find_bar::FindBar;
use crate::ui_test_support::Headless;
use eframe::egui::{self, text::CCursor, text::CCursorRange, Event, Key, Modifiers};
use std::path::Path;

const NOTE: &str = "Start here.md";
const CTRL: Modifiers = Modifiers { alt: false, ctrl: true, shift: false, mac_cmd: false, command: true };

struct Fx {
    app: ShaleApp,
    hl: Headless,
    _dir: test_dir::TestDir,
    /// Holds the sync tree lock, so the autosave stamps nothing into the buffer in the middle of a test.
    _tree: Option<crate::gitsync::TreeGuard>,
}

impl Fx {
    fn new(tag: &str, text: &str) -> Fx {
        let dir = test_dir::TestDir::new(&format!("findbar-{tag}"));
        crate::userguide::write_demo_vault(&dir).unwrap();
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        app.keymap = crate::keys::Keymap::from_overrides_for(&app.cfg.keybindings, false);
        app.cfg.cursor_blink = false;
        app.open(Path::new(NOTE), false);
        let mut hl = Headless::new();
        hl.frames(&mut app, 4);
        app.notes.get_mut(Path::new(NOTE)).unwrap().text = text.to_string();
        hl.frames(&mut app, 3);
        let _tree = app.sync.tree.try_hold().expect("a new window has the tree lock free");
        Fx { app, hl, _dir: dir, _tree: Some(_tree) }
    }

    fn frames(&mut self, n: usize) {
        self.hl.frames(&mut self.app, n);
    }

    fn text(&self) -> String {
        self.app.notes.get(Path::new(NOTE)).unwrap().text.clone()
    }

    fn editor(&self) -> &crate::editor::NoteEditor {
        &self.app.tabbar.tabs[self.app.tabbar.active].editor
    }

    fn bar(&self) -> &FindBar {
        &self.editor().find
    }

    fn editor_id(&self) -> egui::Id {
        self.editor().id
    }

    fn press(&mut self, key: Key, modifiers: Modifiers) {
        for pressed in [true, false] {
            self.hl.frame(&mut self.app, vec![Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }]);
        }
        self.frames(2);
    }

    fn type_text(&mut self, s: &str) {
        self.hl.frame(&mut self.app, vec![Event::Text(s.to_string())]);
        self.frames(3);
    }

    /// The text box has the keyboard with this selection (chars).
    fn select(&mut self, from: usize, to: usize) {
        let id = self.editor_id();
        self.app.tabbar.tabs[self.app.tabbar.active].editor.request_focus = true;
        self.frames(3);
        let mut st = egui::text_edit::TextEditState::load(self.hl.ctx(), id).unwrap_or_default();
        st.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(from), CCursor::new(to))));
        st.store(self.hl.ctx(), id);
        self.frames(2);
    }

    /// The selected text of the editor.
    fn selected(&self) -> String {
        let r = egui::text_edit::TextEditState::load(self.hl.ctx(), self.editor_id()).and_then(|st| st.cursor.char_range()).unwrap();
        let (a, b) = (r.primary.index.0.min(r.secondary.index.0), r.primary.index.0.max(r.secondary.index.0));
        self.text().chars().skip(a).take(b - a).collect()
    }

    fn cursor(&self) -> usize {
        egui::text_edit::TextEditState::load(self.hl.ctx(), self.editor_id()).and_then(|st| st.cursor.char_range()).map_or(0, |r| r.primary.index.0)
    }

    fn field_has_focus(&self) -> bool {
        let id = crate::find_bar::field_id(self.editor_id());
        self.hl.ctx().memory(|m| m.has_focus(id))
    }

    fn text_has_focus(&self) -> bool {
        self.hl.ctx().memory(|m| m.has_focus(self.editor_id()))
    }

    /// Ctrl+F and then these characters.
    fn find(&mut self, needle: &str) {
        self.press(Key::F, CTRL);
        self.type_text(needle);
    }

    fn scroll(&self) -> f32 {
        self.app.tabbar.tabs[self.app.tabbar.active].place.scroll.unwrap_or(0.0)
    }

    fn current_text(&self) -> Option<String> {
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
    fx.press(Key::F, CTRL);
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
    fx.press(Key::K, Modifiers { alt: false, ctrl: true, shift: true, mac_cmd: false, command: true });
    fx.press(Key::O, Modifiers { alt: false, ctrl: true, shift: true, mac_cmd: false, command: true });
    fx.frames(3);
    // the rows of the laid-out text: a folded line has a row of no height
    let hidden = |fx: &Fx| fx.editor().last_layout.clone().unwrap().0.rows.get(4).is_some_and(|r| r.row.size.y < 1.0);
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
    fx.app.open_in_split_right(crate::app::View::Note(Path::new("Notes and links.md").to_path_buf()));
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
    fx.app.notes.get_mut(Path::new(NOTE)).unwrap().text = "cat dog cat cat\n".to_string();
    fx.frames(3);
    assert_eq!(fx.bar().matches().len(), 3, "searched again");
    assert!(fx.bar().current.is_some());
    fx.app.notes.get_mut(Path::new(NOTE)).unwrap().text = "dog\n".to_string();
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
    fx.app.open(Path::new("Notes and links.md"), true);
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
    fx.press(Key::F, CTRL);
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
