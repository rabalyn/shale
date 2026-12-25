//! A plain `.xml` that holds a diagram (EXT-518) and the import of a file a format claims (EXT-519), in the whole window over the boxes of the test helper.

use super::edit_tests::{files, toasts};
use super::ui_tests::{window_with, W};
use crate::app::{Modal, View};
use crate::extension::diagram::testkit::{make, Plan, Script, ADDON};
use crate::import::dialog::ImportAction;
use crate::ui_test_support::poll_until;
use std::path::{Path, PathBuf};
use test_dir::TestDir;

const FORMAT: &str =
    "\n[[file_formats]]\nid = \"boxes\"\nname = \"Boxes\"\nkind = \"diagram\"\nsuffixes = [\".boxes\", \".boxes.xml\"]\nnew_suffix = \".boxes\"\nxml_roots = [\"boxes\"]\nlimits = { max_bytes = 65536, max_pages = 10, max_items = 100 }\n";
const XML: &[u8] = b"<?xml version=\"1.0\"?>\n<!-- made by hand -->\n<boxes a=\"1\"/>\n";

fn world(tag: &str, on: bool, files: &[(&str, &[u8])]) -> W {
    let vault = TestDir::new(&format!("{tag}-vault"));
    for (name, bytes) in files {
        crate::fsutil::write_atomic(&vault.join(name), bytes).unwrap();
    }
    let plan = Plan::new(&[]);
    window_with(tag, vault, None, on, (ADDON, "name = \"Paper\"", FORMAT), make(Script::default(), &plan, &Default::default()))
}

fn read(w: &W, name: &str) -> Vec<u8> {
    std::fs::read(w.vault.join(name)).unwrap()
}

fn open(w: &mut W, name: &str) {
    w.app.open(Path::new(name), false);
}

// spec: EXT-518
#[test]
fn ext_518_an_xml_that_holds_a_diagram_stays_text_and_the_copy_opens() {
    let mut w = world("xml-offer", true, &[("Plan.xml", XML)]);
    open(&mut w, "Plan.xml");
    assert!(matches!(w.view(), View::Text(_)), "{:?}", w.view());
    assert!(w.says("This file holds a Boxes diagram."));
    w.click("Open as diagram");
    w.until("the copy is open", |w| matches!(w.view(), View::Diagram(_)));
    assert_eq!(w.view(), View::Diagram(PathBuf::from("Plan.boxes")));
    assert_eq!((read(&w, "Plan.boxes"), read(&w, "Plan.xml")), (XML.to_vec(), XML.to_vec()));
    // the name is taken now: a second copy is numbered and nothing is replaced
    crate::fsutil::write_atomic(&w.vault.join("Plan.boxes"), b"mine").unwrap();
    w.app.open_xml_copy(Path::new("Plan.xml"));
    assert_eq!(files(&w.vault).into_iter().filter(|n| n.ends_with(".boxes")).count(), 2);
    assert_eq!((read(&w, "Plan.boxes"), read(&w, "Plan 1.boxes")), (b"mine".to_vec(), XML.to_vec()));
}

// spec: EXT-518
#[test]
fn ext_518_no_offer_and_no_file_without_the_add_on_for_another_root_or_past_the_limit() {
    let big = [XML, &vec![b' '; 70_000][..]].concat();
    let other: &[u8] = b"<?xml version=\"1.0\"?><project><boxes/></project>";
    for (tag, on, name, bytes, offer) in [("xml-off", false, "Plan.xml", XML, false), ("xml-other", true, "Plan.xml", other, false), ("xml-txt", true, "Plan.txt", XML, false), ("xml-big", true, "Plan.xml", &big[..], true)] {
        let mut w = world(tag, on, &[(name, bytes)]);
        open(&mut w, name);
        assert_eq!(w.says("Open as diagram"), offer, "{tag}");
        w.app.open_xml_copy(Path::new(name));
        assert!(files(&w.vault).iter().all(|n| !n.ends_with(".boxes")), "{tag}: {}", toasts(&w));
        assert!(toasts(&w).contains("No file was made") || toasts(&w).contains("was not copied"), "{tag}: {}", toasts(&w));
        assert_eq!(read(&w, name), bytes, "{tag}");
    }
}

/// A file of the folder outside the vault that holds `bytes`.
fn outside(tag: &str, name: &str, bytes: &[u8]) -> (TestDir, PathBuf) {
    let dir = TestDir::new(tag);
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    (dir, path)
}

/// Drop the files onto the window and press Import.
fn import(w: &mut W, paths: &[PathBuf]) -> Vec<String> {
    let (items, notes) = crate::import::items_from_paths(paths);
    w.app.open_import(items, notes, None);
    let Some(Modal::Import(d)) = &w.app.modal else { panic!("no dialog: {}", toasts(w)) };
    let kinds = d.items.iter().map(|i| i.kind().to_string()).collect();
    // (Import is off while the files of the vault are read to see whether it holds the bytes already)
    poll_until("the import", || {
        w.hl.frame(&mut w.app, vec![]);
        let Some(Modal::Import(mut d)) = w.app.modal.take() else { return true };
        let done = w.app.import_action(&mut d, ImportAction::Import);
        if !done {
            w.app.modal = Some(Modal::Import(d));
        }
        done
    });
    kinds
}

/// The files of the vault below `z_media`, by name without the date.
fn media(w: &W) -> Vec<(String, PathBuf)> {
    let (y, m, _) = crate::media::local_date();
    let folder = Path::new("z_media").join(format!("{y:04}")).join(format!("{m:02}"));
    let mut out: Vec<(String, PathBuf)> = files(&w.vault.join(&folder)).into_iter().map(|n| (n.get(7..).unwrap_or_default().to_string(), folder.join(&n))).collect();
    out.sort();
    out
}

// spec: EXT-519
#[test]
fn ext_519_an_imported_diagram_is_copied_as_its_file_and_opened() {
    let mut w = world("import-diagram", true, &[("a.md", b"# a\n")]);
    // (more than 4 KiB: smaller files are never looked up as held already, IMP-106)
    let bytes = [XML, &[b' '; 5000][..]].concat();
    let (_dir, path) = outside("import-diagram-from", "Plan.boxes.xml", &bytes);
    assert_eq!(import(&mut w, std::slice::from_ref(&path)), ["Diagram"]);
    let saved = media(&w);
    assert_eq!(saved.len(), 1, "{saved:?}");
    assert_eq!(saved[0].0, "Plan.boxes.xml");
    assert_eq!(std::fs::read(w.vault.join(&saved[0].1)).unwrap(), bytes);
    assert_eq!(files(&w.vault).into_iter().filter(|n| n.ends_with(".md")).collect::<Vec<_>>(), ["a.md"], "no note is made");
    w.until("the diagram is open", |w| matches!(w.view(), View::Diagram(_)));
    assert_eq!(w.view(), View::Diagram(saved[0].1.clone()));
    // the same bytes again: nothing is written and the file the vault holds is opened
    w.app.open(Path::new("a.md"), false);
    w.until("the note is open", |w| !matches!(w.view(), View::Diagram(_)));
    let (_dir2, again) = outside("import-diagram-again", "Plan.boxes.xml", &bytes);
    import(&mut w, &[again]);
    assert_eq!(media(&w), saved);
    w.until("the held diagram is open", |w| w.view() == View::Diagram(saved[0].1.clone()));
}

// spec: EXT-519
#[test]
fn ext_519_without_the_add_on_and_for_a_disguised_program_the_file_is_an_attachment() {
    let mut off = world("import-off", false, &[]);
    let (_dir, path) = outside("import-off-from", "Plan.boxes", XML);
    assert_eq!(import(&mut off, &[path]), ["Files"]);
    let mut on = world("import-program", true, &[]);
    let (_dir2, program) = outside("import-program-from", "Run.boxes", b"\x7fELF\x02\x01\x01\x00\x00\x00\x00\x00\x00\x00\x00\x00");
    assert_eq!(import(&mut on, &[program]), ["Files"]);
    assert!(media(&on).iter().all(|(n, _)| !n.ends_with(".boxes")), "{:?}", media(&on));
}
