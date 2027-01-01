//! Folding in the editor (EDIT-070…EDIT-086, KEY-030…KEY-034) driven in the whole window with real
//! clicks and key presses.

use crate::app::{Options, ShaleApp};
use crate::ui_test_support::Headless;
use eframe::egui::{self, Event, Key, Modifiers, PointerButton, Pos2, Rect};
use std::path::Path;

const NOTE: &str = "A.md";

struct W {
    app: ShaleApp,
    hl: Headless,
    /// shared by a window and the one that is started again on the same vault
    dir: std::sync::Arc<test_dir::TestDir>,
}

const CTRL_SHIFT: Modifiers = Modifiers { alt: false, ctrl: true, shift: true, mac_cmd: false, command: true };

impl W {
    fn new(tag: &str, note: &str, preview: bool) -> W {
        W::new_with(tag, note, preview, |_| {})
    }

    /// Like `new`, with a look at the app's settings before the note is opened.
    fn new_with(tag: &str, note: &str, preview: bool, setup: impl FnOnce(&mut ShaleApp)) -> W {
        let dir = test_dir::TestDir::new(&format!("fold-{tag}"));
        std::fs::write(dir.join(NOTE), note).unwrap();
        std::fs::write(dir.join("B.md"), "# Other\nx\ny").unwrap();
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        app.cfg.date_prefix_new_notes = false;
        app.cfg.cursor_blink = false;
        app.cfg.line_numbers = true;
        app.cfg.live_preview = preview;
        app.keymap = crate::keys::Keymap::from_overrides_for(&app.cfg.keybindings, false);
        setup(&mut app);
        app.open(Path::new(NOTE), false);
        let mut w = W { app, hl: Headless::new(), dir: std::sync::Arc::new(dir) };
        w.hl.frames(&mut w.app, 4);
        w
    }

    fn editor(&self) -> &crate::editor::NoteEditor {
        &self.app.tabbar.tabs[self.app.tabbar.active].editor
    }

    fn text(&self) -> String {
        self.app.notes.get(Path::new(NOTE)).unwrap().text.clone()
    }

    /// The cursor as a char index.
    fn cursor(&self) -> usize {
        egui::text_edit::TextEditState::load(self.hl.ctx(), self.editor().id).and_then(|s| s.cursor.char_range()).map(|r| r.primary.index.0).unwrap()
    }

    /// The line (from 0) of the cursor.
    fn cursor_line(&self) -> usize {
        let text = self.text();
        crate::editor_preview::line_of(&text, crate::markdown::char_to_byte(&text, self.cursor()))
    }

    /// Put the cursor at the start of the line with `needle`, the keyboard in the editor.
    fn cursor_in(&mut self, needle: &str) {
        let text = self.text();
        let at = crate::markdown::byte_to_char(&text, text.find(needle).unwrap());
        self.app.focus_editor();
        self.app.tabbar.tabs[self.app.tabbar.active].editor.pending_cursor = Some(at);
        self.hl.frames(&mut self.app, 4);
    }

    fn press(&mut self, key: Key, modifiers: Modifiers) {
        self.hl.frame(&mut self.app, vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }]);
        self.hl.frames(&mut self.app, 3);
    }

    /// Ctrl+Shift+[ (a US keyboard sends the curly bracket for it, KEY-077).
    fn fold(&mut self) {
        self.press(Key::OpenCurlyBracket, CTRL_SHIFT);
    }

    /// Ctrl+Shift+].
    fn unfold(&mut self) {
        self.press(Key::CloseCurlyBracket, CTRL_SHIFT);
    }

    /// Ctrl+K Ctrl+0.
    fn fold_all(&mut self) {
        self.press(Key::K, Modifiers::COMMAND);
        self.press(Key::Num0, Modifiers::COMMAND);
    }

    /// Ctrl+K Ctrl+J.
    fn unfold_all(&mut self) {
        self.press(Key::K, Modifiers::COMMAND);
        self.press(Key::J, Modifiers::COMMAND);
    }

    fn text_x(&self) -> f32 {
        self.editor().last_layout().as_ref().unwrap().1.x
    }

    /// The screen rectangle of the first row of the line that starts with `needle`.
    fn row_of(&self, needle: &str) -> Rect {
        let (galley, pos) = self.editor().last_layout().unwrap();
        let row = galley.rows.iter().find(|r| r.row.glyphs.iter().map(|g| g.chr).collect::<String>().starts_with(needle)).unwrap_or_else(|| panic!("no row starting with {needle:?}"));
        Rect::from_min_size(pos + row.pos.to_vec2(), row.row.size)
    }

    /// The heights of the rows of the laid-out note, one per line (no line of these notes wraps).
    fn heights(&self) -> Vec<f32> {
        self.editor().last_layout().unwrap().0.rows.iter().map(|r| r.row.size.y).collect()
    }

    /// How many lines have rows of no height.
    fn hidden(&self) -> usize {
        self.heights().iter().filter(|h| **h < 1.0).count()
    }

    /// The line numbers painted in the gutter.
    fn numbers(&mut self) -> Vec<usize> {
        self.hl.frames(&mut self.app, 1);
        let x = self.text_x();
        // (in the gutter, a few points left of the text: a heading's number of the preview stands at the start of its text, which
        // the hidden `# ` no longer pushes right, #1210)
        let mut n: Vec<usize> = self.hl.text.iter().filter(|(_, p)| p.x < x - 4.0 && p.x > x - 60.0).filter_map(|(t, _)| t.parse().ok()).collect();
        n.sort_unstable();
        n
    }

    /// The lines of the file (from 1) that have a row in the last frame. (The gutter cannot say it for a front matter, whose lines
    /// have no number, EDIT-334; no line of these notes wraps.)
    fn lines_shown(&mut self) -> Vec<usize> {
        self.hl.frames(&mut self.app, 1);
        self.heights().iter().enumerate().filter(|(_, h)| **h >= 1.0).map(|(i, _)| i + 1).collect()
    }

    fn hover(&mut self, p: Pos2) {
        self.hl.frame(&mut self.app, vec![Event::PointerMoved(p)]);
        self.hl.frames(&mut self.app, 1);
    }

    fn click(&mut self, p: Pos2) {
        self.hl.click(&mut self.app, p, PointerButton::Primary);
    }

    /// The marker of the header line that starts with `needle`: the pointer goes over its row first, so that it shows.
    fn marker(&mut self, needle: &str) -> Rect {
        let row = self.row_of(needle);
        let x = self.text_x();
        self.hover(Pos2::new(x + 30.0, row.center().y));
        let line = crate::editor_preview::line_of(&self.text(), self.text().find(needle).unwrap());
        self.editor().fold.widgets.iter().find(|w| w.line == line).and_then(|w| w.marker).unwrap_or_else(|| panic!("no marker at {needle:?}: {:?}", self.editor().fold.widgets))
    }

    fn badge(&self, line: usize) -> Option<Rect> {
        self.editor().fold.widgets.iter().find(|w| w.line == line).and_then(|w| w.badge)
    }

    fn painted(&self, text: &str) -> bool {
        self.hl.text.iter().any(|(t, _)| t == text)
    }
}

/// Seven lines: # One (with ## Sub in it) and # Two, no line break at the end.
const SECTIONS: &str = "# One\nfirst\nsecond\n## Sub\nthird\n# Two\nfourth";

// spec: EDIT-071, EDIT-074, EDIT-018
#[test]
fn edit_071_a_folded_block_shows_its_header_and_a_badge_and_hides_its_lines_with_and_without_the_preview() {
    for preview in [false, true] {
        let mut w = W::new(&format!("hidden-{preview}"), SECTIONS, preview);
        w.cursor_in("# Two");
        assert_eq!(w.hidden(), 0, "nothing is hidden before a fold");
        assert_eq!(w.numbers(), vec![1, 2, 3, 4, 5, 6, 7]);
        // a click on the marker of "# One" folds it
        let m = w.marker("# One");
        w.click(m.center());
        let h = w.heights();
        assert_eq!(w.hidden(), 4, "preview {preview}: the four lines under # One have no height: {h:?}");
        assert!(h[0] > 1.0 && h[5] > 1.0, "the header and what follows stay");
        assert_eq!(w.numbers(), vec![1, 6, 7], "preview {preview}: no number for a hidden line (EDIT-018)");
        assert!(w.painted("\u{2026} 4 lines"), "the badge: {:?}", w.hl.text);
        assert!(w.badge(0).is_some());
        // the folded text is still in the note, and the marker of a folded block stays without hovering
        assert_eq!(w.text(), SECTIONS);
        w.hover(Pos2::new(5.0, 5.0));
        assert!(w.editor().fold.widgets.iter().any(|x| x.line == 0 && x.marker.is_some()));
        // the badge unfolds it
        let badge = w.badge(0).unwrap();
        w.click(badge.center());
        assert_eq!(w.hidden(), 0, "preview {preview}: the badge unfolds");
        assert_eq!(w.numbers(), vec![1, 2, 3, 4, 5, 6, 7]);
    }
}

// spec: EDIT-074
#[test]
fn edit_074_the_marker_shows_on_hover_and_a_click_on_it_toggles_the_fold() {
    let mut w = W::new("marker", SECTIONS, false);
    w.cursor_in("# Two");
    // no marker while the pointer is elsewhere
    w.hover(Pos2::new(700.0, 600.0));
    assert!(w.editor().fold.widgets.iter().all(|x| x.marker.is_none()), "{:?}", w.editor().fold.widgets);
    // on a line that is no header there is none either
    let row = w.row_of("first");
    let x = w.text_x();
    w.hover(Pos2::new(x + 30.0, row.center().y));
    assert!(w.editor().fold.widgets.iter().all(|x| x.marker.is_none()));
    // over a header there is one, left of the text
    let m = w.marker("## Sub");
    assert!(m.max.x < x, "left of the text: {m:?} {x}");
    // "## Sub" has only "third" under it
    w.click(m.center());
    assert!(w.painted("\u{2026} 1 line"), "{:?}", w.hl.text);
    assert_eq!(w.numbers(), vec![1, 2, 3, 4, 6, 7]);
    // the marker of the folded block unfolds it
    let m = w.marker("## Sub");
    w.click(m.center());
    assert_eq!(w.hidden(), 0);
    // the folds are not written anywhere
    assert_eq!(std::fs::read_to_string(w.dir.join(NOTE)).unwrap(), SECTIONS);
}

// spec: EDIT-074
#[test]
fn edit_074_without_the_gutter_the_marker_is_left_of_the_text() {
    let mut w = W::new("no-gutter", SECTIONS, false);
    w.app.cfg.line_numbers = false;
    w.cursor_in("# Two");
    let x = w.text_x();
    let m = w.marker("# One");
    assert!(m.max.x < x && m.min.x > x - 20.0, "{m:?} {x}");
    w.click(m.center());
    assert_eq!(w.hidden(), 4);
}

// spec: EDIT-073, KEY-030, KEY-031, KEY-032, KEY-033, EDIT-077, KEY-077
#[test]
fn key_030_the_fold_keys_fold_and_unfold_at_the_cursor_and_all() {
    let mut w = W::new("keys", SECTIONS, true);
    w.cursor_in("## Sub");
    w.fold();
    assert_eq!(w.hidden(), 1, "## Sub is folded");
    assert_eq!(w.numbers(), vec![1, 2, 3, 4, 6, 7]);
    w.unfold();
    assert_eq!(w.hidden(), 0, "unfold");
    // fold all, from a line inside a block: the cursor goes to the header that stays
    w.cursor_in("second");
    w.fold_all();
    assert_eq!(w.numbers(), vec![1, 6], "only the two # headings stay");
    assert_eq!(w.cursor_line(), 0, "the cursor is on the header of the fold that hid its line");
    assert_eq!(w.cursor(), "# One".len());
    w.unfold_all();
    assert_eq!(w.hidden(), 0);
    // the keys do nothing to the text
    assert_eq!(w.text(), SECTIONS);
}

// spec: EDIT-075
#[test]
fn edit_075_the_cursor_moving_into_a_folded_block_unfolds_it() {
    let mut w = W::new("cursor", SECTIONS, false);
    w.cursor_in("## Sub");
    w.fold();
    assert_eq!(w.hidden(), 1);
    // at the end of the header the cursor is still outside
    w.press(Key::End, Modifiers::NONE);
    assert_eq!(w.hidden(), 1, "still folded");
    // Down goes into the hidden line: the block opens, and the cursor is in it
    w.press(Key::ArrowDown, Modifiers::NONE);
    assert_eq!(w.hidden(), 0, "Down into the block unfolds it");
    assert_eq!(w.cursor_line(), 4, "the cursor is on the line that was hidden");
    // a jump to a line in a fold (a link, a search) unfolds what hides it, and only that
    w.cursor_in("# One");
    w.fold_all();
    assert_eq!(w.numbers(), vec![1, 6]);
    let text = w.text();
    w.app.tabbar.tabs[w.app.tabbar.active].editor.pending_cursor = Some(crate::markdown::byte_to_char(&text, text.find("third").unwrap()));
    w.hl.frames(&mut w.app, 5);
    assert_eq!(w.numbers(), vec![1, 2, 3, 4, 5, 6], "# One and ## Sub are open, # Two stays folded");
}

// spec: EDIT-076, EDIT-072, EDIT-075
#[test]
fn edit_076_selecting_everything_leaves_folds_alone_and_typing_and_undo_work_around_them() {
    let mut w = W::new("select", SECTIONS, false);
    w.cursor_in("# Two");
    w.fold();
    w.cursor_in("# One");
    w.fold();
    assert_eq!(w.numbers(), vec![1, 6]);
    // Ctrl+A selects the hidden text too, and nothing unfolds
    w.press(Key::A, Modifiers::COMMAND);
    assert_eq!(w.numbers(), vec![1, 6], "still folded with everything selected");
    // typing at the end of a header goes into the note, and the fold stays with its block
    w.cursor_in("# One");
    w.press(Key::End, Modifiers::NONE);
    w.hl.frame(&mut w.app, vec![Event::Text("!".into())]);
    w.hl.frames(&mut w.app, 3);
    assert_eq!(w.text(), SECTIONS.replace("# One", "# One!"));
    assert_eq!(w.numbers(), vec![1, 6], "editing the header keeps it folded");
    // Ctrl+Z takes the typing back and leaves the fold
    w.press(Key::Z, Modifiers::COMMAND);
    assert_eq!(w.text(), SECTIONS);
    assert_eq!(w.numbers(), vec![1, 6]);
    // lines added above keep the fold on its block
    w.app.tabbar.tabs[w.app.tabbar.active].editor.pending_cursor = Some(0);
    w.hl.frames(&mut w.app, 3);
    w.app.notes.get_mut(Path::new(NOTE)).unwrap().text = (format!("intro\n\n{SECTIONS}")).into();
    w.hl.frames(&mut w.app, 4);
    assert_eq!(w.numbers(), vec![1, 2, 3, 8], "intro, a blank line, # One and # Two");
}

// spec: EDIT-072
#[test]
fn edit_072_folds_are_kept_per_note_for_the_session_and_not_in_the_file() {
    let mut w = W::new("per-note", SECTIONS, false);
    w.cursor_in("# Two");
    w.fold();
    assert_eq!(w.numbers(), vec![1, 2, 3, 4, 5, 6]);
    // another note, and back
    w.app.open(Path::new("B.md"), false);
    w.hl.frames(&mut w.app, 4);
    assert_eq!(w.numbers(), vec![1, 2, 3], "B has no folds");
    w.app.open(Path::new(NOTE), false);
    w.hl.frames(&mut w.app, 4);
    assert_eq!(w.numbers(), vec![1, 2, 3, 4, 5, 6], "A is folded again where it was");
    assert_eq!(std::fs::read_to_string(w.dir.join(NOTE)).unwrap(), SECTIONS);
}

// spec: EDIT-070, EDIT-071
#[test]
fn edit_070_quotes_and_lists_fold_too_and_a_table_inside_a_fold_is_not_drawn() {
    let note = "> q1\n> q2\n> q3\n\n- item\n    - child\n    - child 2\n- next\n\n# H\n\n| Alpha | Beta |\n|---|---|\n| one | two |\n\nafter";
    let mut w = W::new("kinds", note, true);
    w.cursor_in("after");
    assert!(w.painted("Alpha") && w.painted("Beta"), "the table is a grid: {:?}", w.hl.text);
    w.cursor_in("> q1");
    w.fold();
    assert_eq!(w.heights().iter().take(3).filter(|h| **h < 1.0).count(), 2, "the quote's two last lines");
    w.cursor_in("- item");
    w.fold();
    let n = w.numbers();
    assert!(n.contains(&5) && !n.contains(&6) && !n.contains(&7) && n.contains(&8), "{n:?}");
    // a heading section with a table: folded, the grid is not drawn over the hidden text
    w.cursor_in("# H");
    w.fold();
    w.hl.frames(&mut w.app, 2);
    assert!(!w.painted("Alpha") && !w.painted("Beta"), "no grid cells: {:?}", w.hl.text);
    assert!(w.painted("\u{2026} 6 lines"), "{:?}", w.hl.text);
}

// spec: EDIT-073
#[test]
fn edit_073_unfolding_an_outer_block_leaves_the_folds_inside_it() {
    let mut w = W::new("nested", SECTIONS, false);
    w.cursor_in("## Sub");
    w.fold();
    w.cursor_in("# One");
    w.fold();
    assert_eq!(w.numbers(), vec![1, 6, 7]);
    w.unfold();
    assert_eq!(w.numbers(), vec![1, 2, 3, 4, 6, 7], "## Sub stays folded");
}

// spec: EDIT-078
#[test]
fn edit_078_vim_za_zc_zo_zm_zr_fold_and_unfold() {
    let mut w = W::new("vim", SECTIONS, false);
    w.app.cfg.vim_mode = true;
    w.hl.frames(&mut w.app, 3);
    w.cursor_in("## Sub");
    let type_keys = |w: &mut W, keys: &str| {
        w.hl.frame(&mut w.app, vec![Event::Text(keys.into())]);
        w.hl.frames(&mut w.app, 3);
    };
    type_keys(&mut w, "zc");
    assert_eq!(w.hidden(), 1, "zc folds ## Sub");
    type_keys(&mut w, "zo");
    assert_eq!(w.hidden(), 0, "zo opens it");
    type_keys(&mut w, "za");
    assert_eq!(w.hidden(), 1, "za folds");
    type_keys(&mut w, "za");
    assert_eq!(w.hidden(), 0, "and unfolds");
    type_keys(&mut w, "zM");
    assert_eq!(w.numbers(), vec![1, 6], "zM folds all");
    type_keys(&mut w, "zR");
    assert_eq!(w.hidden(), 0, "zR opens all");
    assert_eq!(w.text(), SECTIONS, "the text is not touched");
}

/// A note with a code block: lines 0 to 6.
const CODE: &str = "intro\n\n```rust\nfn main() {}\nlet x = 1;\n```\n\nafter";

impl W {
    /// The rectangles painted with the code background (the boxes of the code blocks).
    fn boxes(&self) -> Vec<Rect> {
        self.hl.rects.iter().filter(|(_, c)| *c == crate::theme::palette().code_bg).map(|(r, _)| *r).collect()
    }
}

// spec: EDIT-080
#[test]
fn edit_080_a_code_block_in_the_preview_is_a_box_with_a_language_badge_and_without_its_fences() {
    let mut w = W::new("code-box", CODE, true);
    w.cursor_in("after");
    // the closing fence has no row, the opening one keeps its row for the badge but shows no text
    let h = w.heights();
    assert!(h[5] < 1.0, "the closing fence is hidden: {h:?}");
    assert!(h[2] > 1.0 && h[3] > 1.0, "the opening fence keeps its row: {h:?}");
    let boxes = w.boxes();
    assert_eq!(boxes.len(), 1, "one box: {boxes:?}");
    let (top, last) = (w.row_of("```rust").min.y, w.row_of("let x").max.y);
    assert!(boxes[0].min.y <= top + 0.5 && boxes[0].max.y >= last, "the box spans the block: {:?} {top} {last}", boxes[0]);
    assert!(boxes[0].min.x < w.text_x() && boxes[0].max.x > w.text_x() + 200.0, "and the text width: {:?}", boxes[0]);
    assert!(w.painted("rust"), "the badge names the language: {:?}", w.hl.text);
    // the opening fence's text is not drawn: its glyphs are invisible
    let (galley, _) = w.editor().last_layout().unwrap();
    let fence_row = &galley.rows[2];
    assert!(fence_row.row.glyphs.iter().all(|g| g.size().x < 2.0), "hidden like other markup: {:?}", fence_row.row.glyphs.iter().map(|g| g.size().x).collect::<Vec<_>>());
    // the cursor in the block shows the fences raw again, the box stays
    w.cursor_in("let x");
    assert_eq!(w.hidden(), 0, "both fences are there: {:?}", w.heights());
    assert_eq!(w.boxes().len(), 1);
    assert!(w.painted("rust"));
    assert_eq!(w.text(), CODE, "the text is never touched");
}

// spec: EDIT-080
#[test]
fn edit_080_a_block_without_a_language_says_code_and_with_the_preview_off_there_is_no_box() {
    let note = "```\nplain\n```\n\n~~~python\nx = 1\n~~~\n\nend";
    let mut w = W::new("code-plain", note, true);
    w.cursor_in("end");
    assert_eq!(w.boxes().len(), 2);
    assert!(w.painted("code") && w.painted("python"), "{:?}", w.hl.text);
    let mut w = W::new("code-raw", note, false);
    w.cursor_in("end");
    assert!(w.boxes().is_empty(), "the raw drawing has no box");
    assert_eq!(w.hidden(), 0, "and shows the fences");
    assert!(!w.painted("code"));
}

// spec: EDIT-080
#[test]
fn edit_080_a_code_block_folds_to_its_opening_row_with_and_without_the_preview() {
    for preview in [true, false] {
        let mut w = W::new(&format!("code-fold-{preview}"), CODE, preview);
        w.cursor_in("let x");
        // Fold from a line inside the block: the block folds and the cursor goes to its header
        w.fold();
        assert_eq!(w.cursor_line(), 2, "preview {preview}");
        assert_eq!(w.numbers(), vec![1, 2, 3, 7, 8], "preview {preview}: the three lines under the fence have no number");
        assert!(w.painted("\u{2026} 3 lines"), "preview {preview}: {:?}", w.hl.text);
        if preview {
            // the box is the opening row alone, with its badge
            let b = w.boxes();
            assert_eq!(b.len(), 1);
            assert!(b[0].height() < 40.0, "{:?}", b[0]);
            assert!(w.painted("rust"));
        }
        // the key and the badge unfold it again
        w.unfold();
        assert_eq!(w.hidden(), 0, "preview {preview}");
        assert_eq!(w.numbers(), vec![1, 2, 3, 4, 5, 6, 7, 8]);
    }
}

/// A mail note: the front matter is lines 0 to 3, a quote is lines 6 and 7, the signature lines 10 to 12.
const MAIL: &str = "---\ntype: email\nfrom: Anna <anna@example.org>\nsubject: Hi\n---\nHello\n\n> q1\n> q2\n\nThanks\n-- \nAnna\nAcme";

// spec: EDIT-081
#[test]
fn edit_081_a_note_opens_with_its_front_matter_folded_to_a_summary_line() {
    let mut w = W::new("front", MAIL, true);
    let n = w.lines_shown();
    assert!(n.contains(&1) && n.contains(&6) && !n.contains(&2) && !n.contains(&5), "only the first line of the front matter stays: {n:?}");
    assert_eq!(w.numbers(), vec![1, 2, 3, 5, 6, 7], "no number for the front matter, the first line after it is 1 (EDIT-334)");
    assert!(w.painted("Properties \u{b7} email \u{b7} Anna"), "the summary line: {:?}", w.hl.text.iter().map(|t| &t.0).collect::<Vec<_>>());
    assert!(w.editor().fold.widgets.iter().all(|x| x.line != 0 || x.marker.is_none()), "no fold marker: the raw lines are reached by editing (EDIT-084)");
    assert_eq!(w.text(), MAIL, "the text is as it was");
    // a click on the summary line opens the raw front matter, with the cursor in it
    let row = w.row_of("---");
    let x = w.text_x();
    w.click(Pos2::new(x + 40.0, row.center().y));
    assert!(w.painted("type: email") || w.lines_shown().contains(&2), "the lines are open: {:?}", w.lines_shown());
    assert!(w.cursor_line() >= 1 && w.cursor_line() <= 4, "{}", w.cursor_line());
    assert_eq!(std::fs::read_to_string(w.dir.join(NOTE)).unwrap(), MAIL);
}

// spec: EDIT-081, CFG-050
#[test]
fn edit_081_the_setting_raw_leaves_the_front_matter_open_and_a_note_without_one_is_not_affected() {
    let mut w = W::new_with("front-raw", MAIL, true, |app| app.cfg.properties_in_editor = crate::config::PropertiesView::Raw);
    assert!(w.lines_shown().contains(&3), "all the lines of the front matter show: {:?}", w.lines_shown());
    assert!(!w.painted("Properties \u{b7} email"));
    // it can still be folded by hand: a badge with the count, no summary
    let m = w.marker("---");
    w.click(m.center());
    assert!(w.painted("\u{2026} 4 lines"), "{:?}", w.hl.text);
    assert!(!w.painted("Properties \u{b7} email"));
    let w = W::new("front-none", SECTIONS, true);
    assert_eq!(w.hidden(), 0);
}

/// A mail note with a date, from the contact note `B`, for the card in the editor.
const CARD_MAIL: &str = "---\ntype: email\nfrom: B <b@example.org>\ndate: 2026-11-12 14:30\nsubject: Hi there\n---\nHello\n\nWorld";

fn card_on(app: &mut ShaleApp) {
    app.cfg.properties_in_editor = crate::config::PropertiesView::Card;
}

/// Where the text `needle` was painted last frame.
fn at(w: &W, needle: &str) -> Pos2 {
    w.hl.text.iter().find(|(t, _)| t == needle).unwrap_or_else(|| panic!("{needle:?} not painted: {:?}", w.hl.text.iter().map(|t| &t.0).collect::<Vec<_>>())).1
}

// spec: EDIT-081, CFG-050
#[test]
fn edit_081_the_setting_card_draws_the_card_in_place_of_the_summary_line_and_a_click_opens_the_front_matter() {
    let mut w = W::new_with("card", CARD_MAIL, true, card_on);
    // folded as with Folded, but the card is drawn, not the summary line
    let n = w.lines_shown();
    assert!(n.contains(&1) && n.contains(&7) && !n.contains(&2) && !n.contains(&5), "folded: {n:?}");
    assert_eq!(w.numbers(), vec![1, 2, 3], "the numbers start after the front matter (EDIT-334)");
    assert!(!w.hl.text.iter().any(|(t, _)| t.starts_with("Properties \u{b7}")), "no summary line: {:?}", w.hl.text);
    assert!(w.painted("Hi there") && w.painted("B"), "the card: {:?}", w.hl.text);
    assert!(!w.painted("All properties"), "no raw-lines toggle in the editor");
    // the row of the first line is as high as the card and the text starts under it
    let row = w.row_of("---");
    let (subject, hello) = (at(&w, "Hi there"), w.row_of("Hello"));
    assert!(row.height() > 40.0, "room for the card: {row:?}");
    assert!(subject.y >= row.min.y && subject.y < row.max.y, "the card is in its row: {subject:?} {row:?}");
    assert!(hello.min.y >= row.max.y - 0.5, "the text is under the card: {hello:?} {row:?}");
    assert_eq!(w.text(), CARD_MAIL, "the text is as it was");
    // a click on the card, away from the people and the dates, opens the lines with the cursor in them
    let x = w.text_x();
    w.click(Pos2::new(x + 300.0, row.min.y + 3.0));
    assert!(w.lines_shown().contains(&2), "open: {:?}", w.lines_shown());
    assert!(!w.painted("Hi there"), "the card is gone");
    assert!((1..=5).contains(&w.cursor_line()), "{}", w.cursor_line());
    // the cursor leaving folds it, and the card is back
    w.cursor_in("Hello");
    assert!(!w.lines_shown().contains(&2), "folded again: {:?}", w.lines_shown());
    assert!(w.painted("Hi there"), "the card again: {:?}", w.hl.text);
    assert_eq!(std::fs::read_to_string(w.dir.join(NOTE)).unwrap(), CARD_MAIL);
    // Folded still has the line and Raw neither
    let w = W::new("card-folded", CARD_MAIL, true);
    assert!(w.painted("Properties \u{b7} email \u{b7} B \u{b7} 2026-11-12") && !w.painted("Hi there"), "{:?}", w.hl.text);
}

// spec: EDIT-081
#[test]
fn edit_081_a_person_of_the_card_opens_the_note_and_a_front_matter_without_a_card_keeps_the_summary_line() {
    let mut w = W::new_with("card-links", CARD_MAIL, true, card_on);
    let name = at(&w, "B");
    w.click(name + egui::vec2(3.0, 5.0));
    assert!(matches!(&w.app.tabbar.tabs[w.app.tabbar.active].view, crate::app::View::Note(p) if p == Path::new("B.md")), "the contact note opened");
    // the date shows its day in the calendar
    let mut w = W::new_with("card-date", CARD_MAIL, true, card_on);
    let day = crate::time::days_from_civil(2026, 11, 12);
    let date = at(&w, "2026-11-12 14:30");
    // the position of a right-aligned text is its right edge
    w.click(date + egui::vec2(-40.0, 5.0));
    assert!(w.app.cal.side.selected == day || w.app.cal.main.selected == day, "the calendar shows the day: {} {}", w.app.cal.side.selected, w.app.cal.main.selected);
    assert_eq!(w.text(), CARD_MAIL);
    // a front matter with no property has no card: the summary line stays
    let w = W::new_with("card-none", "---\nnothing to see\n---\nBody", true, card_on);
    assert!(w.painted("Properties"), "the summary line: {:?}", w.hl.text);
    assert!(w.row_of("---").height() < 40.0, "an ordinary row");
}

// spec: EDIT-084
#[test]
fn edit_084_the_cursor_entering_the_front_matter_opens_it_and_leaving_folds_it_again() {
    let mut w = W::new("front-cursor", MAIL, false);
    w.cursor_in("Hello");
    assert!(!w.lines_shown().contains(&2), "folded: {:?}", w.lines_shown());
    // Cmd/Ctrl+Up goes to the first line (egui: `command` + ArrowUp is the start of the text on every
    // platform, while Ctrl+Home does nothing on macOS): the raw front matter opens
    w.press(Key::ArrowUp, Modifiers::COMMAND);
    assert_eq!(w.cursor_line(), 0);
    assert!(w.lines_shown().contains(&2) && w.lines_shown().contains(&4), "opened: {:?}", w.lines_shown());
    // moving on to the body folds it back
    w.press(Key::ArrowDown, Modifiers::COMMAND);
    assert!(!w.lines_shown().contains(&2), "folded again: {:?}", w.lines_shown());
    // an Up arrow from the first line of the body goes into the hidden lines: they open and take the cursor
    w.cursor_in("Hello");
    w.press(Key::ArrowUp, Modifiers::NONE);
    assert_eq!(w.cursor_line(), 4);
    assert!(w.lines_shown().contains(&3), "{:?}", w.lines_shown());
    w.press(Key::ArrowDown, Modifiers::NONE);
    assert!(!w.lines_shown().contains(&3), "folded again after the cursor left: {:?}", w.lines_shown());
}

// spec: EDIT-084
#[test]
fn edit_084_the_raw_lines_open_by_editing_and_fold_again_whoever_opened_them_and_typing_on_the_folded_line_opens_them() {
    let mut w = W::new("front-hand", MAIL, false);
    // a fold key on the folded line opens it with the cursor in it; the cursor leaving folds it again
    w.cursor_in("---");
    w.unfold();
    assert!(w.lines_shown().contains(&3), "opened by the key: {:?}", w.lines_shown());
    w.cursor_in("Hello");
    assert!(!w.lines_shown().contains(&3), "the cursor leaving folds what a key opened too: {:?}", w.lines_shown());
    // put the cursor on the folded line and type: the text goes into the front matter, which opens
    w.cursor_in("---");
    w.hl.frame(&mut w.app, vec![Event::Text("x".into())]);
    w.hl.frames(&mut w.app, 3);
    assert!(w.lines_shown().contains(&3), "typing opens it: {:?}", w.lines_shown());
}

// spec: EDIT-084
#[test]
fn edit_084_after_the_click_in_vim_normal_mode_the_front_matter_stays_open_in_every_frame() {
    for card in [true, false] {
        let mut w = W::new_with(&format!("vim-front-frames-{card}"), CARD_MAIL, true, move |app| {
            app.cfg.vim_mode = true;
            if card {
                card_on(app);
            }
        });
        w.cursor_in("Hello");
        let row = w.row_of("---");
        let p = Pos2::new(w.text_x() + if card { 300.0 } else { 40.0 }, if card { row.min.y + 3.0 } else { row.center().y });
        w.hl.frame(&mut w.app, vec![Event::PointerMoved(p)]);
        for pressed in [true, false] {
            w.hl.frame(&mut w.app, vec![Event::PointerButton { pos: p, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }]);
        }
        // the window draws no further frame by itself once nothing asks for one: none of these may show the card again
        for frame in 0..5 {
            w.hl.frames(&mut w.app, 1);
            assert!(w.editor().last_layout().unwrap().0.rows[1].row.size.y >= 1.0, "card {card}: folded again in frame {frame} after the click");
        }
    }
}

// spec: EDIT-084
#[test]
fn edit_084_a_click_on_the_plain_text_of_the_card_opens_the_front_matter_with_and_without_vim() {
    for vim in [false, true] {
        let mut w = W::new_with(&format!("card-text-{vim}"), CARD_MAIL, true, move |app| {
            app.cfg.vim_mode = vim;
            card_on(app);
        });
        let subject = at(&w, "Hi there");
        w.click(subject + egui::vec2(10.0, 6.0));
        w.hl.frames(&mut w.app, 3);
        assert!(w.lines_shown().contains(&2), "vim {vim}: open: {:?}", w.lines_shown());
    }
}

// spec: EDIT-084, TXT-001
#[test]
fn edit_084_a_drag_over_the_text_of_the_card_selects_it_for_ctrl_c_and_leaves_it_folded() {
    for vim in [false, true] {
        let mut w = W::new_with(&format!("card-drag-{vim}"), CARD_MAIL, true, move |app| {
            app.cfg.vim_mode = vim;
            card_on(app);
        });
        w.cursor_in("Hello");
        let subject = at(&w, "Hi there");
        let (from, to) = (subject + egui::vec2(0.5, 6.0), subject + egui::vec2(200.0, 6.0));
        let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        for step in [Event::PointerMoved(from), button(from, true), Event::PointerMoved(from.lerp(to, 0.5)), Event::PointerMoved(to), button(to, false)] {
            w.hl.frame(&mut w.app, vec![step]);
        }
        w.hl.frames(&mut w.app, 3);
        assert!(!w.lines_shown().contains(&2), "vim {vim}: stays folded: {:?}", w.lines_shown());
        assert_eq!(w.copied_by(vec![vec![Event::Copy], vec![]]), vec!["Hi there".to_string()], "vim {vim}");
        assert_eq!(w.text(), CARD_MAIL);
    }
}

/// What the person does before the click on the card or the summary line.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Before {
    Normal,
    Visual,
    VisualLine,
    NoKeyboard,
}

/// With Vim mode on: a click on what stands for the front matter opens it with the cursor on the first property, in normal mode; a click on
/// a property moves the cursor there; leaving folds it again.
fn vim_click_opens_the_front_matter(tag: &str, note: &str, card: bool, before: Before) {
    let what = format!("card {card}, {before:?}");
    let mut w = W::new_with(tag, note, true, move |app| {
        app.cfg.vim_mode = true;
        if card {
            card_on(app);
        }
    });
    w.cursor_in("Hello");
    let typed = |w: &mut W, t: &str| {
        w.hl.frame(&mut w.app, vec![Event::Text(t.into())]);
        w.hl.frames(&mut w.app, 3);
    };
    match before {
        Before::Normal => {}
        Before::Visual => typed(&mut w, "vl"),
        Before::VisualLine => typed(&mut w, "V"),
        Before::NoKeyboard => {
            let id = w.editor().id;
            w.hl.ctx().memory_mut(|m| m.surrender_focus(id));
            w.hl.frames(&mut w.app, 2);
        }
    }
    assert!(!w.lines_shown().contains(&2), "{what}: folded before the click: {:?}", w.lines_shown().len());
    let row = w.row_of("---");
    let x = w.text_x() + if card { 300.0 } else { 40.0 };
    w.click(Pos2::new(x, if card { row.min.y + 3.0 } else { row.center().y }));
    w.hl.frames(&mut w.app, 3);
    assert!(w.lines_shown().contains(&2), "{what}: the front matter is open");
    assert_eq!(w.cursor_line(), 1, "{what}: the cursor is on the first property");
    assert_eq!(w.editor().vim.mode, crate::vim::Mode::Normal, "{what}");
    assert!(w.hl.ctx().memory(|m| m.has_focus(w.editor().id)), "{what}: the note has the keyboard");
    // the cursor is vim's too: `j` goes on from there
    typed(&mut w, "j");
    assert_eq!(w.cursor_line(), 2, "{what}: j goes down from the first property");
    // a click on a line of the open front matter moves the cursor there
    let row = w.row_of("subject");
    w.click(Pos2::new(w.text_x() + 10.0, row.center().y));
    let subject = w.text().lines().position(|l| l.starts_with("subject")).unwrap();
    assert_eq!(w.cursor_line(), subject, "{what}: the clicked property");
    // leaving it brings the card back
    typed(&mut w, "G");
    assert!(!w.lines_shown().contains(&2), "{what}: folded again");
    assert_eq!(w.text(), note, "{what}: the text is as it was");
}

// spec: EDIT-081, EDIT-084
#[test]
fn edit_084_in_vim_normal_mode_a_click_on_the_card_or_the_summary_line_opens_the_front_matter() {
    for card in [true, false] {
        vim_click_opens_the_front_matter(&format!("vim-front-{card}"), CARD_MAIL, card, Before::Normal);
    }
}

// spec: EDIT-081, EDIT-084
#[test]
fn edit_084_from_vim_visual_modes_and_without_the_keyboard_a_click_opens_the_front_matter_too() {
    for card in [true, false] {
        for before in [Before::Visual, Before::VisualLine, Before::NoKeyboard] {
            vim_click_opens_the_front_matter(&format!("vim-front-{card}-{before:?}"), CARD_MAIL, card, before);
        }
    }
}

// spec: EDIT-081, EDIT-084, EDIT-245
#[test]
fn edit_084_in_a_large_note_with_vim_mode_a_click_opens_the_front_matter() {
    let note = format!("{CARD_MAIL}\n{}", (0..1500).map(|n| format!("paragraph number {n}\n\n")).collect::<String>());
    for card in [true, false] {
        vim_click_opens_the_front_matter_in_a_large_note(&note, card);
    }
}

fn vim_click_opens_the_front_matter_in_a_large_note(note: &str, card: bool) {
    let mut w = W::new_with(&format!("vim-front-large-{card}"), note, true, move |app| {
        app.cfg.vim_mode = true;
        if card {
            card_on(app);
        }
    });
    let row = w.row_of("---");
    let x = w.text_x() + if card { 300.0 } else { 40.0 };
    w.click(Pos2::new(x, if card { row.min.y + 3.0 } else { row.center().y }));
    w.hl.frames(&mut w.app, 3);
    let row = w.row_of("from");
    assert!(row.height() >= 1.0, "card {card}: the front matter is open");
    assert_eq!(w.editor().vim.mode, crate::vim::Mode::Normal, "card {card}");
    w.hl.frame(&mut w.app, vec![Event::Text("x".into())]);
    w.hl.frames(&mut w.app, 3);
    assert_eq!(w.text(), note.replacen("type: email", "ype: email", 1), "card {card}: vim's cursor is on the first property");
}

/// A note with a front matter of many generic rows, so that its card is taller than the line limit.
fn tall_card() -> String {
    let rows: String = (1..=14).map(|i| format!("key{i}: value {i}\n")).collect();
    format!("---\n{rows}---\nBody")
}

// spec: EDIT-084
#[test]
fn edit_084_the_marker_of_a_tall_card_switches_between_the_clipped_card_and_the_full_one_and_stays_visible() {
    let note = tall_card();
    let mut w = W::new_with("card-clip", &note, true, card_on);
    let clipped = w.row_of("---").height();
    let marker = |w: &W| w.editor().fold.widgets.iter().find(|x| x.line == 0).and_then(|x| x.marker);
    let m = marker(&w).expect("the marker shows without the pointer on the card");
    // a click on it shows the whole card, and the marker is still there
    w.click(m.center());
    let full = w.row_of("---").height();
    assert!(full > clipped + 20.0, "the card grew: {clipped} -> {full}");
    assert!(marker(&w).is_some(), "the marker stays in the full state");
    // and back; the front matter was never opened and the text is as it was
    let m = marker(&w).unwrap();
    w.click(m.center());
    assert!((w.row_of("---").height() - clipped).abs() < 0.5, "clipped again");
    assert!(marker(&w).is_some());
    assert!(!w.lines_shown().contains(&2), "the raw lines did not open: {:?}", w.lines_shown());
    assert_eq!(w.text(), note);
    // the card comes back after editing: a click on the card opens the raw lines, the cursor leaving folds them
    let row = w.row_of("---");
    let x = w.text_x();
    w.click(Pos2::new(x + 300.0, row.min.y + 3.0));
    assert!(w.lines_shown().contains(&2), "{:?}", w.lines_shown());
    w.cursor_in("Body");
    assert!(!w.lines_shown().contains(&2) && marker(&w).is_some(), "the card is back with its marker: {:?}", w.lines_shown());
    // a short card has no marker: there is nothing to switch
    let w = W::new_with("card-short", CARD_MAIL, true, card_on);
    assert!(w.editor().fold.widgets.iter().all(|x| x.line != 0 || x.marker.is_none()));
}

// spec: CFG-088, EDIT-084
#[test]
fn cfg_088_the_setting_sets_the_height_of_the_clipped_card() {
    let note = tall_card();
    let height = |lines: usize| {
        let w = W::new_with(&format!("card-lines-{lines}"), &note, true, move |app| {
            card_on(app);
            app.cfg.properties_card_lines = lines;
        });
        w.row_of("---").height()
    };
    let (three, ten) = (height(3), height(10));
    assert!(three < ten - 40.0, "more lines, a higher card: {three} {ten}");
    // a value out of the range is kept in it
    assert_eq!(height(0), three, "at least three lines");
    // a card that fits in the limit has no marker
    let w = W::new_with("card-lines-fits", &note, true, |app| {
        card_on(app);
        app.cfg.properties_card_lines = 40;
    });
    assert!(w.editor().fold.widgets.iter().all(|x| x.line != 0 || x.marker.is_none()));
}

// spec: EDIT-082, EDIT-083
#[test]
fn edit_082_a_mail_note_opens_with_its_quotes_and_signature_folded_and_other_notes_do_not() {
    let mut w = W::new("mail", MAIL, true);
    // front matter 4 lines, the quote's second line, the signature's two lines
    assert_eq!(w.hidden(), 4 + 1 + 2, "{:?}", w.heights());
    assert!(w.painted("\u{2026} 1 quoted line"), "{:?}", w.hl.text.iter().map(|t| &t.0).collect::<Vec<_>>());
    assert!(w.painted("\u{2026} 2 lines"), "the signature");
    // the folds are not in the file, and a click on the quote's badge opens it
    assert_eq!(std::fs::read_to_string(w.dir.join(NOTE)).unwrap(), MAIL);
    let badge = w.badge(7).expect("a badge on the quote's first line");
    w.click(badge.center());
    assert_eq!(w.hidden(), 4 + 2);
    // a note that is no mail keeps its quotes and signature open
    let plain = MAIL.replace("type: email", "type: note");
    let w = W::new("not-mail", &plain, true);
    assert_eq!(w.hidden(), 4, "only the front matter: {:?}", w.heights());
}

// spec: EDIT-085
#[test]
fn edit_085_the_folds_a_note_starts_with_are_set_once_per_session_and_never_written() {
    let mut w = W::new("start-once", MAIL, false);
    w.cursor_in("---");
    w.unfold();
    assert!(w.numbers().contains(&3));
    // another note and back: it is not folded by default a second time
    w.app.open(Path::new("B.md"), false);
    w.hl.frames(&mut w.app, 4);
    w.app.open(Path::new(NOTE), false);
    w.hl.frames(&mut w.app, 4);
    assert!(w.numbers().contains(&3), "the user's unfold is remembered: {:?}", w.numbers());
    assert_eq!(std::fs::read_to_string(w.dir.join(NOTE)).unwrap(), MAIL);
}

impl W {
    /// The texts that the frames of these events put on the clipboard, and three frames after them.
    fn copied_by(&mut self, steps: Vec<Vec<Event>>) -> Vec<String> {
        let mut out = vec![];
        let mut take = |o: egui::FullOutput| {
            out.extend(o.platform_output.commands.iter().filter_map(|c| match c {
                egui::OutputCommand::CopyText(s) => Some(s.clone()),
                _ => None,
            }))
        };
        for events in steps {
            take(self.hl.frame(&mut self.app, events));
        }
        for _ in 0..3 {
            take(self.hl.frame(&mut self.app, vec![]));
        }
        out
    }

    fn click_copied(&mut self, p: Pos2) -> Vec<String> {
        self.copied_by(vec![vec![Event::PointerMoved(p)], vec![crate::ui_test_support::Headless::button(p, PointerButton::Primary, true)], vec![crate::ui_test_support::Headless::button(p, PointerButton::Primary, false)]])
    }

    fn key_copied(&mut self, key: Key) -> Vec<String> {
        self.copied_by(vec![vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: CTRL_SHIFT }]])
    }

    /// Where the copy button of the code block that opens at `line` is, if it is shown.
    fn copy_button(&self, line: usize) -> Option<Rect> {
        self.editor().fold.widgets.iter().find(|w| w.line == line).and_then(|w| w.copy)
    }
}

// spec: EDIT-090, EDIT-091, EDIT-094
#[test]
fn edit_090_the_copy_button_shows_on_hover_and_a_click_copies_the_code_without_touching_cursor_or_text() {
    let mut w = W::new("copy-click", CODE, true);
    w.cursor_in("after");
    w.hover(Pos2::new(700.0, 600.0));
    assert!(w.copy_button(2).is_none(), "no button while the pointer and the cursor are elsewhere");
    let row = w.row_of("let x");
    let x = w.text_x();
    w.hover(Pos2::new(x + 30.0, row.center().y));
    let button = w.copy_button(2).expect("the pointer over the box shows the button");
    let box_ = w.boxes()[0];
    assert!(button.max.x < box_.max.x - 20.0 && button.center().y < row.min.y, "top right of the box, left of the badge: {button:?} {box_:?}");
    let cursor = w.cursor();
    let copied = w.click_copied(button.center());
    assert_eq!(copied, vec!["fn main() {}\nlet x = 1;".to_string()], "the code only, no fences, no newline at the end");
    assert_eq!(w.cursor(), cursor, "the click did not move the cursor into the block");
    assert_eq!(w.hidden(), 1, "the closing fence is still hidden: the cursor is not in the block");
    assert_eq!(w.text(), CODE);
    assert!(w.painted("Copied"), "the button says so: {:?}", w.hl.text);
    // after a moment it is the icon again
    w.hl.frames(&mut w.app, 40);
    assert!(!w.painted("Copied"));
    // with the preview off there is no box and no button
    let mut raw = W::new("copy-raw", CODE, false);
    raw.cursor_in("let x");
    assert!(raw.copy_button(2).is_none());
}

// spec: EDIT-090, EDIT-094
#[test]
fn edit_090_the_button_shows_while_the_cursor_is_in_the_block_and_on_a_folded_block_and_does_not_unfold_it() {
    let mut w = W::new("copy-cursor", CODE, true);
    w.cursor_in("let x");
    w.hover(Pos2::new(700.0, 600.0));
    assert!(w.copy_button(2).is_some(), "the cursor is in the block");
    w.fold();
    w.cursor_in("after");
    w.hover(Pos2::new(700.0, 600.0));
    let numbers = w.numbers();
    assert_eq!(numbers, vec![1, 2, 3, 7, 8], "folded");
    let button = w.copy_button(2).expect("a folded block shows it always");
    let cursor = w.cursor();
    assert_eq!(w.click_copied(button.center()), vec!["fn main() {}\nlet x = 1;".to_string()]);
    assert_eq!(w.numbers(), numbers, "still folded");
    assert_eq!(w.cursor(), cursor);
}

// spec: EDIT-092, KEY-035
#[test]
fn key_035_the_key_copies_the_block_at_the_cursor_and_does_nothing_outside_one() {
    let mut w = W::new("copy-key", CODE, true);
    w.cursor_in("let x");
    assert_eq!(w.key_copied(Key::C), vec!["fn main() {}\nlet x = 1;".to_string()]);
    assert!(w.painted("Copied"));
    // on the opening fence too, and on a folded block
    w.cursor_in("```rust");
    assert_eq!(w.key_copied(Key::C).len(), 1);
    w.fold();
    assert_eq!(w.key_copied(Key::C), vec!["fn main() {}\nlet x = 1;".to_string()]);
    // outside a block: nothing, and the text stays
    w.cursor_in("after");
    assert!(w.key_copied(Key::C).is_empty());
    assert_eq!(w.text(), CODE);
}

// spec: KEY-037
#[test]
fn key_037_the_copy_key_does_nothing_in_the_reading_view() {
    let mut w = W::new("copy-reading", CODE, true);
    w.cursor_in("let x");
    w.app.toggle_reading_view();
    w.hl.frames(&mut w.app, 4);
    assert!(w.key_copied(Key::C).is_empty());
}

/// The reading view of the open note (EDIT-095…EDIT-099): the same folds as the editor's.
impl W {
    fn reading(&mut self) {
        if !self.app.tabbar.tabs[self.app.tabbar.active].reading {
            self.app.toggle_reading_view();
        }
        self.hl.frames(&mut self.app, 4);
    }

    /// Where the reading view painted `text` (a whole text of a line).
    fn at(&self, text: &str) -> Pos2 {
        self.hl.text.iter().find(|(t, _)| t == text).unwrap_or_else(|| panic!("{text:?} is not painted: {:?}", self.hl.text)).1
    }

    /// The marker of the line `line` in the reading view, with the pointer over the text `text` painted there.
    fn reader_marker(&mut self, text: &str, line: usize) -> Rect {
        let p = self.at(text);
        self.hover(Pos2::new(p.x + 6.0, p.y + 6.0));
        self.editor().fold.widgets.iter().find(|w| w.line == line).and_then(|w| w.marker).unwrap_or_else(|| panic!("no marker at line {line}: {:?}", self.editor().fold.widgets))
    }

    fn reader_badge(&self, line: usize) -> Option<Rect> {
        self.editor().fold.widgets.iter().find(|w| w.line == line).and_then(|w| w.badge)
    }
}

// spec: EDIT-095, EDIT-096
#[test]
fn edit_096_a_marker_in_the_reading_view_folds_a_section_to_its_first_line_and_a_badge_and_the_badge_unfolds_it() {
    let mut w = W::new("reader-marker", SECTIONS, false);
    w.reading();
    assert!(w.painted("first") && w.painted("second") && w.painted("third"), "{:?}", w.hl.text);
    // no marker while the pointer is elsewhere
    w.hover(Pos2::new(1400.0, 800.0));
    assert!(w.editor().fold.widgets.iter().all(|x| x.marker.is_none()), "{:?}", w.editor().fold.widgets);
    // over a header there is one, left of the text
    let m = w.reader_marker("One", 0);
    assert!(m.max.x < w.at("One").x, "left of the text: {m:?}");
    w.click(m.center());
    w.hl.frames(&mut w.app, 2);
    for gone in ["first", "second", "Sub", "third"] {
        assert!(!w.painted(gone), "{gone:?} is hidden: {:?}", w.hl.text);
    }
    assert!(w.painted("One") && w.painted("Two") && w.painted("fourth"), "the header and what follows stay");
    assert!(w.painted("\u{2026} 4 lines"), "the badge: {:?}", w.hl.text);
    // the folded block keeps its marker without hovering; the text of the note is untouched
    w.hover(Pos2::new(1400.0, 800.0));
    assert!(w.editor().fold.widgets.iter().any(|x| x.line == 0 && x.marker.is_some()));
    assert_eq!(w.text(), SECTIONS);
    assert_eq!(std::fs::read_to_string(w.dir.join(NOTE)).unwrap(), SECTIONS);
    // the badge unfolds it
    let badge = w.reader_badge(0).unwrap();
    w.click(badge.center());
    w.hl.frames(&mut w.app, 2);
    assert!(w.painted("second") && w.painted("third") && !w.painted("\u{2026} 4 lines"), "{:?}", w.hl.text);
    // and the marker of a folded block does as well
    let m = w.reader_marker("Sub", 3);
    w.click(m.center());
    w.hl.frames(&mut w.app, 2);
    assert!(!w.painted("third") && w.painted("\u{2026} 1 line"), "{:?}", w.hl.text);
    let m = w.reader_marker("Sub", 3);
    w.click(m.center());
    w.hl.frames(&mut w.app, 2);
    assert!(w.painted("third"));
}

// spec: EDIT-095
#[test]
fn edit_095_the_reading_view_and_the_editor_share_the_folds_of_the_note() {
    let mut w = W::new("reader-shared", SECTIONS, false);
    // folded in the editor: folded in the reading view
    w.cursor_in("## Sub");
    w.fold();
    w.reading();
    assert!(!w.painted("third") && w.painted("Sub") && w.painted("second") && w.painted("\u{2026} 1 line"), "{:?}", w.hl.text);
    // folded in the reading view: folded in the editor (the cursor goes where it is not hidden: EDIT-075)
    w.app.toggle_reading_view();
    w.cursor_in("# Two");
    w.reading();
    let m = w.reader_marker("One", 0);
    w.click(m.center());
    w.hl.frames(&mut w.app, 2);
    w.app.toggle_reading_view();
    w.hl.frames(&mut w.app, 4);
    assert_eq!(w.hidden(), 4, "# One is folded in the editor too (## Sub inside it stays folded)");
    // and back again: unfold all in the editor, the reading view shows everything
    w.unfold_all();
    w.reading();
    assert!(w.painted("second") && w.painted("third"), "{:?}", w.hl.text);
}

// spec: EDIT-096
#[test]
fn edit_096_quotes_lists_code_and_signatures_fold_in_the_reading_view_and_the_front_matter_has_no_marker() {
    let note = "---\ntitle: T\n---\n\n> q1\n> q2\n> q3\n\n- item\n    - child\n- next\n\n```rust\nlet x = 1;\nlet y = 2;\n```\n\nafter";
    let mut w = W::new("reader-kinds", note, false);
    w.reading();
    // the quote
    let m = w.reader_marker("q1", 4);
    w.click(m.center());
    w.hl.frames(&mut w.app, 2);
    assert!(w.painted("q1") && !w.painted("q2") && !w.painted("q3") && w.painted("\u{2026} 2 lines"), "{:?}", w.hl.text);
    // the list item with its child
    let m = w.reader_marker("item", 8);
    w.click(m.center());
    w.hl.frames(&mut w.app, 2);
    assert!(!w.painted("child") && w.painted("next") && w.painted("\u{2026} 1 line"), "{:?}", w.hl.text);
    // the code block: its box stays, with the badge, without its code
    assert!(w.painted("rust") && w.hl.text.iter().any(|(t, _)| t.contains("let x = 1;")), "{:?}", w.hl.text);
    let top = w.hl.text.iter().find(|(t, _)| t == "rust").unwrap().1;
    w.hover(Pos2::new(top.x - 60.0, top.y + 4.0));
    let m = w.editor().fold.widgets.iter().find(|x| x.line == 12).and_then(|x| x.marker).expect("the code block has a marker");
    w.click(m.center());
    w.hl.frames(&mut w.app, 2);
    assert!(w.painted("rust") && !w.hl.text.iter().any(|(t, _)| t.contains("let x = 1;")) && w.painted("\u{2026} 3 lines"), "{:?}", w.hl.text);
    assert!(w.painted("after"));
    // the front matter is the card with its own toggle: no marker of ours
    w.hover(Pos2::new(1400.0, 800.0));
    assert!(w.editor().fold.widgets.iter().all(|x| x.line != 0), "{:?}", w.editor().fold.widgets);
}

// spec: EDIT-096, EDIT-082
#[test]
fn edit_096_a_mail_note_shows_its_quotes_folded_in_the_reading_view_with_the_quote_badge() {
    let note = "---\ntype: email\nsubject: S\n---\n\nHello\n\n> old one\n> old two\n> old three\n\n-- \nAnna\nAnna's phone\n";
    let mut w = W::new("reader-mail", note, false);
    w.reading();
    assert!(w.painted("Hello") && !w.painted("old two") && !w.painted("old three"), "{:?}", w.hl.text);
    assert!(w.painted("\u{2026} 2 quoted lines"), "{:?}", w.hl.text);
    assert!(!w.painted("Anna's phone") && w.painted("\u{2026} 2 lines"), "the signature is folded too: {:?}", w.hl.text);
    let badge = w.reader_badge(7).unwrap();
    w.click(badge.center());
    w.hl.frames(&mut w.app, 2);
    assert!(w.painted("old two") && w.painted("old three"), "{:?}", w.hl.text);
}

// spec: EDIT-098, KEY-031
#[test]
fn edit_098_fold_all_and_unfold_all_work_in_the_reading_view_and_the_keys_at_the_cursor_do_not() {
    let mut w = W::new("reader-keys", SECTIONS, false);
    w.cursor_in("# Two");
    w.reading();
    w.fold_all();
    assert!(w.painted("One") && w.painted("Two") && w.painted("\u{2026} 4 lines") && w.painted("\u{2026} 1 line"), "{:?}", w.hl.text);
    assert!(!w.painted("first") && !w.painted("fourth") && !w.painted("Sub"), "{:?}", w.hl.text);
    w.unfold_all();
    assert!(w.painted("first") && w.painted("Sub") && w.painted("fourth"), "{:?}", w.hl.text);
    // fold and unfold at the cursor are for the editor
    w.fold();
    assert!(w.painted("first") && w.painted("fourth"), "{:?}", w.hl.text);
    assert_eq!(w.text(), SECTIONS);
    // the same folds in the editor
    w.fold_all();
    w.app.toggle_reading_view();
    w.hl.frames(&mut w.app, 4);
    assert_eq!(w.numbers(), vec![1, 6]);
}

// spec: EDIT-097
#[test]
fn edit_097_the_outline_and_footnote_jumps_unfold_what_hides_their_target() {
    let note = "Claim[^1] here.\n\n# Part\nbody\n## Inner\ninner text\n# Notes\n\n[^1]: The body\n";
    let mut w = W::new("reader-jump", note, false);
    w.reading();
    w.fold_all();
    assert!(!w.painted("inner text") && !w.painted("The body"), "{:?}", w.hl.text);
    // a click in the outline on "Inner", which sits in the folded "# Part"
    w.app.goto_heading(Path::new(NOTE), 4);
    w.hl.frames(&mut w.app, 4);
    assert!(w.painted("body") && w.painted("Inner") && !w.painted("inner text"), "# Part is open, # Inner (the target) is a folded line: {:?}", w.hl.text);
    assert!(!w.painted("The body"), "the folds around the footnote stay: {:?}", w.hl.text);
    // a click on the footnote mark in the text goes to the definition in the folded "# Notes"
    let claim = w.at("Claim1 here.");
    let mark = {
        let _defined = crate::markdown::DefinedFootnotes::set(["1".to_string()].into());
        let (job, _, _, _) = crate::reader::inline_painted("Claim[^1] here.", &[], 15.0, crate::theme::palette().text, false);
        let galley = w.hl.ctx().fonts_mut(|f| f.layout_job(job));
        claim + galley.pos_from_cursor(egui::text::CCursor::new(5)).center().to_vec2() + egui::Vec2::new(2.0, 0.0)
    };
    w.click(mark);
    w.hl.frames(&mut w.app, 6);
    assert!(w.painted("1 The body"), "# Notes is open now: {:?}", w.hl.text);
}

// spec: EDIT-095
#[test]
fn edit_095_a_table_and_a_formula_inside_a_fold_are_not_drawn_in_the_reading_view() {
    let note = "# H\n\n| Alpha | Beta |\n|---|---|\n| one | two |\n\n$$\nx^2\n$$\n\nafter\n\n# Other\n\n| Gamma | Delta |\n|---|---|\n| three | four |\n";
    let mut w = W::new("reader-table", note, false);
    w.reading();
    assert!(w.painted("Alpha") && w.painted("Gamma"), "{:?}", w.hl.text);
    let m = w.reader_marker("H", 0);
    w.click(m.center());
    w.hl.frames(&mut w.app, 2);
    assert!(!w.painted("Alpha") && !w.painted("Beta") && !w.painted("after"), "no grid over the hidden lines: {:?}", w.hl.text);
    assert!(w.painted("Gamma") && w.painted("Delta"), "the table of the other section is there");
}

/// A generated large note (#364): 20 000 lines with a heading every 40 lines, a list, a quote and 300 code blocks.
fn large_note() -> String {
    let mut t = String::new();
    let mut lines = 0;
    let mut code = 0;
    let mut round = 0;
    while lines < 20_000 {
        if round % 6 == 0 {
            t.push_str(&format!("## Section {}\n\n", round / 6));
            lines += 2;
        }
        t.push_str("Some text of a paragraph that is neither short nor long, with a [[link]] and **bold**.\n- an item\n    - a child\n> a quote\n> goes on\n\n");
        lines += 6;
        if code < 300 && round % 3 == 0 {
            code += 1;
            t.push_str("```rust\nfn main() {\n    let x = 1;\n    println!(\"{x}\");\n}\n```\n\n");
            lines += 7;
        }
        round += 1;
    }
    t
}

// spec: EDIT-099, EDIT-109
/// Timing of the fold engine and the code boxes on a large note (#364). Not a check of anything and not part
/// of `cargo test`: `cargo test --release large_note_timing -- --ignored --nocapture`.
#[test]
#[ignore = "a timing, run it by hand: cargo test --release large_note_timing -- --ignored --nocapture"]
fn large_note_timing() {
    use std::time::Instant;
    let text = large_note();
    let blocks = crate::fold::find_blocks(&text);
    let codes = blocks.iter().filter(|b| b.kind == crate::fold::FoldKind::Code).count();
    println!("note: {} lines, {} bytes, {} blocks, {} code blocks", text.lines().count(), text.len(), blocks.len(), codes);
    let avg = |n: u32, mut f: Box<dyn FnMut()>| {
        let t = Instant::now();
        for _ in 0..n {
            f();
        }
        t.elapsed() / n
    };
    let t = text.clone();
    println!("find_blocks: {:?}", avg(20, Box::new(move || drop(crate::fold::find_blocks(&t)))));
    // an unchanged frame (the cache), and a frame after an edit that keeps the length (the text alternates)
    let edited = text.replacen("## Section 1\n", "## Section 2\n", 1);
    let mut state = crate::fold_ui::FoldUi::default();
    let (t, e) = (text.clone(), edited.clone());
    let mut flip = false;
    println!("FoldUi::begin, nothing folded, unchanged text: {:?}", avg(20, Box::new(move || drop(state.begin(Path::new("A.md"), &t, crate::config::PropertiesView::Raw)))));
    let mut state = crate::fold_ui::FoldUi::default();
    let t = text.clone();
    println!(
        "FoldUi::begin, nothing folded, after an edit: {:?}",
        avg(
            20,
            Box::new(move || {
                flip = !flip;
                drop(state.begin(Path::new("A.md"), if flip { &t } else { &e }, crate::config::PropertiesView::Raw))
            })
        )
    );
    let mut state = crate::fold_ui::FoldUi::default();
    let frame = state.begin(Path::new("A.md"), &text, crate::config::PropertiesView::Raw);
    state.apply(Path::new("A.md"), &frame, crate::fold::FoldCmd::FoldAll, 0);
    let t = text.clone();
    let mut again = crate::fold_ui::FoldUi::default();
    again.apply(Path::new("A.md"), &frame, crate::fold::FoldCmd::FoldAll, 0);
    println!("FoldUi::begin, everything folded, unchanged text: {:?}", avg(20, Box::new(move || drop(state.begin(Path::new("A.md"), &t, crate::config::PropertiesView::Raw)))));
    let (t, e) = (text.clone(), edited.clone());
    let mut flip = false;
    println!(
        "FoldUi::begin, everything folded, after an edit: {:?}",
        avg(
            20,
            Box::new(move || {
                flip = !flip;
                drop(again.begin(Path::new("A.md"), if flip { &t } else { &e }, crate::config::PropertiesView::Raw))
            })
        )
    );
    // what the editor's layouter builds for the text when it changes (the link list is empty here)
    let t = text.clone();
    println!("editor::highlight_with_math (the job the layouter builds when the text changes): {:?}", avg(5, Box::new(move || drop(crate::editor::highlight_with_math(&t, &[], &crate::fonts::EditorFonts::uniform(15.0), &[], Some(0..0))))));
    // the same by blocks (EDIT-109): the first time, after an edit of one character and after the cursor moved to another line
    let fonts = crate::fonts::EditorFonts::uniform(15.0);
    let mut formats = crate::editor::FormatCache::default();
    let s = Instant::now();
    drop(formats.highlight(&text, &[], &fonts, &[], Some(0..0)));
    println!("editor::FormatCache::highlight, first time (every block): {:?}", s.elapsed());
    let (typed, mut flip) = (text.replacen("Some text", "Some  text", 1), false);
    let mid = text.len() / 2;
    let typed = format!("{}x{}", &typed[..mid], &typed[mid..]);
    println!(
        "editor::FormatCache::highlight, after an edit of one block: {:?}",
        avg(
            20,
            Box::new({
                let (t, e, fonts) = (text.clone(), typed.clone(), fonts.clone());
                move || {
                    flip = !flip;
                    drop(formats.highlight(if flip { &e } else { &t }, &[], &fonts, &[], Some(0..0)))
                }
            })
        )
    );
    let mut formats = crate::editor::FormatCache::default();
    drop(formats.highlight(&text, &[], &fonts, &[], Some(0..0)));
    let mut line = 0;
    println!(
        "editor::FormatCache::highlight, the cursor moved to another line: {:?}",
        avg(
            20,
            Box::new({
                let (t, fonts) = (text.clone(), crate::fonts::EditorFonts::uniform(15.0));
                move || {
                    line = (line + 9_000) % 20_000;
                    drop(formats.highlight(&t, &[], &fonts, &[], Some(line..line + 1)))
                }
            })
        )
    );
    let t = text.clone();
    println!("syntax::fences alone:{:?}", avg(20, Box::new(move || drop(crate::syntax::fences(&crate::markdown::lines_with_offsets(&t).into_iter().map(|(_, l)| l).collect::<Vec<_>>())))));
    // the whole window: the editor and the reading view drawing the note, per frame
    for reading in [false, true] {
        let mut w = W::new("timing", &text, true);
        if reading {
            w.reading();
        }
        let t = Instant::now();
        w.hl.frames(&mut w.app, 10);
        println!("whole frame, {} view, 20 000 lines, nothing folded: {:?}", if reading { "reading" } else { "editor" }, t.elapsed() / 10);
        if !reading {
            // the frames that matter (#372): the pointer moves over the note (nothing changed), and a key is typed
            w.app.focus_editor();
            w.hl.frames(&mut w.app, 3);
            let t = Instant::now();
            for i in 0..10 {
                w.hl.frame(&mut w.app, vec![Event::PointerMoved(Pos2::new(300.0 + i as f32, 300.0))]);
            }
            println!("whole frame, editor view, the pointer moving over the note: {:?}", t.elapsed() / 10);
            let t = Instant::now();
            for _ in 0..10 {
                w.hl.frame(&mut w.app, vec![Event::Text("x".into())]);
            }
            println!("whole frame, editor view, a key typed: {:?}", t.elapsed() / 10);
        }
        w.app.tabbar.tabs[w.app.tabbar.active].editor.fold.request = Some(crate::fold::FoldCmd::FoldAll);
        w.hl.frames(&mut w.app, 3);
        let t = Instant::now();
        w.hl.frames(&mut w.app, 10);
        println!("whole frame, {} view, everything folded: {:?}", if reading { "reading" } else { "editor" }, t.elapsed() / 10);
    }
    // the code boxes over a laid-out text
    let ctx = egui::Context::default();
    crate::theme::apply(&ctx);
    let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::Vec2::new(900.0, 700.0))), ..Default::default() };
    let mut folds = crate::fold_ui::FoldUi::default();
    let frame = folds.begin(Path::new("A.md"), &text, crate::config::PropertiesView::Raw);
    let _ = ctx.run_ui(raw, |ui| {
        let s = Instant::now();
        let galley = ui.painter().layout(text.clone(), egui::FontId::monospace(14.0), egui::Color32::WHITE, 800.0);
        println!("layout of the whole text as one galley (egui's, not ours): {:?}", s.elapsed());
        let index = crate::galley_index::GalleyIndex::new(&galley);
        let s = Instant::now();
        let mut n = 0;
        for _ in 0..20 {
            n = crate::code_box::shapes(ui, &frame, (&galley, &index), Pos2::new(40.0, 0.0), 840.0, 14.0).len();
        }
        println!("code_box::shapes, clip is the screen (the top of the note on it): {:?} ({n} shapes)", s.elapsed() / 20);
        ui.set_clip_rect(Rect::from_min_size(Pos2::new(0.0, 100_000.0), egui::Vec2::new(900.0, 700.0)));
        let s = Instant::now();
        for _ in 0..20 {
            n = crate::code_box::shapes(ui, &frame, (&galley, &index), Pos2::new(40.0, 0.0), 840.0, 14.0).len();
        }
        println!("code_box::shapes, clip somewhere in the middle: {:?} ({n} shapes)", s.elapsed() / 20);
    });
}

// spec: EDIT-100
#[test]
fn edit_100_an_unchanged_text_reuses_the_blocks_and_any_change_of_the_text_finds_them_again() {
    use crate::fold::{find_blocks, FoldCmd, View};
    use std::sync::Arc;
    let rel = Path::new("A.md");
    let text = "# One\nfirst\n## Sub\nsecond\n# Two\nthird\n```rust\nlet a = 1;\n```\n";
    let mut ui = crate::fold_ui::FoldUi::default();
    let a = ui.begin(rel, text, crate::config::PropertiesView::Raw);
    let b = ui.begin(rel, text, crate::config::PropertiesView::Raw);
    assert!(Arc::ptr_eq(&a.blocks, &b.blocks), "the same text parses nothing");
    // the same length, one byte different: found again
    let edited = text.replace("# Two", "# Tw0");
    assert_eq!(edited.len(), text.len());
    let c = ui.begin(rel, &edited, crate::config::PropertiesView::Raw);
    assert!(!Arc::ptr_eq(&a.blocks, &c.blocks));
    assert_eq!(*c.blocks, find_blocks(&edited));
    assert_eq!(c.blocks[2].title, "# Tw0");
    // a change at the very end, a longer and a shorter text
    for t in [format!("{edited}x"), text.to_string(), text[..text.len() - 1].to_string(), String::new()] {
        let f = ui.begin(rel, &t, crate::config::PropertiesView::Raw);
        assert_eq!(*f.blocks, find_blocks(&t), "{t:?}");
        assert!(Arc::ptr_eq(&f.blocks, &ui.begin(rel, &t, crate::config::PropertiesView::Raw).blocks));
    }
    // a command changes the folds of the same text: the frame follows, from the cached blocks, and equals the uncached one
    let frame = ui.begin(rel, text, crate::config::PropertiesView::Raw);
    ui.apply(rel, &frame, FoldCmd::FoldAll, 0);
    let folded = ui.begin(rel, text, crate::config::PropertiesView::Raw);
    assert!(Arc::ptr_eq(&frame.blocks, &folded.blocks) && folded.folded.len() == folded.blocks.len());
    assert_eq!(folded.view, View::of(&find_blocks(text), &folded.folded));
    // folds survive an edit of another line, and a fresh state with the same folds gives the same frame
    let moved = text.replace("first", "1st!!");
    let after = ui.begin(rel, &moved, crate::config::PropertiesView::Raw);
    let mut fresh = crate::fold_ui::FoldUi::default();
    let f0 = fresh.begin(rel, &moved, crate::config::PropertiesView::Raw);
    fresh.apply(rel, &f0, FoldCmd::FoldAll, 0);
    let expected = fresh.begin(rel, &moved, crate::config::PropertiesView::Raw);
    assert_eq!((&after.folded, &after.view), (&expected.folded, &expected.view));
    ui.apply(rel, &after, FoldCmd::UnfoldAll, 0);
    assert!(ui.begin(rel, &moved, crate::config::PropertiesView::Raw).folded.is_empty());
}

// spec: EDIT-103
#[test]
fn edit_103_a_folded_code_block_in_the_reading_view_has_its_badge_in_the_row_of_its_box() {
    let note = "text\n\n```rust\nlet x = 1;\nlet y = 2;\n```\n\nafter";
    let mut w = W::new("reader-code-badge", note, false);
    w.reading();
    let top = w.at("rust");
    w.hover(Pos2::new(top.x - 60.0, top.y + 4.0));
    let m = w.editor().fold.widgets.iter().find(|x| x.line == 2).and_then(|x| x.marker).expect("the code block has a marker");
    w.click(m.center());
    w.hl.frames(&mut w.app, 2);
    assert!(!w.hl.text.iter().any(|(t, _)| t.contains("let x")), "{:?}", w.hl.text);
    let badge = w.reader_badge(2).expect("the badge");
    let (lang, after) = (w.at("rust"), w.at("after"));
    assert!(badge.center().y > lang.y && badge.center().y < lang.y + 24.0 && badge.max.x < lang.x, "in the row of the language badge, left of it: {badge:?} {lang:?}");
    // the box ends just under the row: "after" follows at once, no empty body and no row of its own for the badge
    assert!(after.y - lang.y < 60.0, "after {after:?} lang {lang:?}");
    w.click(badge.center());
    w.hl.frames(&mut w.app, 2);
    assert!(w.painted("let x = 1;\nlet y = 2;") || w.hl.text.iter().any(|(t, _)| t.contains("let x = 1;")), "{:?}", w.hl.text);
}

// spec: EDIT-102
#[test]
fn edit_102_a_very_large_note_draws_only_what_is_near_and_a_jump_still_reaches_its_line() {
    let note: String = (0..1500).map(|n| format!("# Head {n}\nparagraph number {n}\n")).collect();
    let mut w = W::new("reader-cull", &note, false);
    w.reading();
    w.hl.frames(&mut w.app, 3);
    let paragraphs = w.hl.text.iter().filter(|(t, _)| t.starts_with("paragraph number")).count();
    assert!(w.painted("paragraph number 0") && !w.painted("paragraph number 1400"), "{paragraphs} painted");
    assert!(paragraphs < 300, "{paragraphs} painted of 1500");
    // a jump to a far line draws and shows it
    w.app.tabbar.tabs[w.app.tabbar.active].reader_line = Some(2800);
    w.hl.frames(&mut w.app, 80);
    assert!(w.painted("Head 1400") && w.painted("paragraph number 1400"), "{:?}", w.hl.text.iter().filter(|(t, p)| p.y > 0.0 && p.y < 900.0 && t.contains("1")).take(12).collect::<Vec<_>>());
    assert!(!w.painted("paragraph number 0"));
}

/// A note of three paragraphs for the tests of the kept layout (#372).
const LAYOUT_NOTE: &str = "# Title\n\nFirst paragraph with a [[B]] link in it.\n\nSecond paragraph of the note, long enough to move inside.\n\nThird paragraph.\n";

impl W {
    /// How many times the editor built and laid out the note.
    fn layouts(&self) -> u32 {
        self.editor().layout.builds
    }

    /// The galley of the last frame.
    fn galley(&self) -> std::sync::Arc<egui::Galley> {
        self.editor().last_layout().unwrap().0
    }
}

// spec: EDIT-105
#[test]
fn edit_105_the_laid_out_note_is_kept_until_the_text_the_raw_lines_or_the_preview_change() {
    let mut w = W::new("layout-kept", LAYOUT_NOTE, true);
    w.cursor_in("Second");
    let (builds, galley) = (w.layouts(), w.galley());
    assert!(builds > 0);
    // the pointer moves, frames go by: nothing is built again, the galley is the same one
    for i in 0..4 {
        w.hover(Pos2::new(300.0 + i as f32, 200.0));
    }
    assert_eq!(w.layouts(), builds, "an unchanged frame builds nothing");
    assert!(std::sync::Arc::ptr_eq(&galley, &w.galley()), "and shows the same galley");
    // the cursor moves inside the same line: the raw lines are the same
    w.press(Key::ArrowRight, Modifiers::NONE);
    assert_eq!(w.layouts(), builds, "a cursor that stays in its line builds nothing");
    // into another line: it is raw now, the old one is rendered
    w.cursor_in("Third");
    let moved = w.layouts();
    assert!(moved > builds, "the cursor in another raw line lays out again");
    w.hl.frames(&mut w.app, 3);
    assert_eq!(w.layouts(), moved, "once");
    // an edit
    w.hl.frame(&mut w.app, vec![Event::Text("x".into())]);
    w.hl.frames(&mut w.app, 3);
    let edited = w.layouts();
    assert!(edited > moved, "an edit lays out again");
    assert!(w.text().contains('x'), "the key was typed: {:?}", w.text());
    w.hl.frames(&mut w.app, 3);
    assert_eq!(w.layouts(), edited, "and once");
    // the preview toggled off and on
    w.app.toggle_live_preview();
    w.hl.frames(&mut w.app, 3);
    let off = w.layouts();
    assert!(off > edited, "the preview off lays out again");
    w.app.toggle_live_preview();
    w.hl.frames(&mut w.app, 3);
    assert!(w.layouts() > off, "and on again");
}

// spec: EDIT-105 (#714: the flake of the test above)
#[test]
fn edit_105_a_block_the_syntax_worker_colours_in_another_note_does_not_lay_this_one_out_again() {
    // `syntax::generation` counts the blocks of every note and view of the process (and of every
    // test running beside this one): a note without code does not depend on it
    let mut w = W::new("layout-syntax-gen", LAYOUT_NOTE, true);
    w.cursor_in("Third");
    let kept = w.layouts();
    let before = crate::syntax::generation();
    let code: String = (0..40).map(|n| format!("let unique_714_{n} = {n};\n")).collect();
    crate::syntax::highlight_shown("rust", &code);
    let end = std::time::Instant::now() + test_dir::HANG_GUARD;
    while crate::syntax::generation() == before && std::time::Instant::now() < end {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(crate::syntax::generation() > before, "the worker coloured the block");
    w.hl.frames(&mut w.app, 3);
    assert_eq!(w.layouts(), kept, "a note with no code block is not laid out again for it");
}

// spec: EDIT-105
#[test]
fn edit_105_a_note_with_numbered_headings_and_the_kept_layout_shows_the_same_as_before() {
    // the numbers of the headings are room in the job (LINK-014): the kept layout has them too
    let note = "---\nnumbered-headings: true\n---\n# One\ntext\n## Two\ntext\n# Three\n";
    let mut w = W::new("layout-numbers", note, true);
    w.cursor_in("text");
    let first: Vec<String> = w.hl.text.iter().map(|t| t.0.clone()).collect();
    assert!(first.iter().any(|t| t == "1") && first.iter().any(|t| t == "1.1") && first.iter().any(|t| t == "2"), "{first:?}");
    let builds = w.layouts();
    w.hl.frames(&mut w.app, 3);
    assert_eq!(w.layouts(), builds);
    let again: Vec<String> = w.hl.text.iter().map(|t| t.0.clone()).collect();
    assert!(again.iter().any(|t| t == "1.1"), "the numbers are painted from the kept layout: {again:?}");
}

/// A second app on the vault of `w`, with the vault state `w` wrote (through its file format) and the note opened.
fn restarted(w: &mut W) -> W {
    w.app.remember_open_files();
    let bytes = crate::vault_state::to_bytes(&w.app.vdata.state);
    let (state, _) = crate::vault_state::parse::<crate::vault_state::VaultState>(&bytes).unwrap();
    let dir = w.dir.clone();
    let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
    app.cfg.cursor_blink = false;
    app.cfg.line_numbers = true;
    app.cfg.live_preview = true;
    app.vdata.state.folds = state.folds;
    app.open(Path::new(NOTE), false);
    let mut second = W { app, hl: Headless::new(), dir };
    second.hl.frames(&mut second.app, 4);
    second
}

// spec: EDIT-079
#[test]
fn edit_079_folds_survive_a_restart_in_the_editor_and_the_reading_view() {
    let mut w = W::new("persist", SECTIONS, true);
    w.cursor_in("## Sub");
    w.fold();
    assert_eq!(w.hidden(), 1);
    let mut second = restarted(&mut w);
    assert_eq!(second.hidden(), 1, "## Sub is folded again after the restart");
    assert_eq!(second.numbers(), vec![1, 2, 3, 4, 6, 7]);
    assert_eq!(second.text(), SECTIONS, "the note file is untouched");
    // the reading view shows the same folds (EDIT-095)
    let active = second.app.tabbar.active;
    second.app.tabbar.tabs[active].reading = true;
    second.hl.frames(&mut second.app, 4);
    assert!(second.painted("\u{2026} 1 line"), "{:?}", second.hl.text);
    // unfolding everything is remembered as well
    second.app.tabbar.tabs[active].reading = false;
    second.hl.frames(&mut second.app, 2);
    second.cursor_in("# One");
    second.unfold_all();
    assert_eq!(second.hidden(), 0);
    let third = restarted(&mut second);
    assert_eq!(third.hidden(), 0, "an unfolded note stays unfolded");
}

// spec: EDIT-079
#[test]
fn edit_079_a_fold_whose_block_is_gone_is_dropped_and_a_note_that_is_gone_loses_its_entry() {
    let mut w = W::new("stale", SECTIONS, true);
    let key = |kind: &str, title: &str, nth: usize, line: usize| serde_json::from_value(serde_json::json!({"kind": kind, "title": title, "nth": nth, "line": line})).unwrap();
    let saved = vec![key("heading", "Sub", 0, 3), key("heading", "Gone", 0, 40)];
    let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(w.dir.to_path_buf()), view: None, keys: None }, false);
    app.cfg.live_preview = true;
    app.vdata.state.folds.insert(NOTE.to_string(), saved.clone());
    app.vdata.state.folds.insert("Missing.md".to_string(), saved);
    app.open(Path::new(NOTE), false);
    let mut hl = Headless::new();
    hl.frames(&mut app, 4);
    w.app = app;
    w.hl = hl;
    assert_eq!(w.hidden(), 1, "the block that is still there is folded");
    w.app.remember_open_files();
    let kept = &w.app.vdata.state.folds;
    assert_eq!(kept.get(NOTE).map(Vec::len), Some(1), "the fold of the gone block is dropped: {kept:?}");
    assert!(!kept.contains_key("Missing.md"), "a note that is not in the vault has no entry: {kept:?}");
}

// spec: EDIT-079
#[test]
fn edit_079_a_renamed_note_keeps_its_folds() {
    let mut w = W::new("renamed", SECTIONS, true);
    w.cursor_in("## Sub");
    w.fold();
    w.app.remember_open_files();
    assert!(w.app.vdata.state.folds.contains_key(NOTE));
    w.app.rename(Path::new(NOTE), "C").unwrap();
    w.hl.frames(&mut w.app, 4);
    assert_eq!(w.hidden(), 1, "still folded under the new name");
    w.app.remember_open_files();
    let kept = &w.app.vdata.state.folds;
    assert!(kept.contains_key("C.md") && !kept.contains_key(NOTE), "{kept:?}");
}

/// A fold key as the vault state keeps it.
fn fold_key(title: &str, line: usize) -> crate::fold::Key {
    serde_json::from_value(serde_json::json!({"kind": "heading", "title": title, "nth": 0, "line": line})).unwrap()
}

// spec: EDIT-079
#[test]
fn edit_079_moving_one_note_or_folder_keeps_the_folds_of_the_other_notes_in_the_editor() {
    use std::path::PathBuf;
    let (a, b, c) = (vec![fold_key("A", 1)], vec![fold_key("B", 2)], vec![fold_key("C", 3)]);
    let mut ui = crate::fold_ui::FoldUi::default();
    ui.restore(Path::new("A.md"), &a);
    ui.restore(Path::new("B.md"), &b);
    ui.restore(&Path::new("sub").join("C.md"), &c);
    let of = |ui: &crate::fold_ui::FoldUi, rel: &Path| ui.snapshot().into_iter().find(|(p, _)| p == rel).map(|(_, k)| k);
    // a single file: its folds follow, the others stay
    ui.moved(|p| (p == Path::new("A.md")).then(|| PathBuf::from("Z.md")));
    assert_eq!(of(&ui, Path::new("Z.md")), Some(Some(a.clone())), "the moved note's folds follow it");
    assert_eq!(of(&ui, Path::new("A.md")), None, "nothing is left under the old path");
    assert_eq!(of(&ui, Path::new("B.md")), Some(Some(b.clone())), "a note that did not move keeps its folds");
    assert_eq!(of(&ui, &Path::new("sub").join("C.md")), Some(Some(c.clone())));
    // a folder: the folds of what is below it follow; an entry already at a target (stale) is replaced
    let stale = vec![fold_key("Old", 9)];
    ui.restore(&Path::new("moved").join("C.md"), &stale);
    ui.moved(|p| p.strip_prefix("sub").ok().map(|rest| Path::new("moved").join(rest)));
    assert_eq!(of(&ui, &Path::new("moved").join("C.md")), Some(Some(c)), "the moved note's folds replace the stale entry");
    assert_eq!(of(&ui, &Path::new("sub").join("C.md")), None);
    assert_eq!(of(&ui, Path::new("B.md")), Some(Some(b)));
    assert_eq!(of(&ui, Path::new("Z.md")), Some(Some(a)));
}

// spec: EDIT-079
#[test]
fn edit_079_renaming_or_moving_one_note_keeps_the_stored_folds_of_all_the_others() {
    let mut w = W::new("others", SECTIONS, true);
    let dir = Path::new("dir");
    {
        let v = w.app.vault.as_mut().unwrap();
        v.create_file(crate::git::TreeGuard::shared_test(), Path::new("C.md"), "# C\nx\ny").unwrap();
        v.create_file(crate::git::TreeGuard::shared_test(), &dir.join("D.md"), "# D\nx\ny").unwrap();
    }
    w.hl.frames(&mut w.app, 2);
    w.cursor_in("## Sub");
    w.fold();
    // B.md was never opened in this session: its folds are only in the vault state
    let stored = |t: &str, l: usize| vec![fold_key(t, l)];
    let state = &mut w.app.vdata.state.folds;
    state.insert("B.md".to_string(), stored("Other", 1));
    state.insert("C.md".to_string(), stored("C", 1));
    state.insert("dir/D.md".to_string(), stored("D", 1));
    w.app.remember_open_files();
    let (a, b) = (w.app.vdata.state.folds[NOTE].clone(), stored("Other", 1));
    assert_eq!(a.len(), 1, "A.md is shown and folded");

    w.app.rename(Path::new("C.md"), "C2").unwrap();
    w.hl.frames(&mut w.app, 4);
    w.app.remember_open_files();
    let kept = &w.app.vdata.state.folds;
    assert_eq!(kept.get(NOTE), Some(&a), "the shown note keeps its folds: {kept:?}");
    assert_eq!(kept.get("B.md"), Some(&b), "the note never opened keeps its folds: {kept:?}");
    assert_eq!(kept.get("C2.md"), Some(&stored("C", 1)), "{kept:?}");
    assert!(!kept.contains_key("C.md"), "{kept:?}");
    assert_eq!(w.hidden(), 1, "the shown note is still folded");

    w.app.rename(dir, "dir2").unwrap();
    w.hl.frames(&mut w.app, 4);
    w.app.remember_open_files();
    let kept = &w.app.vdata.state.folds;
    assert_eq!(kept.get(NOTE), Some(&a), "{kept:?}");
    assert_eq!(kept.get("B.md"), Some(&b), "{kept:?}");
    assert_eq!(kept.get("C2.md"), Some(&stored("C", 1)), "{kept:?}");
    assert_eq!(kept.get("dir2/D.md"), Some(&stored("D", 1)), "{kept:?}");
    assert!(!kept.contains_key("dir/D.md"), "{kept:?}");
    assert_eq!(w.hidden(), 1);
}

// spec: EDIT-079
#[test]
fn edit_079_folds_that_are_what_a_note_starts_with_are_not_written() {
    let mut w = W::new("defaults", "---\ntitle: x\n---\n# One\nfirst", true);
    w.app.remember_open_files();
    assert!(w.app.vdata.state.folds.is_empty(), "{:?}", w.app.vdata.state.folds);
}

// spec: EDIT-079
#[test]
fn edit_079_an_unreadable_entry_in_the_state_file_loses_only_its_folds() {
    let json = br#"{"folds": {"A.md": [{"kind": "heading", "title": "x", "nth": 0, "line": 1}], "B.md": "oops", "C.md": [{"kind": "nonsense"}]}}"#;
    let (state, _) = crate::vault_state::parse::<crate::vault_state::VaultState>(json).unwrap();
    assert_eq!(state.folds.keys().collect::<Vec<_>>(), vec!["A.md"]);
    let again = crate::vault_state::parse::<crate::vault_state::VaultState>(&crate::vault_state::to_bytes(&state)).unwrap().0;
    assert_eq!(again.folds, state.folds);
}

impl W {
    /// The selection as two char indices (moving end, other end).
    fn selection(&self) -> (usize, usize) {
        let r = egui::text_edit::TextEditState::load(self.hl.ctx(), self.editor().id).and_then(|s| s.cursor.char_range()).unwrap();
        (r.primary.index.0, r.secondary.index.0)
    }

    /// Select `from..to` (chars) with the keyboard in the editor.
    fn select(&mut self, from: usize, to: usize) {
        self.cursor_in("intro");
        let id = self.editor().id;
        let mut st = egui::text_edit::TextEditState::load(self.hl.ctx(), id).unwrap_or_default();
        st.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(from), egui::text::CCursor::new(to))));
        st.store(self.hl.ctx(), id);
        self.hl.frames(&mut self.app, 2);
    }

    /// A click as a person makes it: the pointer is over the spot, the button is held for a few frames
    /// (the pointer shakes a little) and let go. The clipboard texts of it.
    fn held_click_copied(&mut self, p: Pos2) -> Vec<String> {
        let b = |down| crate::ui_test_support::Headless::button(p, PointerButton::Primary, down);
        let steps = vec![vec![Event::PointerMoved(p), b(true)], vec![], vec![], vec![], vec![Event::PointerMoved(p + egui::vec2(1.0, 0.0))], vec![b(false)]];
        self.copied_by(steps)
    }
}

// spec: EDIT-112, EDIT-094
#[test]
fn edit_112_a_click_held_on_the_copy_button_leaves_the_cursor_and_the_selection_where_they_were() {
    // the selection outside the block, inside it, and a plain cursor
    for (from, to) in [(0, 5), (13, 20), (44, 44), (28, 28)] {
        let mut w = W::new("copy-held", CODE, true);
        w.select(from, to);
        let row = w.row_of("let x");
        let x = w.text_x();
        w.hover(Pos2::new(x + 30.0, row.center().y));
        let button = w.copy_button(2).expect("the pointer over the box shows the button");
        let before = w.selection();
        let copied = w.held_click_copied(button.center());
        assert_eq!(copied, vec!["fn main() {}\nlet x = 1;".to_string()], "the button worked");
        assert_eq!(w.selection(), before, "the selection {from}..{to} is as it was");
        assert_eq!(w.text(), CODE);
    }
}

// spec: EDIT-112, EDIT-074
#[test]
fn edit_112_a_click_held_on_a_fold_marker_or_badge_leaves_the_cursor_where_it_was() {
    let mut w = W::new("marker-held", SECTIONS, true);
    w.cursor_in("# Two");
    let at = w.selection();
    let m = w.marker("# One");
    let b = |down| crate::ui_test_support::Headless::button(m.center(), PointerButton::Primary, down);
    for events in [vec![Event::PointerMoved(m.center()), b(true)], vec![], vec![], vec![Event::PointerMoved(m.center() + egui::vec2(1.0, 0.0))], vec![b(false)]] {
        w.hl.frame(&mut w.app, events);
    }
    w.hl.frames(&mut w.app, 3);
    assert_eq!(w.hidden(), 4, "the marker folded the block");
    assert_eq!(w.selection(), at, "the marker did not move the cursor");
    // the badge of the folded block unfolds it, the same way
    let badge = w.badge(0).expect("a folded block has a badge");
    let b = |down| crate::ui_test_support::Headless::button(badge.center(), PointerButton::Primary, down);
    for events in [vec![Event::PointerMoved(badge.center()), b(true)], vec![], vec![], vec![Event::PointerMoved(badge.center() + egui::vec2(1.0, 0.0))], vec![b(false)]] {
        w.hl.frame(&mut w.app, events);
    }
    w.hl.frames(&mut w.app, 3);
    assert_eq!(w.hidden(), 0, "the badge unfolded it");
    assert_eq!(w.selection(), at, "the badge did not move the cursor");
}

const CARD_TASKS: &str = "---\ncreated: 2026-01-01T10:00:00+00:00\nmodified: 2026-01-01T10:00:00+00:00\ndone: false\ntags: [a]\n---\nHello\n\nWorld";

// spec: EDIT-187
#[test]
fn edit_187_the_folded_card_of_the_editor_has_the_edit_toggle_and_the_widgets_change_the_note_in_one_undo_step() {
    let mut w = W::new_with("card-edit", CARD_TASKS, true, card_on);
    assert!(w.painted("Edit") && !w.painted("Done"), "{:?}", w.hl.text);
    let p = at(&w, "Edit") + egui::vec2(3.0, 4.0);
    w.click(p);
    w.hl.frames(&mut w.app, 3);
    assert!(w.painted("Done") && w.painted("done:") && w.painted("Add property"), "the rows are widgets: {:?}", w.hl.text);
    // a click on the box of `done` writes the property into the text of the buffer, and the card follows
    let r = w.hl.find_label(&mut w.app, "done");
    w.click(r.center());
    w.hl.frames(&mut w.app, 3);
    let text = w.text();
    assert!(text.contains("\ndone: true\n") && text.ends_with("---\nHello\n\nWorld"), "{text}");
    assert_ne!(text.lines().find(|l| l.starts_with("modified: ")), Some("modified: 2026-01-01T10:00:00+00:00"), "a card edit is an edit: modified moves");
    // the editor shows the new text, and one step of undo brings the old one back
    let mut undone = w.text();
    assert!(w.app.undo.of(Path::new(NOTE)).undo(&mut undone).is_some());
    assert_eq!(undone, CARD_TASKS);
    // the toggle is off again with Done
    let p = at(&w, "Done") + egui::vec2(3.0, 4.0);
    w.click(p);
    w.hl.frames(&mut w.app, 3);
    assert!(w.painted("Edit"), "{:?}", w.hl.text);
}

/// Lines: 0 Intro, 1 level 1, 2 level 2, 3 and 4 level 3, 5 level 2, 6 level 1, 7 After.
const NESTED: &str = "Intro\n> one\n> > two\n> > > three\n> > > four\n> > five\n> six\nAfter";

// spec: ZAM-022
#[test]
fn zam_022_folding_a_quote_level_in_the_reading_view_hides_the_levels_inside_and_unfolding_shows_them() {
    let mut w = W::new("nested-reader", NESTED, false);
    w.reading();
    for t in ["one", "two", "three", "four", "five", "six"] {
        assert!(w.painted(t), "{t:?} is shown: {:?}", w.hl.text);
    }
    // the marker of the second level folds that level and the third inside it; the first stays
    let m = w.reader_marker("two", 2);
    w.click(m.center());
    w.hl.frames(&mut w.app, 2);
    for gone in ["three", "four", "five"] {
        assert!(!w.painted(gone), "{gone:?} is hidden: {:?}", w.hl.text);
    }
    assert!(w.painted("one") && w.painted("two") && w.painted("six") && w.painted("After"), "the rest stays: {:?}", w.hl.text);
    assert!(w.painted("\u{2026} 3 lines"), "the badge counts the lines of the level: {:?}", w.hl.text);
    assert_eq!(w.text(), NESTED, "a fold is not written into the note");
    // the badge opens the level again
    let badge = w.reader_badge(2).expect("a badge at the level's first line");
    w.click(badge.center());
    w.hl.frames(&mut w.app, 2);
    assert!(w.painted("three") && w.painted("four") && w.painted("five") && !w.painted("\u{2026} 3 lines"), "{:?}", w.hl.text);
    // the third level folds by itself, the second stays open
    let m = w.reader_marker("three", 3);
    w.click(m.center());
    w.hl.frames(&mut w.app, 2);
    assert!(!w.painted("four") && w.painted("five") && w.painted("\u{2026} 1 line"), "{:?}", w.hl.text);
}

// spec: ZAM-022
#[test]
fn zam_022_folding_a_quote_level_in_the_editor_hides_the_rows_inside_it() {
    for preview in [false, true] {
        let mut w = W::new(&format!("nested-editor-{preview}"), NESTED, preview);
        assert_eq!(w.hidden(), 0);
        let m = w.marker("> > two");
        w.click(m.center());
        w.hl.frames(&mut w.app, 2);
        assert_eq!(w.hidden(), 3, "{preview}: level 2 and 3 minus the header: {:?}", w.heights());
        assert!(w.painted("\u{2026} 3 lines"), "{preview}: {:?}", w.hl.text);
        let badge = w.badge(2).expect("the badge");
        w.click(badge.center());
        assert_eq!(w.hidden(), 0, "{preview}");
        assert_eq!(w.text(), NESTED);
    }
}

/// A ticket note with nested quotes in its text: line 8 is the first line of level 2.
const TICKET: &str = "---\ntype: zammad-ticket\ntitle: Printer\n---\nAnswer\n\n> one\n> > two\n> > > three\n> > > four\n> > five\n> six\n\nEnd";

// spec: ZAM-023
#[test]
fn zam_023_a_ticket_note_opens_with_the_levels_from_two_up_folded_and_another_note_with_none() {
    let mut w = W::new("ticket", TICKET, true);
    // the front matter is folded (4 lines hide 3), level 2 hides its 3 lines under the first
    assert_eq!(w.hidden(), 3 + 3, "{:?}", w.heights());
    assert!(w.painted("\u{2026} 3 quoted lines"), "{:?}", w.hl.text.iter().map(|t| &t.0).collect::<Vec<_>>());
    assert_eq!(std::fs::read_to_string(w.dir.join(NOTE)).unwrap(), TICKET, "nothing is written");
    // a click on the badge opens the level; the third level inside it starts folded as well and hides its line
    let badge = w.badge(7).expect("a badge on the level's first line");
    w.click(badge.center());
    assert_eq!(w.hidden(), 3 + 1, "{:?}", w.heights());
    // the same text in a note of another type is open
    let other = TICKET.replace("zammad-ticket", "note");
    let w = W::new("not-ticket", &other, true);
    assert_eq!(w.hidden(), 3, "only the front matter: {:?}", w.heights());
}

// spec: EDIT-292
#[test]
fn edit_292_the_folds_after_an_edit_of_the_text_box_are_those_of_a_new_parse_and_the_old_text_is_not_kept() {
    use crate::markdown::line_edit::Edited;
    let text = "---\ntitle: T\n---\nintro\n# One\nsome prose\n- item\n  - child\nmore prose\n> [!note] A\n> body\n## Two\nend\n".to_string();
    let rel = Path::new("A.md");
    let props = crate::config::PropertiesView::Raw;
    let mut state = crate::fold_ui::FoldUi::default();
    let first = state.begin_at(rel, &text, props, (7, None));
    assert_eq!(*first.blocks, crate::fold::find_blocks(&text));
    // every key a person could type at every byte: the frame by the edit is the frame of a new parse
    let mut checked = 0;
    for at in (0..text.len()).filter(|i| text.is_char_boundary(*i)) {
        for (removed, typed) in [(0, "x"), (0, "\n"), (0, "#"), (1, "")] {
            if at + removed > text.len() || !text.is_char_boundary(at + removed) {
                continue;
            }
            let mut new = text.clone();
            new.replace_range(at..at + removed, typed);
            let span = crate::note_blocks::span_of_edit(&new, at, removed, typed.len());
            let edited = Edited { from: 7, to: 8, old: text[span.start..span.old_end].to_string(), span };
            let mut fresh_state = crate::fold_ui::FoldUi::default();
            let want = fresh_state.begin(rel, &new, props);
            let mut state = crate::fold_ui::FoldUi::default();
            state.begin_at(rel, &text, props, (7, None));
            let got = state.begin_at(rel, &new, props, (8, Some(&edited)));
            assert_eq!(*got.blocks, *want.blocks, "{removed} bytes at {at} replaced by {typed:?}");
            assert_eq!(*got.callouts, *want.callouts, "{removed} bytes at {at} replaced by {typed:?}");
            checked += 1;
        }
    }
    assert!(checked > 100);
    assert!(crate::fold_ui::after_made() > 50, "keys left the folds as they were and were found by the changed lines: {}", crate::fold_ui::after_made());
}

// spec: EDIT-194
#[test]
fn edit_194_a_key_in_prose_keeps_the_blocks_and_one_that_makes_a_block_finds_them_again() {
    let text = "intro\n# One\nsome prose\n- item\n  - child\nmore prose\n## Two\nend\n".to_string();
    let rel = Path::new("A.md");
    let mut state = crate::fold_ui::FoldUi::default();
    let props = crate::config::PropertiesView::Raw;
    let first = state.begin(rel, &text, props);
    assert_eq!(*first.blocks, crate::fold::find_blocks(&text));
    // a key typed into a line of prose: the blocks are the same ones, and the same for a second look at the text
    let typed = text.replace("some prose", "some prosex");
    let at_once = first.at(&typed);
    assert!(std::sync::Arc::ptr_eq(&first.blocks, &at_once.blocks), "no block is found again");
    let again = first.at(&typed);
    assert!(std::sync::Arc::ptr_eq(&at_once.blocks, &again.blocks));
    // the next frame has the text of that look
    let next = state.begin(rel, &typed, props);
    assert!(std::sync::Arc::ptr_eq(&first.blocks, &next.blocks));
    assert_eq!(*next.blocks, crate::fold::find_blocks(&typed));
    // a heading typed in the prose, a title changed, a line added: found again, as a new parse has them
    for new in [typed.replace("some prosex", "# Three"), typed.replace("# One", "# Onex"), typed.replace("some prosex", "some\nprosex"), typed.replace("- item", "- items")] {
        let f = state.begin(rel, &new, props);
        assert_eq!(*f.blocks, crate::fold::find_blocks(&new), "{new:?}");
        assert_eq!(*f.callouts, crate::callout::editor::find(&new));
    }
}

// spec: KEY-077, KEY-030, KEY-031, KEY-032, KEY-033
#[test]
fn key_077_the_fold_keys_fold_and_unfold_and_ctrl_k_ctrl_0_folds_all() {
    let mut w = W::new("key077", SECTIONS, true);
    w.cursor_in("## Sub");
    // Ctrl+Shift+[ and Ctrl+Shift+], with the bracket or the curly bracket as the keyboard sends it
    w.press(Key::OpenBracket, CTRL_SHIFT);
    assert_eq!(w.hidden(), 1, "## Sub is folded");
    w.press(Key::CloseBracket, CTRL_SHIFT);
    assert_eq!(w.hidden(), 0);
    w.fold();
    assert_eq!(w.hidden(), 1);
    w.unfold();
    assert_eq!(w.hidden(), 0);
    // Ctrl+K Ctrl+0: fold all, from a line inside a block; Ctrl+K Ctrl+J: unfold all
    w.cursor_in("second");
    w.fold_all();
    assert_eq!(w.numbers(), vec![1, 6], "only the two # headings stay");
    w.unfold_all();
    assert_eq!(w.hidden(), 0);
    // the keys changed nothing in the text, and Ctrl+K deleted nothing (egui's own Ctrl+K deletes to the end of the paragraph)
    assert_eq!(w.text(), SECTIONS);
    // Ctrl+K alone waits for its second chord and does nothing; another key ends the wait
    w.cursor_in("## Sub");
    w.press(Key::K, Modifiers::COMMAND);
    w.press(Key::G, Modifiers::NONE);
    w.press(Key::Num0, Modifiers::COMMAND);
    assert_eq!(w.hidden(), 0, "Ctrl+0 on its own is the pane key, not fold all");
    // the old keys are free: Ctrl+Shift+O no longer folds all (it lists the headings)
    w.press(Key::O, CTRL_SHIFT);
    assert_eq!(w.hidden(), 0);
}

// spec: KEY-077
#[test]
fn key_077_z_c_z_o_z_m_z_r_fold_in_vim_normal_mode() {
    let mut w = W::new_with("key077-vim", SECTIONS, true, |app| app.cfg.vim_mode = true);
    w.cursor_in("## Sub");
    let z = |w: &mut W, key: Key, shift: bool| {
        w.press(Key::Z, Modifiers::NONE);
        w.press(key, if shift { Modifiers::SHIFT } else { Modifiers::NONE });
    };
    z(&mut w, Key::C, false);
    assert_eq!(w.hidden(), 1, "z c folds the block at the cursor");
    z(&mut w, Key::O, false);
    assert_eq!(w.hidden(), 0, "z o unfolds it");
    z(&mut w, Key::M, true);
    assert_eq!(w.numbers(), vec![1, 6], "z M folds all");
    z(&mut w, Key::R, true);
    assert_eq!(w.hidden(), 0, "z R unfolds all");
    assert_eq!(w.text(), SECTIONS, "nothing was typed");
}

/// Ctrl as a keyboard sends it here: the keys of an open list ask for Ctrl itself.
const CTRL: Modifiers = Modifiers { alt: false, ctrl: true, shift: false, mac_cmd: false, command: true };

/// Six rows for the `[[x ` list of the tests below.
struct SixRows;

impl crate::link_prefix::Source for SixRows {
    fn list(&self, _typed: &str) -> crate::link_prefix::Listing {
        let rows = (1..=6).map(|i| crate::link_prefix::Row { label: format!("row {i}"), detail: String::new(), link: format!("[row {i}](https://forge.example.test/{i})"), download: None }).collect();
        crate::link_prefix::Listing { header: "Test rows".into(), rows, hint: None }
    }

    fn revision(&self) -> u64 {
        0
    }
}

/// A source that has no row yet.
struct NoRows;

impl crate::link_prefix::Source for NoRows {
    fn list(&self, _typed: &str) -> crate::link_prefix::Listing {
        crate::link_prefix::Listing { header: "Test empty".into(), rows: vec![], hint: Some("Searching".into()) }
    }

    fn revision(&self) -> u64 {
        0
    }
}

fn register_rows(owner: &str, prefix: &str, source: std::sync::Arc<dyn crate::link_prefix::Source>) {
    crate::link_prefix::register(owner, crate::link_prefix::Shown { name: "Test", icon: "test" }, prefix, None, source);
}

/// The note with `## Sub` folded and an empty last line to type a list on, the keyboard there.
fn folded_with_a_line(tag: &str, setup: impl FnOnce(&mut ShaleApp)) -> W {
    // (a tag, for the list of tags)
    let note = format!("{SECTIONS} #alpha\n\n");
    let mut w = W::new_with(tag, &note, false, setup);
    w.cursor_in("## Sub");
    w.fold();
    assert_eq!(w.hidden(), 1);
    w.app.focus_editor();
    w.app.tabbar.tabs[w.app.tabbar.active].editor.pending_cursor = Some(note.chars().count());
    w.hl.frames(&mut w.app, 4);
    w
}

impl W {
    fn typed(&mut self, text: &str) {
        self.hl.frame(&mut self.app, vec![Event::Text(text.into())]);
        self.hl.frames(&mut self.app, 3);
    }

    /// The keys of a sequence that waits, as the status bar shows them.
    fn waiting(&self) -> Option<String> {
        let now = self.hl.ctx().input(|i| i.time);
        self.app.keymap.pending_text(now).map(|(keys, _)| keys)
    }
}

// spec: KEY-089, KEY-077, EXT-465
#[test]
fn key_089_in_an_open_list_ctrl_k_and_ctrl_j_move_the_row_and_no_sequence_of_the_note_begins() {
    register_rows("fold-ui-rows", "kkr", std::sync::Arc::new(SixRows));
    for vim in [false, true] {
        let mut w = folded_with_a_line(&format!("key089-{vim}"), |app| app.cfg.vim_mode = vim);
        if vim {
            let i = Event::Key { key: Key::I, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
            w.hl.frame(&mut w.app, vec![i, Event::Text("i".into())]);
            w.hl.frames(&mut w.app, 3);
        }
        w.typed("[[kkr x");
        assert!(w.editor().assist.ext.open, "vim {vim}");
        w.press(Key::J, CTRL);
        w.press(Key::ArrowDown, Modifiers::NONE);
        assert_eq!(w.editor().assist.ext.sel, 2, "vim {vim}");
        // one press is one row up, and nothing waits for a second key
        w.press(Key::K, CTRL);
        assert_eq!((w.editor().assist.ext.sel, w.waiting()), (1, None), "vim {vim}");
        // Ctrl+K then Ctrl+J is one row up and one down, and unfolds nothing
        w.press(Key::K, CTRL);
        w.press(Key::J, CTRL);
        assert_eq!((w.editor().assist.ext.sel, w.hidden()), (1, 1), "vim {vim}: the fold stays");
        assert!(w.text().ends_with("[[kkr x"), "vim {vim}: {:?}", w.text());
    }
    crate::link_prefix::unregister("fold-ui-rows");
}

// spec: KEY-089
#[test]
fn key_089_a_waiting_sequence_is_dropped_when_a_list_opens() {
    register_rows("fold-ui-wait", "kkw", std::sync::Arc::new(SixRows));
    let mut w = folded_with_a_line("key089-wait", |_| {});
    w.press(Key::K, CTRL);
    assert_eq!(w.waiting().as_deref(), Some("Ctrl+K"), "no list: the sequence waits");
    w.typed("[[kkw x");
    assert!(w.editor().assist.ext.open);
    assert_eq!(w.waiting(), None, "the list dropped it");
    w.press(Key::J, CTRL);
    assert_eq!((w.editor().assist.ext.sel, w.hidden()), (1, 1), "Ctrl+J is the list's, not the second key");
    crate::link_prefix::unregister("fold-ui-wait");
}

// spec: KEY-089
#[test]
fn key_089_without_a_list_and_with_one_without_rows_the_sequences_of_the_note_work() {
    register_rows("fold-ui-none", "kkn", std::sync::Arc::new(NoRows));
    let mut w = folded_with_a_line("key089-none", |_| {});
    w.unfold_all();
    assert_eq!(w.hidden(), 0, "no list");
    w.typed("[[kkn x");
    assert!(w.editor().assist.ext.open && w.editor().assist.ext.rows().count() == 0);
    w.fold_all();
    assert!(w.hidden() >= 4, "a list with no row takes no key: {:?}", w.lines_shown());
    crate::link_prefix::unregister("fold-ui-none");
}

// spec: KEY-089, KEY-009
#[test]
fn key_089_a_persons_own_sequence_that_starts_with_a_list_key_is_the_lists_in_every_scope_of_the_note() {
    register_rows("fold-ui-own", "kko", std::sync::Arc::new(SixRows));
    let own = |app: &mut ShaleApp| {
        app.cfg.keybindings.insert("note.fold_all".into(), vec!["Ctrl+J Ctrl+0".into()]);
        app.cfg.keybindings.insert("note.link_download".into(), vec!["Ctrl+K Ctrl+L".into()]);
        app.keymap = crate::keys::Keymap::from_overrides_for(&app.cfg.keybindings, false);
        for (a, keys) in [(crate::keys::Action::NoteFoldAll, "Ctrl+J Ctrl+0"), (crate::keys::Action::LinkDownload, "Ctrl+K Ctrl+L")] {
            assert_eq!(app.keymap.display(a), keys);
        }
    };
    let mut w = folded_with_a_line("key089-own", own);
    w.typed("[[kko x");
    assert!(w.editor().assist.ext.open);
    w.press(Key::J, CTRL);
    assert_eq!((w.editor().assist.ext.sel, w.waiting()), (1, None), "Ctrl+J moves down");
    w.press(Key::K, CTRL);
    assert_eq!((w.editor().assist.ext.sel, w.waiting()), (0, None), "Ctrl+K moves up");
    crate::link_prefix::unregister("fold-ui-own");
}

// spec: KEY-089
#[test]
fn key_089_every_typed_list_of_the_note_keeps_ctrl_k() {
    register_rows("fold-ui-all", "kka", std::sync::Arc::new(SixRows));
    for (tag, typed) in [("notes", "[["), ("add-on", "[[kka x"), ("people", "[[p sh"), ("headings", "[[#"), ("tag", "x #al"), ("callout", "> [!"), ("menu", "- !"), ("files", "[!")] {
        let mut w = folded_with_a_line(&format!("key089-all-{tag}"), |_| {});
        w.typed(typed);
        assert!(w.editor().assist.takes_keys(), "{tag}: the list is open and has rows");
        w.press(Key::K, CTRL);
        assert_eq!((w.waiting(), w.hidden()), (None, 1), "{tag}");
    }
    crate::link_prefix::unregister("fold-ui-all");
}

// spec: EDIT-011
#[test]
fn edit_011_home_and_end_as_real_keys_in_vim_normal_mode_of_a_short_and_a_large_note() {
    for paragraphs in [2, 1500] {
        let long = "word ".repeat(80);
        let note = format!("first\n  {long}\n{}last line", "paragraph\n\n".repeat(paragraphs));
        let mut w = W::new_with(&format!("vim-home-end-{paragraphs}"), &note, false, |app| app.cfg.vim_mode = true);
        w.cursor_in("  word");
        let line = |w: &W| w.text().chars().position(|c| c == '\n').unwrap() + 1;
        let start = line(&w);
        let end = start + 2 + long.len() - 1;
        w.press(Key::End, Modifiers::NONE);
        assert_eq!(w.cursor(), end, "{paragraphs}: the end of the line, not of the wrapped row");
        w.press(Key::Home, Modifiers::NONE);
        assert_eq!(w.cursor(), start, "{paragraphs}");
        w.hl.frame(&mut w.app, vec![Event::Text("3".into())]);
        w.press(Key::Home, Modifiers::NONE);
        w.hl.frame(&mut w.app, vec![Event::Text("l".into())]);
        w.hl.frames(&mut w.app, 3);
        assert_eq!(w.cursor(), start + 1, "{paragraphs}: Home after a count is no digit");
        w.press(Key::End, Modifiers::COMMAND);
        // vim's cursor: the box of a large note holds a slice, whose own places are not the note's
        assert_eq!(w.editor().vim.cursor, w.text().chars().count() - 1, "{paragraphs}: Ctrl+End");
        w.press(Key::Home, Modifiers::COMMAND);
        assert_eq!(w.editor().vim.cursor, 0, "{paragraphs}: Ctrl+Home");
        assert_eq!(w.editor().vim.mode, crate::vim::Mode::Normal);
        assert_eq!(w.text(), note, "{paragraphs}: nothing is typed");
    }
}
