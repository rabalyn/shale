//! Chips in the rendered lines of the editor (FRG-217, #1490): an address an add-on knows is drawn as a chip in room the layout leaves for it, the written text stays in the
//! galley, and the click, the hover and the heights of the background pass work as for any other line. Each test registers a decorator that knows a host of its own: the registry
//! is the process's and the tests run in parallel.

use super::chip_ui::{self, ChipMark};
use super::window_tests::{generated_note, key, press_with, Solo, CTRL};
use super::*;
use crate::link_chip::{Chip, Decorator, Tone};
use egui::Event;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Knows the addresses that hold `host`: the words of its chip are `issue ` and the last piece of the address; counts how often it is asked about one of them (the
/// registry is the process's: the tests that run at the same time ask it about theirs too).
struct Knows {
    host: &'static str,
    words: String,
    asked: Arc<AtomicUsize>,
}

impl Decorator for Knows {
    fn chip(&self, url: &str) -> Option<Chip> {
        let known = url.contains(self.host);
        if known {
            self.asked.fetch_add(1, Ordering::Relaxed);
        }
        known.then(|| Chip { icon: "●", bare: format!("{}{}", self.words, url.rsplit('/').next().unwrap_or("")), tone: Tone::Good })
    }

    fn card(&self, _url: &str) -> Vec<String> {
        Vec::new()
    }
}

/// An editor in the preview on `note`, in a window of its own that knows the addresses of `host` (the whole note in the text box when `whole`).
fn start(tag: &str, host: &'static str, note: &str, whole: bool) -> (Solo, Arc<AtomicUsize>) {
    crate::link_chip::this_is_the_window();
    let asked: Arc<AtomicUsize> = Arc::default();
    crate::link_chip::register(tag, Arc::new(Knows { host, words: "issue ".to_string(), asked: asked.clone() }));
    (Solo::new(tag, note.to_string(), 600.0, whole), asked)
}

/// What the last frame painted as a chip: the words and where.
fn chips_of(solo: &Solo) -> Vec<(String, Rect)> {
    solo.rig.rects.iter().filter(|(t, _)| t.starts_with('●')).cloned().collect()
}

/// The x on the screen of the char `c` of the text box.
fn x_of(solo: &Solo, c: usize) -> f32 {
    let view = solo.view();
    view.pos().x + view.galley().pos_from_cursor(CCursor::new(c)).min.x
}

/// A click at `p`: the action of the frame that releases the button.
fn click(solo: &mut Solo, p: Pos2) -> Option<EditorAction> {
    solo.frame(vec![Event::PointerMoved(p)]);
    solo.frame(vec![press_with(p, true, Modifiers::NONE)]);
    let modifiers = solo.rig.modifiers;
    solo.rig.frame(&mut solo.ed, &mut solo.text, &solo.vault, vec![press_with(p, false, modifiers)])
}

const ADDRESS: &str = "https://chip-one.example.test/ada/shale/issues/1";

// spec: FRG-217
#[test]
fn frg_217_a_known_address_in_a_rendered_line_is_a_chip_in_room_of_its_own_and_the_galley_holds_the_written_text() {
    let note = format!("see {ADDRESS} and the words after it\n\nthe cursor line\n");
    let (mut solo, _) = start("frg217-one", "chip-one.example.test", &note, true);
    solo.ed.pending_cursor = Some(note.chars().count() - 3);
    solo.frames(5);
    assert_eq!(solo.view().galley().job.text, note, "the galley holds the written text");
    assert_eq!(solo.text, note, "the note is not changed");
    let chips = chips_of(&solo);
    assert_eq!(chips.iter().map(|c| c.0.as_str()).collect::<Vec<_>>(), ["● issue 1"], "{:?}", solo.rig.rects.iter().map(|r| &r.0).collect::<Vec<_>>());
    let (start, end) = (4, 4 + ADDRESS.len());
    let rect = chips[0].1;
    assert!(x_of(&solo, end) - x_of(&solo, start) >= rect.width(), "the room is as wide as the chip: {} for {}", x_of(&solo, end) - x_of(&solo, start), rect.width());
    assert!(rect.min.x >= x_of(&solo, start) - 0.5, "the chip starts where the address does");
    assert!(x_of(&solo, end) >= rect.max.x - 0.5, "the words after it start behind it");
    crate::link_chip::unregister("frg217-one");
}

// spec: FRG-217
#[test]
fn frg_217_the_raw_lines_and_a_line_with_the_preview_off_show_the_written_text_as_without_an_add_on() {
    let note = "see https://chip-two.example.test/ada/shale/issues/2 and the words after it\n\nthe cursor line\n".to_string();
    let without = |tag: &str, cursor: Option<usize>, preview: bool| {
        // (a host nobody knows: the job of a person without the add-on)
        let (mut solo, _) = start(tag, "nobody-knows.example.test", &note, true);
        solo.ed.live_preview = preview;
        solo.ed.pending_cursor = cursor;
        solo.frames(5);
        solo
    };
    let with = |tag: &str, cursor: Option<usize>, preview: bool| {
        let (mut solo, _) = start(tag, "chip-two.example.test", &note, true);
        solo.ed.live_preview = preview;
        solo.ed.pending_cursor = cursor;
        solo.frames(5);
        // (taken back at once: the run of a person without the add-on follows)
        crate::link_chip::unregister(tag);
        solo
    };
    // the cursor on the line of the address: no chip, the sections of a line without an add-on
    let (a, b) = (with("frg217-raw-a", Some(6), true), without("frg217-raw-b", Some(6), true));
    assert!(chips_of(&a).is_empty(), "the cursor's line is raw");
    assert_eq!(a.view().galley().job.sections, b.view().galley().job.sections);
    // the preview off: the same
    let (a, b) = (with("frg217-off-a", None, false), without("frg217-off-b", None, false));
    assert!(chips_of(&a).is_empty(), "no preview, no chip");
    assert_eq!(a.view().galley().job.sections, b.view().galley().job.sections);
    // an add-on that was taken back: the same too
    let (mut c, _) = start("frg217-gone", "chip-two.example.test", &note, true);
    crate::link_chip::unregister("frg217-gone");
    c.frames(5);
    let d = without("frg217-gone-b", None, true);
    assert!(chips_of(&c).is_empty());
    assert_eq!(c.view().galley().job.sections, d.view().galley().job.sections, "with no decorator the job is the one of today");
    for tag in ["frg217-raw-a", "frg217-raw-b", "frg217-off-a", "frg217-off-b", "frg217-gone-b"] {
        crate::link_chip::unregister(tag);
    }
}

// spec: FRG-217
#[test]
fn frg_217_a_link_with_words_keeps_them_and_gets_the_glyph_of_the_state_before_them_also_at_the_start_of_a_row() {
    let address = "https://chip-three.example.test/ada/shale/issues/3";
    let note = format!("[the issue]({address}) is open\n\nthe cursor line\n");
    let (mut solo, _) = start("frg217-three", "chip-three.example.test", &note, true);
    solo.ed.pending_cursor = Some(note.chars().count() - 3);
    solo.frames(5);
    let chips = chips_of(&solo);
    assert_eq!(chips.iter().map(|c| c.0.as_str()).collect::<Vec<_>>(), ["●"], "only the glyph is painted, the words are the person's");
    assert_eq!(solo.view().galley().job.text, note);
    let sections = solo.view().galley().job.sections.clone();
    let head = sections.iter().find(|s| s.byte_range.start.0 == 0).expect("the `[` is a section of its own");
    assert!(head.leading_space == 0.0 && head.format.font_id.size == crate::math::paint::HIDDEN_SIZE, "hidden, with no room of its own");
    let words = sections.iter().find(|s| s.byte_range.start.0 == 1).expect("the words follow the `[`");
    assert!(words.leading_space > 4.0, "the room of the glyph is before the words, which are at the start of a row: {}", words.leading_space);
    assert!(words.format.color != Color32::TRANSPARENT, "the words are drawn");
    let rect = chips[0].1;
    assert!(rect.min.x >= x_of(&solo, 0) - 0.5 && rect.max.x <= x_of(&solo, 1) + 0.5, "the glyph is in the room: {rect:?} between {} and {}", x_of(&solo, 0), x_of(&solo, 1));
    crate::link_chip::unregister("frg217-three");
}

// spec: FRG-217
#[test]
fn frg_217_the_same_address_is_a_chip_in_a_rendered_line_and_not_in_a_raw_one_and_one_address_is_no_prefix_of_another() {
    let a = "https://chip-four.example.test/a/b/issues/1";
    let note = format!("one {a}\n\ntwo {a}2\n\nthree {a}\n");
    let (mut solo, _) = start("frg217-four", "chip-four.example.test", &note, true);
    solo.ed.pending_cursor = Some(note.find("three").unwrap());
    solo.frames(5);
    let mut texts: Vec<String> = chips_of(&solo).into_iter().map(|c| c.0).collect();
    texts.sort();
    assert_eq!(texts, ["● issue 1", "● issue 12"], "the raw line has none, `/issues/1` and `/issues/12` each have their own");
    crate::link_chip::unregister("frg217-four");
}

// spec: FRG-217
#[test]
fn frg_217_select_all_and_copy_give_the_address_and_typing_in_another_line_keeps_the_chip_at_its_moved_place() {
    let address = "https://chip-five.example.test/ada/shale/issues/5";
    let note = format!("é ü {address} öö\n\nthe cursor line\n");
    let (mut solo, _) = start("frg217-five", "chip-five.example.test", &note, true);
    solo.ed.pending_cursor = Some(note.chars().count() - 3);
    solo.frames(5);
    assert_eq!(chips_of(&solo).len(), 1);
    // typing in another line of the same frame: the chip is still there, the text is the typed one
    solo.frame(vec![Event::Text("ß".into())]);
    assert!(solo.text.contains("the cursor lißne") || solo.text.contains("ß"), "{:?}", solo.text);
    assert_eq!(solo.view().galley().job.text, solo.text);
    assert_eq!(chips_of(&solo).len(), 1, "the chip is kept in the frame of the key");
    solo.frames(3);
    assert_eq!(chips_of(&solo).len(), 1);
    // select all and copy: the written text, with the address
    solo.rig.modifiers = CTRL;
    solo.frame(vec![key(Key::A, CTRL)]);
    solo.rig.modifiers = Modifiers::NONE;
    solo.frame(vec![Event::Copy]);
    assert!(solo.rig.copied.last().is_some_and(|c| c.contains(address)), "{:?}", solo.rig.copied);
    assert!(chips_of(&solo).is_empty(), "a selection makes its lines raw");
    crate::link_chip::unregister("frg217-five");
}

/// A mark for the tests of [`chip_ui::Plan::at`].
fn mark(range: Range<usize>) -> ChipMark {
    let ctx = egui::Context::default();
    let mut made = None;
    let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(300.0, 200.0))), ..Default::default() };
    let mut out = ctx.run_ui(raw, |ui| {
        made = Some(ui.painter().layout_no_wrap("● x".to_string(), egui::FontId::proportional(12.0), Color32::WHITE));
    });
    out.textures_delta.clear();
    ChipMark { range, label: false, room: 20.0, galley: made.expect("a galley") }
}

// spec: FRG-217
#[test]
fn frg_217_a_key_typed_in_the_frame_moves_the_chips_of_other_lines_and_drops_the_ones_in_its_own() {
    let old = "é https://a.test/1\nü line\n  https://b.test/2 öö\n";
    let (a, b) = (old.find("https://a").unwrap(), old.find("https://b").unwrap());
    let len = "https://a.test/1".len();
    let plan = chip_ui::Plan::of(vec![mark(a..a + len), mark(b..b + len)]);
    let ranges = |marks: Vec<ChipMark>| marks.into_iter().map(|m| m.range).collect::<Vec<_>>();
    assert_eq!(ranges(plan.at(old, old)), [a..a + len, b..b + len], "the same text: as planned");
    // a multi-byte char typed in another line: the later chip moves by its bytes
    let typed = old.replacen("ü line", "ü ßline", 1);
    let moved = ranges(plan.at(old, &typed));
    assert_eq!(moved.len(), 2);
    for r in &moved {
        assert!(typed.is_char_boundary(r.start) && typed.is_char_boundary(r.end) && typed[r.clone()].starts_with("https://"), "{:?}", &typed[r.clone()]);
    }
    assert_eq!(moved[1].start, b + 2);
    // typed in the line of the first chip: that one is dropped for the frame, the other is moved
    let typed = old.replacen("é ", "é x ", 1);
    let moved = ranges(plan.at(old, &typed));
    assert_eq!(moved.len(), 1);
    assert_eq!(&typed[moved[0].clone()], "https://b.test/2");
}

// spec: FRG-217
#[test]
fn frg_217_the_pointer_on_a_chip_or_on_the_glyph_of_a_link_with_words_finds_the_link_and_a_click_opens_it_there_and_shift_opens_the_browser() {
    let labelled = "https://chip-six.example.test/ada/shale/issues/6";
    let note = format!("a {labelled} b\n\n[the issue]({labelled}) c\n\nthe cursor line\n");
    let (mut solo, _) = start("frg217-six", "chip-six.example.test", &note, true);
    solo.ed.pending_cursor = Some(note.chars().count() - 3);
    solo.frames(5);
    let chips = chips_of(&solo);
    assert_eq!(chips.iter().map(|c| c.0.as_str()).collect::<Vec<_>>(), ["● issue 6", "●"], "a chip, and the glyph of the link with words");
    // the char under the pointer is a char of the link (the hover card and the click go by it)
    let (bare_at, label_at) = (note.find(labelled).unwrap()..note.find(labelled).unwrap() + labelled.len(), note.find("[the issue]").unwrap()..note.find("[the issue]").unwrap() + "[the issue](".len() + labelled.len() + 1);
    for (rect, link) in [(chips[0].1, bare_at), (chips[1].1, label_at)] {
        solo.frame(vec![Event::PointerMoved(rect.center())]);
        let under = solo.view().char_under(rect.center()).map(|c| markdown::char_to_byte(&solo.text, c));
        assert!(under.is_some_and(|b| link.contains(&b)), "the pointer on {rect:?} is on char {under:?} of the link {link:?}");
    }
    // a click on the chip opens it in the forge window; Shift+click opens the browser; the glyph of a link with words does the same
    for (n, what) in [(0, "the chip"), (1, "the glyph")] {
        solo.frames(2);
        let p = chips_of(&solo)[n].1.center();
        match click(&mut solo, p) {
            Some(EditorAction::OpenChip(u)) => assert_eq!(u, labelled, "{what}"),
            other => panic!("{what}: a click opens the item in the window, not {:?}", other.map(|_| "another action")),
        }
        // the click made its line raw: the cursor goes back to the last line
        solo.ed.pending_cursor = Some(note.chars().count() - 3);
        solo.frames(4);
        solo.rig.modifiers = Modifiers::SHIFT;
        let p = chips_of(&solo)[n].1.center();
        match click(&mut solo, p) {
            Some(EditorAction::OpenUrl(u)) => assert_eq!(u, labelled, "{what} with Shift"),
            other => panic!("{what}: Shift+click opens the browser, not {:?}", other.map(|_| "another action")),
        }
        solo.rig.modifiers = Modifiers::NONE;
        solo.ed.pending_cursor = Some(note.chars().count() - 3);
        solo.frames(4);
    }
    crate::link_chip::unregister("frg217-six");
}

// spec: FRG-217
#[test]
fn frg_217_a_picture_an_iframe_code_a_comment_a_folded_line_front_matter_and_an_unknown_address_have_no_chip() {
    let known = "https://chip-seven.example.test/x";
    let cases = [
        format!("![alt]({known}/7)"),
        format!("<iframe src=\"{known}/8\"></iframe>"),
        format!("`{known}/6`"),
        format!("```\n{known}/5\n```"),
        format!("%% {known}/4 %%"),
        format!("> [!note]- Folded\n> {known}/3"),
        "https://elsewhere.example.test/x/2".to_string(),
    ];
    for (n, case) in cases.iter().enumerate() {
        let note = format!("{case}\n\nplain {known}/1 text\n\nlast\n");
        let (mut solo, _) = start("frg217-seven", "chip-seven.example.test", &note, true);
        solo.ed.pending_cursor = Some(note.chars().count() - 3);
        solo.frames(5);
        assert_eq!(chips_of(&solo).iter().map(|c| c.0.as_str()).collect::<Vec<_>>(), ["● issue 1"], "case {n} {case:?}: only the plain address is a chip");
    }
    let note = format!("---\nlink: {known}/4\n---\n\nplain {known}/1 text\n\nlast\n");
    let (mut solo, _) = start("frg217-seven", "chip-seven.example.test", &note, true);
    solo.ed.pending_cursor = Some(note.chars().count() - 3);
    solo.frames(5);
    assert_eq!(chips_of(&solo).iter().map(|c| c.0.as_str()).collect::<Vec<_>>(), ["● issue 1"], "none in the front matter");
    crate::link_chip::unregister("frg217-seven");
}

// spec: FRG-217
#[test]
fn frg_217_a_chip_wider_than_the_column_is_cut_and_makes_no_row_of_its_own() {
    let note = "https://chip-eight.example.test/ada/shale/issues/8\n\nthe cursor line\n".to_string();
    let rows = |words: &str, tag: &'static str| {
        crate::link_chip::this_is_the_window();
        crate::link_chip::register(tag, Arc::new(Knows { host: "chip-eight.example.test", words: words.to_string(), asked: Arc::default() }));
        let mut solo = Solo::new(tag, note.clone(), 600.0, true);
        solo.ed.pending_cursor = Some(note.chars().count() - 3);
        solo.frames(5);
        crate::link_chip::unregister(tag);
        let width = chips_of(&solo).first().map(|c| c.1.width());
        (solo.view().galley().rows.len(), width)
    };
    let (short, narrow) = rows("issue ", "frg217-wide-a");
    let (long, wide) = rows(&"word ".repeat(200), "frg217-wide-b");
    assert_eq!(short, long, "the same rows with a chip that is cut");
    assert!(narrow.is_some() && wide.is_some_and(|w| w <= 700.0), "{narrow:?} {wide:?}: no wider than the column");
}

// spec: FRG-217
#[test]
fn frg_217_no_lookup_for_a_note_without_http_and_an_idle_frame_asks_once_per_address_and_lays_out_nothing() {
    let note = "no address in this note\n\nthe cursor line\n";
    let (mut solo, asked) = start("frg217-cost-a", "chip-nine.example.test", note, true);
    solo.frames(6);
    assert_eq!(asked.load(Ordering::Relaxed), 0, "a note without `http` costs no lookup");
    // it knows the same host: taken back, so that the lookups below are the ones of the second decorator
    crate::link_chip::unregister("frg217-cost-a");
    let note = "see https://chip-nine.example.test/ada/shale/issues/9 and\n\nthe cursor line\n".to_string();
    let (mut solo, asked) = start("frg217-cost-b", "chip-nine.example.test", &note, true);
    solo.ed.pending_cursor = Some(note.chars().count() - 3);
    solo.frames(6);
    let (before, work, generation) = (asked.load(Ordering::Relaxed), solo.work(), crate::link_chip::generation());
    solo.frames(3);
    // (a test that runs at the same time may register a decorator of its own: then the frame that sees it asks once more)
    let moved = (crate::link_chip::generation() - generation).min(3) as usize;
    let lookups = asked.load(Ordering::Relaxed) - before;
    assert!((3..=3 + moved).contains(&lookups), "one lookup per address and frame: {lookups}, {moved} more allowed");
    assert_eq!(solo.work(), work, "a frame where nothing changed lays out nothing");
    crate::link_chip::unregister("frg217-cost-b");
}

// spec: FRG-217
#[test]
fn frg_217_the_height_the_background_pass_measures_is_the_one_of_the_whole_note_with_chips_that_change_the_wrapping_and_only_other_words_measure_again() {
    let base = generated_note(7, 500);
    let mut note = String::new();
    for (i, p) in base.split("\n\n").enumerate() {
        note.push_str(p);
        note.push_str("\n\n");
        if i % 7 == 3 {
            note.push_str(&format!("{}https://chip-ten.example.test/a/b/issues/{i} end\n\n", "alpha ".repeat(14)));
        }
    }
    let (mut part, _) = start("frg217-ten", "chip-ten.example.test", &note, false);
    let (mut whole, _) = start("frg217-ten-whole", "chip-ten.example.test", &note, true);
    whole.frames(4);
    let measure = |solo: &mut Solo| {
        let mut frames = 0;
        while !solo.ed.win.blocks().all_measured() && frames < 3000 {
            solo.frame(vec![]);
            frames += 1;
        }
        assert!(solo.ed.win.blocks().all_measured(), "measured after {frames} frames");
        solo.ed.win.blocks().total_height()
    };
    part.frames(3);
    let (a, b) = (measure(&mut part), whole.view().galley().rect.height());
    let rooms = whole.view().galley().job.sections.iter().filter(|s| s.leading_space > 20.0 && crate::math::paint::is_hidden_formula(&s.format)).count();
    assert!(rooms >= 5, "the note has chips in room of their own: {rooms}");
    assert!((a - b).abs() < 2.0, "the heights of the blocks laid out in the background add up to the height of the whole note: {a} and {b}");
    // a snapshot that says the same of this note: every height is kept
    // (the frames that look are frames without the background pass: a note of few blocks would be measured again in the same frame)
    part.ed.no_background = true;
    crate::link_chip::changed();
    part.frame(vec![]);
    assert!(part.ed.win.blocks().all_measured(), "a snapshot that changes no chip of the note drops no height");
    // one that says other words: the heights are measured again, and are those of the whole note with the new words
    crate::link_chip::register("frg217-ten", Arc::new(Knows { host: "chip-ten.example.test", words: "a much longer title of the issue that wraps ".to_string(), asked: Arc::default() }));
    part.frame(vec![]);
    assert!(!part.ed.win.blocks().all_measured(), "the heights of the old words are dropped");
    part.ed.no_background = false;
    whole.frames(4);
    let (again, b) = (measure(&mut part), whole.view().galley().rect.height());
    assert!((again - b).abs() < 2.0, "the new heights are those of the whole note: {again} and {b}");
    crate::link_chip::unregister("frg217-ten");
    crate::link_chip::unregister("frg217-ten-whole");
}
