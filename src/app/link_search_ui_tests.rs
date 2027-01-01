//! The list of a link source that asks its server, in the whole window (#1584, EXT-431, EXT-435, EXT-436, EXT-448), with a fixture add-on
//! whose fake helper answers `link/search`. What is counted is what the helper was asked. The registry of link sources is one for the whole
//! run: each test has an add-on id and a letter of its own.

use super::super::Options;
use super::*;
use crate::extension::app::testkit::{with_manifest, Script};
use crate::ui_test_support::Headless;
use eframe::egui::{text::CCursor, text::CCursorRange, Event, Key, Modifiers};
use serde_json::{json, Value};
use std::path::Path;

const BEFORE: &str = "plain words\n\n";
const URL: &str = "https://box.example.org/dcim/devices/1/";

/// Runs `step` until it holds, for at most the guard against a hang; fails naming `what` after that.
fn steps_until(what: &str, mut step: impl FnMut() -> bool) {
    let end = std::time::Instant::now() + test_dir::HANG_GUARD;
    while std::time::Instant::now() < end {
        if step() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("not reached: {what}");
}

struct W {
    app: ShaleApp,
    hl: Headless,
    script: Arc<Script>,
    addon: &'static str,
    _dirs: [test_dir::TestDir; 2],
}

impl W {
    fn new(addon: &'static str, letter: &str) -> W {
        let tail = "\n[link_source]\nname = \"Fixture\"\nicon = \"server\"\n";
        let f = with_manifest(addon, addon, &format!("link_assist = \"{letter}\""), tail);
        f.script.features.lock().unwrap().push(shale_source_protocol::feature::LINK_SOURCE.to_string());
        let vault = test_dir::TestDir::new(&format!("link-search-{addon}"));
        std::fs::write(vault.join("A.md"), BEFORE).unwrap();
        std::fs::write(vault.join(format!("{letter} rack plan.md")), "x\n").unwrap();
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(vault.to_path_buf()), view: None, keys: None }, false);
        app.addons_app = f.app;
        app.cfg.vim_mode = false;
        app.cfg.enabled_addons = vec![addon.to_string()];
        let account = json!({"accounts": [{"id": "a1", "name": "Work", "url": "https://box.example.org", "sync_on_start": false}]});
        app.cfg.addons.insert(addon.to_string(), account);
        app.open(Path::new("A.md"), false);
        app.focus_editor();
        let mut w = W { app, hl: Headless::new_held(), script: f.script, addon, _dirs: [vault, f.dir] };
        w.hl.frames(&mut w.app, 4);
        w.cursor_at_end();
        w
    }

    fn cursor_at_end(&mut self) {
        let end = self.text().chars().count();
        let id = self.app.tabbar.tabs[self.app.tabbar.active].editor.id;
        let mut state = egui::text_edit::TextEditState::load(self.hl.ctx(), id).unwrap_or_default();
        state.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(end))));
        state.store(self.hl.ctx(), id);
        self.hl.frames(&mut self.app, 4);
    }

    fn text(&self) -> String {
        self.app.notes[Path::new("A.md")].text.clone()
    }

    /// The text without the `created:` and `modified:` that a save adds (VAULT-045): a slow machine autosaves between two steps of a test,
    /// a fast one does not (DEV-130).
    fn body(&self) -> String {
        crate::note_props::unstamped(&self.text())
    }

    fn asked(&self) -> Vec<String> {
        self.script.seen(shale_source_protocol::LINK_SEARCH).iter().filter_map(|p| p.get("query").and_then(Value::as_str).map(str::to_string)).collect()
    }

    fn type_text(&mut self, text: &str) {
        self.hl.frame(&mut self.app, vec![Event::Text(text.to_string())]);
        self.hl.frames(&mut self.app, 3);
    }

    fn press(&mut self, key: Key, modifiers: Modifiers) {
        let event = |pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers };
        self.hl.frame(&mut self.app, vec![event(true)]);
        self.hl.frame(&mut self.app, vec![event(false)]);
        self.hl.frames(&mut self.app, 3);
    }

    fn painted(&self, what: &str) -> bool {
        self.hl.text.iter().any(|(t, _)| t.contains(what))
    }

    fn until(&mut self, what: &str) {
        steps_until(what, || {
            self.hl.frames(&mut self.app, 1);
            self.painted(what)
        });
    }
}

// spec: EXT-431, EXT-435
#[test]
fn ext_435_the_typed_list_asks_once_and_a_pick_writes_a_web_link() {
    let mut w = W::new("search-typed", "qsa");
    w.type_text("[[qsa rack");
    w.until("Hit for rack");
    assert_eq!(w.asked(), ["rack"]);
    w.press(Key::Enter, Modifiers::NONE);
    assert_eq!(w.body(), format!("{BEFORE}[Hit for rack]({URL})"));
}

// spec: EXT-436
#[test]
fn ext_436_a_note_whose_name_begins_with_the_typed_text_stands_below_the_hits_and_is_there_offline() {
    let mut w = W::new("search-notes", "qsb");
    w.script.answer(shale_source_protocol::LINK_SEARCH, vec![json!({"hits": [{"title": "", "url": URL}]})]);
    w.type_text("[[qsb rack");
    w.until("The search failed");
    assert!(w.painted("qsb rack plan"));
    w.press(Key::Enter, Modifiers::NONE);
    assert_eq!(w.body(), format!("{BEFORE}[[qsb rack plan]]"));
}

// spec: EXT-444, EXT-448, IMM-011, NBX-010
#[test]
fn ext_448_the_opened_list_of_an_add_on_searches_and_one_undo_takes_the_pick_back() {
    let mut w = W::new("search-opened", "qsc");
    w.app.open_link_list("search-opened");
    w.hl.frames(&mut w.app, 4);
    w.type_text("switch");
    w.until("Hit for switch");
    assert_eq!(w.body(), BEFORE, "nothing is written before the pick");
    w.press(Key::Enter, Modifiers::NONE);
    assert_eq!(w.body(), format!("{BEFORE}[Hit for switch]({URL})"));
    w.press(Key::Z, Modifiers::COMMAND);
    assert_eq!(w.body(), BEFORE);
}

// spec: EXT-448
#[test]
fn ext_448_a_switched_off_add_on_has_no_list_and_its_text_is_a_note_name_again() {
    let mut w = W::new("search-off", "qsd");
    assert_eq!(crate::link_prefix::prefix_of("search-off").as_deref(), Some("qsd"));
    w.app.cfg.enabled_addons.clear();
    w.hl.frames(&mut w.app, 2);
    assert_eq!(crate::link_prefix::prefix_of("search-off"), None);
    w.type_text("[[qsd rack");
    w.until("qsd rack plan");
    assert!(w.asked().is_empty() && !w.painted("Fixture"));
}

/// A hit with a small picture, of the device `n` of the fixture's server.
fn pictured(n: usize) -> Value {
    json!({"title": format!("Thing {n}"), "kind": "Picture", "url": format!("https://box.example.org/dcim/devices/{n}/"), "picture": true})
}

impl W {
    /// A window whose add-on also lists `link-picture` and whose next searches find `things` hits with a picture.
    fn with_pictures(addon: &'static str, letter: &str, searches: &[usize]) -> W {
        let w = W::new(addon, letter);
        w.script.features.lock().unwrap().push(shale_source_protocol::feature::LINK_PICTURE.to_string());
        let answers = searches.iter().map(|things| json!({"hits": (1..=*things).map(pictured).collect::<Vec<_>>()})).collect();
        w.script.answer(shale_source_protocol::LINK_SEARCH, answers);
        w
    }

    fn pictures_asked(&self) -> Vec<String> {
        self.script.seen(shale_source_protocol::LINK_PICTURE).iter().filter_map(|p| p.get("url").and_then(Value::as_str).map(str::to_string)).collect()
    }

    /// Where the row of the list that holds `what` begins: the list is painted last, after the file tree with the same note.
    fn left_of(&self, what: &str) -> Option<f32> {
        self.hl.text.iter().rfind(|(t, _)| t.contains(what)).map(|(_, at)| at.x)
    }

    /// Frames until the row that holds `what` has no place for a picture: it begins where the note's row does.
    fn until_text_row(&mut self, what: &str) {
        let note = format!("{} rack plan", crate::link_prefix::prefix_of(self.addon).expect("a letter"));
        steps_until("the row to be a text row", || {
            self.hl.frames(&mut self.app, 1);
            self.left_of(what).is_some() && self.left_of(what) == self.left_of(&note)
        });
    }

    /// Frames until `n` pictures were asked for.
    fn until_asked(&mut self, n: usize) {
        steps_until("the picture requests", || {
            self.hl.frames(&mut self.app, 1);
            self.pictures_asked().len() >= n
        });
    }

    /// The files below the add-on's data folder and the vault, the vault's own `.shale` aside.
    fn files(&self) -> Vec<std::path::PathBuf> {
        fn walk(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
            for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                match entry.path() {
                    path if path.file_name().is_some_and(|n| n == ".shale") => {}
                    path if path.is_dir() => walk(&path, out),
                    path => out.push(path),
                }
            }
        }
        let mut out = Vec::new();
        for dir in &self._dirs {
            walk(dir, &mut out);
        }
        out.sort();
        out
    }
}

// spec: EXT-457
#[test]
fn ext_457_an_add_on_without_the_feature_is_never_asked_for_a_picture_and_its_rows_are_text_rows() {
    let mut w = W::new("search-no-picture", "qse");
    w.script.answer(shale_source_protocol::LINK_SEARCH, vec![json!({"hits": [pictured(1)]})]);
    w.type_text("[[qse rack");
    w.until("Thing 1");
    w.until_text_row("Thing 1");
    assert!(w.pictures_asked().is_empty());
}

// spec: EXT-457
#[test]
fn ext_457_an_answer_over_the_limit_or_not_base64_leaves_a_text_row() {
    let mut w = W::with_pictures("search-bad-picture", "qsf", &[2]);
    let over = "A".repeat((shale_source_protocol::MAX_LINK_PICTURE / 3 + 2) * 4);
    w.script.answer(shale_source_protocol::LINK_PICTURE, vec![json!({"data_base64": "not base64!"}), json!({"data_base64": over})]);
    w.type_text("[[qsf rack");
    w.until_asked(2);
    w.until_text_row("Thing 1");
    assert_eq!(w.pictures_asked().len(), 2, "once each");
}

// spec: EXT-458
#[test]
fn ext_458_each_drawn_row_is_asked_once_and_the_rows_keep_their_words_and_their_pick() {
    let mut w = W::with_pictures("search-pictures", "qsg", &[3]);
    w.type_text("[[qsg rack");
    w.until("Thing 3");
    let files = w.files();
    w.until_asked(3);
    w.hl.frames(&mut w.app, 8);
    let (thing, note) = (w.left_of("Thing 1").expect("the row"), w.left_of("qsg rack plan").expect("the note's row"));
    assert!(thing >= note + 40.0, "a place before the words: {thing} {note}");
    w.press(Key::Escape, Modifiers::NONE);
    w.app.open_link_list("search-pictures");
    w.hl.frames(&mut w.app, 4);
    w.type_text("rack");
    w.until("Thing 3");
    w.hl.frames(&mut w.app, 40);
    assert_eq!(w.pictures_asked().len(), 3, "kept in memory");
    assert_eq!(w.files(), files, "nothing is written");
    let words = "Thing 1 · Picture";
    w.hl.find_label_topmost(&mut w.app, words);
    w.press(Key::Enter, Modifiers::NONE);
    assert!(w.text().contains("[Thing 1](https://box.example.org/dcim/devices/1/)"), "{}", w.text());
}

// spec: EXT-458
#[test]
fn ext_458_a_key_that_may_not_ends_the_picture_requests_of_its_account() {
    let mut w = W::with_pictures("search-forbidden", "qsh", &[4, 1]);
    let refuse = json!({"refuse": shale_source_protocol::LINK_FILE_FORBIDDEN});
    w.script.answer(shale_source_protocol::LINK_PICTURE, vec![refuse.clone(), refuse]);
    w.type_text("[[qsh rack");
    w.until_asked(1);
    w.until_text_row("Thing 1");
    let asked = w.pictures_asked().len();
    assert!(asked <= 2, "at most two were out: {asked}");
    w.type_text(" p");
    steps_until("the second search", || {
        w.hl.frames(&mut w.app, 1);
        w.asked().len() == 2
    });
    w.until("Thing 1");
    w.until_text_row("Thing 1");
    assert_eq!(w.pictures_asked().len(), asked);
}

// spec: EXT-459
#[test]
fn ext_459_a_changed_account_and_a_switched_off_add_on_drop_the_pictures() {
    let mut w = W::with_pictures("search-dropped", "qsi", &[1, 1, 1]);
    w.type_text("[[qsi rack");
    w.until_asked(1);
    w.press(Key::Escape, Modifiers::NONE);
    let account = json!({"accounts": [{"id": "a1", "name": "Work 2", "url": "https://box.example.org", "sync_on_start": false}]});
    w.app.cfg.addons.insert("search-dropped".to_string(), account);
    w.hl.frames(&mut w.app, 4);
    w.app.open_link_list("search-dropped");
    w.hl.frames(&mut w.app, 4);
    w.type_text("rack");
    w.until_asked(2);
    w.press(Key::Escape, Modifiers::NONE);
    w.app.cfg.enabled_addons.clear();
    w.hl.frames(&mut w.app, 4);
    w.app.cfg.enabled_addons = vec!["search-dropped".to_string()];
    w.hl.frames(&mut w.app, 4);
    w.app.open_link_list("search-dropped");
    w.hl.frames(&mut w.app, 4);
    w.type_text("rack");
    w.until_asked(3);
}

/// The pages of a paged add-on: hits `from..=to` and the cursor of the next one.
fn paged_hits(from: usize, to: usize, next: Option<&str>) -> Value {
    let mut answer = json!({"hits": (from..=to).map(pictured).collect::<Vec<_>>()});
    if let Some(next) = next {
        answer["next"] = json!(next);
    }
    answer
}

impl W {
    /// A window whose add-on lists `link-more` and `link-picture` and answers its searches with `pages`.
    fn paged(addon: &'static str, letter: &str, pages: Vec<Value>) -> W {
        let w = W::new(addon, letter);
        for feature in [shale_source_protocol::feature::LINK_MORE, shale_source_protocol::feature::LINK_PICTURE] {
            w.script.features.lock().unwrap().push(feature.to_string());
        }
        w.script.answer(shale_source_protocol::LINK_SEARCH, pages);
        w
    }

    /// The cursor and the limit of every search asked.
    fn cursors(&self) -> Vec<(String, u64)> {
        let seen = self.script.seen(shale_source_protocol::LINK_SEARCH);
        seen.iter().map(|p| (p.get("cursor").and_then(Value::as_str).unwrap_or("none").to_string(), p["limit"].as_u64().unwrap_or(0))).collect()
    }

    fn shows(&self, n: usize) -> bool {
        let words = format!("Thing {n}  ");
        self.hl.text.iter().any(|(t, _)| t.starts_with(&words))
    }

    fn down(&mut self, times: usize) {
        for _ in 0..times {
            self.press(Key::ArrowDown, Modifiers::NONE);
        }
    }
}

// spec: EXT-461, EXT-463
#[test]
fn ext_461_the_arrow_keys_bring_the_further_pages_and_a_row_of_one_can_be_picked() {
    let mut w = W::paged("search-paged", "qsp", vec![paged_hits(1, 20, Some("p2")), paged_hits(21, 40, None)]);
    w.type_text("[[qsp rack");
    w.until("More results");
    assert!(w.shows(1) && w.shows(8) && !w.shows(10), "eight rows in sight");
    w.hl.frames(&mut w.app, 20);
    assert_eq!(w.cursors(), [(String::new(), 20)], "nothing further while the list rests");
    w.down(14);
    assert_eq!(w.cursors().len(), 1, "row 15 of 20 is not near the end");
    w.down(2);
    steps_until("the second page", || {
        w.hl.frames(&mut w.app, 1);
        w.cursors().len() == 2 && !w.painted("Loading more")
    });
    assert_eq!(w.cursors()[1], ("p2".to_string(), 20));
    assert!(w.shows(17), "the chosen row stays in sight");
    // rows that were never in sight ask nothing, however slow the machine is ("at rest" is the real clock, so rows passed may ask on a
    // slow one; that they ask nothing before the rest is ext_458_no_picture_is_asked_before_the_list_came_to_rest, with a given clock).
    // At most nine rows are in sight, so with row 22 chosen none below row 30 ever was.
    // the break: in `draw_source_rows` of link_prefix.rs, also call `self.pictures(ui.ctx(), 0..rows);`
    let picture = |n: usize| format!("https://box.example.org/dcim/devices/{n}/");
    w.down(5);
    steps_until("the picture of row 22", || {
        w.hl.frames(&mut w.app, 1);
        w.pictures_asked().contains(&picture(22))
    });
    for _ in 0..40 {
        w.hl.frames(&mut w.app, 1);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let asked = w.pictures_asked();
    assert!((31..=40).all(|n| !asked.contains(&picture(n))), "a row that was never in sight asked: {asked:?}");
    w.down(18);
    assert!(w.shows(40) && w.painted("These are all results."));
    assert_eq!(w.cursors().len(), 2);
    w.press(Key::Enter, Modifiers::NONE);
    assert_eq!(w.body(), format!("{BEFORE}[Thing 40](https://box.example.org/dcim/devices/40/)"));
}

// spec: EXT-458, EXT-463
#[test]
fn ext_463_only_the_rows_in_sight_ask_for_a_picture() {
    let mut w = W::paged("search-sight", "qsq", vec![paged_hits(1, 20, None)]);
    w.type_text("[[qsq rack");
    w.until_asked(8);
    w.hl.frames(&mut w.app, 20);
    assert!(w.pictures_asked().len() <= 9, "{:?}", w.pictures_asked());
}

// spec: EXT-461
#[test]
fn ext_461_the_wheel_over_the_list_brings_the_next_page() {
    let mut w = W::paged("search-wheel", "qsr", vec![paged_hits(1, 20, Some("p2")), paged_hits(21, 40, None)]);
    w.type_text("[[qsr rack");
    w.until("More results");
    let at = w.hl.text.iter().find(|(t, _)| t.starts_with("Thing 2  ")).map(|(_, at)| *at).expect("a row");
    let wheel = |w: &mut W| {
        let delta = eframe::egui::vec2(0.0, -200.0);
        let turn = Event::MouseWheel { unit: eframe::egui::MouseWheelUnit::Point, delta, modifiers: Modifiers::NONE, phase: eframe::egui::TouchPhase::Move, source: eframe::egui::MouseWheelSource::Wheel };
        w.hl.frame(&mut w.app, vec![Event::PointerMoved(at + eframe::egui::vec2(4.0, 4.0)), turn]);
        w.hl.frames(&mut w.app, 20);
    };
    wheel(&mut w);
    assert_eq!(w.cursors().len(), 1, "the first turn is not near the end");
    // (each turn runs 21 frames: a bound of its own)
    for _ in 0..40 {
        wheel(&mut w);
        if w.cursors().len() == 2 {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("no second page after 40 turns of the wheel");
}

// spec: EXT-461
#[test]
fn ext_461_the_last_line_of_a_short_list_is_pressed_for_the_next_page() {
    let mut w = W::paged("search-press", "qst", vec![paged_hits(1, 3, Some("p2")), paged_hits(4, 6, None)]);
    w.type_text("[[qst rack");
    w.until("More results");
    let at = w.hl.text.iter().find(|(t, _)| t.starts_with("More results")).map(|(_, at)| *at + eframe::egui::vec2(4.0, 4.0)).expect("the line");
    let button = |pressed| Event::PointerButton { pos: at, button: eframe::egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    for event in [Event::PointerMoved(at), button(true), button(false)] {
        w.hl.frame(&mut w.app, vec![event]);
    }
    w.until("Thing 6  ");
    assert_eq!(w.cursors().len(), 2);
}

// spec: EXT-461
#[test]
fn ext_461_the_wheel_over_a_short_list_brings_the_next_page() {
    let mut w = W::paged("search-short", "qsu", vec![paged_hits(1, 3, Some("p2")), paged_hits(4, 6, None)]);
    w.type_text("[[qsu rack");
    w.until("More results");
    let at = w.hl.text.iter().find(|(t, _)| t.starts_with("Thing 2  ")).map(|(_, at)| *at + eframe::egui::vec2(4.0, 4.0)).expect("a row");
    let delta = eframe::egui::vec2(0.0, -200.0);
    let turn = Event::MouseWheel { unit: eframe::egui::MouseWheelUnit::Point, delta, modifiers: Modifiers::NONE, phase: eframe::egui::TouchPhase::Move, source: eframe::egui::MouseWheelSource::Wheel };
    w.hl.frame(&mut w.app, vec![Event::PointerMoved(at), turn]);
    w.until("Thing 6  ");
    assert_eq!(w.cursors().len(), 2);
}

impl W {
    /// One gesture of the wheel over the row of `Thing 2`: a turn in each of `frames` frames, with no rest between them.
    fn gesture(&mut self, at: eframe::egui::Pos2, frames: usize) {
        for _ in 0..frames {
            let delta = eframe::egui::vec2(0.0, -400.0);
            let turn = Event::MouseWheel { unit: eframe::egui::MouseWheelUnit::Point, delta, modifiers: Modifiers::NONE, phase: eframe::egui::TouchPhase::Move, source: eframe::egui::MouseWheelSource::Wheel };
            self.hl.frame(&mut self.app, vec![Event::PointerMoved(at), turn]);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    /// Where the row of `Thing 2` is.
    fn second_row(&self) -> eframe::egui::Pos2 {
        let at = self.hl.text.iter().find(|(t, _)| t.starts_with("Thing 2  ")).map(|(_, at)| *at).expect("a row");
        at + eframe::egui::vec2(4.0, 4.0)
    }
}

/// One gesture over `after`, the answers to every page after the first, sends one request; the next gesture sends one more.
fn one_request_a_gesture(addon: &'static str, letter: &str, after: Value) {
    let mut pages = vec![paged_hits(1, 20, Some("p2"))];
    pages.extend((3..40).map(|n| {
        let mut page = after.clone();
        page["next"] = json!(format!("p{n}"));
        page
    }));
    let mut w = W::paged(addon, letter, pages);
    w.type_text(&format!("[[{letter} rack"));
    w.until("More results");
    let at = w.second_row();
    w.gesture(at, 60);
    w.hl.frames(&mut w.app, 20);
    assert_eq!(w.cursors().len(), 2, "one gesture, one request");
    w.gesture(at, 1);
    steps_until("the request of the next gesture", || {
        w.hl.frames(&mut w.app, 1);
        w.cursors().len() == 3
    });
}

// spec: EXT-461
#[test]
fn ext_461_one_gesture_sends_one_request_for_pages_that_bring_nothing_new() {
    one_request_a_gesture("search-twice", "qsv", paged_hits(1, 20, None));
}

// spec: EXT-461
#[test]
fn ext_461_one_gesture_sends_one_request_when_the_page_fails() {
    one_request_a_gesture("search-failing", "qsw", json!({"hits": [{"title": "", "url": URL}]}));
}

// spec: EXT-461
#[test]
fn ext_461_one_long_gesture_goes_on_through_pages_with_new_rows() {
    let pages = vec![paged_hits(1, 20, Some("p2")), paged_hits(21, 40, Some("p3")), paged_hits(41, 60, None)];
    let mut w = W::paged("search-long", "qsx", pages);
    w.type_text("[[qsx rack");
    w.until("More results");
    let at = w.second_row();
    for _ in 0..40 {
        w.gesture(at, 5);
        if w.shows(60) {
            break;
        }
    }
    assert!(w.shows(60), "the last row of the third page is reached without a rest");
    assert_eq!(w.cursors().len(), 3);
}

// spec: EXT-461
#[test]
fn ext_461_an_add_on_without_the_feature_is_asked_and_listed_as_before() {
    let mut w = W::new("search-unpaged", "qss");
    w.script.answer(shale_source_protocol::LINK_SEARCH, vec![paged_hits(1, 20, Some("p2"))]);
    w.type_text("[[qss rack");
    w.until("Thing 8");
    w.down(12);
    let seen = w.script.seen(shale_source_protocol::LINK_SEARCH);
    assert_eq!(seen.len(), 1);
    assert_eq!((seen[0].get("cursor"), seen[0]["limit"].as_u64()), (None, Some(8)));
    assert!(!w.painted("Thing 9  ") && !w.painted("More results"));
}
