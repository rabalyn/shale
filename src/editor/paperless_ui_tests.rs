//! The `[[d ` list of Paperless documents typed into the real editor (DMS-031, DMS-034, DMS-036 to DMS-038, #969). The debounce, the
//! stale answers and the cache are `dms/completion_tests.rs`.

use super::tests::{vault_for_tests, Harness};
use super::*;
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
    let end = std::time::Instant::now() + std::time::Duration::from_secs(60);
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
    let backend: Backend = Arc::new(move |_| {
        c.fetch_add(1, Ordering::SeqCst);
        Ok(vec![row(11, "Rechnung [Strom] <b>**fett**</b>", "2026-03-05 · ACME"), row(12, "Rechnung Gas", "")])
    });
    (backend, calls)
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
    let backend: Backend = Arc::new(|_| Err("token refused".into()));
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
