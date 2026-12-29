//! The "New document from a template…" wizard driven through the whole window, headless, with real
//! pointer events (TEX-071 to TEX-074): the kinds of every set, the choices, Create, Cancel, the
//! hand-written starter with its files, and the vault without sets.

use super::engine::Kind;
use super::sets_tests::{make_set, META};
use super::settings_ui_tests::{found, good, T};
use crate::app::Modal;
use std::path::Path;

const THESIS: &str = "name = \"Thesis\"\ndescription = \"A bachelor or master thesis\"\nmapping = \"book\"\nclass = \"my\"\n\
[[fields]]\nkey = \"title\"\nlabel = \"Title\"\ncommand = \"title\"\nrequired = true\n\
[[fields]]\nkey = \"author\"\nlabel = \"Author\"\ncommand = \"author\"\nrequired = true\n\
[[fields]]\nkey = \"type\"\nlabel = \"Type of the work\"\ncommand = \"type\"\nchoices = [\"Bachelor thesis\", \"Master thesis\"]\n";
const SLIDES: &str = "name = \"Talk\"\ndescription = \"Slides for a talk\"\nmapping = \"beamer\"\nclass = \"my\"\n[[fields]]\nkey = \"title\"\nlabel = \"Title\"\ncommand = \"title\"\nrequired = true\n";

fn window(tag: &str) -> T {
    let mut t = T::new(tag, found(Ok(good(Kind::System, &[])), Err("not installed"), None));
    t.app.cfg.date_prefix_new_notes = false;
    t
}

fn open(t: &mut T, folder: &str) {
    // the wizard is opened from a folder that is there (SYNC-149 refuses one that is gone); one that cannot be made stays missing
    let _ = std::fs::create_dir_all(t.dir.join(folder));
    t.app.open_new_tex_document(Path::new(folder));
    t.hl.frames(&mut t.app, 4);
}

fn read(t: &T, rel: &str) -> String {
    std::fs::read_to_string(t.dir.join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

/// Click the text that is painted, for a control with no accessibility label of its own (a dropdown
/// shows its value as text).
fn click_text(t: &mut T, text: &str) {
    assert!(t.shows(text), "{text:?} in {:?}", t.painted());
    let at = t.hl.text.iter().find(|(s, _)| s == text).map(|(_, p)| *p + eframe::egui::vec2(6.0, 6.0)).unwrap();
    t.hl.click(&mut t.app, at, eframe::egui::PointerButton::Primary);
}

/// The files and folders at the top of the vault, sorted.
fn names(t: &T) -> Vec<String> {
    let mut found: Vec<String> = std::fs::read_dir(&t.dir).unwrap().filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    found.sort();
    found
}

fn active_note(t: &T) -> std::path::PathBuf {
    t.app.tabbar.tabs[t.app.tabbar.active].view.path().expect("a note is open").to_path_buf()
}

// spec: TEX-071, TEX-072
#[test]
fn tex_071_the_wizard_lists_every_kind_per_set_and_creates_the_note_in_the_folder_with_the_choice() {
    let mut t = window("newdoc-create");
    make_set(&t.dir, "hs", META, &[("thesis", THESIS), ("slides", SLIDES)]);
    make_set(&t.dir, "other", META.replace("Test set", "Other set").as_str(), &[("note", "name = \"Plain note\"\nmapping = \"article\"\nclass = \"my\"\n")]);
    std::fs::create_dir_all(t.dir.join("Work")).unwrap();
    open(&mut t, "Work");
    assert!(matches!(t.app.modal, Some(Modal::NewTexDocument(_))));
    for want in ["New document from a template", "Other set", "Plain note", "Test set", "Thesis", "A bachelor or master thesis", "Talk", "Slides for a talk", "Create", "Cancel"] {
        assert!(t.shows(want), "{want:?} in {:?}", t.painted());
    }
    assert!(!t.shows("Type of the work"), "the first kind of the first set is chosen: it has no choices");
    // pick the thesis and another type
    t.click("Thesis");
    assert!(t.shows("Type of the work"));
    click_text(&mut t, "Bachelor thesis");
    t.click("Master thesis");
    t.click("Create");
    assert!(t.app.modal.is_none(), "Create closes the wizard");
    assert_eq!(active_note(&t), Path::new("Work/Thesis.md"), "a new note of the folder, open in the editor");
    let text = crate::note_props::without_new_dates(&read(&t, "Work/Thesis.md"));
    assert!(text.starts_with("---\nlatex-template: hs/thesis\ntitle: <Title>\nauthor: <Author>\ntype: Master thesis\n---\n# Introduction\n"), "{text}");
    // the same kind again does not replace the note
    open(&mut t, "Work");
    t.click("Thesis");
    t.click("Create");
    assert_eq!(active_note(&t), Path::new("Work/Thesis 1.md"));
    assert!(read(&t, "Work/Thesis 1.md").contains("type: Bachelor thesis\n"), "the first choice when none was picked");
    // slides: frames
    open(&mut t, "");
    t.click("Talk");
    t.click("Create");
    assert_eq!(active_note(&t), Path::new("Talk.md"));
    assert!(crate::note_props::without_new_dates(&read(&t, "Talk.md")).contains("latex-template: hs/slides\ntitle: <Title>\n---\n## Outline\n"));
}

// spec: TEX-071
#[test]
fn tex_071_cancel_makes_nothing_and_a_vault_without_sets_says_where_to_import_one() {
    let mut t = window("newdoc-cancel");
    // no sets: the message and a way to the guided setup
    open(&mut t, "");
    assert!(t.shows("This vault has no template sets yet") && t.shows("Set up…"), "{:?}", t.painted());
    t.click("Set up…");
    assert!(matches!(t.app.modal, Some(Modal::TexSetup)), "the guided setup opens");
    // with a set: Cancel closes and creates nothing
    make_set(&t.dir, "hs", META, &[("thesis", THESIS)]);
    let before = names(&t);
    open(&mut t, "");
    t.click("Cancel");
    assert!(t.app.modal.is_none());
    let after = names(&t);
    assert_eq!(before, after);
    // Escape closes it too
    open(&mut t, "");
    t.hl.frame(&mut t.app, vec![eframe::egui::Event::Key { key: eframe::egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: eframe::egui::Modifiers::NONE }]);
    t.hl.frames(&mut t.app, 3);
    assert!(t.app.modal.is_none());
}

// spec: TEX-074
#[test]
fn tex_074_a_hand_written_starter_is_used_as_it_is_with_its_files_and_an_existing_file_stays() {
    let mut t = window("newdoc-hand");
    let dir = make_set(&t.dir, "hs", META, &[("thesis", THESIS)]);
    std::fs::create_dir_all(dir.join("starters")).unwrap();
    std::fs::write(dir.join("starters/thesis.md"), "---\nlatex-template: hs/thesis\ntitle: Mine\nauthor: Me\nbibliography: refs.bib\n---\n# Einleitung\n").unwrap();
    std::fs::write(dir.join("starters/refs.bib"), "@book{a, title={A}}").unwrap();
    open(&mut t, "Work");
    assert!(t.shows("ships its own starter note") && !t.shows("Type of the work"), "no choices for a note that is used as it is: {:?}", t.painted());
    t.click("Create");
    assert_eq!(crate::note_props::without_new_dates(&read(&t, "Work/Thesis.md")), "---\nlatex-template: hs/thesis\ntitle: Mine\nauthor: Me\nbibliography: refs.bib\n---\n# Einleitung\n");
    assert_eq!(read(&t, "Work/refs.bib"), "@book{a, title={A}}");
    // a second document: the bibliography of the folder is not replaced
    std::fs::write(t.dir.join("Work/refs.bib"), "@book{mine}").unwrap();
    open(&mut t, "Work");
    t.click("Create");
    assert_eq!(read(&t, "Work/refs.bib"), "@book{mine}");
    assert!(t.app.toasts.iter().any(|(m, _)| m == "Kept the refs.bib that is in the folder already"), "{:?}", t.app.toasts.iter().map(|t| &t.0).collect::<Vec<_>>());
    assert!(t.dir.join("Work/Thesis 1.md").exists());
}

// spec: TEX-074
#[test]
fn tex_074_a_file_next_to_the_starter_that_cannot_be_made_is_said_and_no_note_is_made() {
    let mut t = window("newdoc-fail");
    let dir = make_set(&t.dir, "hs", META, &[("thesis", THESIS)]);
    std::fs::create_dir_all(dir.join("starters")).unwrap();
    std::fs::write(dir.join("starters/thesis.md"), "---\nlatex-template: hs/thesis\n---\n# A\n").unwrap();
    std::fs::write(dir.join("starters/refs.bib"), "@book{a}").unwrap();
    // the folder of the new document is below a file
    std::fs::write(t.dir.join("blocker"), "x").unwrap();
    open(&mut t, "blocker/sub");
    t.click("Create");
    // the folder cannot be there: nothing is written, the person is told, and no note is made (SYNC-149)
    assert!(t.app.toasts.iter().any(|(m, _)| *m == crate::i18n::tr("tex-folder-gone")), "{:?}", t.app.toasts.iter().map(|t| &t.0).collect::<Vec<_>>());
    assert!(!t.dir.join("blocker/sub").exists());
}

// spec: EXT-275
#[test]
fn ext_275_the_new_document_wizard_shows_the_note_of_the_missing_add_on() {
    let mut t = window("newdoc-no-addon");
    t.app.tex.latex = super::export_ui_tests::no_add_on(false);
    t.app.open_new_tex_document(std::path::Path::new(""));
    assert!(t.shows("need the LaTeX add-on, which is not installed"), "{:?}", t.painted());
}
