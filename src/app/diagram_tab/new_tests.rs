//! "New draw.io diagram" (EXT-513 to EXT-516) in the whole window over the boxes of the test helper, whose manifest here says how a new file is made. The add-on's answer
//! is taken in by a frame, so what a test changes between the ask and the next frame is changed "while the add-on was working". Nothing is timed (DEV-130).

use super::edit_tests::{files, toasts};
use super::ui_tests::{window_with, W};
use crate::extension::diagram::testkit::{make, Fault, Plan, SaveOut, Script, ADDON};
use crate::palette::Context;
use crate::ui_test_support::HeldClock;
use shale_source_protocol::{DIAGRAM_OPEN, DIAGRAM_SAVE};
use std::path::Path;
use test_dir::TestDir;

const FORMAT: &str =
    "\n[[file_formats]]\nid = \"boxes\"\nname = \"Boxes\"\nkind = \"diagram\"\nsuffixes = [\".boxes\"]\nnew_suffix = \".boxes\"\nmenu_label = \"New boxes diagram\"\nlimits = { max_bytes = 1048576, max_pages = 10, max_items = 100 }\n";
const KEY: &str = "testboxes/boxes";

fn world(tag: &str, on: bool, script: Script, faults: &[(&'static str, Fault)]) -> W {
    let vault = TestDir::new(&format!("{tag}-vault"));
    std::fs::create_dir(vault.join("Sub")).unwrap();
    crate::fsutil::write_atomic(&vault.join("Sub/Note.md"), b"first\n").unwrap();
    let plan = Plan::new(faults);
    window_with(tag, vault, None, on, (ADDON, "name = \"Paper\"", FORMAT), make(script, &plan, &Default::default()))
}

/// Ask for a diagram and give frames until the answer was taken in.
fn ask(w: &mut W, folder: &str, embed: Option<&str>) {
    w.app.new_diagram(KEY, Path::new(folder), embed.map(Into::into));
}

fn finish(w: &mut W) {
    w.until("the answer is taken in", |w| !w.app.diagram_tabs.making());
}

/// The diagrams of a folder of the vault.
fn made(w: &W, folder: &str) -> Vec<String> {
    files(&w.vault.join(folder)).into_iter().filter(|n| n.ends_with(".boxes")).collect()
}

// spec: EXT-513
#[test]
fn ext_513_the_entries_show_only_while_an_add_on_that_makes_new_files_is_on() {
    let listed = |w: &W| {
        let context = Context { new_diagram: w.app.side.new_diagram, ..Context::default() };
        w.app.palette.items(&w.app.keymap, &context).iter().any(|i| i.label == "New draw.io diagram")
    };
    let mut off = world("diagram-new-off", false, Script::default(), &[]);
    assert!(off.app.diagram_tabs.offers().is_empty() && !listed(&off) && !off.app.side.shows(crate::sidebar::Item::Diagram));
    assert!(!off.says("New boxes diagram"));
    off.app.new_diagram_command();
    assert!(!off.app.diagram_tabs.making() && toasts(&off).contains("No add-on that can make a diagram is on"), "{}", toasts(&off));

    let mut on = world("diagram-new-on", true, Script::default(), &[]);
    let offers = on.app.diagram_tabs.offers();
    assert_eq!((offers.len(), offers[0].label.as_str(), offers[0].insert_label().as_str()), (1, "New boxes diagram", "Insert new Boxes diagram here"));
    assert!(listed(&on) && on.app.side.shows(crate::sidebar::Item::Diagram));
    assert!(on.says("New boxes diagram"), "the file list and the empty view offer it");
}

// spec: EXT-515
#[test]
fn ext_515_a_new_diagram_is_a_new_file_of_the_folder_and_opens_in_a_tab() {
    let _clock = HeldClock::new();
    let mut w = world("diagram-new-file", true, Script::default(), &[]);
    ask(&mut w, "Sub", None);
    finish(&mut w);
    let names = made(&w, "Sub");
    assert_eq!(names.len(), 1, "{names:?} {}", toasts(&w));
    assert!(names[0].ends_with("Diagram.boxes"), "{names:?}");
    assert_eq!(std::fs::read(w.vault.join("Sub").join(&names[0])).unwrap(), b"boxes\n");
    let rel = Path::new("Sub").join(&names[0]);
    assert_eq!(w.view(), crate::app::View::Diagram(rel.clone()));
    assert!(w.app.vault.as_ref().unwrap().file(&rel).is_some(), "the file is in the index");

    // a second one does not touch the first
    crate::fsutil::write_atomic(&w.vault.join(&rel), b"boxes\nmine 1 1\n").unwrap();
    ask(&mut w, "Sub", None);
    finish(&mut w);
    assert_eq!(made(&w, "Sub").len(), 2);
    assert_eq!(std::fs::read(w.vault.join(&rel)).unwrap(), b"boxes\nmine 1 1\n");
}

// spec: EXT-515
#[test]
fn ext_515_a_file_that_appears_while_the_add_on_works_is_left_as_it_is() {
    let _clock = HeldClock::new();
    let mut w = world("diagram-new-appears", true, Script::default(), &[]);
    ask(&mut w, "Sub", None);
    // the name the new file would get, taken by someone else before the answer is taken in
    let name = w.app.with_date_prefix("Diagram.boxes");
    crate::fsutil::write_atomic(&w.vault.join("Sub").join(&name), b"theirs").unwrap();
    finish(&mut w);
    assert_eq!(std::fs::read(w.vault.join("Sub").join(&name)).unwrap(), b"theirs");
    assert_eq!(made(&w, "Sub").len(), 2, "{}", toasts(&w));
}

/// What is wrong with the add-on: a name, the script of its helper and the calls that fail.
type Case = (&'static str, Script, &'static [(&'static str, Fault)]);

// spec: EXT-515, EXT-514
#[test]
fn ext_515_an_add_on_that_fails_or_does_not_know_how_leaves_no_file_and_says_so() {
    let _clock = HeldClock::new();
    let bad = |blank: &'static [u8]| Script { blank: Some(blank), ..Script::default() };
    let cases: [Case; 8] = [
        ("old", Script { blank: None, ..Script::default() }, &[]),
        ("error", Script { open_error: Some("no"), ..Script::default() }, &[]),
        ("dies", Script::default(), &[(DIAGRAM_SAVE, Fault::Die), (DIAGRAM_SAVE, Fault::Die), (DIAGRAM_SAVE, Fault::Die)]),
        ("dies-at-open", Script::default(), &[(DIAGRAM_OPEN, Fault::Die), (DIAGRAM_OPEN, Fault::Die), (DIAGRAM_OPEN, Fault::Die)]),
        ("damaged", Script { save: SaveOut::Damaged, ..Script::default() }, &[]),
        ("empty", Script { save: SaveOut::Empty, ..Script::default() }, &[]),
        ("two-pages", bad(b"boxes\npage p2\n"), &[]),
        ("read-only", Script { read_only: Some("it cannot be changed"), ..Script::default() }, &[]),
    ];
    for (name, script, faults) in cases {
        let mut w = world(&format!("diagram-new-{name}"), true, script, faults);
        ask(&mut w, "Sub", Some("Sub/Note.md"));
        finish(&mut w);
        assert_eq!(files(&w.vault.join("Sub")), ["Note.md"], "{name}: {}", toasts(&w));
        assert!(toasts(&w).contains("No file was made"), "{name}: {}", toasts(&w));
        assert_eq!(std::fs::read(w.vault.join("Sub/Note.md")).unwrap(), b"first\n", "{name}");
    }
}

// spec: EXT-515
#[test]
fn ext_515_nothing_is_written_when_the_vault_or_the_folder_went_while_the_add_on_worked() {
    let _clock = HeldClock::new();
    // the vault is left
    let mut w = world("diagram-new-left", true, Script::default(), &[]);
    ask(&mut w, "Sub", None);
    let other = TestDir::new("diagram-new-left-other");
    std::fs::create_dir(other.join("Sub")).unwrap();
    w.app.open_vault(&other);
    w.hl.frames(&mut w.app, 2);
    assert!(!w.app.diagram_tabs.making() && toasts(&w).contains("the vault was closed"), "{}", toasts(&w));
    assert!(made(&w, "Sub").is_empty() && files(&other.join("Sub")).is_empty());

    // the folder is removed, and is not made again
    let mut w = world("diagram-new-folder", true, Script::default(), &[]);
    ask(&mut w, "Sub", None);
    std::fs::remove_dir_all(w.vault.join("Sub")).unwrap();
    finish(&mut w);
    assert!(!w.vault.join("Sub").exists() && toasts(&w).contains("is not there any more"), "{}", toasts(&w));

    // the add-on is switched off
    let mut w = world("diagram-new-switched", true, Script::default(), &[]);
    ask(&mut w, "Sub", None);
    w.app.cfg.enabled_addons.clear();
    finish(&mut w);
    assert!(made(&w, "Sub").is_empty(), "{}", toasts(&w));

    // the same vault folder under another root: the answer is not for this vault
    let mut w = world("diagram-new-root", true, Script::default(), &[]);
    ask(&mut w, "Sub", None);
    let elsewhere = TestDir::new("diagram-new-root-other");
    std::fs::create_dir(elsewhere.join("Sub")).unwrap();
    w.app.vault.as_mut().unwrap().root = elsewhere.to_path_buf();
    finish(&mut w);
    assert!(files(&elsewhere.join("Sub")).is_empty() && made(&w, "Sub").is_empty() && toasts(&w).contains("another vault is open"), "{}", toasts(&w));
}

// spec: EXT-516
#[test]
fn ext_516_the_embed_goes_into_the_note_as_it_is_then_and_a_note_that_is_gone_keeps_the_file() {
    let _clock = HeldClock::new();
    let note = Path::new("Sub/Note.md");
    let mut w = world("diagram-new-embed", true, Script::default(), &[]);
    w.app.open(note, false);
    w.hl.frames(&mut w.app, 2);
    ask(&mut w, "Sub", Some("Sub/Note.md"));
    // typed while the add-on worked
    let doc = w.app.notes.get_mut(note).unwrap();
    doc.text = "first\ntyped".into();
    doc.dirty = true;
    finish(&mut w);
    let names = made(&w, "Sub");
    assert_eq!(names.len(), 1);
    let text = w.app.notes.get(note).map(|d| d.text.clone()).unwrap();
    // (the app writes `created` and `modified` above the text)
    assert!(text.ends_with(&format!("first\ntyped\n![[{}]]\n", names[0])), "{text:?} {}", toasts(&w));
    assert_eq!(std::fs::read_to_string(w.vault.join(note)).unwrap(), text);

    // a note that is not open is changed on disk
    let mut w = world("diagram-new-embed-disk", true, Script::default(), &[]);
    ask(&mut w, "Sub", Some("Sub/Note.md"));
    finish(&mut w);
    let text = std::fs::read_to_string(w.vault.join(note)).unwrap();
    assert!(text.ends_with(&format!("first\n![[{}]]\n", made(&w, "Sub")[0])), "{text:?}");

    // the note is gone: the diagram stays, the note is not made again, the person is told
    let mut w = world("diagram-new-embed-gone", true, Script::default(), &[]);
    ask(&mut w, "Sub", Some("Sub/Note.md"));
    std::fs::remove_file(w.vault.join(note)).unwrap();
    finish(&mut w);
    assert_eq!(made(&w, "Sub").len(), 1);
    assert!(!w.vault.join(note).exists() && toasts(&w).contains("its link was not put into"), "{}", toasts(&w));
}
