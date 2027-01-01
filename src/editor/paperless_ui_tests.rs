//! The `[[d ` list of Paperless documents typed into the real editor (DMS-031, DMS-034, DMS-036 to DMS-038, #969). The debounce, the
//! stale answers and the cache are `dms/completion_tests.rs`.

use super::tests::{vault_for_tests, Harness};
use super::*;
use crate::dms::client::Page;
use crate::dms::completion::{Backend, Row};
use egui::Event;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

const REL: &str = "Start here.md";

fn key(key: Key) -> Event {
    Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers: Modifiers::NONE }
}

fn row(id: u64, title: &str, detail: &str) -> Row {
    Row { id, title: title.into(), detail: detail.into() }
}

/// An editor with focus whose Paperless server answers `backend`.
fn setup(tag: &str, backend: Option<Backend>) -> (NoteEditor, Harness, Vault, test_dir::TestDir, String) {
    let (v, d) = vault_for_tests(tag);
    let mut ed = NoteEditor::new(egui::Id::unique(tag.to_string()));
    ed.request_focus = true;
    if let Some(b) = backend {
        ed.assist.dms.set_server("https://paperless.example", "d", b);
    }
    let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
    let mut text = String::new();
    h.frame(&mut ed, &mut text, &v, Path::new(REL), vec![]);
    (ed, h, v, d, text)
}

fn frame(ed: &mut NoteEditor, h: &mut Harness, v: &Vault, text: &mut String, events: Vec<Event>) {
    h.frame(ed, text, v, Path::new(REL), events);
}

/// Type `typed`, then frame until the search of the debounce is answered (DEV-058: until the condition, with a bound).
fn type_and_wait(ed: &mut NoteEditor, h: &mut Harness, v: &Vault, text: &mut String, typed: &str, done: impl Fn(&NoteEditor) -> bool) {
    frame(ed, h, v, text, vec![Event::Text(typed.into())]);
    let end = std::time::Instant::now() + test_dir::HANG_GUARD;
    while !done(ed) {
        assert!(std::time::Instant::now() < end, "the list did not come: {:?}", h.texts);
        frame(ed, h, v, text, vec![]);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    frame(ed, h, v, text, vec![]);
}

fn two_rows() -> (Backend, Arc<AtomicUsize>) {
    let calls = Arc::new(AtomicUsize::new(0));
    let c = calls.clone();
    let backend: Backend = Arc::new(move |_, _| {
        c.fetch_add(1, Ordering::SeqCst);
        Ok(last(vec![row(11, "Rechnung [Strom] <b>**fett**</b>", "2026-03-05 · ACME"), row(12, "Rechnung Gas", "")]))
    });
    (backend, calls)
}

/// A page with nothing after it.
fn last(items: Vec<Row>) -> Page<Row> {
    Page { items, more: false }
}

fn shown(h: &Harness, what: &str) -> bool {
    h.texts.iter().any(|t| t.contains(what))
}

// spec: DMS-034
// spec: DMS-038
#[test]
fn dms_034_the_list_has_a_paperless_header_and_the_rows_and_shows_the_servers_words_as_plain_text() {
    let (backend, _) = two_rows();
    let (mut ed, mut h, v, _d, mut text) = setup("dms34", Some(backend));
    type_and_wait(&mut ed, &mut h, &v, &mut text, "see [[d rech", |e| !e.assist.dms.rows.is_empty());
    assert!(ed.assist.is_open() && !ed.assist.ac_active, "the notes' list is not open beside it");
    assert!(shown(&h, "Paperless"), "the header: {:?}", h.texts);
    assert!(shown(&h, "Rechnung [Strom] <b>**fett**</b>") && shown(&h, "Rechnung Gas"), "the titles as text, markup and all: {:?}", h.texts);
    assert!(shown(&h, "2026-03-05 · ACME"), "the details: {:?}", h.texts);
    assert_eq!(text, "see [[d rech", "nothing was written");
}

// spec: DMS-037
// spec: DMS-034
#[test]
fn dms_037_enter_picks_the_selected_document_and_writes_a_plain_link() {
    let (backend, _) = two_rows();
    let (mut ed, mut h, v, _d, mut text) = setup("dms37", Some(backend));
    type_and_wait(&mut ed, &mut h, &v, &mut text, "see [[d rech", |e| !e.assist.dms.rows.is_empty());
    frame(&mut ed, &mut h, &v, &mut text, vec![key(Key::ArrowDown)]);
    frame(&mut ed, &mut h, &v, &mut text, vec![]);
    frame(&mut ed, &mut h, &v, &mut text, vec![key(Key::Enter)]);
    assert_eq!(text, "see [Rechnung Gas](https://paperless.example/documents/12/details)");
    frame(&mut ed, &mut h, &v, &mut text, vec![]);
    assert!(!ed.assist.is_open(), "the list is closed after a pick");
    // the first row, with the label cleaned of brackets and markup left as it is
    let (mut ed, mut h, v, _d, mut text) = setup("dms37b", Some(two_rows().0));
    type_and_wait(&mut ed, &mut h, &v, &mut text, "[[d rech", |e| !e.assist.dms.rows.is_empty());
    frame(&mut ed, &mut h, &v, &mut text, vec![key(Key::Tab)]);
    assert_eq!(text, "[Rechnung Strom <b>**fett**</b>](https://paperless.example/documents/11/details)");
}

// spec: DMS-034
#[test]
fn dms_034_esc_closes_the_list_and_enter_then_is_a_new_line() {
    let (backend, _) = two_rows();
    let (mut ed, mut h, v, _d, mut text) = setup("dms34esc", Some(backend));
    type_and_wait(&mut ed, &mut h, &v, &mut text, "[[d rech", |e| !e.assist.dms.rows.is_empty());
    frame(&mut ed, &mut h, &v, &mut text, vec![key(Key::Escape)]);
    frame(&mut ed, &mut h, &v, &mut text, vec![]);
    assert!(!ed.assist.is_open() && !shown(&h, "Paperless"), "Esc closes it: {:?}", h.texts);
    frame(&mut ed, &mut h, &v, &mut text, vec![Event::Text("x".into())]);
    frame(&mut ed, &mut h, &v, &mut text, vec![]);
    assert!(!ed.assist.is_open(), "typing on keeps it closed for this [[");
    frame(&mut ed, &mut h, &v, &mut text, vec![key(Key::Enter)]);
    assert_eq!(text, "[[d rechx\n", "Enter is a new line, nothing was picked");
}

// spec: DMS-031, DMS-030
// spec: DMS-005
#[test]
fn dms_031_the_plain_list_asks_nothing_and_a_vault_without_a_server_has_no_paperless_list() {
    let (backend, calls) = two_rows();
    let (mut ed, mut h, v, _d, mut text) = setup("dms31", Some(backend));
    // `[[` and a name, `[[dx ` and `[[d` without a blank: the notes' list
    for typed in ["[[Ide", "\n[[dx rech", "\n[[drech"] {
        frame(&mut ed, &mut h, &v, &mut text, vec![Event::Text(typed.into())]);
        frame(&mut ed, &mut h, &v, &mut text, vec![]);
        assert!(ed.assist.ac_active && !ed.assist.dms.open, "{typed:?}: the notes' list");
    }
    std::thread::sleep(std::time::Duration::from_millis(300));
    frame(&mut ed, &mut h, &v, &mut text, vec![]);
    assert_eq!(calls.load(Ordering::SeqCst), 0, "no request");
    // no server in the vault: `[[d ` is just a name with a blank in it
    let (mut ed, mut h, v, _d, mut text) = setup("dms31b", None);
    ed.assist.set_paperless(&crate::dms::settings::PaperlessVault::default());
    frame(&mut ed, &mut h, &v, &mut text, vec![Event::Text("[[d rech".into())]);
    std::thread::sleep(std::time::Duration::from_millis(300));
    frame(&mut ed, &mut h, &v, &mut text, vec![]);
    assert!(ed.assist.ac_active && !ed.assist.dms.open && !shown(&h, "Paperless"), "{:?}", h.texts);
}

// spec: DMS-036
#[test]
fn dms_036_an_error_is_one_muted_line_and_typing_goes_on() {
    let backend: Backend = Arc::new(|_, _| Err("token refused".into()));
    let (mut ed, mut h, v, _d, mut text) = setup("dms36", Some(backend));
    type_and_wait(&mut ed, &mut h, &v, &mut text, "[[d rech", |e| e.assist.dms.status_line().is_some_and(|l| l.contains("token refused")));
    assert!(shown(&h, "Paperless: token refused"), "{:?}", h.texts);
    // no dialog or notice, and the keys still type
    frame(&mut ed, &mut h, &v, &mut text, vec![Event::Text("n".into())]);
    assert_eq!(text, "[[d rechn");
    // Enter with no rows is a new line, not a pick
    frame(&mut ed, &mut h, &v, &mut text, vec![key(Key::Enter)]);
    assert_eq!(text, "[[d rechn\n");
}

// spec: EXT-444, DMS-037
#[test]
fn ext_444_the_paperless_list_opens_at_a_place_and_the_selection_is_the_label_of_the_link() {
    let (backend, _) = two_rows();
    let (mut ed, mut h, v, _d, mut text) = setup("ext444d", Some(backend));
    frame(&mut ed, &mut h, &v, &mut text, vec![Event::Text("see Gas".into())]);
    ed.set_selection(&h.ctx, egui::text::CCursorRange::two(egui::text::CCursor::new(4), egui::text::CCursor::new(7)));
    frame(&mut ed, &mut h, &v, &mut text, vec![]);
    ed.open_link_list(crate::dms::completion::OWNER);
    let end = std::time::Instant::now() + test_dir::HANG_GUARD;
    while ed.assist.dms.rows.is_empty() {
        assert!(std::time::Instant::now() < end, "the list did not come: {:?}", h.texts);
        frame(&mut ed, &mut h, &v, &mut text, vec![]);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(text, "see Gas", "nothing is written before the pick");
    let (_, action) = h.frame(&mut ed, &mut text, &v, Path::new(REL), vec![key(Key::Enter)]);
    assert_eq!(text, "see [Gas](https://paperless.example/documents/11/details)");
    assert!(matches!(action, Some(EditorAction::PaperlessPick { id: 11, ref title, ref link, .. }) if title == "Gas" && text.contains(link.as_str())), "the app decides link or download");
}

// spec: NBX-015, DMS-037
#[test]
fn nbx_015_selected_words_with_a_bar_still_get_a_broken_bar_in_a_paperless_link() {
    let (backend, _) = two_rows();
    let (mut ed, mut h, v, _d, mut text) = setup("nbx015d", Some(backend));
    frame(&mut ed, &mut h, &v, &mut text, vec![Event::Text("see G|s".into())]);
    ed.set_selection(&h.ctx, egui::text::CCursorRange::two(egui::text::CCursor::new(4), egui::text::CCursor::new(7)));
    frame(&mut ed, &mut h, &v, &mut text, vec![]);
    ed.open_link_list(crate::dms::completion::OWNER);
    let end = std::time::Instant::now() + test_dir::HANG_GUARD;
    while ed.assist.dms.rows.is_empty() {
        assert!(std::time::Instant::now() < end, "the list did not come: {:?}", h.texts);
        frame(&mut ed, &mut h, &v, &mut text, vec![]);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let (_, action) = h.frame(&mut ed, &mut text, &v, Path::new(REL), vec![key(Key::Enter)]);
    assert_eq!(text, "see [G¦s](https://paperless.example/documents/11/details)");
    assert!(matches!(action, Some(EditorAction::PaperlessPick { ref title, ref link, .. }) if title == "G¦s" && text.ends_with(link.as_str())), "the download looks for this link");
}

// spec: EXT-522, DMS-069
#[test]
fn ext_522_paperless_searches_a_typed_bar_and_the_row_keeps_its_cells() {
    let asked = Arc::new(std::sync::Mutex::new(String::new()));
    let a = asked.clone();
    let backend: Backend = Arc::new(move |q, _| {
        *a.lock().unwrap() = q.to_string();
        Ok(last(vec![row(11, "Plan A1|22", "")]))
    });
    let (mut ed, mut h, v, _d, _) = setup("dms069", Some(backend));
    let mut text = "| a | b |\n|---|---|\n| x | ".to_string();
    frame(&mut ed, &mut h, &v, &mut text, vec![]);
    ed.set_selection(&h.ctx, egui::text::CCursorRange::one(egui::text::CCursor::new(text.chars().count())));
    frame(&mut ed, &mut h, &v, &mut text, vec![]);
    type_and_wait(&mut ed, &mut h, &v, &mut text, "[[d A1\\|22", |e| !e.assist.dms.rows.is_empty());
    assert_eq!(asked.lock().unwrap().as_str(), "A1|22");
    let (_, action) = h.frame(&mut ed, &mut text, &v, Path::new(REL), vec![key(Key::Enter)]);
    let link = "[Plan A1\\|22](https://paperless.example/documents/11/details)";
    assert_eq!(text, format!("| a | b |\n|---|---|\n| x | {link}"));
    assert!(matches!(action, Some(EditorAction::PaperlessPick { link: ref l, ref title, .. }) if l == link && title == "Plan A1|22"));
}

// spec: EXT-447, DMS-039
#[test]
fn ext_447_the_rebound_switch_key_works_the_old_one_does_not_and_the_line_shows_the_new_one() {
    let (backend, _) = two_rows();
    let (mut ed, mut h, v, _d, mut text) = setup("ext447", Some(backend));
    let mut keymap = crate::keys::Keymap::from_overrides(&Default::default());
    keymap.set(crate::keys::Action::LinkDownload, crate::keys::Binding::parse("Alt+Shift+F9").unwrap()).unwrap();
    keymap.publish_link_switch(&h.ctx);
    let hint = crate::keys::link_switch(&h.ctx).hint().unwrap();
    type_and_wait(&mut ed, &mut h, &v, &mut text, "[[d rech", |e| !e.assist.dms.rows.is_empty());
    assert!(shown(&h, &format!("{hint}: the other of link and download")), "{:?}", h.texts);
    let chord = |k: Key| Event::Key { key: k, physical_key: Some(k), pressed: true, repeat: false, modifiers: Modifiers::ALT | Modifiers::SHIFT };
    frame(&mut ed, &mut h, &v, &mut text, vec![chord(Key::L)]);
    assert!(!ed.assist.dms.flip, "the old key switches nothing");
    frame(&mut ed, &mut h, &v, &mut text, vec![chord(Key::F9)]);
    assert!(ed.assist.dms.flip, "the new key does");
}

// spec: DMS-034
#[test]
fn dms_034_a_list_with_no_row_does_not_hold_enter_while_searching_or_with_no_hit() {
    // still searching: the server does not answer before Enter
    let gate = Arc::new(std::sync::Mutex::new(()));
    let held = gate.clone();
    let slow: Backend = Arc::new(move |_, _| {
        drop(held.lock());
        Ok(last(vec![row(11, "late", "")]))
    });
    let (mut ed, mut h, v, _d, mut text) = setup("dms34-wait", Some(slow));
    let guard = gate.lock().unwrap();
    frame(&mut ed, &mut h, &v, &mut text, vec![Event::Text("- see [[d rech".into())]);
    frame(&mut ed, &mut h, &v, &mut text, vec![]);
    assert!(ed.assist.dms.open && ed.assist.dms.rows.is_empty(), "open, no row yet");
    frame(&mut ed, &mut h, &v, &mut text, vec![key(Key::Enter)]);
    assert_eq!(text, "- see [[d rech\n- ");
    drop(guard);
    frame(&mut ed, &mut h, &v, &mut text, vec![]);
    assert!(!ed.assist.is_open(), "the list is closed");
    assert_eq!(text, "- see [[d rech\n- ", "an answer that comes late writes nothing");

    // no hit
    let none: Backend = Arc::new(|_, _| Ok(last(vec![])));
    let (mut ed, mut h, v, _d, mut text) = setup("dms34-none", Some(none));
    type_and_wait(&mut ed, &mut h, &v, &mut text, "- see [[d rech", |e| e.assist.dms.open && e.assist.dms.rows.is_empty());
    frame(&mut ed, &mut h, &v, &mut text, vec![key(Key::Enter)]);
    assert_eq!(text, "- see [[d rech\n- ");
}

/// A library of 30 documents, 20 to a page, and the pages that were asked for.
fn paged() -> (Backend, Arc<std::sync::Mutex<Vec<u32>>>) {
    let asked: Arc<std::sync::Mutex<Vec<u32>>> = Arc::default();
    let a = asked.clone();
    let backend: Backend = Arc::new(move |_, page| {
        a.lock().unwrap().push(page);
        let from = u64::from(page - 1) * 20;
        let items = (from + 1..=(from + 20).min(30)).map(|i| row(i, &format!("Document {i}"), "")).collect();
        Ok(Page { items, more: from + 20 < 30 })
    });
    (backend, asked)
}

/// Frames until `done`, with a bound (DEV-130).
fn wait(ed: &mut NoteEditor, h: &mut Harness, v: &Vault, text: &mut String, done: impl Fn(&NoteEditor) -> bool) {
    let end = std::time::Instant::now() + test_dir::HANG_GUARD;
    while !done(ed) {
        assert!(std::time::Instant::now() < end, "it did not come: {:?}", h.texts);
        frame(ed, h, v, text, vec![]);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    frame(ed, h, v, text, vec![]);
}

/// Where the words `what` were painted in the last frame.
fn place(h: &Harness, what: &str) -> Pos2 {
    h.rects.iter().find(|(t, _)| t.starts_with(what)).unwrap_or_else(|| panic!("“{what}” is not on screen: {:?}", h.texts)).1.center()
}

fn click(at: Pos2, pressed: bool) -> Event {
    Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE }
}

// spec: DMS-065, EXT-464
#[test]
fn dms_065_the_arrow_keys_scroll_a_long_list_and_bring_the_next_page() {
    let (backend, asked) = paged();
    let (mut ed, mut h, v, _d, mut text) = setup("dms65keys", Some(backend));
    type_and_wait(&mut ed, &mut h, &v, &mut text, "[[d doc", |e| !e.assist.dms.rows.is_empty());
    assert!(shown(&h, "Document 1") && !shown(&h, "Document 9"), "only the rows in sight are drawn: {:?}", h.texts);
    assert!(shown(&h, &crate::i18n::tr("link-pages-more")), "{:?}", h.texts);
    for _ in 0..19 {
        frame(&mut ed, &mut h, &v, &mut text, vec![key(Key::ArrowDown)]);
    }
    wait(&mut ed, &mut h, &v, &mut text, |e| e.assist.dms.rows.len() == 30);
    assert_eq!(*asked.lock().unwrap(), [1, 2]);
    assert_eq!(ed.assist.dms.sel, 19, "the chosen row stayed");
    assert!(shown(&h, "Document 20") && shown(&h, &crate::i18n::tr("link-pages-all")), "it is in sight: {:?}", h.texts);
    for _ in 0..10 {
        frame(&mut ed, &mut h, &v, &mut text, vec![key(Key::ArrowDown)]);
    }
    frame(&mut ed, &mut h, &v, &mut text, vec![key(Key::Enter)]);
    assert_eq!(text, "[Document 30](https://paperless.example/documents/30/details)");
}

// spec: DMS-065
#[test]
fn dms_065_the_wheel_and_a_press_on_the_last_line_bring_the_next_page_and_the_list_stays_open() {
    // the wheel over the list
    let (backend, asked) = paged();
    let (mut ed, mut h, v, _d, mut text) = setup("dms65wheel", Some(backend));
    type_and_wait(&mut ed, &mut h, &v, &mut text, "[[d doc", |e| !e.assist.dms.rows.is_empty());
    let at = place(&h, "Document 3");
    frame(&mut ed, &mut h, &v, &mut text, vec![Event::PointerMoved(at)]);
    assert_eq!(*asked.lock().unwrap(), [1], "the pointer over the list asks nothing");
    let wheel = Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, -5000.0), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel, modifiers: Modifiers::NONE };
    // (the wheel is turned on at the end of the rows, as a person does it)
    for _ in 0..3 {
        frame(&mut ed, &mut h, &v, &mut text, vec![wheel.clone()]);
    }
    wait(&mut ed, &mut h, &v, &mut text, |e| e.assist.dms.rows.len() == 30);
    assert_eq!(*asked.lock().unwrap(), [1, 2]);
    assert!(ed.assist.dms.open);
    // a press on the last line: the list does not close under the pointer
    let (backend, asked) = paged();
    let (mut ed, mut h, v, _d, mut text) = setup("dms65press", Some(backend));
    type_and_wait(&mut ed, &mut h, &v, &mut text, "[[d doc", |e| !e.assist.dms.rows.is_empty());
    let at = place(&h, &crate::i18n::tr("link-pages-more"));
    frame(&mut ed, &mut h, &v, &mut text, vec![Event::PointerMoved(at)]);
    frame(&mut ed, &mut h, &v, &mut text, vec![click(at, true)]);
    frame(&mut ed, &mut h, &v, &mut text, vec![]);
    frame(&mut ed, &mut h, &v, &mut text, vec![click(at, false)]);
    wait(&mut ed, &mut h, &v, &mut text, |e| e.assist.dms.rows.len() == 30);
    assert_eq!(*asked.lock().unwrap(), [1, 2]);
    assert!(ed.assist.dms.open, "the list stayed open: {:?}", h.texts);
}

/// A server whose first page has no row (`more`: and says there is another one), and the pages asked for.
fn none_at_first(more: bool) -> (Backend, Arc<std::sync::Mutex<Vec<u32>>>) {
    let pages = Arc::new(std::sync::Mutex::new(Vec::new()));
    let log = pages.clone();
    let backend: Backend = Arc::new(move |_, page| {
        log.lock().unwrap().push(page);
        Ok(match page {
            1 => Page { items: vec![], more },
            _ => last(vec![row(12, "Rechnung Gas", "")]),
        })
    });
    (backend, pages)
}

/// A line to type in with another line below it, the cursor at the end of the first.
fn above_a_line(ed: &mut NoteEditor, h: &mut Harness, v: &Vault, text: &mut String) {
    for events in [vec![Event::Text("a\nbelow".into())], vec![key(Key::ArrowUp)], vec![key(Key::End)]] {
        frame(ed, h, v, text, events);
    }
}

// spec: DMS-067
#[test]
fn dms_067_with_no_row_and_more_to_look_at_the_down_key_asks_the_next_page() {
    let (backend, pages) = none_at_first(true);
    let (mut ed, mut h, v, _d, mut text) = setup("dms67more", Some(backend));
    above_a_line(&mut ed, &mut h, &v, &mut text);
    type_and_wait(&mut ed, &mut h, &v, &mut text, " [[d rech", |e| e.assist.dms.status_line().as_deref() == Some("Paperless: none found yet"));
    assert!(ed.assist.takes_keys());
    frame(&mut ed, &mut h, &v, &mut text, vec![key(Key::ArrowDown)]);
    wait(&mut ed, &mut h, &v, &mut text, |e| !e.assist.dms.rows.is_empty());
    frame(&mut ed, &mut h, &v, &mut text, vec![key(Key::Enter)]);
    assert_eq!(text, "a [Rechnung Gas](https://paperless.example/documents/12/details)\nbelow");
    assert_eq!(*pages.lock().unwrap(), [1, 2]);
}

// spec: DMS-067
#[test]
fn dms_067_with_no_row_and_nothing_more_the_down_key_is_the_editors() {
    let (backend, pages) = none_at_first(false);
    let (mut ed, mut h, v, _d, mut text) = setup("dms67none", Some(backend));
    above_a_line(&mut ed, &mut h, &v, &mut text);
    type_and_wait(&mut ed, &mut h, &v, &mut text, " [[d rech", |e| e.assist.dms.status_line().as_deref() == Some("Paperless: no document found"));
    assert!(!ed.assist.takes_keys());
    frame(&mut ed, &mut h, &v, &mut text, vec![key(Key::ArrowDown)]);
    frame(&mut ed, &mut h, &v, &mut text, vec![Event::Text("!".into())]);
    assert_eq!(text, "a [[d rech\nbelow!");
    assert_eq!(*pages.lock().unwrap(), [1]);
}

/// An editor on `note` with the cursor `right` chars into its first line.
fn cursor_in(tag: &str, note: &str, right: usize) -> (NoteEditor, Harness, Vault, test_dir::TestDir, String) {
    let (mut ed, mut h, v, d, _) = setup(tag, None);
    let mut text = note.to_string();
    frame(&mut ed, &mut h, &v, &mut text, vec![]);
    for k in [Key::Home].into_iter().chain(std::iter::repeat_n(Key::ArrowRight, right)) {
        frame(&mut ed, &mut h, &v, &mut text, vec![key(k)]);
    }
    assert_eq!(ed.selection_bytes(&h.ctx, &text), right..right);
    (ed, h, v, d, text)
}

// spec: UX-003, DEV-130
#[test]
fn ux_003_the_text_is_searched_for_a_menu_only_when_the_menu_key_is_pressed() {
    let (mut ed, mut h, v, _d, mut text) = cursor_in("menu-searches", "a $x^2$ b", 4);
    let searches = || MENU_SEARCHES.with(|c| c.get());
    for _ in 0..3 {
        frame(&mut ed, &mut h, &v, &mut text, vec![]);
    }
    assert_eq!(searches(), 0, "no key, no search");
    crate::clickable::menu_key::frame(&h.ctx, true);
    frame(&mut ed, &mut h, &v, &mut text, vec![]);
    assert_eq!(searches(), 1);
    assert!(crate::formula_menu::is_open(&h.ctx));
}

// spec: UX-003
#[test]
fn ux_003_the_menu_key_in_plain_text_stays_free_and_changes_nothing() {
    let (mut ed, mut h, v, _d, mut text) = cursor_in("menu-plain", "plain words", 3);
    crate::clickable::menu_key::frame(&h.ctx, true);
    frame(&mut ed, &mut h, &v, &mut text, vec![]);
    assert!(crate::clickable::menu_key::pressed(&h.ctx), "nothing took the press");
    assert!(!crate::formula_menu::is_open(&h.ctx));
    assert_eq!((text.as_str(), ed.selection_bytes(&h.ctx, &text)), ("plain words", 3..3));
}
