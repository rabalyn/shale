//! The `[[x ` list of an add-on typed into the real editor (EXT-024, FRG-204, FRG-205, FRG-207): drawn from the rows of the source, made when the text changes and not in
//! every frame, a pick writes one plain link in place of `[[query` and the `]]` after it and nothing else, an add-on that is off leaves `[[x ` the plain list of notes.

use super::tests::{vault_for_tests, Harness};
use super::*;
use crate::link_prefix::{self, Listing, Row, Source};
use egui::Event;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

const SHOWN: link_prefix::Shown = link_prefix::Shown { name: "Test forges", icon: "test" };
const REL: &str = "Start here.md";
const ONE: &str = "https://git.example.test/ada/shale/issues/12";
const TWO: &str = "https://git.example.test/ada/shale/issues/13";

fn key(key: Key) -> Event {
    Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers: Modifiers::NONE }
}

/// Two rows, the first with a title that tries to end the label.
#[derive(Default)]
struct TwoRows {
    asked: AtomicUsize,
}

impl Source for TwoRows {
    fn list(&self, _typed: &str) -> Listing {
        self.asked.fetch_add(1, Ordering::Relaxed);
        let row = |label: &str, detail: &str, link: String| Row { label: label.into(), detail: detail.into(), link, download: None };
        Listing {
            header: "Test forges".into(),
            rows: vec![row("shale#12 Search", "ada/shale", link_prefix::markdown_link("shale#12 x](https://evil.example.test/) [y", ONE)), row("shale#13 Other", "ada/shale", link_prefix::markdown_link("shale#13", TWO))],
            hint: None,
        }
    }

    fn revision(&self) -> u64 {
        0
    }
}

fn setup(tag: &str, prefix: &str) -> (NoteEditor, Harness, Vault, test_dir::TestDir, String, Arc<TwoRows>) {
    let (v, d) = vault_for_tests(tag);
    let source = Arc::<TwoRows>::default();
    link_prefix::register(tag, SHOWN, prefix, None, source.clone());
    let mut ed = NoteEditor::new(egui::Id::unique(tag.to_string()));
    ed.request_focus = true;
    let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
    let mut text = String::new();
    h.frame(&mut ed, &mut text, &v, Path::new(REL), vec![]);
    (ed, h, v, d, text, source)
}

fn frame(ed: &mut NoteEditor, h: &mut Harness, v: &Vault, text: &mut String, events: Vec<Event>) {
    h.frame(ed, text, v, Path::new(REL), events);
}

fn shown(h: &Harness, what: &str) -> bool {
    h.texts.iter().any(|t| t.contains(what))
}

// spec: EXT-315, EXT-024, FRG-204, FRG-207
#[test]
fn ext_024_after_the_prefix_and_a_blank_the_list_of_the_add_on_is_drawn_once_made_and_nothing_is_written() {
    let (mut ed, mut h, v, _d, mut text, source) = setup("lpui-a", "tqu");
    frame(&mut ed, &mut h, &v, &mut text, vec![Event::Text("see [[tqu sh".into())]);
    for _ in 0..10 {
        frame(&mut ed, &mut h, &v, &mut text, vec![]);
    }
    assert!(ed.assist.is_open() && ed.assist.ext.open && !ed.assist.ac_active, "the add-on's list, and the notes' list is not open beside it");
    assert!(shown(&h, "Test forges") && shown(&h, "shale#12 Search") && shown(&h, "shale#13 Other") && shown(&h, "ada/shale"), "the header, the rows and their details: {:?}", h.texts);
    assert_eq!(text, "see [[tqu sh", "nothing was written");
    assert_eq!(source.asked.load(Ordering::Relaxed), 1, "the rows were made once for the text, not in each of the frames");
    frame(&mut ed, &mut h, &v, &mut text, vec![Event::Text("a".into())]);
    frame(&mut ed, &mut h, &v, &mut text, vec![]);
    assert_eq!(source.asked.load(Ordering::Relaxed), 2, "a key makes them again");
    link_prefix::unregister("lpui-a");
}

// spec: FRG-204, EXT-024, FRG-205
#[test]
fn frg_205_a_pick_replaces_the_query_and_the_closing_brackets_with_one_plain_link_and_the_text_around_it_stays() {
    let (mut ed, mut h, v, _d, mut text, _source) = setup("lpui-b", "tqv");
    frame(&mut ed, &mut h, &v, &mut text, vec![Event::Text("see [[tqv sh".into())]);
    frame(&mut ed, &mut h, &v, &mut text, vec![]);
    frame(&mut ed, &mut h, &v, &mut text, vec![key(Key::Enter)]);
    // the label of the first row had `](…)` in it: it can end nothing
    let expected = "see [shale#12 x)(https://evil.example.test/) (y](https://git.example.test/ada/shale/issues/12)";
    assert_eq!(text, expected);
    assert_eq!(crate::lists::find_web_links(&text).len(), 1);
    frame(&mut ed, &mut h, &v, &mut text, vec![]);
    assert!(!ed.assist.is_open(), "the list is closed after a pick");
    assert_eq!(text, expected, "and nothing else was written");
    // the second row by the arrow key and Tab, with the `]]` that was there taken along
    let mut text = "a [[tqv sh]] b".to_string();
    ed.pending_cursor = Some("a [[tqv sh".chars().count());
    frame(&mut ed, &mut h, &v, &mut text, vec![]);
    frame(&mut ed, &mut h, &v, &mut text, vec![]);
    frame(&mut ed, &mut h, &v, &mut text, vec![key(Key::ArrowDown)]);
    frame(&mut ed, &mut h, &v, &mut text, vec![]);
    frame(&mut ed, &mut h, &v, &mut text, vec![key(Key::Tab)]);
    assert_eq!(text, "a [shale#13](https://git.example.test/ada/shale/issues/13) b");
    link_prefix::unregister("lpui-b");
}

// spec: EXT-024
#[test]
fn ext_024_esc_closes_the_list_and_enter_then_is_a_new_line() {
    let (mut ed, mut h, v, _d, mut text, _source) = setup("lpui-c", "tqw");
    frame(&mut ed, &mut h, &v, &mut text, vec![Event::Text("[[tqw sh".into())]);
    frame(&mut ed, &mut h, &v, &mut text, vec![]);
    assert!(ed.assist.ext.open);
    frame(&mut ed, &mut h, &v, &mut text, vec![key(Key::Escape)]);
    frame(&mut ed, &mut h, &v, &mut text, vec![]);
    assert!(!ed.assist.is_open() && !shown(&h, "Test forges"), "Esc closes it: {:?}", h.texts);
    frame(&mut ed, &mut h, &v, &mut text, vec![key(Key::Enter)]);
    assert_eq!(text, "[[tqw sh\n", "nothing was picked");
    link_prefix::unregister("lpui-c");
}

// spec: EXT-024
#[test]
fn ext_024_with_the_add_on_off_or_another_prefix_the_list_is_the_notes_and_the_people_list_is_unchanged() {
    let (mut ed, mut h, v, _d, mut text, source) = setup("lpui-d", "tqy");
    // a prefix without a blank, another prefix, and `[[p ` (people): the list of notes, as before
    for typed in ["[[tqyx", "\n[[tqz sh", "\n[[p sh"] {
        frame(&mut ed, &mut h, &v, &mut text, vec![Event::Text(typed.into())]);
        frame(&mut ed, &mut h, &v, &mut text, vec![]);
        assert!(!ed.assist.ext.open && ed.assist.ac_active, "{typed:?}: not the add-on's list");
    }
    assert_eq!(source.asked.load(Ordering::Relaxed), 0, "the source is not asked for what is not its query");
    // the add-on is switched off: `[[tqy sh` is the plain list of notes
    link_prefix::unregister("lpui-d");
    frame(&mut ed, &mut h, &v, &mut text, vec![Event::Text("\n[[tqy sh".into())]);
    frame(&mut ed, &mut h, &v, &mut text, vec![]);
    assert!(!ed.assist.ext.open && ed.assist.ac_active && !shown(&h, "Test forges"), "{:?}", h.texts);
}

/// Rows that a sync batch changes between the arrow key and Enter: `phases[revision]`.
struct Shifting {
    revision: std::sync::atomic::AtomicU64,
}

const PHASES: [&[&str]; 3] = [&["one", "two", "three"], &["zero", "one", "two", "three"], &["x", "y"]];

fn issue_link(word: &str) -> String {
    link_prefix::markdown_link(word, &format!("https://git.example.test/ada/shale/issues/{word}"))
}

impl Source for Shifting {
    fn list(&self, _typed: &str) -> Listing {
        let rows = PHASES[self.revision.load(Ordering::Relaxed) as usize].iter().map(|w| Row { label: (*w).into(), detail: String::new(), link: issue_link(w), download: None }).collect();
        Listing { header: "Test shifting".into(), rows, hint: None }
    }

    fn revision(&self) -> u64 {
        self.revision.load(Ordering::Relaxed)
    }
}

// spec: FRG-204, EXT-024
#[test]
fn frg_204_enter_writes_the_link_the_person_looked_at_when_the_rows_are_made_again_and_nothing_when_that_row_is_gone() {
    let (v, _d) = vault_for_tests("lpui-shift");
    let source = Arc::new(Shifting { revision: std::sync::atomic::AtomicU64::new(0) });
    link_prefix::register("lpui-shift", SHOWN, "tqs", None, source.clone());
    let mut ed = NoteEditor::new(egui::Id::unique("lpui-shift".to_string()));
    ed.request_focus = true;
    let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
    let mut text = String::new();
    frame(&mut ed, &mut h, &v, &mut text, vec![]);
    frame(&mut ed, &mut h, &v, &mut text, vec![Event::Text("see [[tqs w".into())]);
    frame(&mut ed, &mut h, &v, &mut text, vec![]);
    // two arrows: on the third row, "three"
    frame(&mut ed, &mut h, &v, &mut text, vec![key(Key::ArrowDown)]);
    frame(&mut ed, &mut h, &v, &mut text, vec![key(Key::ArrowDown)]);
    assert_eq!(ed.assist.ext.picked_link(), Some(issue_link("three")));
    // a batch moves the rows, and Enter comes in the same frame: it writes the row that was looked at, not the one that is now at its place
    source.revision.store(1, Ordering::Relaxed);
    frame(&mut ed, &mut h, &v, &mut text, vec![key(Key::Enter)]);
    assert_eq!(text, format!("see {}", issue_link("three")), "the link of the row the person was on");
    link_prefix::unregister("lpui-shift");

    // the row is gone when Enter comes: nothing is written in that frame, and the list stays on its first row
    let source = Arc::new(Shifting { revision: std::sync::atomic::AtomicU64::new(0) });
    link_prefix::register("lpui-shift", SHOWN, "tqs", None, source.clone());
    let mut text = String::new();
    let mut ed = NoteEditor::new(egui::Id::unique("lpui-shift2".to_string()));
    ed.request_focus = true;
    frame(&mut ed, &mut h, &v, &mut text, vec![]);
    frame(&mut ed, &mut h, &v, &mut text, vec![Event::Text("see [[tqs w".into())]);
    frame(&mut ed, &mut h, &v, &mut text, vec![]);
    frame(&mut ed, &mut h, &v, &mut text, vec![key(Key::ArrowDown)]);
    source.revision.store(2, Ordering::Relaxed);
    frame(&mut ed, &mut h, &v, &mut text, vec![key(Key::Enter)]);
    assert_eq!(text, "see [[tqs w", "the row is gone: Enter wrote nothing, and made no new line either");
    assert!(ed.assist.ext.open && ed.assist.ext.sel == 0);
    frame(&mut ed, &mut h, &v, &mut text, vec![key(Key::Enter)]);
    assert_eq!(text, format!("see {}", issue_link("x")), "the next Enter writes the first row of what is listed now");
    link_prefix::unregister("lpui-shift");
}

/// A source that has no row yet: it is still searching.
struct Searching;

impl Source for Searching {
    fn list(&self, _typed: &str) -> Listing {
        Listing { header: "Test searching".into(), rows: vec![], hint: Some("Searching…".into()) }
    }

    fn revision(&self) -> u64 {
        0
    }
}

// spec: EXT-024
#[test]
fn ext_024_a_list_with_no_row_does_not_hold_enter() {
    let (v, _d) = vault_for_tests("lpui-none");
    link_prefix::register("lpui-none", SHOWN, "tqn", None, Arc::new(Searching));
    let mut ed = NoteEditor::new(egui::Id::unique("lpui-none".to_string()));
    ed.request_focus = true;
    let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
    let mut text = String::new();
    frame(&mut ed, &mut h, &v, &mut text, vec![]);
    frame(&mut ed, &mut h, &v, &mut text, vec![Event::Text("- see [[tqn zzzqq".into())]);
    frame(&mut ed, &mut h, &v, &mut text, vec![]);
    assert!(ed.assist.ext.open && ed.assist.ext.rows().count() == 0, "open, no row");
    frame(&mut ed, &mut h, &v, &mut text, vec![key(Key::Enter)]);
    assert_eq!(text, "- see [[tqn zzzqq\n- ");
    frame(&mut ed, &mut h, &v, &mut text, vec![]);
    assert!(!ed.assist.is_open(), "the list is closed");
    link_prefix::unregister("lpui-none");
}
