//! Turn selection into note (EDIT-450 to EDIT-455) and Change type to (EDIT-460 to EDIT-465): no case loses or overwrites text.

use super::*;
use crate::app::data_tests::{app_in, toasted, type_text};
use crate::palette::Answer;
use crate::vault_state::{AddressBook, BookKind, FolderRule};
use std::path::Path;

/// The answers of the box come back to the handler of the flow's source.
fn answer(app: &mut ShaleApp, flow: &Flow) {
    app.palette.begin(flow.clone());
    let handler = app.palette_handlers.get(&flow.source).cloned().expect("a handler of the source");
    handler(app, flow);
}

const NOTE: &str = "# Plan\n\nkeep above\n\n## Trip\n\n- [ ] book [[Hotel]] ![](./pic.png)\n\nkeep below\n";

fn opened(tag: &str, files: &[(&str, &[u8])]) -> (ShaleApp, test_dir::TestDir, egui::Context) {
    let (mut app, d) = app_in(tag, files);
    app.cfg.date_prefix_new_notes = false;
    let ctx = egui::Context::default();
    app.ctx = Some(ctx.clone());
    app.open(Path::new(files[0].0), false);
    (app, d, ctx)
}

/// The buffer of `rel` without the `created:` and `modified:` a save puts in (VAULT-045).
fn text(app: &ShaleApp, rel: &str) -> String {
    crate::note_props::unstamped(&app.notes[Path::new(rel)].text).to_string()
}

fn raw(app: &ShaleApp, rel: &str) -> String {
    app.notes[Path::new(rel)].text.to_string()
}

fn disk(d: &Path, rel: &str) -> Option<String> {
    crate::fsutil::read_to_string(d.join(rel)).ok()
}

fn split_of(app: &ShaleApp, rel: &str, part: &str) -> Split {
    let seen = raw(app, rel);
    let at = seen.find(part).expect("the part to turn into a note");
    Split { rel: PathBuf::from(rel), sel: at..at + part.len(), seen: Arc::new(seen) }
}

const PART: &str = "## Trip\n\n- [ ] book [[Hotel]] ![](./pic.png)";

// spec: EDIT-451
#[test]
fn edit_451_the_name_is_the_first_heading_else_the_first_line() {
    assert_eq!(suggested_name("some words\n## The [[Trip|journey]] *plan*\nmore"), "The Trip-journey plan");
    assert_eq!(suggested_name("\n- [ ] call Ada\nmore"), "call Ada");
    assert_eq!(suggested_name("#tag and words"), "tag and words");
}

// spec: EDIT-450, EDIT-452
#[test]
fn edit_452_the_note_is_made_first_then_a_link_takes_the_place_and_one_undo_brings_the_text_back() {
    let (mut app, d, _) = opened("edit-452", &[("Plan.md", NOTE.as_bytes())]);
    let split = split_of(&app, "Plan.md", PART);
    app.split_into(split, Path::new(""), "Trip");
    let made = disk(&d, "Trip.md").expect("the new note");
    assert!(made.contains(PART), "{made}");
    let after = NOTE.replace(PART, "[[Trip]]");
    assert_eq!(text(&app, "Plan.md"), after);
    let mut undone = raw(&app, "Plan.md");
    assert!(app.undo.of(Path::new("Plan.md")).undo(&mut undone).is_some());
    assert_eq!(crate::note_props::unstamped(&undone), NOTE, "one step");
    assert!(disk(&d, "Trip.md").is_some(), "undo leaves the new note");
}

// spec: EDIT-452
#[test]
fn edit_452_a_file_of_that_name_is_not_overwritten_and_the_note_stays() {
    let (mut app, d, _) = opened("edit-452-there", &[("Plan.md", NOTE.as_bytes()), ("Trip.md", b"mine\n")]);
    let split = split_of(&app, "Plan.md", PART);
    app.split_into(split, Path::new(""), "Trip");
    assert_eq!(disk(&d, "Trip.md").unwrap(), "mine\n");
    assert_eq!(disk(&d, "Trip 1.md"), None);
    assert_eq!(text(&app, "Plan.md"), NOTE);
    assert!(toasted(&app, "Trip.md"));
}

// spec: EDIT-452
#[test]
fn edit_452_when_the_new_note_cannot_be_written_the_open_note_stays() {
    // a file where the folder should be: nothing can be written there
    let (mut app, d, _) = opened("edit-452-fail", &[("Plan.md", NOTE.as_bytes()), ("block", b"a file\n")]);
    let split = split_of(&app, "Plan.md", PART);
    app.split_into(split, Path::new("block"), "Trip");
    assert_eq!(text(&app, "Plan.md"), NOTE);
    assert_eq!(disk(&d, "block").unwrap(), "a file\n");
    assert!(!app.toasts.is_empty(), "a message says why");
}

// spec: EDIT-452
#[test]
fn edit_452_typing_before_the_selection_moves_it_and_a_change_of_it_keeps_both() {
    let (mut app, d, _) = opened("edit-452-typed", &[("Plan.md", NOTE.as_bytes())]);
    let split = split_of(&app, "Plan.md", PART);
    // more text behind the selection: it is still exactly there
    type_text(&mut app, "Plan.md", &format!("{NOTE}typed\n"));
    app.split_into(split, Path::new(""), "Trip");
    assert_eq!(text(&app, "Plan.md"), format!("{}typed\n", NOTE.replace(PART, "[[Trip]]")));

    // the selection itself changed: the new note is made, the open note is left
    let changed = NOTE.replace("book", "cancel");
    type_text(&mut app, "Plan.md", NOTE);
    let split = split_of(&app, "Plan.md", PART);
    type_text(&mut app, "Plan.md", &changed);
    app.split_into(split, Path::new(""), "Other");
    assert!(disk(&d, "Other.md").unwrap().contains(PART));
    assert_eq!(text(&app, "Plan.md"), changed);
    assert!(toasted(&app, "Other"));
}

// spec: EDIT-452
#[test]
fn edit_452_a_tab_closed_meanwhile_gets_the_link_only_when_the_text_is_still_there() {
    let (mut app, d, _) = opened("edit-452-closed", &[("Plan.md", NOTE.as_bytes()), ("Other.md", b"x\n")]);
    let split = split_of(&app, "Plan.md", PART);
    app.open(Path::new("Other.md"), false);
    app.notes.remove(Path::new("Plan.md"));
    app.split_into(split.clone(), Path::new(""), "Trip");
    assert!(disk(&d, "Plan.md").unwrap().contains("[[Trip]]"));
    assert_eq!(text(&app, "Other.md"), "x\n");

    crate::fsutil::write_atomic(&d.join("Plan.md"), b"another program wrote this\n").unwrap();
    app.split_into(split, Path::new(""), "Again");
    assert!(disk(&d, "Again.md").unwrap().contains(PART));
    assert_eq!(disk(&d, "Plan.md").unwrap(), "another program wrote this\n");
    assert!(toasted(&app, "Again"));
}

// spec: EDIT-453
#[test]
fn edit_453_links_and_pictures_lead_to_the_same_files_from_another_folder() {
    let note = "see\n\n![](./pic.png) [doc](other/doc.md) [[#Stays]] [[#Goes]]\n\n## Stays\n";
    let part = "![](./pic.png) [doc](other/doc.md) [[#Stays]] [[#Goes]]";
    let (mut app, d, _) = opened("edit-453", &[("a/Plan.md", note.as_bytes()), ("a/pic.png", b"p"), ("a/other/doc.md", b"d\n"), ("pic.png", b"other")]);
    let split = split_of(&app, "a/Plan.md", part);
    app.split_into(split, Path::new("b"), "Moved");
    let made = disk(&d, "b/Moved.md").unwrap();
    let v = app.vault.as_ref().unwrap();
    let new = Path::new("b/Moved.md");
    let found: Vec<_> = markdown::find_links(&made).iter().map(|l| v.resolve(&markdown::written_target(&made, l), Some(new))).collect();
    assert_eq!(found[0], Some(PathBuf::from("a/pic.png")), "{made}");
    assert_eq!(found[1], Some(PathBuf::from("a/other/doc.md")), "{made}");
    assert!(made.contains("[[Plan#Stays]]"), "{made}");
}

// spec: EDIT-454
#[test]
fn edit_454_definitions_the_selection_needs_are_copied_and_ones_used_elsewhere_refuse() {
    let note = "a[^1] [x][ref]\n\nb[^2]\n\n[^1]: one\n[^2]: two\n[ref]: https://example.org\n";
    assert_eq!(definitions_for(note, 0..note.find("\n\nb").unwrap()), Ok(vec!["[^1]: one".to_string(), "[ref]: https://example.org".to_string()]));
    let held = note.find("[^1]: one").unwrap()..note.len();
    assert_eq!(definitions_for(note, held), Err(()), "the rest of the note uses what the selection holds");
    assert_eq!(definitions_for(note, 0..note.len()), Ok(Vec::new()));

    let (mut app, d, _) = opened("edit-454", &[("N.md", note.as_bytes())]);
    let held = split_of(&app, "N.md", "[^1]: one");
    app.split_from(&egui::Context::default(), Path::new("N.md"), &held.seen, held.sel);
    assert!(app.palette.flow.is_none() && text(&app, "N.md") == note, "refused, nothing asked");
    let split = split_of(&app, "N.md", "a[^1] [x][ref]");
    app.split_into(split, Path::new(""), "Part");
    let made = disk(&d, "Part.md").unwrap();
    assert!(made.contains("[^1]: one") && made.contains("[ref]: https://example.org"), "{made}");
    assert_eq!(text(&app, "N.md"), note.replace("a[^1] [x][ref]", "[[Part]]"), "the definitions stay here too");
}

// spec: EDIT-450
#[test]
fn edit_450_without_a_selection_or_in_front_matter_nothing_is_asked() {
    let note = "---\na: 1\n---\nbody\n\n\n";
    let (mut app, _d, ctx) = opened("edit-450-off", &[("N.md", note.as_bytes())]);
    let rel = Path::new("N.md");
    let end = note.len();
    for sel in [0..0, end - 2..end, 4..8] {
        app.toasts.clear();
        app.split_from(&ctx, rel, note, sel.clone());
        assert!(app.palette.flow.is_none(), "{sel:?}");
        assert_eq!(app.toasts.len(), 1, "{sel:?}");
    }
    assert_eq!(text(&app, "N.md"), note);
}

// spec: EDIT-450, PAL-013
#[test]
fn edit_450_the_name_then_the_folder_are_asked_and_the_answers_make_the_note() {
    let (mut app, d, ctx) = opened("edit-450-ask", &[("a/Plan.md", NOTE.as_bytes())]);
    let rel = Path::new("a/Plan.md");
    let at = NOTE.find(PART).unwrap();
    app.split_from(&ctx, rel, NOTE, at..at + PART.len() + 1);
    let mut flow = app.palette.flow.clone().expect("the name is asked");
    flow.answers.push(Answer::Text("Trip".into()));
    answer(&mut app, &flow);
    flow.answers.push(Answer::Folder(PathBuf::from("a")));
    answer(&mut app, &flow);
    assert!(disk(&d, "a/Trip.md").unwrap().contains(PART));
    assert!(text(&app, "a/Plan.md").contains("[[Trip]]\n\nkeep below"));
}

// spec: EDIT-455, TPL-040
#[test]
fn edit_455_a_folder_with_a_rule_makes_the_note_from_its_template_and_never_drops_the_text() {
    let (mut app, d, _) = opened("edit-455", &[("Plan.md", NOTE.as_bytes()), ("templates/notes/Meet.md", b"# Meeting\n")]);
    app.vdata.settings.templates.folder_rules.push(FolderRule { folder: "Meetings".into(), template: "Meet".into() });
    let split = split_of(&app, "Plan.md", PART);
    app.split_into(split, Path::new("Meetings"), "Trip");
    let made = disk(&d, "Meetings/Trip.md").expect("made by the rule");
    assert!(made.contains("# Meeting") && made.contains("book [[Hotel]] ![](../pic.png)"), "{made}");
    assert!(text(&app, "Plan.md").contains("[[Trip]]"));
}

// spec: EDIT-461
#[test]
fn edit_461_the_type_changes_in_one_undo_step() {
    let note = "---\ntags: [x]\n---\nbody\n";
    let (mut app, _d, _) = opened("edit-461", &[("N.md", note.as_bytes())]);
    assert!(!app.change_type(Path::new("N.md"), "meeting"), "no folder to move to");
    let new = raw(&app, "N.md");
    assert!(new.contains("type: meeting") && new.contains("tags: [x]"), "{new}");
    let mut undone = new;
    assert!(app.undo.of(Path::new("N.md")).undo(&mut undone).is_some());
    assert_eq!(crate::note_props::unstamped(&undone), note);
}

// spec: EDIT-462
#[test]
fn edit_462_damaged_read_only_unopened_and_synced_notes_are_left_alone() {
    let damaged = "---\ntags: [a, b\n---\nbody\n";
    let (mut app, d, _) = opened("edit-462", &[("N.md", damaged.as_bytes()), ("R.md", b"x\n")]);
    let n = Path::new("N.md");
    assert!(!app.change_type(n, "meeting"));
    assert_eq!(text(&app, "N.md"), damaged);
    assert_eq!(disk(&d, "N.md").unwrap(), damaged);
    assert_eq!(app.toasts.len(), 1);

    app.open(Path::new("R.md"), false);
    let r = Path::new("R.md");
    assert_eq!(app.type_change_off(r, "x\n"), None);
    let was = std::fs::metadata(d.join("R.md")).unwrap().permissions();
    let mut read_only = was.clone();
    read_only.set_readonly(true);
    std::fs::set_permissions(d.join("R.md"), read_only).unwrap();
    assert!(app.type_change_off(r, "x\n").is_some());
    assert!(!app.change_type(r, "meeting"));
    assert_eq!(text(&app, "R.md"), "x\n");
    app.split_from(&egui::Context::default(), r, "x\n", 0..1);
    assert!(app.palette.flow.is_none(), "a read-only note is not split");
    // a tab that does not show the note
    assert!(app.type_change_off(n, "x\n").is_some());
    // so that the folder can be removed everywhere
    std::fs::set_permissions(d.join("R.md"), was).unwrap();
}

// spec: EDIT-462
#[test]
fn edit_462_a_note_of_a_synced_address_book_keeps_its_type() {
    let (mut app, _d, _) = opened("edit-462-synced", &[("Z/Ada.md", b"hi\n")]);
    app.vdata.settings.address_books = vec![AddressBook { name: "Z".into(), folder: "Z".into(), kind: BookKind::Zammad, ..Default::default() }];
    assert!(!app.change_type(Path::new("Z/Ada.md"), "meeting"));
    assert_eq!(text(&app, "Z/Ada.md"), "hi\n");
    assert_eq!(app.toasts.len(), 1);
}

// spec: EDIT-452
#[test]
fn edit_452_line_ends_of_the_note_and_of_the_moved_text_stay() {
    let note = "a\r\n\r\n- one\r\n- two\r\n\r\nz\r\n";
    let (mut app, d, _) = opened("edit-452-crlf", &[("N.md", note.as_bytes())]);
    let split = split_of(&app, "N.md", "- one\r\n- two");
    app.split_into(split, Path::new(""), "List");
    assert!(disk(&d, "List.md").unwrap().contains("- one\r\n- two\r\n"));
    assert_eq!(text(&app, "N.md"), "a\r\n\r\n[[List]]\r\n\r\nz\r\n");
}

// spec: EDIT-463, PPL-024
#[test]
fn edit_463_a_person_is_offered_a_move_into_the_address_book() {
    let (mut app, d, ctx) = opened("edit-463", &[("Ada.md", b"hi\n")]);
    app.vdata.settings.address_books = vec![AddressBook { name: "Friends".into(), folder: "People".into(), kind: BookKind::Own, ..Default::default() }];
    let rel = Path::new("Ada.md");
    app.type_from_menu(&ctx, rel, "person");
    assert!(text(&app, "Ada.md").contains("type: person"));
    let mut flow = app.palette.flow.clone().expect("where it goes is asked");
    flow.answers.push(Answer::Choice(0));
    answer(&mut app, &flow);
    app.finish_move_job();
    assert!(disk(&d, "People/Ada.md").unwrap().contains("type: person"));
    assert_eq!(disk(&d, "Ada.md"), None);
}

// spec: EDIT-455, TPL-040
#[test]
fn edit_455_esc_in_the_questions_of_the_folder_template_changes_nothing() {
    let template = "{{prompt:Who is it}}\n{{selection}}\n";
    let (mut app, d, _) = opened("edit-455-esc", &[("Plan.md", NOTE.as_bytes()), ("templates/notes/Meet.md", template.as_bytes())]);
    app.vdata.settings.templates.folder_rules.push(FolderRule { folder: "Meetings".into(), template: "Meet".into() });
    let split = split_of(&app, "Plan.md", PART);
    app.split_into(split, Path::new("Meetings"), "Trip");
    assert!(app.palette.flow.is_some(), "the template asks first");
    let ctx = app.ctx.clone().expect("a window");
    app.palette.close(&ctx);
    assert_eq!(disk(&d, "Meetings/Trip.md"), None);
    assert_eq!(text(&app, "Plan.md"), NOTE);
}

// spec: EDIT-450, EDIT-460, KEY-002
#[test]
fn edit_450_the_two_actions_work_from_a_key() {
    let (mut app, _d, ctx) = opened("edit-450-key", &[("N.md", b"one\n")]);
    app.note_key(&ctx, KeyAction::NoteChangeType);
    assert_eq!(app.palette.flow.as_ref().map(|f| f.source.as_str()), Some(TYPE_SOURCE));
    app.palette.close(&ctx);
    app.modal = None;
    app.note_key(&ctx, KeyAction::NoteTurnIntoNote);
    assert!(app.palette.flow.is_none(), "nothing is selected");
    assert!(toasted(&app, &crate::i18n::tr("menu-off-no-selection")));
}
