//! A jump to a line of a note through the whole window (headless): the line is on the screen, in the middle of the view
//! (EDIT-333, NAV-025, #1601). The note has front matter, shown as the properties card, and was not shown in the frames before.

use crate::app::{Action, Options, ShaleApp};
use crate::ui_test_support::Headless;
use eframe::egui::{self, Event, Modifiers, Pos2, Rect};
use std::path::{Path, PathBuf};

const HIT: &str = "NEEDLE";

struct W {
    app: ShaleApp,
    hl: Headless,
    dir: test_dir::TestDir,
}

/// Where the hit's row and the visible part of its text are on the screen.
#[derive(Debug, Clone, Copy)]
struct Seen {
    row: Rect,
    clip: Rect,
}

/// The front matter and `lines` lines of text: headings, short lines and paragraphs that wrap over several rows; with `rich`
/// also tables and pictures above the hit. Line `hit` of the text (from 0) holds the word of the search.
fn note(lines: usize, hit: usize, rich: bool) -> String {
    let mut s = String::from("---\ntitle: Long\nstatus: open\ntags: [a, b, c]\npriority: 2\nowner: someone\ndue: 2027-01-01\n---\n");
    for i in 0..lines {
        if i == hit {
            s.push_str(&format!("here is the {HIT} line\n"));
        } else if rich && i < hit && i % 25 == 5 {
            s.push_str("![[p.png]]\n");
        } else if rich && i < hit && i % 25 == 12 {
            s.push_str("| a | b |\n| - | - |\n| 1 | 2 |\n| 3 | 4 |\n");
        } else if i % 17 == 0 {
            s.push_str(&format!("## Heading {i}\n"));
        } else if i % 3 == 0 {
            s.push_str(&format!("paragraph {i} {}\n", "with many words that wrap ".repeat(14)));
        } else {
            s.push_str(&format!("line {i}\n"));
        }
    }
    s
}

/// The line in the file (from 0) that holds the word of the search.
fn file_line(long: &str) -> usize {
    long.lines().position(|l| l.contains(HIT)).unwrap()
}

impl W {
    /// A window that shows the note "A first" of a vault that also holds "Long" with the text `long`.
    fn new(tag: &str, long: &str) -> W {
        let dir = test_dir::TestDir::new(&format!("jump-{tag}"));
        std::fs::write(dir.join("A first.md"), "a short note\n").unwrap();
        std::fs::write(dir.join("Long.md"), long).unwrap();
        let picture = egui::ColorImage::filled([600, 400], egui::Color32::GRAY);
        std::fs::write(dir.join("p.png"), crate::media::png_bytes(&picture).unwrap()).unwrap();
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        app.open(Path::new("A first.md"), false);
        let mut hl = Headless::new_held();
        hl.settle(&mut app);
        hl.frames(&mut app, 4);
        W { app, hl, dir }
    }

    /// Open the hit on line `line` of the file (from 0), as the search does.
    fn jump(&mut self, line: usize) {
        self.app.actions.push(Action::GotoMatch { rel: PathBuf::from("Long.md"), line, col: 0 });
    }

    /// Frames until the window's jobs are done and every picture has its size, then some more (no wait for a time, DEV-130).
    fn settle_frames(&mut self) {
        self.hl.frames(&mut self.app, 10);
        self.hl.settle_until(&mut self.app, "the pictures of the note", |hl, _| !crate::media::look::Looks::of(hl.ctx()).busy());
        self.hl.frames(&mut self.app, 60);
    }

    /// Go to the heading that holds the word, in the editor or the reading view.
    fn heading(&mut self, long: &str) {
        self.app.actions.push(Action::GotoHeading { rel: PathBuf::from("Long.md"), line: file_line(long), entry: None });
    }

    fn landing(&self) -> bool {
        self.app.tabbar.tabs[self.app.tabbar.active].editor.landing.target().is_some()
    }

    /// The heading is on the screen, near its top.
    fn assert_at_the_top(&mut self) {
        let s = self.seen().expect("the heading is drawn");
        assert!(s.row.top() >= s.clip.top() - 1.0 && s.row.bottom() <= s.clip.top() + s.clip.height() * 0.2, "the heading is at the top: {s:?}");
    }

    fn wheel(&mut self, by: f32) {
        let pos = Pos2::new(900.0, 450.0);
        let wheel = Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, by), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel, modifiers: Modifiers::NONE };
        self.hl.frame(&mut self.app, vec![Event::PointerMoved(pos), wheel]);
    }

    /// The row of the hit as painted by the next frame, when the text box holds it.
    fn seen(&mut self) -> Option<Seen> {
        fn find(shape: &egui::Shape, clip: Rect, out: &mut Option<Seen>) {
            match shape {
                egui::Shape::Text(t) => {
                    if let Some(at) = t.galley.text().find(HIT) {
                        let c = t.galley.text()[..at].chars().count();
                        let row = t.galley.pos_from_cursor(egui::text::CCursor::new(egui::text::CharIndex(c))).translate(t.pos.to_vec2());
                        *out = Some(Seen { row, clip });
                    }
                }
                egui::Shape::Vec(v) => v.iter().for_each(|s| find(s, clip, out)),
                _ => {}
            }
        }
        let out = self.hl.frame(&mut self.app, vec![]);
        let mut seen = None;
        out.shapes.iter().for_each(|s| find(&s.shape, s.clip_rect, &mut seen));
        seen
    }

    fn assert_in_view(&mut self, middle: bool) {
        let s = self.seen().expect("the line of the hit is drawn");
        assert!(s.row.top() >= s.clip.top() && s.row.bottom() <= s.clip.bottom(), "the hit is on the screen: {s:?}");
        if middle {
            assert!((s.row.center().y - s.clip.center().y).abs() < s.clip.height() * 0.2, "the hit is near the middle: {s:?}");
        }
    }
}

fn open_hit(tag: &str, lines: usize, hit: usize, rich: bool, middle: bool) {
    let long = note(lines, hit, rich);
    let mut w = W::new(tag, &long);
    w.jump(file_line(&long));
    w.settle_frames();
    w.assert_in_view(middle);
}

// spec: EDIT-333, NAV-025
#[test]
fn edit_333_a_search_hit_far_down_a_note_that_was_not_open_is_in_the_middle() {
    open_hit("far", 600, 450, false, true);
}

// spec: EDIT-333, NAV-025
#[test]
fn edit_333_a_search_hit_just_below_the_first_screen_is_in_the_middle() {
    open_hit("near", 600, 40, false, true);
}

// spec: EDIT-333, NAV-025
#[test]
fn edit_333_a_search_hit_near_the_end_of_a_note_is_on_the_screen() {
    open_hit("end", 600, 597, false, false);
}

// spec: EDIT-333, NAV-025
#[test]
fn edit_333_a_search_hit_below_pictures_and_tables_is_in_the_middle() {
    open_hit("rich", 400, 300, true, true);
}

// spec: EDIT-333, NAV-025
#[test]
fn edit_333_a_search_hit_deep_in_a_very_long_note_is_in_the_middle() {
    open_hit("long", 4000, 3500, false, true);
}

// spec: EDIT-333, NAV-025
#[test]
fn edit_333_a_search_hit_below_code_blocks_and_callouts_is_in_the_middle() {
    let mut long = note(400, 300, false);
    let block = "```rust\nfn a() {}\nfn b() {}\n```\n\n> [!note] A callout\n> with a line\n> and another\n\n$$\nx^2\n$$\n\n";
    long = long.replacen("line 40\n", &block.repeat(12), 1);
    let mut w = W::new("blocks", &long);
    w.jump(file_line(&long));
    w.settle_frames();
    w.assert_in_view(true);
}

// spec: EDIT-333, NAV-025
#[test]
fn edit_333_a_search_hit_opens_in_a_tab_that_was_scrolled_in_another_note() {
    let long = note(600, 300, false);
    let mut w = W::new("scrolled", &long);
    std::fs::write(w.dir.join("Other.md"), note(600, 500, false)).unwrap();
    w.app.open(Path::new("Other.md"), false);
    w.settle_frames();
    w.wheel(-6000.0);
    w.hl.frames(&mut w.app, 20);
    w.jump(file_line(&long));
    w.settle_frames();
    w.assert_in_view(true);
}

// spec: EDIT-333, NAV-025
#[test]
fn edit_333_a_search_hit_in_the_note_that_is_open_already_is_in_the_middle() {
    let long = note(600, 450, false);
    let mut w = W::new("open", &long);
    w.app.open(Path::new("Long.md"), false);
    w.settle_frames();
    w.jump(file_line(&long));
    w.settle_frames();
    w.assert_in_view(true);
}

// spec: EDIT-333, NAV-025
#[test]
fn edit_333_a_search_hit_switches_a_reading_tab_to_editing_and_is_in_the_middle() {
    let long = note(600, 450, false);
    let mut w = W::new("reading", &long);
    w.app.open(Path::new("Long.md"), false);
    w.app.tabbar.tabs[w.app.tabbar.active].reading = true;
    w.settle_frames();
    w.jump(file_line(&long));
    w.settle_frames();
    w.assert_in_view(true);
}

/// A long note with pictures and tables, and a heading with the word of the search below them.
fn heading_note() -> String {
    note(400, 300, true).replace("here is the NEEDLE line", "## here is the NEEDLE heading")
}

// spec: EDIT-333, LINK-015
#[test]
fn edit_333_a_heading_link_in_the_editor_puts_the_heading_at_the_top_below_pictures() {
    let long = heading_note();
    let mut w = W::new("heading", &long);
    w.heading(&long);
    w.settle_frames();
    w.assert_at_the_top();
}

// spec: EDIT-333, LINK-015
#[test]
fn edit_333_a_heading_link_in_the_reading_view_puts_the_heading_at_the_top_below_pictures() {
    let long = heading_note();
    let mut w = W::new("heading-reading", &long);
    // the tab shows another note in the reading view: the pictures of "Long" were never read
    w.app.tabbar.tabs[w.app.tabbar.active].reading = true;
    w.settle_frames();
    w.heading(&long);
    w.settle_frames();
    assert!(w.app.tabbar.tabs[w.app.tabbar.active].reading, "the heading is shown in the reading view");
    w.assert_at_the_top();
}

// spec: EDIT-333
#[test]
fn edit_333_the_landing_ends_when_the_place_is_final_and_no_more_passes_are_asked_for() {
    let long = note(400, 300, true);
    let mut w = W::new("ends", &long);
    w.jump(file_line(&long));
    w.hl.frames(&mut w.app, 2);
    assert!(w.landing(), "the note is new: the landing is under way");
    w.settle_frames();
    assert!(!w.landing(), "the place is final");
    w.hl.frames(&mut w.app, 2);
    let causes = w.hl.ctx().repaint_causes();
    assert!(!causes.iter().any(|c| c.file.ends_with("landing.rs")), "the landing asks for no more passes: {causes:?}");
}

// spec: EDIT-333
#[test]
fn edit_333_a_wheel_a_key_or_a_click_ends_the_landing_at_once() {
    let long = note(400, 300, true);
    let key = Event::Key { key: egui::Key::ArrowDown, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
    let pos = Pos2::new(900.0, 450.0);
    let click = Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE };
    let wheel = Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, 200.0), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel, modifiers: Modifiers::NONE };
    for (tag, event) in [("key", key), ("click", click), ("wheel", wheel)] {
        let mut w = W::new(tag, &long);
        w.jump(file_line(&long));
        w.hl.frames(&mut w.app, 3);
        assert!(w.landing(), "{tag}: the landing is under way");
        w.hl.frame(&mut w.app, vec![Event::PointerMoved(pos), event]);
        assert!(!w.landing(), "{tag}: what the person does takes over");
    }
}

/// The box of the pulse around the row of the hit in the next frame: its stroke colour, and whether it is painted before (behind)
/// the text. The second value says where the landing and the pulse are.
impl W {
    fn pulse_box(&mut self, events: Vec<Event>) -> Option<(egui::Color32, bool)> {
        fn flat<'a>(shape: &'a egui::Shape, out: &mut Vec<&'a egui::Shape>) {
            match shape {
                egui::Shape::Vec(v) => v.iter().for_each(|s| flat(s, out)),
                _ => out.push(shape),
            }
        }
        let out = self.hl.frame(&mut self.app, events);
        let mut shapes = vec![];
        out.shapes.iter().for_each(|s| flat(&s.shape, &mut shapes));
        let (text_at, row) = shapes.iter().enumerate().find_map(|(i, s)| match s {
            egui::Shape::Text(t) => {
                let c = t.galley.text()[..t.galley.text().find(HIT)?].chars().count();
                Some((i, t.galley.pos_from_cursor(egui::text::CCursor::new(egui::text::CharIndex(c))).translate(t.pos.to_vec2())))
            }
            _ => None,
        })?;
        shapes.iter().enumerate().find_map(|(i, s)| match s {
            egui::Shape::Rect(r) if r.stroke.width == 2.0 && r.stroke_kind == egui::StrokeKind::Outside && r.rect.width() > 300.0 && r.rect.y_range().contains(row.center().y) => Some((r.stroke.color, i < text_at)),
            _ => None,
        })
    }

    fn pulsing(&self) -> bool {
        self.app.tabbar.tabs[self.app.tabbar.active].editor.landing.pulsing().is_some()
    }

    /// Frames until the landing is over and the pulse of the line runs: no box before that.
    fn until_pulsing(&mut self) {
        for _ in 0..700 {
            if self.pulsing() {
                return;
            }
            assert!(self.pulse_box(vec![]).is_none(), "no pulse while the view is still on its way");
        }
        panic!("no pulse");
    }

    /// The window shows the note "Long" after a jump to its hit, with the pulse running.
    fn pulsing_hit(tag: &str) -> W {
        let long = note(120, 80, true);
        let mut w = W::new(tag, &long);
        w.jump(file_line(&long));
        w.until_pulsing();
        assert!(w.pulse_box(vec![]).is_some(), "the box is painted");
        w
    }
}

// spec: EDIT-335
#[test]
fn edit_335_the_found_line_pulses_behind_its_text_after_the_view_has_arrived_and_then_no_more() {
    let long = note(120, 80, true);
    let mut w = W::new("pulse", &long);
    w.jump(file_line(&long));
    w.hl.frames(&mut w.app, 2);
    assert!(w.landing() && !w.pulsing(), "still landing");
    w.until_pulsing();
    w.assert_in_view(true);
    let seen: Vec<(egui::Color32, bool)> = (0..20).filter_map(|_| w.pulse_box(vec![])).collect();
    assert_eq!(seen.len(), 20, "it stays for a while");
    assert!(seen.iter().all(|(_, behind)| *behind), "behind the text");
    assert!(seen.iter().any(|(c, _)| c.a() < seen[0].0.a()), "it beats");
    // the input time of the frames runs on: after the time of the pulse it is gone and asks for nothing
    w.hl.frames(&mut w.app, 40);
    assert!(!w.pulsing() && w.pulse_box(vec![]).is_none());
    w.hl.frames(&mut w.app, 2);
    let causes = w.hl.ctx().repaint_causes();
    assert!(!causes.iter().any(|c| c.file.ends_with("landing.rs")), "no more passes: {causes:?}");
}

// spec: EDIT-335
#[test]
fn edit_335_the_pulse_ends_on_a_key_a_click_an_edit_and_another_note_but_not_on_the_wheel() {
    let key = Event::Key { key: egui::Key::ArrowRight, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
    let mut w = W::pulsing_hit("pulse-wheel");
    w.wheel(-20.0);
    assert!(w.pulsing() && w.pulse_box(vec![]).is_some(), "a wheel moves the view and the pulse goes on");

    let mut w = W::pulsing_hit("pulse-key");
    assert!(w.pulse_box(vec![key]).is_none() && !w.pulsing(), "a key ends it at once");

    let mut w = W::pulsing_hit("pulse-click");
    let pos = Pos2::new(900.0, 150.0);
    let click = vec![Event::PointerMoved(pos), Headless::button(pos, egui::PointerButton::Primary, true)];
    assert!(w.pulse_box(click).is_none() && !w.pulsing(), "a click ends it at once");

    let mut w = W::pulsing_hit("pulse-edit");
    w.app.notes.get_mut(Path::new("Long.md")).unwrap().text.edit(|t| t.push_str("more\n"), |()| true);
    w.hl.frame(&mut w.app, vec![]);
    assert!(!w.pulsing(), "a change of the text ends it");

    let mut w = W::pulsing_hit("pulse-away");
    w.app.open(Path::new("A first.md"), false);
    w.hl.frames(&mut w.app, 2);
    w.app.open(Path::new("Long.md"), false);
    w.hl.frames(&mut w.app, 3);
    assert!(!w.pulsing(), "it does not come back with the note");
}

// spec: EDIT-335
#[test]
fn edit_335_the_pulse_is_only_painted() {
    let long = note(120, 80, true);
    let mut w = W::pulsing_hit("pulse-paint");
    w.hl.frames(&mut w.app, 45);
    assert!(!w.pulsing(), "over");
    let doc = &w.app.notes[Path::new("Long.md")];
    assert_eq!(&*doc.text, long.as_str());
    assert!(!doc.dirty);
    assert_eq!(std::fs::read_to_string(w.dir.join("Long.md")).unwrap(), long);
    let tab = &w.app.tabbar.tabs[w.app.tabbar.active];
    let at = crate::markdown::byte_to_char(&long, crate::markdown::line_start_byte(&long, file_line(&long)));
    assert_eq!(tab.editor.selection_chars(w.hl.ctx()), Some((at, at)), "the cursor at the hit, nothing selected");
}

// spec: EDIT-335
#[test]
fn edit_335_a_heading_link_pulses_in_the_reading_view_too() {
    let long = heading_note();
    let mut w = W::new("pulse-reading", &long);
    w.app.open(Path::new("Long.md"), false);
    w.app.tabbar.tabs[w.app.tabbar.active].reading = true;
    w.app.open(Path::new("A first.md"), false);
    w.hl.frames(&mut w.app, 2);
    w.heading(&long);
    w.until_pulsing();
    assert!(w.pulse_box(vec![]).is_some_and(|(_, behind)| behind), "a box behind the heading");
    w.hl.frames(&mut w.app, 45);
    assert!(!w.pulsing() && w.pulse_box(vec![]).is_none());
}

// spec: EDIT-333
#[test]
fn edit_333_a_scroll_that_is_asked_for_ends_the_landing_and_is_not_fought() {
    let long = note(400, 300, false);
    for reading in [false, true] {
        let mut w = W::new(&format!("asked-{reading}"), &long);
        if reading {
            w.app.open(Path::new("Long.md"), false);
            w.app.tabbar.tabs[w.app.tabbar.active].reading = true;
            w.hl.frames(&mut w.app, 6);
            w.heading(&long);
        } else {
            w.jump(file_line(&long));
        }
        w.hl.frames(&mut w.app, 4);
        assert!(w.landing(), "reading {reading}: the landing is under way");
        // a place that is restored, as a restored tab has one (NAV-038)
        let active = w.app.tabbar.active;
        w.app.tabbar.tabs[active].place.restore_scroll = Some(0.0);
        w.hl.frames(&mut w.app, 40);
        assert!(!w.landing(), "reading {reading}");
        let at = w.app.tabbar.tabs[active].place.scroll;
        assert_eq!(at, Some(0.0), "reading {reading}: the view stays where it was put");
    }
    // the editor is told to go to another place, by something that is no jump from elsewhere (an undo from a menu, a reveal)
    let mut w = W::new("asked-cursor", &long);
    w.jump(file_line(&long));
    w.hl.frames(&mut w.app, 4);
    assert!(w.landing(), "the landing is under way");
    let active = w.app.tabbar.active;
    w.app.tabbar.tabs[active].editor.pending_cursor = Some(0);
    w.hl.frames(&mut w.app, 60);
    assert!(!w.landing());
    assert!(w.app.tabbar.tabs[active].place.scroll.is_some_and(|y| y < 200.0), "the view went to the start of the note: {:?}", w.app.tabbar.tabs[active].place.scroll);
}
