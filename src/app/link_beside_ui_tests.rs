//! The card beside the open list of a link source, in the whole window (#1625, EXT-466 to EXT-469), with a fixture add-on whose fake helper
//! answers `link/search` and `link/card`. What is counted is what the helper was asked; the rest before asking runs on egui's clock. The
//! registry of link sources is one for the whole run: each test has an add-on id and a letter of its own.

use super::super::Options;
use super::*;
use crate::extension::app::testkit::{with_manifest, Script};
use crate::ui_test_support::Headless;
use eframe::egui::{text::CCursor, text::CCursorRange, Event, Key, LayerId, Modifiers, Order, Pos2, Vec2};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::Arc;

/// An address of the fixture's server that has a card.
fn address(n: usize) -> String {
    format!("https://box.example.org/dcim/devices/{n}/")
}

/// What the card of the address `n` says in its title.
fn card(n: usize) -> String {
    format!("Card of {}", address(n))
}

fn hits(from: usize, to: usize) -> Value {
    json!({"hits": (from..=to).map(|n| json!({"title": format!("Thing {n}"), "kind": "Device", "url": address(n)})).collect::<Vec<_>>()})
}

struct W {
    app: ShaleApp,
    hl: Headless,
    script: Arc<Script>,
    addon: &'static str,
    letter: &'static str,
    _dirs: [test_dir::TestDir; 2],
}

impl W {
    /// A window on a note with a link that has a card, then an empty last line with the cursor, whose add-on finds `things` hits.
    fn new(addon: &'static str, letter: &'static str, things: usize) -> W {
        let tail = "\n[link_source]\nname = \"Fixture\"\nicon = \"server\"\ncard_paths = [\"/dcim/devices/{id}/\"]\n";
        let f = with_manifest(addon, addon, &format!("link_assist = \"{letter}\""), tail);
        for feature in [shale_source_protocol::feature::LINK_SOURCE, shale_source_protocol::feature::LINK_MORE] {
            f.script.features.lock().unwrap().push(feature.to_string());
        }
        f.script.answer(shale_source_protocol::LINK_SEARCH, vec![hits(1, things)]);
        let vault = test_dir::TestDir::new(&format!("link-beside-{addon}"));
        std::fs::write(vault.join("A.md"), format!("plain words\n\n{}\n\n", address(99))).unwrap();
        std::fs::write(vault.join(format!("{letter} rack plan.md")), "x\n").unwrap();
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(vault.to_path_buf()), view: None, keys: None }, false);
        app.addons_app = f.app;
        app.cfg.vim_mode = false;
        app.cfg.enabled_addons = vec![addon.to_string()];
        let account = json!({"accounts": [{"id": "a1", "name": "Work", "url": "https://box.example.org", "sync_on_start": false}]});
        app.cfg.addons.insert(addon.to_string(), account);
        app.open(Path::new("A.md"), false);
        app.focus_editor();
        let mut w = W { app, hl: Headless::new_held(), script: f.script, addon, letter, _dirs: [vault, f.dir] };
        w.hl.frames(&mut w.app, 4);
        let end = w.text().chars().count();
        w.cursor_at(end);
        w
    }

    fn cursor_at(&mut self, at: usize) {
        let id = self.app.tabbar.tabs[self.app.tabbar.active].editor.id;
        let mut state = egui::text_edit::TextEditState::load(self.hl.ctx(), id).unwrap_or_default();
        state.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(at))));
        state.store(self.hl.ctx(), id);
        self.hl.frames(&mut self.app, 4);
    }

    fn text(&self) -> String {
        self.app.notes[Path::new("A.md")].text.clone()
    }

    fn asked(&self) -> Vec<String> {
        self.script.seen(shale_source_protocol::LINK_CARD).iter().filter_map(|p| p.get("url").and_then(Value::as_str).map(str::to_string)).collect()
    }

    fn painted(&self, what: &str) -> bool {
        self.hl.text.iter().any(|(t, _)| t.contains(what))
    }

    fn until_that(&mut self, what: &str, holds: impl Fn(&W) -> bool) {
        let end = std::time::Instant::now() + test_dir::HANG_GUARD;
        while std::time::Instant::now() < end {
            self.hl.frames(&mut self.app, 1);
            if holds(self) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("not reached: {what}");
    }

    fn until(&mut self, what: &str) {
        self.until_that(what, |w| w.painted(what));
    }

    /// Types the letter of the add-on and a word, and waits for the first hit.
    fn type_query(&mut self) {
        let typed = format!("[[{} rack", self.letter);
        self.type_text(&typed);
        self.until("Thing 1");
    }

    fn type_text(&mut self, text: &str) {
        self.hl.frame(&mut self.app, vec![Event::Text(text.to_string())]);
    }

    /// One key, down and up: 0.1 s of egui's clock, less than the card's rest.
    fn press(&mut self, key: Key) {
        let event = |pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
        self.hl.frame(&mut self.app, vec![event(true)]);
        self.hl.frame(&mut self.app, vec![event(false)]);
    }

    fn move_to(&mut self, at: Pos2) {
        self.hl.frame(&mut self.app, vec![Event::PointerMoved(at)]);
    }

    /// A point on the row of the list that shows the hit `n`.
    fn row(&self, n: usize) -> Pos2 {
        let words = format!("Thing {n}  ");
        let at = self.hl.text.iter().find(|(t, _)| t.starts_with(&words)).expect("the row is drawn").1;
        at + Vec2::new(8.0, 6.0)
    }

    fn area(&self, id: egui::Id) -> egui::Rect {
        self.hl.ctx().memory(|m| m.area_rect(id)).expect("the area was drawn")
    }

    fn list(&self) -> egui::Rect {
        self.area(self.app.tabbar.tabs[self.app.tabbar.active].editor.assist.id.with("ext"))
    }
}

// spec: EXT-466
#[test]
fn ext_466_the_highlighted_hit_of_the_typed_list_has_its_card_beside_it() {
    let mut w = W::new("beside-typed", "qba", 3);
    w.type_query();
    w.until(&card(1));
    let beside = w.area(egui::Id::unique("link-beside"));
    assert!(!beside.intersects(w.list()), "{beside:?} {:?}", w.list());
    assert!(beside.left() >= w.list().right(), "right of the list in a wide window");
    w.press(Key::ArrowDown);
    w.hl.frames(&mut w.app, 1);
    assert!(!w.painted(&card(1)), "another row is highlighted");
    w.until(&card(2));
    assert_eq!(w.asked(), vec![address(1), address(2)]);
}

// spec: EXT-466
#[test]
fn ext_466_the_list_at_a_place_has_the_card_too_and_a_note_row_has_none() {
    let mut w = W::new("beside-place", "qbb", 1);
    w.app.open_link_list(w.addon);
    w.hl.frames(&mut w.app, 4);
    w.type_text("rack");
    w.until(&card(1));
    w.press(Key::Escape);
    w.script.answer(shale_source_protocol::LINK_SEARCH, vec![hits(1, 1)]);
    let typed = format!("[[{} rack", w.letter);
    w.type_text(&typed);
    w.until(&card(1));
    w.press(Key::ArrowDown);
    w.hl.frames(&mut w.app, 10);
    assert!(w.painted("rack plan") && !w.painted("Card of"), "the note below the hits has no card");
}

// spec: EXT-467
#[test]
fn ext_467_moving_over_ten_rows_asks_only_for_the_one_rested_on() {
    let mut w = W::new("beside-ten", "qbc", 10);
    w.type_query();
    for _ in 0..9 {
        w.press(Key::ArrowDown);
    }
    w.until(&card(10));
    w.hl.frames(&mut w.app, 20);
    assert_eq!(w.asked(), vec![address(10)]);
}

// spec: EXT-467
#[test]
fn ext_467_one_request_is_out_and_a_late_answer_is_not_shown_under_another_row() {
    let mut w = W::new("beside-one", "qbd", 3);
    w.type_query();
    // (the helper answers the first card request only when the gate opens)
    let (open, gate) = std::sync::mpsc::channel();
    *w.script.gate.lock().unwrap() = Some(gate);
    w.hl.frames(&mut w.app, 10);
    for _ in 0..2 {
        w.press(Key::ArrowDown);
        w.hl.frames(&mut w.app, 10);
    }
    open.send(()).unwrap();
    let mut under_another = false;
    let end = std::time::Instant::now() + test_dir::HANG_GUARD;
    while std::time::Instant::now() < end {
        w.hl.frames(&mut w.app, 1);
        under_another |= w.painted(&card(1));
        if w.painted(&card(3)) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(w.painted(&card(3)) && !under_another);
    assert_eq!(w.asked(), vec![address(1), address(3)], "nothing for the second row while the first was out");
    w.press(Key::ArrowUp);
    w.press(Key::ArrowUp);
    w.hl.frames(&mut w.app, 1);
    assert!(w.painted(&card(1)), "the late answer is in the cache");
}

// spec: EXT-467
#[test]
fn ext_467_a_failed_card_says_why_and_is_not_asked_again_while_the_list_is_open() {
    let mut w = W::new("beside-gone", "qbe", 2);
    w.script.answer(shale_source_protocol::LINK_CARD, vec![json!({"reason": "gone"})]);
    w.type_query();
    w.until("this key may not see it");
    w.press(Key::ArrowDown);
    w.until(&card(2));
    w.press(Key::ArrowUp);
    w.hl.frames(&mut w.app, 30);
    assert!(w.painted("this key may not see it"));
    assert_eq!(w.asked(), vec![address(1), address(2)]);
}

// spec: EXT-468
#[test]
fn ext_468_a_narrow_window_has_no_card() {
    let mut w = W::new("beside-narrow", "qbf", 2);
    w.hl.set_size(Vec2::new(460.0, 900.0));
    w.hl.frames(&mut w.app, 4);
    w.type_query();
    w.hl.frames(&mut w.app, 30);
    let list = w.list();
    assert!(460.0 - list.right() < 232.0 && list.left() < 232.0, "there is no room beside {list:?}");
    assert!(!w.painted("Card of"));
    assert!(w.asked().is_empty(), "nothing is asked for a card that is not shown");
    w.hl.set_size(Vec2::new(1500.0, 900.0));
    w.until(&card(1));
}

// spec: EXT-468
#[test]
fn ext_468_the_card_takes_no_click_and_goes_with_the_list() {
    let mut w = W::new("beside-close", "qbg", 2);
    w.type_query();
    w.until(&card(1));
    w.hl.frames(&mut w.app, 4);
    let middle = w.area(egui::Id::unique("link-beside")).center();
    let layer = LayerId::new(Order::Foreground, egui::Id::unique("link-beside"));
    assert_ne!(w.hl.ctx().layer_id_at(middle), Some(layer), "no pointer");
    let editor = w.app.tabbar.tabs[w.app.tabbar.active].editor.id;
    assert_eq!(w.hl.ctx().memory(|m| m.focused()), Some(editor), "no keyboard");
    w.press(Key::Escape);
    assert!(!w.painted("Thing 1") && !w.painted("Card of"), "gone in the same frame");
    w.script.answer(shale_source_protocol::LINK_SEARCH, vec![hits(1, 2)]);
    w.app.open_link_list(w.addon);
    w.hl.frames(&mut w.app, 4);
    w.type_text("rack");
    w.until(&card(1));
    w.press(Key::Enter);
    assert!(!w.painted("Card of"), "gone with the pick");
}

// spec: EXT-531
#[test]
fn ext_531_a_high_card_low_in_the_window_moves_up_and_ends_inside_it() {
    const HIGH: f32 = 560.0;
    let mut w = W::new("beside-low", "qbk", 2);
    let fields: Vec<Value> = (1..=14).map(|n| json!({"key": format!("f{n}"), "label": format!("Field {n}"), "text": "value"})).collect();
    w.script.answer(shale_source_protocol::LINK_CARD, vec![json!({"card": {"title": card(1), "kind": "Device", "fields": fields}})]);
    w.hl.set_size(Vec2::new(1500.0, HIGH));
    w.hl.frames(&mut w.app, 4);
    w.type_text(&"\n".repeat(14));
    w.hl.frames(&mut w.app, 4);
    w.type_query();
    w.until(&card(1));
    w.hl.frames(&mut w.app, 6);
    let (beside, list) = (w.area(egui::Id::unique("link-beside")), w.list());
    assert!(beside.top() < list.top(), "moved up: {beside:?} {list:?}");
    assert!(beside.bottom() <= HIGH - 8.0 + 1.0, "{beside:?}");
    assert!(!beside.intersects(list), "{beside:?} {list:?}");
}

// spec: EXT-468
#[test]
fn ext_468_the_pointers_link_preview_does_not_open_beside_the_list() {
    let mut w = W::new("beside-hover", "qbh", 2);
    let link = w.text().find("https").expect("the link");
    let end = w.text().chars().count();
    w.cursor_at(link + 3);
    let at = w.app.tabbar.tabs[w.app.tabbar.active].editor.caret_rect.expect("the caret").center();
    w.cursor_at(end);
    w.type_query();
    w.move_to(at);
    w.hl.frames(&mut w.app, 40);
    assert!(w.app.link_preview.open.is_none(), "not while the list is open");
    w.press(Key::Escape);
    w.move_to(at + Vec2::new(1.0, 0.0));
    w.hl.frames(&mut w.app, 40);
    assert!(w.app.link_preview.open.is_some(), "the same rest opens it without the list");
}

// spec: EXT-469
#[test]
fn ext_469_moving_the_pointer_over_a_row_highlights_it_and_enter_picks_it() {
    let mut w = W::new("beside-pointer", "qbi", 3);
    w.type_query();
    w.hl.frames(&mut w.app, 10);
    let row = w.row(2);
    w.move_to(row - Vec2::new(4.0, 0.0));
    w.move_to(row);
    w.until(&card(2));
    w.press(Key::Enter);
    assert!(w.text().contains(&format!("[Thing 2]({})", address(2))), "{}", w.text());
}

// spec: EXT-469
#[test]
fn ext_469_a_resting_pointer_changes_nothing_as_rows_arrive_and_scroll() {
    let mut w = W::new("beside-resting", "qbj", 20);
    w.type_query();
    w.hl.frames(&mut w.app, 10);
    let row = w.row(2);
    w.move_to(row - Vec2::new(4.0, 0.0));
    w.move_to(row);
    w.hl.frames(&mut w.app, 2);
    // the rows slide under the pointer: the keys say which is highlighted
    for _ in 0..10 {
        w.press(Key::ArrowDown);
    }
    w.until(&card(12));
    // new rows arrive under it: the first one is highlighted
    w.script.answer(shale_source_protocol::LINK_SEARCH, vec![hits(31, 50)]);
    w.type_text("s");
    w.until("Thing 31");
    w.hl.frames(&mut w.app, 10);
    w.press(Key::Enter);
    assert!(w.text().contains(&format!("[Thing 31]({})", address(31))), "{}", w.text());
}

// spec: EXT-468
#[test]
fn ext_468_the_list_only_grows_while_open_so_the_card_keeps_its_side() {
    let mut w = W::new("beside-grow", "qbm", 1);
    let titles = ["a.jpg", "Thing 2 in the far corner of the long hall beside the second door.jpg", "c.jpg"];
    let found: Vec<Value> = titles.iter().enumerate().map(|(n, t)| json!({"title": t, "url": address(n + 1), "file": true})).collect();
    w.script.answer(shale_source_protocol::LINK_SEARCH, (0..4).map(|_| json!({"hits": found})).collect());
    w.hl.set_size(Vec2::new(1500.0, 900.0));
    let typed = format!("[[{} rack", w.letter);
    w.type_text(&typed);
    w.until("a.jpg");
    // (the rows on Download say what will be saved, after the words of the highlighted one)
    for pressed in [true, false] {
        let event = Event::Key { key: Key::L, physical_key: None, pressed, repeat: false, modifiers: Modifiers::ALT | Modifiers::SHIFT };
        w.hl.frame(&mut w.app, vec![event]);
    }
    w.hl.frames(&mut w.app, 4);
    let (narrow, mut widest) = (w.list().width(), w.list().width());
    let mut side = None;
    for key in [Key::ArrowDown, Key::ArrowDown, Key::ArrowUp, Key::ArrowUp] {
        w.press(key);
        w.hl.frames(&mut w.app, 12);
        let list = w.list();
        assert!(list.width() >= widest - 0.5, "it got narrower: {} after {widest}", list.width());
        widest = widest.max(list.width());
        if list.width() > narrow + 20.0 {
            let right = w.area(egui::Id::unique("link-beside")).left() >= list.right();
            assert_eq!(*side.get_or_insert(right), right, "the card changed sides");
        }
    }
    assert!(side.is_some(), "the long row widened the list: {narrow} {widest}");
    // typing on: while the new words are looked for there are no rows, and the list keeps its width
    w.type_text("s");
    for _ in 0..12 {
        w.hl.frames(&mut w.app, 1);
        assert!(w.list().width() >= widest - 0.5, "it got narrower: {} after {widest}", w.list().width());
    }
    // closed and opened again for other words it starts at its own width
    w.press(Key::Escape);
    w.type_text("\n[[");
    w.type_text(&format!("{} shed", w.letter));
    w.until("a.jpg");
    assert!(w.list().width() < widest - 20.0, "{} {widest}", w.list().width());
}

// spec: EXT-468
#[test]
fn ext_468_a_window_narrower_than_the_kept_width_keeps_the_list_inside() {
    let mut w = W::new("beside-shrink", "qbn", 1);
    let title = "Thing 1 in the far corner of the long hall beside the second door";
    w.script.answer(shale_source_protocol::LINK_SEARCH, vec![json!({"hits": [{"title": title, "url": address(1)}, {"title": "b", "url": address(2)}]})]);
    w.hl.set_size(Vec2::new(1500.0, 900.0));
    let typed = format!("[[{} rack", w.letter);
    w.type_text(&typed);
    w.until(title);
    w.hl.frames(&mut w.app, 4);
    let wide = w.list().width();
    // the rows are gone (the typed text finds nothing long any more), the window becomes narrower than the list was
    w.script.answer(shale_source_protocol::LINK_SEARCH, vec![json!({"hits": [{"title": "b", "url": address(2)}]})]);
    w.type_text("x");
    w.until_that("the short row", |w| !w.painted(title));
    assert!(w.list().width() >= wide - 0.5, "typing more does not narrow it");
    w.hl.set_size(Vec2::new(wide - 20.0, 900.0));
    w.hl.frames(&mut w.app, 6);
    let list = w.list();
    // (half a pixel: the window moves an area that is too far right in whole pixels)
    assert!(list.width() < wide - 20.0 && list.right() <= wide - 19.5 && list.left() >= 0.0, "{list:?} in {}", wide - 20.0);
}

// spec: DEV-240
#[test]
fn dev_240_no_layout_faults_in_a_high_card_beside_the_list() {
    const HIGH: f32 = 560.0;
    let mut w = W::new("beside-layout", "qbl", 2);
    crate::layout_check::CONDITIONS[0].apply(&mut w.app, w.hl.ctx());
    let fields: Vec<Value> = (1..=14).map(|n| json!({"key": format!("f{n}"), "label": format!("Field {n}"), "text": "value"})).collect();
    w.script.answer(shale_source_protocol::LINK_CARD, vec![json!({"card": {"title": card(1), "kind": "Device", "fields": fields}})]);
    w.hl.set_size(Vec2::new(1500.0, HIGH));
    w.hl.frames(&mut w.app, 4);
    w.type_text(&"\n".repeat(14));
    w.hl.frames(&mut w.app, 4);
    w.type_query();
    w.until(&card(1));
    w.hl.frames(&mut w.app, 6);
    let out = w.hl.frame(&mut w.app, vec![]);
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(1500.0, HIGH));
    let mut look = crate::layout_check::Look::default();
    look.frame("card beside a link list", "usual width, 560 high", w.hl.ctx(), &out, screen, &[]);
    look.finish();
}
