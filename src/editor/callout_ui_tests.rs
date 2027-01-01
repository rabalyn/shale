//! Callouts in the editor (EDIT-160), driven in the whole window with real clicks and key presses.

use crate::app::{Options, ShaleApp};
use crate::callout::{palette::tokens, Kind};
use crate::markdown;
use crate::ui_test_support::Headless;
use eframe::egui::{self, text::CCursor, text::CCursorRange, Color32, Event, Key, Modifiers, PointerButton, Pos2, Rect, Vec2};
use std::collections::BTreeMap;
use std::path::Path;

const NOTE: &str = "Welcome.md";
const CTRL: Modifiers = Modifiers { alt: false, ctrl: true, shift: false, mac_cmd: false, command: true };
const SHIFT: Modifiers = Modifiers { alt: false, ctrl: false, shift: true, mac_cmd: false, command: false };

/// Lines: 0 Intro, 1 blank, 2 the head (folded), 3 and 4 its body, 5 blank, 6 After.
const FOLDED: &str = "Intro\n\n> [!warning]- Careful\n> hidden body\n> second line\n\nAfter the callout\n";

struct Fx {
    app: ShaleApp,
    hl: Headless,
    _dir: test_dir::TestDir,
    /// Holds the sync tree lock, so the autosave stamps nothing into the buffer in the middle of a test.
    _tree: Option<crate::git::TreeGuard>,
}

impl Fx {
    fn new(tag: &str, text: &str) -> Fx {
        let dir = test_dir::TestDir::new(&format!("callout-editor-{tag}"));
        std::fs::write(dir.join(NOTE), text).unwrap();
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        app.keymap = crate::keys::Keymap::from_overrides_for(&app.cfg.keybindings, false);
        app.cfg.cursor_blink = false;
        app.cfg.live_preview = true;
        app.open(Path::new(NOTE), false);
        let mut hl = Headless::new_held();
        hl.frames(&mut app, 4);
        app.notes.get_mut(Path::new(NOTE)).unwrap().text = (text.to_string()).into();
        hl.frames(&mut app, 3);
        let _tree = app.sync.tree.try_hold().expect("a new window has the tree lock free");
        let mut fx = Fx { app, hl, _dir: dir, _tree: Some(_tree) };
        // the cursor below the callout, the keyboard in the text
        fx.put_cursor(text.chars().count());
        fx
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

    fn editor_id(&self) -> egui::Id {
        self.editor().id
    }

    fn press(&mut self, key: Key, modifiers: Modifiers) {
        for pressed in [true, false] {
            self.hl.frame(&mut self.app, vec![Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }]);
        }
        self.frames(3);
    }

    fn type_text(&mut self, s: &str) {
        self.hl.frame(&mut self.app, vec![Event::Text(s.to_string())]);
        self.frames(3);
    }

    /// The text box has the keyboard with the cursor at this char.
    fn put_cursor(&mut self, at: usize) {
        self.select(at, at);
    }

    fn select(&mut self, from: usize, to: usize) {
        let id = self.editor_id();
        self.app.tabbar.tabs[self.app.tabbar.active].editor.request_focus = true;
        self.frames(3);
        let mut st = egui::text_edit::TextEditState::load(self.hl.ctx(), id).unwrap_or_default();
        st.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(from), CCursor::new(to))));
        st.store(self.hl.ctx(), id);
        self.frames(3);
    }

    fn range(&self) -> (usize, usize) {
        let r = egui::text_edit::TextEditState::load(self.hl.ctx(), self.editor_id()).and_then(|st| st.cursor.char_range()).unwrap();
        (r.primary.index.0, r.secondary.index.0)
    }

    fn cursor(&self) -> usize {
        self.range().0
    }

    fn selected(&self) -> String {
        let (p, s) = self.range();
        self.text().chars().skip(p.min(s)).take(p.max(s) - p.min(s)).collect()
    }

    /// The char where line `n` starts, and where it ends.
    fn line_start(&self, n: usize) -> usize {
        let t = self.text();
        markdown::byte_to_char(&t, markdown::line_start_byte(&t, n))
    }

    fn line_end(&self, n: usize) -> usize {
        let t = self.text();
        self.line_start(n) + t.split('\n').nth(n).unwrap().chars().count()
    }

    /// The height of each row of the laid-out note (a row per line: nothing here wraps).
    fn heights(&self) -> Vec<f32> {
        self.editor().last_layout().unwrap().0.rows.iter().map(|r| r.row.size.y).collect()
    }

    fn widget(&self, head: usize) -> super::callout_ui::Widget {
        self.editor().callouts.widgets.iter().find(|w| w.head == head).cloned().unwrap_or_else(|| panic!("no callout at line {head}: {:?}", self.editor().callouts.widgets))
    }

    fn click(&mut self, r: Rect) {
        self.hl.click(&mut self.app, r.center(), PointerButton::Primary);
        self.frames(3);
    }

    /// The format of the section of the laid-out text that holds `needle`.
    fn format_of(&self, needle: &str) -> (egui::text::TextFormat, f32) {
        let galley = self.editor().last_layout().unwrap().0;
        let at = galley.job.text.find(needle).unwrap_or_else(|| panic!("no {needle:?} in the laid-out text"));
        let s = galley.job.sections.iter().find(|s| s.byte_range.start.0 <= at && at < s.byte_range.end.0).unwrap();
        (s.format.clone(), s.leading_space)
    }

    fn painted(&self, text: &str) -> bool {
        self.hl.text.iter().any(|(t, _)| t == text)
    }
}

fn filled(fx: &Fx, fill: Color32) -> bool {
    fx.hl.rects.iter().any(|(_, c)| *c == fill)
}

// spec: EDIT-160
#[test]
fn edit_160_a_callout_has_the_bar_and_the_tint_of_its_type_and_a_bold_title_in_the_colour_of_the_type() {
    let mut fx = Fx::new("bar", "Intro\n\n> [!warning] Careful\n> the body\n\n> [!bug] Other\n> more\n\nAfter\n");
    let (warning, bug) = (tokens(&crate::theme::palette(), Kind::Warning), tokens(&crate::theme::palette(), Kind::Bug));
    for t in [warning, bug] {
        assert!(filled(&fx, t.tint) && filled(&fx, t.bar), "the tint and the bar of the type: {:?}", fx.hl.rects);
    }
    // the box reaches from the head to the last line of the body
    let area = fx.widget(2).area;
    let body = fx.editor().last_layout().unwrap().0.rows[3].rect();
    assert!(area.height() > body.height() * 1.8, "two rows: {area:?}");
    // the title is bold in the colour of the type
    let (title, _) = fx.format_of("Careful");
    assert_eq!(title.color, warning.title);
    assert!(fx.widget(5).area.min.y > area.max.y, "a box of its own");
    // no preview, no hiding: the bar and the tint stay
    fx.app.cfg.live_preview = false;
    fx.frames(3);
    assert!(filled(&fx, warning.tint) && filled(&fx, warning.bar));
}

// spec: EDIT-160
#[test]
fn edit_160_the_marker_hides_while_the_cursor_is_elsewhere_and_shows_in_the_title_line_with_the_room_for_the_icon_gone() {
    let mut fx = Fx::new("marker", "Intro\n\n> [!warning]- Careful\n> body\n\nAfter\n");
    let (marker, _) = fx.format_of("[!warning]-");
    assert_eq!(marker.color, Color32::TRANSPARENT, "hidden away from the cursor");
    let (_, room) = fx.format_of("Careful");
    assert!(room > 0.0, "the room for the icon before the title");
    // the cursor in the title line: the marker as written, so that the mark can be typed by hand
    fx.put_cursor(fx.line_end(2));
    let (marker, _) = fx.format_of("[!warning]-");
    assert_ne!(marker.color, Color32::TRANSPARENT, "shown with the cursor in the line");
    let (_, room) = fx.format_of("Careful");
    assert_eq!(room, 0.0, "no icon on a raw line");
    // the chevron stays in both states
    assert!(fx.widget(2).chevron.is_some());
    // away from it the marker hides again
    fx.put_cursor(fx.line_end(5));
    assert_eq!(fx.format_of("[!warning]-").0.color, Color32::TRANSPARENT);
}

// spec: EDIT-160
#[test]
fn edit_160_a_callout_with_no_title_shows_the_name_of_its_type_after_the_icon() {
    let fx = Fx::new("untitled", "> [!tip]+\n> text\n\nAfter\n");
    assert!(fx.painted("Tip"), "the default title of the type: {:?}", fx.hl.text);
    let de = Fx::new("untitled-de", "---\nlanguage: de\n---\n> [!tip]\n> text\n\nAfter\n");
    assert!(de.painted("Tipp"), "in the language of the note");
}

// spec: EDIT-160
#[test]
fn edit_160_only_a_callout_with_a_mark_has_a_chevron_and_one_without_never_hides_lines() {
    let fx = Fx::new("chevron", "> [!note] Plain\n> one\n> two\n\n> [!tip]+ Open\n> a\n> b\n\n> [!bug]- Shut\n> c\n> d\n\nAfter\n");
    assert!(fx.widget(0).chevron.is_none() && fx.widget(0).dots.is_none(), "no mark: no chevron");
    assert!(fx.widget(4).chevron.is_some() && fx.widget(4).dots.is_none(), "open: a chevron, all lines");
    assert!(fx.widget(8).chevron.is_some() && fx.widget(8).dots.is_some(), "closed: a chevron and the dots");
    let h = fx.heights();
    assert!(h[..9].iter().all(|h| *h > 1.0), "the lines of the first two stay: {h:?}");
    assert!(h[9] > 1.0 && h[10] < 1.0, "the closed one keeps one row and hides the rest: {h:?}");
}

// spec: EDIT-160
#[test]
fn edit_160_a_folded_body_is_one_dimmed_row_of_dots_under_the_title() {
    let fx = Fx::new("dots", FOLDED);
    let h = fx.heights();
    assert!(h[3] > 1.0 && h[4] < 1.0, "the first line of the body keeps its row, the next has no height: {h:?}");
    assert!(fx.painted("\u{2026}"), "the dots are painted");
    let (galley, pos) = fx.editor().last_layout().unwrap();
    let dots = fx.hl.text.iter().find(|(t, _)| t == "\u{2026}").unwrap().1;
    let row = galley.rows[3].rect().translate(pos.to_vec2());
    assert!(dots.y >= row.min.y - 2.0 && dots.y <= row.max.y, "on the row of the first body line: {dots:?} {row:?}");
    // the text of the body is not painted
    assert!(!fx.painted("hidden body") && !fx.painted("second line"));
}

// spec: EDIT-160
#[test]
fn edit_160_a_click_on_the_chevron_writes_the_other_mark_one_undo_step_each_and_shows_or_hides_the_body() {
    let mut fx = Fx::new("chevron-click", FOLDED);
    let chevron = fx.widget(2).chevron.unwrap();
    fx.click(chevron);
    assert_eq!(fx.text(), FOLDED.replace("[!warning]-", "[!warning]+"), "one character, nothing else");
    assert!(fx.heights()[4] > 1.0, "the body shows");
    assert!(fx.widget(2).dots.is_none());
    let chevron = fx.widget(2).chevron.unwrap();
    fx.click(chevron);
    assert_eq!(fx.text(), FOLDED, "closed again");
    assert!(fx.heights()[4] < 1.0);
    // two clicks are two steps of Ctrl+Z, never merged
    fx.press(Key::Z, CTRL);
    assert_eq!(fx.text(), FOLDED.replace("[!warning]-", "[!warning]+"), "the second flip is undone");
    fx.press(Key::Z, CTRL);
    assert_eq!(fx.text(), FOLDED, "and the first");
    // the note is changed like by typing: it is to be saved
    assert!(fx.app.notes.get(Path::new(NOTE)).unwrap().dirty);
}

// spec: EDIT-160
#[test]
fn edit_160_a_click_on_the_dots_opens_the_callout() {
    let mut fx = Fx::new("dots-click", FOLDED);
    let dots = fx.widget(2).dots.unwrap();
    fx.click(dots);
    assert!(fx.text().contains("[!warning]+ Careful"), "{:?}", fx.text());
    assert!(fx.heights()[4] > 1.0, "all the lines show");
    assert!(!fx.painted("\u{2026}") && fx.widget(2).dots.is_none());
    fx.press(Key::Z, CTRL);
    assert_eq!(fx.text(), FOLDED, "one undo step");
}

// spec: EDIT-160
#[test]
fn edit_160_the_arrow_keys_jump_over_a_folded_body_and_typing_never_goes_into_it() {
    let mut fx = Fx::new("arrows", FOLDED);
    fx.put_cursor(fx.line_end(2));
    fx.press(Key::ArrowDown, Modifiers::NONE);
    assert_eq!(fx.cursor(), fx.line_start(5), "past the body, on the line after the callout");
    fx.press(Key::ArrowUp, Modifiers::NONE);
    assert_eq!(fx.cursor(), fx.line_end(2), "going back it stops at the end of the title");
    fx.press(Key::ArrowDown, Modifiers::NONE);
    fx.type_text("X");
    assert_eq!(fx.text(), FOLDED.replacen("\n\nAfter", "\nX\nAfter", 1), "typed on the line after: the body is as it was");
    assert!(fx.text().contains("> hidden body\n> second line\n"));
}

// spec: EDIT-160
#[test]
fn edit_160_a_selection_across_a_folded_callout_takes_its_hidden_lines_and_copy_and_cut_include_them() {
    let mut fx = Fx::new("select", FOLDED);
    fx.put_cursor(fx.line_end(2));
    fx.press(Key::ArrowDown, SHIFT);
    let selected = fx.selected();
    assert!(selected.contains("> hidden body\n> second line"), "the hidden lines are selected: {selected:?}");
    assert_eq!(fx.range().1, fx.line_end(2), "from where it began");
    // copy
    let out = fx.hl.frame(&mut fx.app, vec![Event::Copy]);
    let copied: Vec<String> = out.platform_output.commands.iter().filter_map(|c| if let egui::OutputCommand::CopyText(s) = c { Some(s.clone()) } else { None }).collect();
    assert_eq!(copied, vec![selected.clone()]);
    // cut takes them out of the note
    let out = fx.hl.frame(&mut fx.app, vec![Event::Cut]);
    let cut: Vec<String> = out.platform_output.commands.iter().filter_map(|c| if let egui::OutputCommand::CopyText(s) = c { Some(s.clone()) } else { None }).collect();
    fx.frames(3);
    assert_eq!(cut, vec![selected]);
    assert!(!fx.text().contains("hidden body"));
}

// spec: EDIT-160
#[test]
fn edit_160_select_all_leaves_the_callout_folded() {
    let mut fx = Fx::new("all", FOLDED);
    fx.press(Key::A, CTRL);
    assert_eq!(fx.selected(), FOLDED);
    assert_eq!(fx.text(), FOLDED, "nothing was opened");
}

// spec: EDIT-160
#[test]
fn edit_160_find_opens_a_folded_callout_that_holds_the_match_and_writes_the_mark() {
    let mut fx = Fx::new("find", FOLDED);
    fx.press(Key::F, CTRL);
    fx.type_text("second");
    fx.press(Key::Enter, Modifiers::NONE);
    fx.frames(4);
    assert!(fx.text().contains("[!warning]+ Careful"), "the mark was written: {:?}", fx.text());
    assert!(fx.heights()[4] > 1.0, "the line of the match shows");
    assert_eq!(fx.editor().find.matches().len(), 1);
    // a match in the head or outside needs nothing
    let mut fx = Fx::new("find-head", FOLDED);
    fx.press(Key::F, CTRL);
    fx.type_text("Careful");
    fx.frames(3);
    assert_eq!(fx.text(), FOLDED, "the title is not hidden");
}

// spec: EDIT-160, EDIT-012
#[test]
fn edit_160_go_to_line_opens_a_folded_callout_that_holds_the_line() {
    let mut fx = Fx::new("goto", FOLDED);
    fx.app.cfg.vim_mode = true;
    fx.frames(3);
    fx.put_cursor(0);
    fx.press(Key::Escape, Modifiers::NONE);
    fx.type_text(":5");
    fx.press(Key::Enter, Modifiers::NONE);
    fx.frames(3);
    assert!(fx.text().contains("[!warning]+ Careful"), "{:?}", fx.text());
    assert_eq!(
        {
            let t = fx.text();
            crate::editor_preview::line_of(&t, markdown::char_to_byte(&t, fx.editor().vim.cursor))
        },
        4,
        "the cursor is on the fifth line, in the open body"
    );
    assert!(fx.heights()[4] > 1.0);
}

// spec: EDIT-160
#[test]
fn edit_160_a_jump_of_the_cursor_into_the_body_opens_it_where_the_arrow_keys_skip_it() {
    let mut fx = Fx::new("jump", FOLDED);
    let to = fx.line_start(4);
    fx.app.tabbar.tabs[fx.app.tabbar.active].editor.pending_cursor = Some(to);
    fx.frames(4);
    assert!(fx.text().contains("[!warning]+"), "{:?}", fx.text());
    assert_eq!(fx.cursor(), to);
}

// spec: EDIT-160
#[test]
fn edit_160_a_callout_inside_a_folded_one_is_hidden_with_it() {
    let fx = Fx::new("nested", "> [!note]- Outer\n> a\n> > [!tip]- Inner\n> > deep\n\nAfter\n");
    let h = fx.heights();
    assert!(h[1] > 1.0 && h[2] < 1.0 && h[3] < 1.0, "{h:?}");
    assert_eq!(fx.editor().callouts.widgets.len(), 1, "the inner one is not drawn");
}

// ---- empty callouts: a clean picture (EDIT-160, #1127) ----

/// Put `text` in the note with the cursor at char `cursor`, and run frames until the picture is settled.
fn place(fx: &mut Fx, text: &str, cursor: usize) {
    fx.app.notes.get_mut(Path::new(NOTE)).unwrap().text = text.to_string().into();
    fx.frames(3);
    fx.put_cursor(cursor);
}

/// The area in which the callouts' own shapes are: the note's text, a margin to the left for the bar and one above
/// and below for what sticks out of a row.
fn scan_area(fx: &Fx) -> Rect {
    let (galley, pos) = fx.editor().last_layout().unwrap();
    let right = fx.editor().callouts.widgets.iter().map(|w| w.area.max.x).fold(pos.x, f32::max);
    Rect::from_min_max(Pos2::new(pos.x - 60.0, pos.y - 70.0), Pos2::new(right, pos.y + galley.size().y + 70.0))
}

/// The shapes of the last frame that are in the area of the callouts, but for the text cursor (a vertical line) and
/// the backgrounds (shapes that hold the whole text).
fn shapes_in_area(fx: &Fx) -> Vec<(&'static str, Rect)> {
    let (galley, pos) = fx.editor().last_layout().unwrap();
    let text = Rect::from_min_size(pos, galley.size());
    let scan = scan_area(fx);
    // (not the text cursor, nor what the window paints above the note's text: neither is a callout's)
    let caret = fx.editor().selection(fx.hl.ctx()).map(|r| galley.pos_from_cursor(r.primary).translate(pos.to_vec2()).expand(2.0));
    let is_caret = |r: &Rect| r.width() <= 3.0 && caret.is_some_and(|c| c.contains_rect(*r));
    fx.hl.shapes.iter().filter(|(kind, r)| *kind != "line" && scan.intersects(*r) && r.max.y > pos.y && !is_caret(r) && !r.contains_rect(text)).copied().collect()
}

/// What the frame painted that no callout may paint: a shape that is neither the tint, the bar, a shape of the icon in
/// the room before the title (the head row, as wide as the room), nor the chevron.
fn unexpected(fx: &Fx) -> Vec<String> {
    let (galley, pos) = fx.editor().last_layout().unwrap();
    let widgets = fx.editor().callouts.widgets.clone();
    let near = |a: Rect, b: Rect| (a.min - b.min).abs().max_elem() < 0.6 && (a.max - b.max).abs().max_elem() < 0.6;
    let lines = markdown::lines_with_offsets(&galley.job.text);
    let mut bad = Vec::new();
    for (kind, r) in shapes_in_area(fx) {
        let ok = widgets.iter().any(|w| {
            let bar = Rect::from_min_size(w.area.min, Vec2::new(3.0, w.area.height()));
            let chevron = w.chevron.is_some_and(|c| c.expand(1.0).contains_rect(r));
            let (off, line) = lines[w.head];
            // the room of the head line: the leading space of the sections in it
            let room = galley.job.sections.iter().filter(|s| s.byte_range.start.0 >= off && s.byte_range.start.0 <= off + line.len()).map(|s| s.leading_space).fold(0.0, f32::max);
            let row = galley.rows[w.head].rect().translate(pos.to_vec2());
            let icon = Rect::from_min_max(Pos2::new(pos.x - 2.0, row.min.y - 1.0), Pos2::new(pos.x + room + 2.0, row.max.y + 1.0));
            kind == "rect" && (near(r, w.area) || near(r, bar)) || chevron || room > 0.0 && icon.contains_rect(r)
        });
        if !ok {
            bad.push(format!("{kind} {r:?}"));
        }
    }
    bad
}

/// How many shapes of each kind the callouts' area has.
fn counts(fx: &Fx) -> BTreeMap<&'static str, usize> {
    let mut out = BTreeMap::new();
    for (kind, _) in shapes_in_area(fx) {
        *out.entry(kind).or_insert(0) += 1;
    }
    out
}

/// The frame is clean: no box or dot of a task or bullet was painted, no shape but the allowed ones is there, and the
/// tint and the bar of every callout are.
fn assert_clean(fx: &mut Fx, what: &str) {
    crate::task_box::take_painted();
    fx.frames(1);
    let painted = crate::task_box::take_painted();
    assert!(painted.is_empty(), "{what}: a box or dot of a task was painted: {painted:?}");
    assert!(!fx.editor().callouts.widgets.is_empty(), "{what}: no callout was drawn");
    let bad = unexpected(fx);
    assert!(bad.is_empty(), "{what}: shapes that no callout paints: {bad:?}");
    for w in &fx.editor().callouts.widgets {
        let tint_and_bar = fx.hl.shapes.iter().filter(|(k, r)| *k == "rect" && r.min.x <= w.area.min.x + 0.6 && r.min.y >= w.area.min.y - 0.6 && r.max.y <= w.area.max.y + 0.6).count();
        assert!(tint_and_bar >= 2, "{what}: the tint and the bar of the callout at line {} are missing", w.head);
    }
}

const CUSTOM: &str = "idea";

/// The words of every type, from the code's own list (the first word of each), and the custom type of the tests.
fn words() -> Vec<String> {
    let mut words: Vec<String> = crate::callout::WORDS.iter().map(|(_, w)| w[0].to_string()).collect();
    words.push(CUSTOM.to_string());
    words
}

/// The empty forms of a callout of type `w` that the issue names, written after a first line `Intro`.
const FORMS: [&str; 18] = [
    "> [!{w}]",
    "> [!{w}] ",
    "> [!{w}]\n",
    "> [!{w}] \n",
    "> [!{w}]\n>",
    "> [!{w}]\n> ",
    "> [!{w}]\n>\n",
    "> [!{w}]\n> \n",
    "> [!{w}] Title",
    "> [!{w}]+",
    "> [!{w}]-",
    "> [!{w}]+ ",
    "> [!{w}]- ",
    "> [!{w}]+ Title",
    "> [!{w}]\n\nAfter",
    "> [!{w}] \n\nAfter",
    "> [!note] Outer\n> > [!{w}]",
    "> [!note] Outer\n> > [!{w}] \n> >",
];

/// The forms of the first round: the ones that matter for every type.
const SHORT: [usize; 6] = [0, 1, 4, 9, 11, 15];

fn custom_table() -> Vec<crate::callout::custom::CustomType> {
    vec![crate::callout::custom::CustomType { name: CUSTOM.into(), colour: "#e0a030".into(), icon: "info".into(), aliases: vec![] }]
}

/// Restores the dark palette and no custom types when a test ends.
struct Restore;

impl Drop for Restore {
    fn drop(&mut self) {
        crate::theme::set_palette(crate::theme::Palette::shale());
        crate::callout::custom::set(&[]);
    }
}

/// The cursor positions to try in `text` (chars): the first line, the end of the head line, the end of the line after it
/// (the empty body line) and the end of the note.
fn cursors(text: &str) -> Vec<usize> {
    let lines: Vec<&str> = text.split('\n').collect();
    let head = lines.iter().rposition(|l| l.contains("[!")).unwrap();
    let end_of = |n: usize| lines[..=n].iter().map(|l| l.chars().count() + 1).sum::<usize>() - 1;
    let mut out = vec![0, end_of(head), end_of((head + 1).min(lines.len() - 1)), text.chars().count()];
    out.sort_unstable();
    out.dedup();
    out
}

// spec: EDIT-160
#[test]
fn edit_160_an_empty_callout_of_every_type_paints_only_its_tint_bar_icon_title_and_chevron() {
    let _restore = Restore;
    let mut fx = Fx::new("empty-all", "x");
    fx.app.vdata.settings.callout_types = custom_table();
    for word in words() {
        for &f in &SHORT {
            let text = format!("Intro\n\n{}", FORMS[f].replace("{w}", &word));
            // the cursor away from the callout: its head is drawn rendered, with the room for the icon
            place(&mut fx, &text, 0);
            assert_clean(&mut fx, &format!("{text:?}, cursor at 0"));
        }
    }
}

// spec: EDIT-160
#[test]
fn edit_160_an_empty_callout_in_every_form_cursor_position_and_theme_paints_a_clean_picture() {
    let _restore = Restore;
    let latte = crate::themes::Themes::load(None).get("Catppuccin Latte").expect("a built-in light theme").palette;
    let mut fx = Fx::new("empty-forms", "x");
    fx.app.vdata.settings.callout_types = custom_table();
    for palette in [crate::theme::Palette::shale(), latte] {
        crate::theme::switch_palette(fx.hl.ctx(), palette);
        fx.frames(2);
        // the type of the report's ring (abstract), info, the plain one and the custom one
        for (w, word) in ["abstract", "info", "note", CUSTOM].into_iter().enumerate() {
            for (f, form) in FORMS.into_iter().enumerate() {
                let text = format!("Intro\n\n{}", form.replace("{w}", word));
                // one cursor place per case, rotated by the type and the form: every place of a form is met
                // across the types (a case is a full frame or more, so not all combinations)
                let places = cursors(&text);
                let at = places[(w + f) % places.len()];
                place(&mut fx, &text, at);
                assert_clean(&mut fx, &format!("{text:?}, cursor at {at}, dark: {}", palette.dark));
            }
        }
    }
}

// spec: EDIT-160
#[test]
fn edit_160_a_note_of_empty_heads_one_after_the_other_paints_no_circle_above_them() {
    // the note of the report: heads with no title and no body, a blank line between them, after the properties
    let _restore = Restore;
    let mut fx = Fx::new("empty-report", "x");
    for trailing in ["", " "] {
        let heads = ["note", "abstract", "abstract", "abstract", "info", "info"].map(|w| format!("> [!{w}]{trailing}")).join("\n\n");
        let text = format!("---\ncreated: 2026-12-08T10:30:38+01:00\nmodified: 2026-12-08T10:30:53+01:00\n---\n{heads}\n\n");
        place(&mut fx, &text, text.chars().count());
        assert_clean(&mut fx, &format!("the report's note, heads end in {trailing:?}"));
        assert_eq!(fx.editor().callouts.widgets.len(), 6);
    }
}

// spec: EDIT-160
#[test]
fn edit_160_one_character_typed_as_the_title_changes_nothing_of_the_picture_but_the_title() {
    let _restore = Restore;
    let mut fx = Fx::new("empty-typed", "x");
    fx.app.vdata.settings.callout_types = custom_table();
    for word in words() {
        for form in ["> [!{w}]", "> [!{w}] ", "> [!{w}]+ "] {
            let text = format!("Intro\n\n{}", form.replace("{w}", &word));
            place(&mut fx, &text, 0);
            assert_clean(&mut fx, &format!("{text:?}"));
            let empty = counts(&fx);
            // a character in the title, and the cursor away again
            let head_end = fx.line_end(2);
            fx.put_cursor(head_end);
            fx.type_text("x");
            fx.put_cursor(0);
            assert_clean(&mut fx, &format!("{text:?} with a title"));
            assert_eq!(counts(&fx), empty, "{text:?}: the shapes of the empty callout and of the one with a title are the same");
        }
    }
}

// spec: EDIT-500
#[test]
fn edit_500_two_enters_leave_a_callout_one_undo_step_each() {
    // the break: take `quote_enter::enter` out of the closure in `smart_edit_keys`
    let note = "> [!note] T\n> hello\n\nAfter\n";
    let mut fx = Fx::new("quote-enter", note);
    fx.put_cursor(fx.line_end(1));
    fx.press(Key::Enter, Modifiers::NONE);
    let one = "> [!note] T\n> hello\n> \n\nAfter\n";
    assert_eq!(fx.text(), one);
    fx.press(Key::Enter, Modifiers::NONE);
    assert_eq!(fx.text(), "> [!note] T\n> hello\n\n\nAfter\n");
    fx.press(Key::Z, CTRL);
    assert_eq!(fx.text(), one);
    fx.press(Key::Z, CTRL);
    assert_eq!(fx.text(), note);
}

// spec: EDIT-500, EDIT-501
#[test]
fn edit_500_vim_o_and_capital_o_keep_the_quote_marks() {
    // the break: take `quote_enter::enter` out of `'o'` or `quote_enter::above` out of `'O'` in vim.rs
    let mut fx = Fx::new("quote-vim", "> [!note] T\n> - one\n\nAfter\n");
    fx.app.cfg.vim_mode = true;
    fx.frames(3);
    fx.put_cursor(fx.line_start(1));
    fx.press(Key::Escape, Modifiers::NONE);
    fx.type_text("o");
    assert_eq!(fx.text(), "> [!note] T\n> - one\n> - \n\nAfter\n");
    fx.press(Key::Escape, Modifiers::NONE);
    fx.type_text("O");
    assert_eq!(fx.text(), "> [!note] T\n> - one\n> \n> - \n\nAfter\n");
}

// spec: EDIT-500
#[test]
fn edit_500_enter_behind_the_marks_of_a_head_line_keeps_the_callout() {
    // the break: take the `starts_callout` branch out of `quote_enter::enter`
    let note = "> [!note] T\n> hello\n";
    let mut fx = Fx::new("quote-head", note);
    fx.put_cursor(2);
    fx.press(Key::Enter, Modifiers::NONE);
    assert_eq!(fx.text(), "\n> [!note] T\n> hello\n");
    fx.type_text("x");
    assert_eq!(fx.text(), "\n> x[!note] T\n> hello\n", "the cursor stayed behind the marks of the head line");
}
