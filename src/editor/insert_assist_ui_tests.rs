//! The callout types after `[!` in a quote and the `!` menu of insert actions, typed into the real editor
//! (EDIT-169, EDIT-170, #785).

use super::tests::{vault_for_tests, Harness};
use super::*;
use egui::Event;

fn key(key: Key) -> Event {
    Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers: Modifiers::NONE }
}

/// An editor with focus, its harness and a vault; one frame is run so the text box has the keyboard.
fn setup(tag: &str) -> (NoteEditor, Harness, Vault, test_dir::TestDir, String) {
    let (v, d) = vault_for_tests(tag);
    let mut ed = NoteEditor::new(egui::Id::unique(tag.to_string()));
    ed.request_focus = true;
    let mut h = Harness { ctx: egui::Context::default(), time: 0.0, texts: vec![], rects: vec![] };
    let mut text = String::new();
    h.frame(&mut ed, &mut text, &v, Path::new("Start here.md"), vec![]);
    (ed, h, v, d, text)
}

/// Type `typed` and let the lists look at it.
fn type_text(ed: &mut NoteEditor, h: &mut Harness, v: &Vault, text: &mut String, typed: &str) {
    let rel = Path::new("Start here.md");
    h.frame(ed, text, v, rel, vec![Event::Text(typed.into())]);
    h.frame(ed, text, v, rel, vec![]);
}

fn press(ed: &mut NoteEditor, h: &mut Harness, v: &Vault, text: &mut String, k: Key) {
    let rel = Path::new("Start here.md");
    h.frame(ed, text, v, rel, vec![key(k)]);
    h.frame(ed, text, v, rel, vec![]);
}

fn labels(list: &crate::tag_assist::ListAssist) -> Vec<String> {
    list.items.iter().map(|c| c.label.clone()).collect()
}

/// The cursor, as a character index.
fn cursor(ed: &NoteEditor, h: &Harness) -> usize {
    egui::text_edit::TextEditState::load(&h.ctx, ed.id).and_then(|s| s.cursor.char_range()).map(|r| r.primary.index.0).expect("a cursor")
}

// spec: EDIT-170
#[test]
fn edit_170_a_bang_at_the_start_of_a_line_or_after_blanks_opens_the_menu_and_it_filters() {
    for (tag, before) in [("b170a", ""), ("b170b", "first line\n"), ("b170c", "  "), ("b170d", "\t")] {
        let (mut ed, mut h, v, _d, mut text) = setup(tag);
        type_text(&mut ed, &mut h, &v, &mut text, &format!("{before}!"));
        assert!(ed.assist.bang.active && ed.assist.is_open(), "{before:?}: the menu opens");
        assert_eq!(labels(&ed.assist.bang), ["Image carousel", "Callout", "Embed a file"]);
        type_text(&mut ed, &mut h, &v, &mut text, "car");
        assert_eq!(labels(&ed.assist.bang), ["Image carousel"], "!car filters");
        type_text(&mut ed, &mut h, &v, &mut text, "x");
        assert!(!ed.assist.bang.active, "a key that matches nothing closes it");
        assert_eq!(text, format!("{before}!carx"), "and leaves the text as it is");
    }
}

// spec: EDIT-170
#[test]
fn edit_170_a_bang_right_after_a_list_marker_a_task_box_or_quote_marks_opens_the_menu() {
    for (tag, before) in [("m170a", "- "), ("m170b", "* "), ("m170c", "+ "), ("m170d", "1. "), ("m170e", "- [ ] "), ("m170f", "- [x] "), ("m170g", "> "), ("m170h", "> > "), ("m170i", "> - ")] {
        let (mut ed, mut h, v, _d, mut text) = setup(tag);
        type_text(&mut ed, &mut h, &v, &mut text, &format!("{before}!"));
        assert!(ed.assist.bang.active && ed.assist.is_open(), "{before:?}: the menu opens");
        type_text(&mut ed, &mut h, &v, &mut text, "car");
        assert_eq!(labels(&ed.assist.bang), ["Image carousel"], "{before:?}: it filters");
    }
}

// spec: EDIT-170
#[test]
fn edit_170_an_exclamation_mark_after_a_letter_a_digit_or_punctuation_never_opens_the_menu() {
    for (tag, typed) in [("n170a", "Done!"), ("n170b", "a!"), ("n170c", "wow!!"), ("n170d", "Is it 2!"), ("n170e", "(yes)!"), ("n170f", "see !"), ("n170g", "-!"), ("n170h", ">!"), ("n170i", "- a !"), ("n170j", "1!")] {
        let (mut ed, mut h, v, _d, mut text) = setup(tag);
        type_text(&mut ed, &mut h, &v, &mut text, typed);
        assert!(!ed.assist.bang.active && !ed.assist.is_open(), "{typed:?} opens nothing");
        assert_eq!(text, typed);
        // and the Enter after it is a new line
        press(&mut ed, &mut h, &v, &mut text, Key::Enter);
        assert!(text.starts_with(&format!("{typed}\n")), "{typed:?}: Enter is a new line (a list or quote goes on): {text:?}");
    }
}

// spec: EDIT-170
#[test]
fn edit_170_no_menu_in_code_in_math_and_in_the_front_matter() {
    for (tag, before) in [("c170a", "```\ncode\n"), ("c170b", "---\ntitle: x\n"), ("c170c", "$$\nx = 1\n")] {
        let (mut ed, mut h, v, _d, mut text) = setup(tag);
        type_text(&mut ed, &mut h, &v, &mut text, &format!("{before}!"));
        assert!(!ed.assist.bang.active, "{before:?}: no menu");
    }
    // after the fence is closed it is text again
    let (mut ed, mut h, v, _d, mut text) = setup("c170d");
    type_text(&mut ed, &mut h, &v, &mut text, "```\ncode\n```\n!");
    assert!(ed.assist.bang.active);
}

// spec: EDIT-170
#[test]
fn edit_170_space_and_esc_close_the_menu_and_embeds_go_on_as_before() {
    // a space closes it
    let (mut ed, mut h, v, _d, mut text) = setup("s170a");
    type_text(&mut ed, &mut h, &v, &mut text, "!");
    assert!(ed.assist.bang.active);
    type_text(&mut ed, &mut h, &v, &mut text, " ");
    assert!(!ed.assist.bang.active);
    assert_eq!(text, "! ");
    // Esc closes it, and the text stays
    let (mut ed, mut h, v, _d, mut text) = setup("s170b");
    type_text(&mut ed, &mut h, &v, &mut text, "!ca");
    press(&mut ed, &mut h, &v, &mut text, Key::Escape);
    assert!(!ed.assist.bang.active);
    assert_eq!(text, "!ca");
    // `![[` is an embed: the menu is gone and the note list opens
    let (mut ed, mut h, v, _d, mut text) = setup("s170c");
    type_text(&mut ed, &mut h, &v, &mut text, "!");
    assert!(ed.assist.bang.active);
    type_text(&mut ed, &mut h, &v, &mut text, "[[Ide");
    assert!(!ed.assist.bang.active, "the menu closed at the bracket");
    assert!(ed.assist.ac_active, "the `[[` suggestions of an embed open as ever");
    assert_eq!(text, "![[Ide");
}

// spec: EDIT-170
#[test]
fn edit_170_enter_runs_the_action_and_replaces_what_was_typed() {
    // the carousel: the callout and an empty embed, the cursor in it
    let (mut ed, mut h, v, _d, mut text) = setup("r170a");
    type_text(&mut ed, &mut h, &v, &mut text, "!car");
    press(&mut ed, &mut h, &v, &mut text, Key::Enter);
    assert_eq!(text, "> [!carousel]\n> ![[]]");
    assert!(!ed.assist.bang.active);
    assert_eq!(cursor(&ed, &h), text.chars().count() - 2, "the cursor is between the brackets");
    // Callout: `> [!`, and the list of the types opens
    let (mut ed, mut h, v, _d, mut text) = setup("r170b");
    type_text(&mut ed, &mut h, &v, &mut text, "!call");
    press(&mut ed, &mut h, &v, &mut text, Key::Tab);
    assert_eq!(text, "> [!");
    assert!(ed.assist.callouts.active, "the types are listed next");
    // Embed: the file picker
    let (mut ed, mut h, v, _d, mut text) = setup("r170c");
    type_text(&mut ed, &mut h, &v, &mut text, "!emb");
    press(&mut ed, &mut h, &v, &mut text, Key::Enter);
    assert_eq!(text, "[!");
    assert!(ed.assist.media.active, "the file picker opens");
}

// spec: EDIT-169
#[test]
fn edit_169_in_a_quote_a_bracket_and_a_bang_list_the_callout_types_and_filter_them() {
    let (mut ed, mut h, v, _d, mut text) = setup("t169a");
    type_text(&mut ed, &mut h, &v, &mut text, "> [!");
    assert!(ed.assist.callouts.active, "the types are listed");
    assert!(!ed.assist.media.active, "and the file picker is not");
    let names = labels(&ed.assist.callouts);
    for t in ["note", "abstract", "info", "todo", "tip", "success", "question", "warning", "failure", "danger", "bug", "example", "quote", "carousel"] {
        assert!(names.contains(&t.to_string()), "{t} is listed: {names:?}");
    }
    assert!(ed.assist.callouts.items.iter().any(|c| c.label == "abstract" && c.detail.contains("tldr")), "with its aliases");
    type_text(&mut ed, &mut h, &v, &mut text, "car");
    assert_eq!(labels(&ed.assist.callouts), ["carousel"], "[!car filters");
    press(&mut ed, &mut h, &v, &mut text, Key::Enter);
    assert_eq!(text, "> [!carousel]", "Enter writes the word and the bracket");
    assert!(!ed.assist.callouts.active);
    // an alias finds its type and is written as typed
    let (mut ed, mut h, v, _d, mut text) = setup("t169b");
    type_text(&mut ed, &mut h, &v, &mut text, ">> [!tld");
    assert_eq!(labels(&ed.assist.callouts), ["abstract"]);
    press(&mut ed, &mut h, &v, &mut text, Key::Tab);
    assert_eq!(text, ">> [!tldr]", "Tab completes, with the alias that was typed");
    // Esc closes it
    let (mut ed, mut h, v, _d, mut text) = setup("t169c");
    type_text(&mut ed, &mut h, &v, &mut text, "> [!in");
    assert!(ed.assist.callouts.active);
    press(&mut ed, &mut h, &v, &mut text, Key::Escape);
    assert!(!ed.assist.callouts.active);
    assert_eq!(text, "> [!in");
}

// spec: EDIT-169
#[test]
fn edit_169_outside_a_quote_a_bracket_and_a_bang_still_open_the_file_picker() {
    let (mut ed, mut h, v, _d, mut text) = setup("o169a");
    type_text(&mut ed, &mut h, &v, &mut text, "see [!");
    assert!(ed.assist.media.active, "the file picker opens as before (EDIT-002)");
    assert!(!ed.assist.callouts.active);
    // in a quote, but not at the start of its text: the picker too
    let (mut ed, mut h, v, _d, mut text) = setup("o169b");
    type_text(&mut ed, &mut h, &v, &mut text, "> a picture [!");
    assert!(ed.assist.media.active && !ed.assist.callouts.active);
    // the type of a callout is not a path: a finished head opens nothing
    let (mut ed, mut h, v, _d, mut text) = setup("o169c");
    type_text(&mut ed, &mut h, &v, &mut text, "> [!info] Title");
    assert!(!ed.assist.callouts.active && !ed.assist.media.active);
}

// spec: EDIT-169
#[test]
fn edit_169_the_vaults_custom_types_are_listed_too() {
    let _lock = crate::callout::custom::test_lock();
    crate::callout::custom::set(&[crate::callout::custom::CustomType { name: "idea".into(), colour: "#ff8800".into(), icon: "tip".into(), aliases: vec!["thought".into()] }]);
    let (mut ed, mut h, v, _d, mut text) = setup("u169a");
    type_text(&mut ed, &mut h, &v, &mut text, "> [!tho");
    assert_eq!(labels(&ed.assist.callouts), ["idea"], "found by its alias");
    press(&mut ed, &mut h, &v, &mut text, Key::Enter);
    assert_eq!(text, "> [!thought]");
    crate::callout::custom::set(&[]);
}

// spec: KEY-062, EDIT-170
#[test]
fn key_062_esc_closes_the_menu_only_when_it_is_the_innermost_layer() {
    let (mut ed, mut h, v, _d, mut text) = setup("k170a");
    type_text(&mut ed, &mut h, &v, &mut text, "!");
    assert!(ed.assist.bang.active);
    // a layer opened after the menu is the innermost one: it takes the Esc, the menu stays
    let above = egui::Id::unique("a-layer-above");
    crate::overlay::register(&h.ctx, above);
    press(&mut ed, &mut h, &v, &mut text, Key::Escape);
    assert!(ed.assist.bang.active, "the menu is not the innermost layer: Esc leaves it");
    assert_eq!(text, "!");
}
