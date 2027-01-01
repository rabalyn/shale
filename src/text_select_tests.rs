//! Headless tests of selecting and copying (TXT-001 to TXT-007), through real pointer and key events.

use crate::reader::{self, ReaderAction};
use crate::vault::Vault;
use eframe::egui::{self, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2};
use std::path::Path;

/// A window of 700 x 500 points that draws with `draw`, and what came out of it.
pub(crate) struct Screen<'a> {
    pub ctx: egui::Context,
    time: f64,
    draw: Box<dyn FnMut(&mut egui::Ui) + 'a>,
    /// the texts of the last frame and where they are
    pub painted: Vec<(String, Rect)>,
    /// what was put on the clipboard last
    pub copied: Option<String>,
}

impl<'a> Screen<'a> {
    pub(crate) fn new(draw: impl FnMut(&mut egui::Ui) + 'a) -> Self {
        let mut s = Self { ctx: egui::Context::default(), time: 0.0, draw: Box::new(draw), painted: Vec::new(), copied: None };
        s.settle();
        s
    }

    pub(crate) fn frame(&mut self, events: Vec<Event>) {
        self.time += 0.05;
        let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(700.0, 500.0))), time: Some(self.time), events, ..Default::default() };
        let draw = &mut self.draw;
        let mut out = self.ctx.run_ui(raw, |ui| draw(ui));
        out.textures_delta.clear();
        for c in &out.platform_output.commands {
            if let egui::OutputCommand::CopyText(t) = c {
                self.copied = Some(t.clone());
            }
        }
        self.painted = crate::reader::tests::shapes_text(&out.shapes);
    }

    pub(crate) fn settle(&mut self) {
        for _ in 0..3 {
            self.frame(Vec::new());
        }
    }

    /// Where `shown` is drawn: the rect of the text that is `shown`, else of the first that holds it.
    pub(crate) fn rect(&self, shown: &str) -> Rect {
        let exact = self.painted.iter().find(|(t, _)| t.trim_end() == shown);
        exact.or_else(|| self.painted.iter().find(|(t, _)| t.contains(shown))).unwrap_or_else(|| panic!("`{shown}` is not painted: {:?}", self.painted)).1
    }

    fn button(at: Pos2, button: PointerButton, pressed: bool) -> Event {
        Event::PointerButton { pos: at, button, pressed, modifiers: Modifiers::NONE }
    }

    pub(crate) fn click_with(&mut self, at: Pos2, button: PointerButton) {
        self.frame(vec![Event::PointerMoved(at)]);
        self.frame(vec![Self::button(at, button, true)]);
        self.frame(vec![Self::button(at, button, false)]);
        self.settle();
    }

    pub(crate) fn click(&mut self, at: Pos2) {
        // (not a double click with the press before)
        self.time += 1.0;
        self.click_with(at, PointerButton::Primary);
    }

    pub(crate) fn right_click(&mut self, at: Pos2) {
        self.click_with(at, PointerButton::Secondary);
    }

    pub(crate) fn drag(&mut self, from: Pos2, to: Pos2) {
        self.time += 1.0;
        self.frame(vec![Event::PointerMoved(from)]);
        self.frame(vec![Self::button(from, PointerButton::Primary, true)]);
        self.frame(vec![Event::PointerMoved(from.lerp(to, 0.5))]);
        self.frame(vec![Event::PointerMoved(to)]);
        self.frame(vec![Self::button(to, PointerButton::Primary, false)]);
        self.settle();
    }

    /// Ctrl+C; what it put on the clipboard.
    pub(crate) fn copy(&mut self) -> Option<String> {
        self.copied = None;
        self.frame(vec![Event::Copy]);
        self.frame(Vec::new());
        self.copied.clone()
    }

    /// Choose the entry `name` of the menu that is open.
    pub(crate) fn choose(&mut self, name: &str) {
        let at = self.rect(name).center();
        self.click(at);
    }
}

/// From the left end of `a` to the right end of `b`.
pub(crate) fn across(s: &Screen, a: &str, b: &str) -> (Pos2, Pos2) {
    let (a, b) = (s.rect(a), s.rect(b));
    (a.left_center() + Vec2::new(0.5, 0.0), b.right_center() + Vec2::new(4.0, 0.0))
}

fn note_vault() -> (test_dir::TestDir, Vault) {
    let d = test_dir::TestDir::new("text-select");
    std::fs::write(d.join("Other.md"), "other").unwrap();
    let v = Vault::open(&d).unwrap();
    (d, v)
}

/// The reading view of `text` in a scroll area; `acts` gets what it asks for.
fn reading<'a>(v: &'a Vault, text: &'a str, acts: &'a std::cell::RefCell<Vec<String>>) -> Screen<'a> {
    let (mut scenes, media) = (reader::SceneCache::default(), crate::media::MediaPlayer::default());
    Screen::new(move |ui| {
        egui::ScrollArea::vertical().show(ui, |ui| {
            let action = reader::show(ui, text, v, Path::new("Note.md"), &mut reader::Caches { scenes: &mut scenes, media: &media }, (15.0, true), &reader::Extras::default());
            if let Some(ReaderAction::OpenLink { target, .. }) = action {
                acts.borrow_mut().push(target);
            }
        });
    })
}

// spec: TXT-001, TXT-002, TXT-007
#[test]
fn txt_007_a_drag_in_the_reading_view_selects_across_blocks_and_ctrl_c_copies_it() {
    let (_d, v) = note_vault();
    let acts = Default::default();
    let mut s = reading(&v, "# A heading\n\nfirst paragraph\n\n- one item\n\n```\nlet x = 1;\n```\n", &acts);
    let (from, to) = across(&s, "A heading", "let x = 1;");
    s.drag(from, to);
    let copied = s.copy().expect("something is copied");
    for part in ["A heading", "first paragraph", "one item", "let x = 1;"] {
        assert!(copied.contains(part), "{part}: {copied:?}");
    }
    assert!(copied.contains("A heading\n"), "blocks are on lines of their own: {copied:?}");
}

// spec: TXT-001
#[test]
fn txt_001_a_click_opens_a_link_as_before_and_a_drag_over_it_only_selects() {
    let (_d, v) = note_vault();
    let acts = std::cell::RefCell::new(Vec::new());
    let mut s = reading(&v, "see [[Other]] for more", &acts);
    let line = s.rect("see Other for more");
    let (from, to) = across(&s, "see Other for more", "see Other for more");
    s.drag(from, to);
    assert!(acts.borrow().is_empty(), "a drag opens nothing");
    assert_eq!(s.copy().as_deref(), Some("see Other for more"), "the words of the link, no mark-up");
    s.click(line.center() - Vec2::new(line.width() * 0.5 - line.width() * 0.3, 0.0));
    assert_eq!(*acts.borrow(), ["Other"], "a click opens the link");
    assert_eq!(s.copy(), None, "a click leaves nothing to copy");
}

// spec: TXT-001
#[test]
fn txt_001_a_double_click_selects_a_word() {
    let (_d, v) = note_vault();
    let acts = Default::default();
    let mut s = reading(&v, "alpha beta gamma", &acts);
    let at = s.rect("alpha beta gamma").left_center() + Vec2::new(5.0, 0.0);
    s.time += 1.0;
    s.frame(vec![Event::PointerMoved(at)]);
    for pressed in [true, false, true, false] {
        s.frame(vec![Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }]);
    }
    s.settle();
    assert_eq!(s.copy().as_deref(), Some("alpha"));
}

// spec: TXT-003
#[test]
fn txt_003_the_menu_copies_the_selection_that_a_right_click_keeps() {
    let (_d, v) = note_vault();
    let acts = Default::default();
    let mut s = reading(&v, "alpha beta\n\ngamma delta", &acts);
    let (from, to) = across(&s, "alpha beta", "alpha beta");
    s.drag(from, to);
    // the right click is on the other paragraph, beside the selection
    let other = s.rect("gamma delta").center();
    s.right_click(other);
    s.copied = None;
    s.choose("Copy");
    assert_eq!(s.copied.as_deref(), Some("alpha beta"));
    assert!(!s.painted.iter().any(|(t, _)| t == "Select all"), "the menu is closed");
}

// spec: TXT-003
#[test]
fn txt_003_copy_is_off_without_a_selection() {
    let (_d, v) = note_vault();
    let acts = Default::default();
    let mut s = reading(&v, "alpha beta", &acts);
    let at = s.rect("alpha beta").center();
    s.right_click(at);
    s.copied = None;
    s.choose("Copy");
    assert_eq!(s.copied, None);
}

// spec: TXT-004, TXT-005
#[test]
fn txt_005_select_all_copies_the_whole_note_also_what_was_never_drawn() {
    let (_d, v) = note_vault();
    let text: String = (0..3000).map(|i| format!("line number {i}\n\n")).collect();
    let acts = Default::default();
    let mut s = reading(&v, &text, &acts);
    let at = s.rect("line number 1").center();
    s.right_click(at);
    s.choose("Select all");
    let copied = s.copy().expect("copied");
    assert!(copied.starts_with("line number 0"), "{:?}", &copied[..80]);
    assert!(copied.ends_with("line number 2999"), "{:?}", &copied[copied.len() - 80..]);
    assert_eq!(copied.lines().filter(|l| !l.is_empty()).count(), 3000);
    // and by the menu
    s.right_click(at);
    s.copied = None;
    s.choose("Copy");
    assert_eq!(s.copied.as_deref(), Some(copied.as_str()));
    // a click elsewhere ends it
    s.click(Pos2::new(650.0, 450.0));
    assert_eq!(s.copy(), None);
}

// spec: TXT-004
#[test]
fn txt_004_the_cells_of_a_table_row_are_apart_by_a_tab() {
    let (_d, v) = note_vault();
    let acts = Default::default();
    let mut s = reading(&v, "| Name | Age |\n|---|---|\n| Ada | 36 |\n", &acts);
    let (from, to) = across(&s, "Name", "36");
    s.drag(from, to);
    assert_eq!(s.copy().as_deref().map(|t| t.replace("\n\n", "\n")).as_deref(), Some("Name\tAge\nAda\t36"));
}

// spec: TXT-002
#[test]
fn txt_002_a_text_field_that_has_the_keyboard_keeps_ctrl_c() {
    let (_d, v) = note_vault();
    let (mut scenes, media) = (reader::SceneCache::default(), crate::media::MediaPlayer::default());
    let mut field = String::from("typed");
    let mut s = Screen::new(move |ui| {
        let edit = ui.text_edit_singleline(&mut field);
        if ui.input(|i| i.key_pressed(egui::Key::F1)) {
            edit.request_focus();
        }
        reader::show(ui, "note words", &v, Path::new("Note.md"), &mut reader::Caches { scenes: &mut scenes, media: &media }, (15.0, true), &reader::Extras::default());
    });
    let (from, to) = across(&s, "note words", "note words");
    s.drag(from, to);
    assert_eq!(s.copy().as_deref(), Some("note words"));
    s.frame(vec![Event::Key { key: egui::Key::F1, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
    s.settle();
    assert_ne!(s.copy().as_deref(), Some("note words"), "the old selection is not copied over the field's");
}

// spec: TXT-010
#[test]
fn txt_010_a_view_copies_the_row_under_the_pointer_and_select_all_takes_its_rows_as_lines() {
    let opened = std::cell::Cell::new(0);
    let mut s = Screen::new(|ui| {
        super::view(ui, egui::Id::unique("a-list"), |ui| {
            for (name, when) in [("first row", "today"), ("second row", "monday")] {
                ui.horizontal(|ui| {
                    if ui.button(name).clicked() {
                        opened.set(opened.get() + 1);
                    }
                    ui.label(when);
                });
            }
            ui.allocate_space(ui.available_size());
        });
    });
    let row = s.rect("second row").center();
    s.click(row);
    assert_eq!(opened.get(), 1, "a click opens the row as before");
    s.right_click(row);
    s.choose("Copy line");
    assert_eq!(s.copied.as_deref(), Some("second row\tmonday"));
    s.right_click(row);
    s.choose("Select all");
    assert_eq!(s.copy().as_deref(), Some("first row\ttoday\nsecond row\tmonday"));
}

// spec: TXT-010
#[test]
fn txt_010_a_row_with_a_menu_of_its_own_keeps_it_and_has_the_copy_entries_below() {
    let mut s = Screen::new(|ui| {
        super::view(ui, egui::Id::unique("a-list-with-menus"), |ui| {
            ui.button("a row").context_menu(|ui| {
                let _ = ui.button("Rename");
                if super::more_entries(ui) {
                    ui.close();
                }
            });
            ui.allocate_space(ui.available_size());
        });
    });
    let row = s.rect("a row").center();
    s.right_click(row);
    assert!(s.painted.iter().any(|(t, _)| t == "Rename"), "the row's menu stays: {:?}", s.painted);
    s.choose("Copy line");
    assert_eq!(s.copied.as_deref(), Some("a row"));
}

/// The texts painted inside `within` that Select all did not copy, but for those in `drawn` (buttons, badges and other
/// things that are no text of the content, TXT-005): a label that a later change forgets to gather shows up here.
pub(crate) fn not_copied(painted: &[(String, Rect)], within: Rect, copied: &str, drawn: &[&str]) -> Vec<String> {
    let flat = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let copied = flat(copied);
    painted.iter().filter(|(t, r)| within.contains(r.center()) && !t.trim().is_empty()).map(|(t, _)| flat(t)).filter(|t| !copied.contains(t.as_str()) && !drawn.contains(&t.as_str())).collect()
}

// spec: TXT-005, TXT-007
#[test]
fn txt_005_every_text_the_reading_view_paints_is_in_what_select_all_copies() {
    let (_d, v) = note_vault();
    let text = "---\ntags: [alpha, beta]\nowner: Ada\nstatus: open\n---\n\n# A heading\n\nplain words\n\n- one item\n- [ ] a task\n\n> quoted words\n\n> [!note] A title\n> inside the callout\n\n```\nlet x = 1;\n```\n\n| Name | Age |\n|---|---|\n| Ada | 36 |\n\n![[No such note]]\n\n![[Other]]\n\n```mermaid\nnot a diagram at all\n```\n\nthe last words\n";
    let acts = Default::default();
    let mut s = reading(&v, text, &acts);
    let at = s.rect("A heading").center();
    s.right_click(at);
    s.choose("Select all");
    let copied = s.copy().expect("copied");
    let missing = not_copied(&s.painted, Rect::EVERYTHING, &copied, &["▸", "▾", "Edit", "Copy", "code"]);
    assert!(missing.is_empty(), "painted but not copied: {missing:?}\n{copied:?}");
}

// spec: TXT-005
#[test]
fn txt_005_a_selection_dragged_over_a_very_long_note_keeps_what_was_scrolled_past() {
    let (_d, v) = note_vault();
    let text: String = (0..2500).map(|i| format!("line number {i}\n\n")).collect();
    let acts = Default::default();
    let mut s = reading(&v, &text, &acts);
    // how many lines a frame lays out: only those near the view, all of them while a selection is made (EDIT-102)
    let laid_out = |s: &Screen| s.painted.iter().filter(|(t, _)| t.starts_with("line number")).count();
    let before = laid_out(&s);
    assert!(before < 200, "{before} lines of 2500 are laid out without a selection");
    let from = s.rect("line number 1").left_center() + Vec2::new(0.5, 0.0);
    s.time += 1.0;
    s.frame(vec![Event::PointerMoved(from)]);
    s.frame(vec![Screen::button(from, PointerButton::Primary, true)]);
    s.frame(vec![Event::PointerMoved(from + Vec2::new(30.0, 40.0))]);
    // the wheel scrolls far while the button is held
    let at = Pos2::new(from.x + 30.0, 250.0);
    s.frame(vec![Event::PointerMoved(at)]);
    s.frame(vec![Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: Vec2::new(0.0, -20_000.0), phase: egui::TouchPhase::Move, modifiers: Modifiers::NONE, source: egui::MouseWheelSource::Wheel }]);
    for _ in 0..60 {
        s.frame(Vec::new());
    }
    let end = s.painted.iter().filter(|(t, r)| t.starts_with("line number") && r.center().y > 200.0 && r.center().y < 450.0).map(|(t, r)| (t.clone(), *r)).next().expect("a line in view");
    let number: usize = end.0.trim_start_matches("line number ").trim().parse().expect("its number");
    assert!(number > 200, "scrolled far: {number}");
    let to = end.1.right_center() + Vec2::new(4.0, 0.0);
    s.frame(vec![Event::PointerMoved(to)]);
    s.frame(vec![Screen::button(to, PointerButton::Primary, false)]);
    s.settle();
    assert_eq!(laid_out(&s), 2500, "the selection stands: nothing is left out");
    let copied = s.copy().expect("copied");
    let lines: Vec<&str> = copied.lines().filter(|l| !l.is_empty()).collect();
    for i in 2..number {
        assert!(lines.contains(&format!("line number {i}").as_str()), "line {i} is missing of {number}");
    }
}

/// The widgets the Tab key stops at, one round of them, pressed through `frame`.
pub(crate) fn tab_stops(ctx: &egui::Context, mut frame: impl FnMut(Vec<Event>)) -> Vec<egui::Response> {
    let mut stops: Vec<egui::Response> = Vec::new();
    for _ in 0..500 {
        for pressed in [true, false] {
            frame(vec![Event::Key { key: egui::Key::Tab, physical_key: Some(egui::Key::Tab), pressed, repeat: false, modifiers: Modifiers::NONE }]);
        }
        frame(Vec::new());
        let Some(id) = ctx.memory(|m| m.focused()) else { continue };
        if stops.iter().any(|r| r.id == id) {
            return stops;
        }
        stops.push(ctx.read_response(id).expect("the focused widget was drawn"));
    }
    panic!("the Tab key never comes round: {} stops", stops.len());
}

// spec: TXT-012
#[test]
fn txt_012_the_tab_key_stops_in_the_reading_view_only_at_what_can_be_clicked() {
    let (_d, v) = note_vault();
    let acts = Default::default();
    let text = "> [!note]- Title\n> body\n\n> [!note] Plain\n> body\n\n- [ ] task\n\n1. numbered\n\n```\ncode\n```\n\n| a | b |\n|---|---|\n| c | d |\n\nsee [[Other]]\n";
    let mut s = reading(&v, text, &acts);
    let ctx = s.ctx.clone();
    let stops = tab_stops(&ctx, |events| s.frame(events));
    let dragged_only: Vec<_> = stops.iter().filter(|r| !r.sense.senses_click()).map(|r| r.rect).collect();
    assert!(dragged_only.is_empty(), "text that can only be selected takes the focus: {dragged_only:?}");
    // (a marker of a list is an egui label, which senses a click: its place has to be asked for)
    let marker = s.rect("1.").center();
    assert!(!stops.iter().any(|r| r.rect.contains(marker)), "the Tab key stops at the number of a list");
    let title = s.rect("Title");
    assert!(stops.first().is_some_and(|r| r.rect.contains(title.center())), "the title of the callout is the first stop: {:?}", stops.first().map(|r| r.rect));
    let task = s.rect("task");
    assert!(stops.iter().any(|r| r.rect.right() <= task.left() && r.rect.y_range().contains(task.center().y)), "the checkbox is a stop");
    let link = s.rect("see Other");
    assert!(stops.iter().any(|r| r.rect.contains(link.center())), "the line with the link is a stop");
}

fn key(s: &mut Screen, key: egui::Key, modifiers: Modifiers) {
    s.frame(vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }]);
    s.frame(vec![Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers }]);
    s.frame(Vec::new());
}

fn start(s: &mut Screen) {
    super::text_cursor(&s.ctx, None, vec![(egui::Key::F9, Modifiers::NONE)]);
    s.settle();
}

// spec: TXT-013
#[test]
fn txt_013_the_text_cursor_copies_what_the_pointer_copies_of_the_same_range() {
    let (_d, v) = note_vault();
    let acts = Default::default();
    let text = "# A heading\n\nfirst paragraph, with words\n\n- one item\n\nthe end";
    let mut s = reading(&v, text, &acts);
    let (from, to) = across(&s, "A heading", "the end");
    s.drag(from, to);
    let dragged = s.copy().expect("something is copied");
    s.click(Pos2::new(690.0, 490.0));
    start(&mut s);
    assert_eq!(s.copy(), None, "a caret alone selects nothing");
    for _ in 0..8 {
        key(&mut s, egui::Key::ArrowDown, Modifiers::SHIFT);
    }
    key(&mut s, egui::Key::End, Modifiers::SHIFT);
    assert_eq!(s.copy(), Some(dragged));
    // by word, within the first block
    for _ in 0..8 {
        key(&mut s, egui::Key::ArrowUp, Modifiers::NONE);
    }
    key(&mut s, egui::Key::Home, Modifiers::NONE);
    key(&mut s, egui::Key::ArrowRight, Modifiers { ctrl: true, command: true, shift: true, ..Default::default() });
    assert_eq!(s.copy().as_deref().map(str::trim_end), Some("A"));
}

// spec: TXT-013
#[test]
fn txt_013_tab_reaches_a_link_enter_follows_it_and_the_keys_are_left_alone_outside_the_mode() {
    let (_d, v) = note_vault();
    let acts = std::cell::RefCell::new(Vec::new());
    let mut s = reading(&v, "first words\n\nsee [[Other]] for more", &acts);
    let down = |s: &mut Screen| {
        s.frame(vec![Event::Key { key: egui::Key::ArrowDown, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
        let seen = s.ctx.input(|i| i.key_pressed(egui::Key::ArrowDown));
        s.frame(Vec::new());
        seen
    };
    assert!(down(&mut s), "without the mode the key is the view's");
    start(&mut s);
    assert!(!down(&mut s), "the mode takes it");
    key(&mut s, egui::Key::Escape, Modifiers::NONE);
    assert!(down(&mut s), "Esc ends the mode");
    start(&mut s);
    key(&mut s, egui::Key::Tab, Modifiers::NONE);
    key(&mut s, egui::Key::Enter, Modifiers::NONE);
    s.settle();
    assert_eq!(*acts.borrow(), ["Other"]);
    assert!(down(&mut s), "following a link ends the mode");
}

// spec: TXT-013
#[test]
fn txt_013_the_mode_ends_when_the_text_changes() {
    let text = std::cell::RefCell::new("some words".to_string());
    let mut s = Screen::new(|ui| {
        super::region(ui, egui::Id::unique("changing"), |ui| {
            super::label(ui, egui::Label::new(text.borrow().clone()));
        });
    });
    start(&mut s);
    key(&mut s, egui::Key::End, Modifiers::SHIFT);
    assert_eq!(s.copy().as_deref(), Some("some words"));
    *text.borrow_mut() = "other words".to_string();
    s.settle();
    assert_eq!(s.copy(), None);
    s.frame(vec![Event::Key { key: egui::Key::ArrowDown, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
    assert!(s.ctx.input(|i| i.key_pressed(egui::Key::ArrowDown)));
}

// spec: TXT-013
#[test]
fn txt_013_a_dialog_that_opens_takes_enter_and_no_link_is_followed() {
    let (_d, v) = note_vault();
    let acts = std::cell::RefCell::new(Vec::new());
    let (open, deleted) = (std::cell::Cell::new(false), std::cell::Cell::new(false));
    let (mut scenes, media) = (reader::SceneCache::default(), crate::media::MediaPlayer::default());
    let mut s = Screen::new(|ui| {
        let action = reader::show(ui, "see [[Other]]", &v, Path::new("Note.md"), &mut reader::Caches { scenes: &mut scenes, media: &media }, (15.0, true), &reader::Extras::default());
        if let Some(ReaderAction::OpenLink { target, .. }) = action {
            acts.borrow_mut().push(target);
        }
        if open.get() {
            egui::Modal::new(egui::Id::unique("delete-ask")).show(ui.ctx(), |ui| {
                let button = ui.button("Delete");
                if ui.memory(|m| m.focused()).is_none() {
                    button.request_focus();
                }
                if button.clicked() {
                    deleted.set(true);
                }
            });
        }
    });
    start(&mut s);
    key(&mut s, egui::Key::Tab, Modifiers::NONE);
    open.set(true);
    s.settle();
    key(&mut s, egui::Key::Enter, Modifiers::NONE);
    s.settle();
    assert!(deleted.get(), "Enter is the dialog's");
    assert!(acts.borrow().is_empty(), "{:?}", acts.borrow());
}

// spec: TXT-013
#[test]
fn txt_013_enter_on_a_link_that_is_scrolled_out_of_sight_clicks_nothing() {
    let (_d, v) = note_vault();
    let acts = std::cell::RefCell::new(Vec::new());
    let above = std::cell::Cell::new(0);
    let text = format!("see [[Other]]\n\n{}", "more words\n\n".repeat(60));
    let (mut scenes, media) = (reader::SceneCache::default(), crate::media::MediaPlayer::default());
    let mut s = Screen::new(|ui| {
        // what is above the text, and where a link that was scrolled up would be
        if ui.add_sized([700.0, 100.0], egui::Button::new("toolbar")).clicked() {
            above.set(above.get() + 1);
        }
        // (as wide as the window: shrunk to its short lines, the wheel below would miss it)
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let action = reader::show(ui, &text, &v, Path::new("Note.md"), &mut reader::Caches { scenes: &mut scenes, media: &media }, (15.0, true), &reader::Extras::default());
            if let Some(ReaderAction::OpenLink { target, .. }) = action {
                acts.borrow_mut().push(target);
            }
        });
    });
    start(&mut s);
    key(&mut s, egui::Key::Tab, Modifiers::NONE);
    s.settle();
    let link = s.rect("see Other").center().y;
    s.frame(vec![Event::PointerMoved(Pos2::new(300.0, 300.0))]);
    s.frame(vec![Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: Vec2::new(0.0, 50.0 - link), phase: egui::TouchPhase::Move, modifiers: Modifiers::NONE, source: egui::MouseWheelSource::Wheel }]);
    for _ in 0..60 {
        s.frame(Vec::new());
    }
    assert!(s.painted.iter().all(|(t, r)| !t.contains("Other") || r.center().y < 100.0), "the link is scrolled out of sight: {:?}", s.painted);
    s.frame(vec![Event::PointerGone]);
    key(&mut s, egui::Key::Enter, Modifiers::NONE);
    assert_eq!(above.get(), 0, "nothing above the text is clicked");
    assert!(acts.borrow().is_empty(), "{:?}", acts.borrow());
    // the caret was scrolled to: the next Enter follows the link
    for _ in 0..60 {
        s.frame(Vec::new());
    }
    key(&mut s, egui::Key::Enter, Modifiers::NONE);
    s.settle();
    assert_eq!(above.get(), 0);
    assert_eq!(*acts.borrow(), ["Other"]);
}

// spec: TXT-013
#[test]
fn txt_013_the_menu_that_the_cursor_opens_has_the_keyboard() {
    let (_d, v) = note_vault();
    let acts = Default::default();
    let mut s = reading(&v, "see [[Other]] for more", &acts);
    start(&mut s);
    key(&mut s, egui::Key::Tab, Modifiers::NONE);
    key(&mut s, egui::Key::F9, Modifiers::NONE);
    s.settle();
    let focused = s.ctx.memory(|m| m.focused()).and_then(|id| s.ctx.read_response(id)).expect("an entry has the keyboard");
    // (Copy is greyed out: nothing is selected)
    assert!(focused.rect.contains(s.rect("Select all").center()), "{:?}", focused.rect);
    key(&mut s, egui::Key::Enter, Modifiers::NONE);
    s.settle();
    assert_eq!(s.copy().as_deref(), Some("see Other for more"), "Enter chose the entry");
}

/// The reading view of two lines, with a notice while `notice` is set and `over` drawn above it while `cover` is set.
fn under_notice<'a>(v: &'a Vault, notice: &'a std::cell::Cell<bool>, cover: &'a std::cell::Cell<bool>, over: fn(&egui::Context)) -> Screen<'a> {
    let (mut scenes, media) = (reader::SceneCache::default(), crate::media::MediaPlayer::default());
    Screen::new(move |ui| {
        egui::ScrollArea::vertical().show(ui, |ui| {
            reader::show(ui, "first line\n\nsecond line", v, Path::new("Note.md"), &mut reader::Caches { scenes: &mut scenes, media: &media }, (15.0, true), &reader::Extras::default());
        });
        let ctx = ui.ctx().clone();
        if notice.get() {
            crate::notice_stack::notice(&ctx, "test", crate::notice_stack::Look::Plain, |ui| {
                ui.label("a notice");
            });
        }
        if cover.get() {
            over(&ctx);
        }
    })
}

/// The first line, selected with the text cursor from where it is at its start.
fn first_line(s: &mut Screen) -> Option<String> {
    key(s, egui::Key::Home, Modifiers::NONE);
    key(s, egui::Key::End, Modifiers::SHIFT);
    s.copy()
}

// spec: CFG-105, TXT-013
#[test]
fn cfg_105_a_notice_that_comes_and_goes_leaves_the_text_cursor() {
    let (_d, v) = note_vault();
    let (notice, cover) = (std::cell::Cell::new(false), std::cell::Cell::new(false));
    let mut s = under_notice(&v, &notice, &cover, |_| {});
    start(&mut s);
    assert_eq!(first_line(&mut s).as_deref(), Some("first line"));
    // the break: take `!crate::notice_stack::is_notice(ctx, *l)` out of `layers` in caret.rs
    notice.set(true);
    s.settle();
    assert_eq!(first_line(&mut s).as_deref(), Some("first line"), "the notice appeared");
    notice.set(false);
    s.settle();
    assert_eq!(first_line(&mut s).as_deref(), Some("first line"), "the notice went away");
}

// spec: CFG-105, TXT-013
#[test]
fn cfg_105_a_window_a_menu_and_a_dialog_still_end_the_text_cursor_beside_a_notice() {
    let (_d, v) = note_vault();
    let window: fn(&egui::Context) = |ctx| {
        egui::Window::new("A window").show(ctx, |ui| ui.label("in a window"));
    };
    let menu: fn(&egui::Context) = |ctx| {
        egui::Area::new(egui::Id::unique("a-menu")).order(egui::Order::Foreground).fixed_pos(Pos2::new(300.0, 300.0)).show(ctx, |ui| ui.button("Rename"));
    };
    let dialog: fn(&egui::Context) = |ctx| {
        crate::dialog::Dialog::new("a-dialog", "A dialog").show(ctx, |ui| {
            ui.label("in a dialog");
        });
    };
    // the break: leave `Order::Middle` out of `layers` in caret.rs (the window then goes unseen)
    for (name, over) in [("window", window), ("menu", menu), ("dialog", dialog)] {
        let (notice, cover) = (std::cell::Cell::new(true), std::cell::Cell::new(false));
        let mut s = under_notice(&v, &notice, &cover, over);
        start(&mut s);
        assert_eq!(first_line(&mut s).as_deref(), Some("first line"), "{name}: the cursor is on");
        cover.set(true);
        s.settle();
        assert_eq!(first_line(&mut s), None, "{name}");
    }
}
