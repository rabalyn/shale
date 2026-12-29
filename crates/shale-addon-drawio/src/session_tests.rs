//! One open diagram: the files written for its pages (DIO-091), the budget of the pictures over all pages (EXT-360), a cancel between the steps and the
//! names that are taken. The folders are made by the test and the reader is given the output folder as the host gives it.

use crate::answer::fit_notes;
use crate::session::{Session, CANCELLED, READ_ONLY};
use crate::testkit::{model, mxfile, picture_cell, tiny_png, TWO_PAGES};
use crate::{Diagram, Limits};
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{DisplayItem, DisplayPage};
use std::fs;
use std::path::Path;
use test_dir::TestDir;

/// A session over a file of these pages (`(name, cells)`), the page ids `p1`, `p2`, ...; its pictures may add up to `budget` bytes.
fn session(pages: &[(&str, String)], budget: usize, out: &Path) -> Session {
    let bytes = mxfile(&pages.iter().map(|(name, cells)| (*name, model(cells))).collect::<Vec<_>>());
    Session::with_budget(Diagram::read(bytes.as_bytes(), &Limits::STANDARD).expect("the test file reads"), out.to_path_buf(), budget)
}

/// The names of the files of a folder, sorted.
fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

/// The display list the helper wrote, read as the host reads it.
fn written(dir: &Path, file: &str) -> DisplayPage {
    DisplayPage::parse(&fs::read(dir.join(file)).unwrap()).expect("the host accepts what the helper wrote")
}

fn item<'a>(page: &'a DisplayPage, id: &str) -> &'a DisplayItem {
    page.items.iter().find(|i| i.id == id).expect("the item is on the page")
}

fn picture_of<'a>(page: &'a DisplayPage, id: &str) -> Option<&'a str> {
    item(page, id).picture.as_ref().map(|p| p.file.as_str())
}

// spec: DIO-091
#[test]
fn dio_091_the_pictures_of_all_pages_are_new_files_with_names_unique_over_the_pages_and_an_equal_picture_is_one_file() {
    let d = TestDir::new("drawio-session-names");
    let (one, two) = (tiny_png(1, 1), tiny_png(2, 2));
    // each page of the scene would call its first picture `picture-1.png`: the session keeps the names apart
    let pages = [("One", picture_cell("a", &one)), ("Two", format!("{}{}", picture_cell("b", &one), picture_cell("c", &two)))];
    let mut s = session(&pages, 1 << 20, &d);
    let first = s.page("p1", &|| false).unwrap();
    assert_eq!(first.file, "page-1.json");
    assert_eq!(first.bytes, fs::metadata(d.join("page-1.json")).unwrap().len());
    let p1 = written(&d, &first.file);
    assert_eq!(picture_of(&p1, "a"), Some("picture-1.png"));
    let second = s.page("p2", &|| false).unwrap();
    assert_eq!(second.file, "page-2.json");
    let p2 = written(&d, &second.file);
    assert_eq!(picture_of(&p2, "b"), Some("picture-1.png"), "the same bytes are the file of the first page");
    assert_eq!(picture_of(&p2, "c"), Some("picture-2.png"));
    assert_eq!(names(&d), ["page-1.json", "page-2.json", "picture-1.png", "picture-2.png"], "no temporary file is left");
    assert_eq!(fs::read(d.join("picture-1.png")).unwrap(), one);
    assert_eq!(fs::read(d.join("picture-2.png")).unwrap(), two);
    let size = |p: &DisplayPage, id: &str| item(p, id).picture.as_ref().map(|x| x.bytes);
    assert_eq!((size(&p1, "a"), size(&p2, "b"), size(&p2, "c")), (Some(one.len() as u64), Some(one.len() as u64), Some(two.len() as u64)));
}

// spec: DIO-091
#[test]
fn dio_091_asking_for_a_page_again_costs_no_budget_and_the_pictures_of_a_file_never_pass_it() {
    let d = TestDir::new("drawio-session-budget");
    let (a, b, c) = (tiny_png(1, 1), tiny_png(2, 2), tiny_png(3, 3));
    assert_eq!(a.len(), b.len());
    // the budget holds two of the three pictures (each is 45 bytes)
    let budget = a.len() * 2 + 10;
    let pages = [("One", picture_cell("a", &a)), ("Two", picture_cell("b", &b)), ("Three", picture_cell("c", &c))];
    let mut s = session(&pages, budget, &d);
    let first = s.page("p1", &|| false).unwrap();
    for _ in 0..5 {
        assert_eq!(s.page("p1", &|| false).unwrap(), first, "the same answer, nothing rendered or written again");
    }
    assert_eq!(names(&d), ["page-1.json", "picture-1.png"]);
    // five asks for the first page did not use up the budget: the second page still gets its picture
    let p2 = written(&d, &s.page("p2", &|| false).unwrap().file);
    assert_eq!(picture_of(&p2, "b"), Some("picture-2.png"));
    // the third page does not get one: the page is shown, the picture is a box, and the sum of the pictures is under the budget
    let p3 = written(&d, &s.page("p3", &|| false).unwrap().file);
    assert_eq!(picture_of(&p3, "c"), None);
    assert_eq!(names(&d), ["page-1.json", "page-2.json", "page-3.json", "picture-1.png", "picture-2.png"]);
    let total: usize = ["picture-1.png", "picture-2.png"].iter().map(|n| fs::read(d.join(n)).unwrap().len()).sum();
    assert!(total <= budget, "{total} > {budget}");
}

// spec: DIO-093
#[test]
fn dio_093_a_cancelled_call_writes_nothing_and_the_next_call_of_the_session_works() {
    let d = TestDir::new("drawio-session-cancel");
    let pages = [("One", picture_cell("a", &tiny_png(1, 1)))];
    let mut s = session(&pages, 1 << 20, &d);
    assert_eq!(s.page("p1", &|| true), Err(CANCELLED.to_string()));
    assert!(names(&d).is_empty(), "{:?}", names(&d));
    assert!(s.page("p1", &|| false).is_ok());
    assert_eq!(names(&d), ["page-1.json", "picture-1.png"]);
}

// spec: DIO-093
#[test]
fn dio_093_a_page_that_is_not_in_the_file_is_an_error_and_not_a_panic() {
    let d = TestDir::new("drawio-session-nopage");
    let mut s = session(&[("One", String::new())], 1 << 20, &d);
    assert!(s.has_page("p1") && !s.has_page("p2") && !s.has_page(""));
    assert_eq!(s.page("p2", &|| false), Err("The diagram has no such page.".to_string()));
    assert!(names(&d).is_empty());
}

// spec: DIO-091, DIO-094
#[test]
fn dio_091_a_name_that_is_taken_in_the_output_folder_is_never_overwritten() {
    let d = TestDir::new("drawio-session-taken");
    fs::write(d.join("page-1.json"), b"mine").unwrap();
    let mut s = session(&[("One", String::new())], 1 << 20, &d);
    let why = s.page("p1", &|| false).unwrap_err();
    assert!(why.contains("already has a file"), "{why}");
    assert_eq!(fs::read(d.join("page-1.json")).unwrap(), b"mine");
    let e = TestDir::new("drawio-session-taken-picture");
    fs::write(e.join("picture-1.png"), b"mine").unwrap();
    let mut s = session(&[("One", picture_cell("a", &tiny_png(1, 1)))], 1 << 20, &e);
    assert!(s.page("p1", &|| false).unwrap_err().contains("already has a file"));
    assert_eq!(fs::read(e.join("picture-1.png")).unwrap(), b"mine");
    assert_eq!(names(&e), ["picture-1.png"], "no page file was written for a page whose picture could not be");
}

// spec: DIO-090
#[test]
fn dio_090_the_open_answer_has_the_pages_in_order_the_reason_for_read_only_and_no_note_for_a_clean_file() {
    let d = TestDir::new("drawio-session-opened");
    let s = Session::new(Diagram::read(TWO_PAGES.as_bytes(), &Limits::STANDARD).unwrap(), d.to_path_buf());
    let opened = s.opened();
    opened.validate().unwrap();
    assert_eq!(opened.pages.len(), 2);
    assert_eq!(opened.read_only.as_deref(), Some(READ_ONLY));
    assert_eq!((opened.revision, opened.notes.is_empty()), (0, true));
    assert!(opened.pages.iter().all(|p| s.has_page(&p.id)));
}

// spec: DIO-090, DIO-093
#[test]
fn dio_093_the_notes_of_an_open_are_at_most_sixteen_and_the_last_says_how_many_more() {
    assert_eq!(fit_notes(vec!["a".into(), "b".into()]), ["a", "b"]);
    let many: Vec<String> = (0..40).map(|n| format!("note {n}")).collect();
    let fitted = fit_notes(many);
    assert_eq!(fitted.len(), 16);
    assert_eq!(fitted[0], "note 0");
    assert_eq!(fitted[15], "25 more notes about the file are not shown.");
    let long = fit_notes(vec![format!("x\u{7}{}", "y".repeat(5000))]);
    assert_eq!(long[0].chars().count(), 1000);
    assert!(!long[0].contains('\u{7}'));
}

// spec: DIO-064, DIO-091
#[test]
fn dio_064_a_page_with_a_shape_that_is_not_drawn_answers_its_note_and_asking_again_gives_the_same_notes() {
    let d = TestDir::new("drawio-session-page-notes");
    let boxed = crate::testkit::shape("x", "shape=mxgraph.x.unknown;", 0.0, 0.0, 10.0, 10.0);
    let pages = [("One", boxed), ("Two", String::new())];
    let mut s = session(&pages, 1 << 20, &d);
    let first = s.page("p1", &|| false).unwrap();
    assert_eq!(first.notes, ["1 shape of 1 kind is shown as a box: mxgraph.x.unknown."]);
    first.validate().unwrap();
    assert_eq!(s.page("p1", &|| false).unwrap().notes, first.notes, "the cached answer keeps the notes");
    assert!(s.page("p2", &|| false).unwrap().notes.is_empty(), "a clean page has none");
}

// spec: DIO-091
#[test]
fn dio_091_a_picture_that_was_written_for_an_earlier_page_costs_nothing_again() {
    let d = TestDir::new("drawio-session-reused");
    let (a, b) = (tiny_png(1, 1), tiny_png(2, 2));
    // the budget holds two pictures: the second page names one that is written already and a new one
    let both = format!("{}{}", picture_cell("a", &a), picture_cell("b", &b));
    let mut s = session(&[("One", picture_cell("a", &a)), ("Two", both)], a.len() * 2 + 10, &d);
    s.page("p1", &|| false).unwrap();
    let two = written(&d, &s.page("p2", &|| false).unwrap().file);
    assert_eq!((picture_of(&two, "a"), picture_of(&two, "b")), (Some("picture-1.png"), Some("picture-2.png")));
}
