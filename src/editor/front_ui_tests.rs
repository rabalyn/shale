//! The lists of the front matter in the editor (EDIT-310 to EDIT-314, #1295): the popup, the keys and the pick are those of the tag and
//! citation lists, and they work in insert mode of vim-lite.

use super::tests::Harness;
use super::*;
use crate::front_assist::Hub;
use crate::search_form::vocab::Vocab;
use egui::Event;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

fn key(key: Key) -> Event {
    Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers: Modifiers::NONE }
}

fn write(dir: &Path, rel: &str, text: &str) {
    let path = rel.split('/').fold(dir.to_path_buf(), |p, part| p.join(part));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A vault with a book folder and notes with properties, an editor for `book/index.md` with the lists of its front matter, and a harness.
fn setup(tag: &str) -> (NoteEditor, Harness, Vault, test_dir::TestDir, PathBuf) {
    let d = test_dir::TestDir::new(&format!("front-ui-{tag}"));
    write(&d, "book/index.md", "---\ntitle: Book\n---\n");
    write(&d, "book/Intro.md", "# Intro\n");
    write(&d, "book/Method.md", "# Method\n");
    write(&d, "a.md", "---\nstatus: draft\n---\n");
    write(&d, "refs.bib", "@book{a, title = {A}}\n");
    let v = Vault::open(&d).unwrap();
    let rel = Path::new("book").join("index.md");
    let hub = Hub::new(crate::app::property_table::ALL);
    hub.offer(Some(Arc::new(Vocab::of(&v.search_snapshot(), &AtomicBool::new(false)).unwrap())));
    let mut ed = NoteEditor::new(egui::Id::unique(tag.to_string()));
    ed.request_focus = true;
    ed.assist.front.set_with(Some(&d.join(&rel)), || hub.aid(&d, &rel));
    let h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
    (ed, h, v, d, rel)
}

// spec: EDIT-311
#[test]
fn edit_311_typing_an_order_list_opens_the_popup_and_enter_picks_a_name() {
    let (mut ed, mut h, v, _d, rel) = setup("order");
    let mut text = String::new();
    h.frame(&mut ed, &mut text, &v, &rel, vec![]);
    h.frame(&mut ed, &mut text, &v, &rel, vec![Event::Text("---\norder: [".into())]);
    h.frame(&mut ed, &mut text, &v, &rel, vec![]);
    assert!(ed.assist.front.is_open() && ed.assist.is_open(), "the popup opens right after the bracket");
    assert_eq!(ed.assist.front.open_labels(), ["Intro", "Method"]);
    h.frame(&mut ed, &mut text, &v, &rel, vec![key(Key::ArrowDown)]);
    h.frame(&mut ed, &mut text, &v, &rel, vec![key(Key::Enter)]);
    assert_eq!(text, "---\norder: [Method");
    h.frame(&mut ed, &mut text, &v, &rel, vec![Event::Text(", ".into())]);
    h.frame(&mut ed, &mut text, &v, &rel, vec![]);
    assert_eq!(ed.assist.front.open_labels(), ["Intro"], "what is listed already is not offered again");
    h.frame(&mut ed, &mut text, &v, &rel, vec![key(Key::Escape)]);
    assert!(!ed.assist.front.is_open(), "Esc closes the list");
    assert_eq!(text, "---\norder: [Method, ");
}

// spec: EDIT-310
#[test]
fn edit_310_a_name_is_completed_with_its_colon_and_the_values_of_a_vault_property_follow() {
    let (mut ed, mut h, v, _d, rel) = setup("names");
    let mut text = String::new();
    h.frame(&mut ed, &mut text, &v, &rel, vec![]);
    h.frame(&mut ed, &mut text, &v, &rel, vec![Event::Text("---\nsta".into())]);
    h.frame(&mut ed, &mut text, &v, &rel, vec![]);
    assert_eq!(ed.assist.front.open_labels(), ["status", "start"], "the properties of the vault before the others");
    h.frame(&mut ed, &mut text, &v, &rel, vec![key(Key::Tab)]);
    assert_eq!(text, "---\nstatus: ");
    h.frame(&mut ed, &mut text, &v, &rel, vec![Event::Text("dr".into())]);
    h.frame(&mut ed, &mut text, &v, &rel, vec![]);
    assert_eq!(ed.assist.front.open_labels(), ["draft"], "the values the other notes have");
    h.frame(&mut ed, &mut text, &v, &rel, vec![key(Key::Enter)]);
    assert_eq!(text, "---\nstatus: draft");
}

// spec: EDIT-312
#[test]
fn edit_312_a_bibliography_value_lists_the_bib_files() {
    let (mut ed, mut h, v, _d, rel) = setup("bib");
    let mut text = String::new();
    h.frame(&mut ed, &mut text, &v, &rel, vec![]);
    h.frame(&mut ed, &mut text, &v, &rel, vec![Event::Text("---\nbibliography: ".into())]);
    h.frame(&mut ed, &mut text, &v, &rel, vec![]);
    assert_eq!(ed.assist.front.open_labels(), ["refs.bib"]);
}

// spec: EDIT-310
#[test]
fn edit_310_nothing_is_suggested_in_the_text_of_the_note() {
    let (mut ed, mut h, v, _d, rel) = setup("body");
    let mut text = String::new();
    h.frame(&mut ed, &mut text, &v, &rel, vec![]);
    h.frame(&mut ed, &mut text, &v, &rel, vec![Event::Text("---\ntitle: x\n---\n\norder: [".into())]);
    h.frame(&mut ed, &mut text, &v, &rel, vec![]);
    assert!(!ed.assist.front.is_open(), "{:?}", ed.assist.front.open_labels());
    h.frame(&mut ed, &mut text, &v, &rel, vec![Event::Text("\nsta".into())]);
    h.frame(&mut ed, &mut text, &v, &rel, vec![]);
    assert!(!ed.assist.front.is_open(), "a word that is a property name, in the text");
    h.frame(&mut ed, &mut text, &v, &rel, vec![key(Key::Enter)]);
    assert!(text.ends_with("sta\n"), "Enter is a new line where nothing is listed: {text:?}");
}

// spec: EDIT-310
#[test]
fn edit_310_the_lists_open_in_insert_mode_of_vim_lite_and_not_in_normal_mode() {
    let (mut ed, mut h, v, _d, rel) = setup("vim");
    ed.vim_enabled = true;
    let mut text = String::from("---\norder: [");
    ed.pending_cursor = Some(text.chars().count());
    h.frame(&mut ed, &mut text, &v, &rel, vec![]);
    h.frame(&mut ed, &mut text, &v, &rel, vec![]);
    assert_eq!(ed.vim_status().as_deref(), Some("NORMAL"));
    assert!(!ed.assist.front.is_open(), "normal mode types nothing");
    h.frame(&mut ed, &mut text, &v, &rel, vec![Event::Text("A".into())]);
    h.frame(&mut ed, &mut text, &v, &rel, vec![]);
    assert_eq!(ed.vim_status().as_deref(), Some("INSERT"));
    assert_eq!(ed.assist.front.open_labels(), ["Intro", "Method"]);
    h.frame(&mut ed, &mut text, &v, &rel, vec![key(Key::ArrowDown)]);
    h.frame(&mut ed, &mut text, &v, &rel, vec![key(Key::Enter)]);
    assert_eq!(text, "---\norder: [Method");
}

// spec: EDIT-310
#[test]
fn edit_310_an_empty_line_opens_the_list_of_names_and_typing_filters_it() {
    let (mut ed, mut h, v, _d, rel) = setup("empty-key");
    let mut text = String::new();
    h.frame(&mut ed, &mut text, &v, &rel, vec![]);
    h.frame(&mut ed, &mut text, &v, &rel, vec![Event::Text("---\nstatus: x\n".into())]);
    h.frame(&mut ed, &mut text, &v, &rel, vec![]);
    let all = ed.assist.front.open_labels();
    assert!(all.len() > 10, "every name, more than fit in the popup: {all:?}");
    assert!(!all.contains(&"status".to_string()), "the note has it");
    assert!(all.contains(&"latex-template".to_string()));
    h.frame(&mut ed, &mut text, &v, &rel, vec![Event::Text("ltp".into())]);
    h.frame(&mut ed, &mut text, &v, &rel, vec![]);
    let found = ed.assist.front.open_labels();
    assert!(found.len() < all.len() && found.contains(&"latex-template".to_string()), "{found:?}");
}

// spec: EDIT-310
#[test]
fn edit_310_enter_on_an_untouched_empty_line_is_a_new_line_and_after_an_arrow_it_picks() {
    let (mut ed, mut h, v, _d, rel) = setup("empty-enter");
    let mut text = String::new();
    h.frame(&mut ed, &mut text, &v, &rel, vec![]);
    h.frame(&mut ed, &mut text, &v, &rel, vec![Event::Text("---\n".into())]);
    h.frame(&mut ed, &mut text, &v, &rel, vec![]);
    let all = ed.assist.front.open_labels();
    assert!(!all.is_empty());
    h.frame(&mut ed, &mut text, &v, &rel, vec![key(Key::Enter)]);
    assert_eq!(text, "---\n\n", "nothing was chosen: Enter writes");
    h.frame(&mut ed, &mut text, &v, &rel, vec![]);
    assert!(ed.assist.front.is_open(), "the list is there on the next line");
    h.frame(&mut ed, &mut text, &v, &rel, vec![key(Key::ArrowDown)]);
    h.frame(&mut ed, &mut text, &v, &rel, vec![key(Key::Enter)]);
    assert_eq!(text, format!("---\n\n{}: ", all[1]), "the entry chosen with the arrow");
}

// spec: EDIT-310
#[test]
fn edit_310_esc_keeps_the_list_closed_on_that_line() {
    let (mut ed, mut h, v, _d, rel) = setup("empty-esc");
    let mut text = String::new();
    h.frame(&mut ed, &mut text, &v, &rel, vec![]);
    h.frame(&mut ed, &mut text, &v, &rel, vec![Event::Text("---\n".into())]);
    h.frame(&mut ed, &mut text, &v, &rel, vec![]);
    assert!(ed.assist.front.is_open());
    h.frame(&mut ed, &mut text, &v, &rel, vec![key(Key::Escape)]);
    h.frame(&mut ed, &mut text, &v, &rel, vec![]);
    assert!(!ed.assist.front.is_open(), "Esc closes it");
    h.frame(&mut ed, &mut text, &v, &rel, vec![]);
    assert!(!ed.assist.front.is_open(), "and it stays closed on that line");
}

// spec: EDIT-310
#[test]
fn edit_310_tab_on_an_untouched_empty_line_indents_and_picks_nothing() {
    let (mut ed, mut h, v, _d, rel) = setup("empty-tab");
    let mut text = String::new();
    h.frame(&mut ed, &mut text, &v, &rel, vec![]);
    h.frame(&mut ed, &mut text, &v, &rel, vec![Event::Text("---\n".into())]);
    h.frame(&mut ed, &mut text, &v, &rel, vec![]);
    assert!(ed.assist.front.is_open());
    h.frame(&mut ed, &mut text, &v, &rel, vec![key(Key::Tab)]);
    assert!(text.starts_with("---\n") && !text.contains(':'), "no name was picked: {text:?}");
    assert!(text.len() > 4 && text[4..].chars().all(char::is_whitespace), "the line is indented: {text:?}");
}

// spec: EDIT-297, EDIT-310
#[test]
fn edit_310_a_front_matter_list_with_no_match_does_not_hold_enter() {
    let (mut ed, mut h, v, _d, rel) = setup("no-match");
    let mut text = String::new();
    h.frame(&mut ed, &mut text, &v, &rel, vec![]);
    h.frame(&mut ed, &mut text, &v, &rel, vec![Event::Text("---\norder: [zzzqq".into())]);
    h.frame(&mut ed, &mut text, &v, &rel, vec![]);
    assert!(!ed.assist.front.is_open(), "a list with no match is not shown");
    h.frame(&mut ed, &mut text, &v, &rel, vec![key(Key::Enter)]);
    assert_eq!(text, "---\norder: [zzzqq\n");
}

// spec: EDIT-490
#[test]
fn edit_490_an_open_list_of_values_is_built_once_and_not_for_every_picture() {
    let (mut ed, mut h, v, _d, rel) = setup("built-once");
    let mut text = String::new();
    h.frame(&mut ed, &mut text, &v, &rel, vec![]);
    let before = crate::front_assist::builds();
    h.frame(&mut ed, &mut text, &v, &rel, vec![Event::Text("---\nstatus: ".into())]);
    for _ in 0..5 {
        h.frame(&mut ed, &mut text, &v, &rel, vec![]);
    }
    assert!(ed.assist.front.is_open(), "the list opened with no letter typed");
    assert_eq!(crate::front_assist::builds() - before, 1);
}
