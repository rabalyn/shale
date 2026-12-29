//! The exports of the window send one state of the vault (DATA-040).

use super::{Options, ShaleApp};
use crate::one_state::{busy_words, holder_in_the_middle};
use crate::ui_test_support::poll_until;
use std::path::Path;
use std::sync::atomic::Ordering;
use test_dir::TestDir;

fn window(tag: &str) -> (ShaleApp, TestDir) {
    let root = TestDir::new(&format!("one-state-window-{tag}"));
    std::fs::write(root.join("A.md"), "# A\n").unwrap();
    std::fs::write(root.join("B.md"), "# B\n").unwrap();
    (ShaleApp::build(Options { screenshot: None, vault: Some(root.to_path_buf()), view: None, keys: None }, false), root)
}

// spec: DATA-040, BOOK-011
#[test]
fn data_040_the_book_of_a_folder_is_read_again_after_a_holder() {
    let (mut app, d) = window("book");
    let ctx = eframe::egui::Context::default();
    let mut dialog = app.folder_export_dialog(Path::new("")).unwrap();
    let reads = holder_in_the_middle(&d, "B.md");
    app.start_book_export(&mut dialog, &ctx).unwrap();
    let mut done = None;
    poll_until("the book", || {
        done = app.book_export_tick(&mut dialog);
        done.is_some()
    });
    assert!(done.unwrap().is_ok());
    assert_eq!(reads.load(Ordering::SeqCst), 2);
}

// spec: DATA-040, BOOK-011, EXT-221
#[test]
fn data_040_the_typst_book_of_a_folder_is_compiled_again_after_a_holder() {
    let (mut app, d) = window("typst-book");
    std::fs::write(d.join("B.md"), "# B\n\nBravo.\n").unwrap();
    let data = TestDir::new("one-state-window-typst-data");
    let dialog = app.folder_export_dialog(Path::new("")).unwrap();
    let mut book = dialog.book.unwrap();
    let (engine, runs) = crate::pdf::typst::test_engine::recorded(data.path());
    let opts = crate::pdf::export::ExportOptions { typst: Some("thesis"), engine: Some(engine), ..dialog.opts };
    let reads = holder_in_the_middle(&d, "B.md");
    assert!(book.start(d.to_path_buf(), opts, || {}));
    let mut done = None;
    poll_until("the book", || {
        done = book.poll();
        done.is_some()
    });
    let pdf = done.unwrap().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(reads.load(Ordering::SeqCst), 2);
    // the first try was compiled without the note that was away; what is returned is the second, whole one
    let runs = runs.lock().unwrap();
    assert_eq!(runs.len(), 2);
    assert!(!runs[0].0.contains("Bravo") && runs[1].0.contains("Bravo"), "{}", runs[1].0);
    assert!(pdf.starts_with(b"%PDF") && pdf == runs[1].1);
}

// spec: DATA-040, PDF-001, DOCX-002
#[test]
fn data_040_the_pdf_and_word_export_of_a_note_save_nothing_when_a_holder_came_in_between() {
    let (mut app, d) = window("note");
    let ctx = eframe::egui::Context::default();
    let mut dialog = app.note_export_dialog(Path::new("A.md")).unwrap();
    let reads = holder_in_the_middle(&d, "B.md");
    app.start_note_export(&mut dialog, &ctx).unwrap();
    let mut done = None;
    poll_until("the PDF", || {
        done = app.note_export_tick(&mut dialog);
        done.is_some()
    });
    assert_eq!(done.unwrap(), Err(busy_words()));
    assert_eq!(reads.load(Ordering::SeqCst), 1);

    let mut word = crate::docx_export::dialog::DocxDialog::new("A.md".into(), "A".into(), d.join("A.docx"), Some(d.join("no-pandoc")), None, false, false).with_busy(&app.busy);
    let reads = holder_in_the_middle(&d, "B.md");
    app.start_docx_export(&mut word, &ctx).unwrap();
    let mut done = None;
    poll_until("the Word file", || {
        done = word.poll();
        done.is_some()
    });
    assert_eq!(done.unwrap(), Err(busy_words()));
    assert_eq!(reads.load(Ordering::SeqCst), 1);
}
