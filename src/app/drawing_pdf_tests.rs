//! The PDF of a drawing in several pages and a file that is there already (DRAW-064, DATA-016).

use super::{Options, ShaleApp};
use crate::pdf::export::{Paper, Tiles};
use crate::pdf::export_dialog::{DialogResult, ExportDialog};
use crate::ui_test_support::poll_until;
use std::path::Path;
use test_dir::TestDir;

/// A window on a vault with a drawing eight pages wide, with something on the first and the last, and an older PDF at the place of its export, and the dialog of the drawing.
fn window() -> (ShaleApp, TestDir, ExportDialog) {
    let root = TestDir::new("drawing-pdf");
    let element = |n: u32, x: u32| format!(r#"{{"id":"e{n}","type":"rectangle","x":{x},"y":0,"width":50,"height":500}}"#);
    let drawing = format!(r#"{{"type":"excalidraw","version":2,"elements":[{},{}]}}"#, element(0, 0), element(1, 5000));
    std::fs::write(root.join("Map.excalidraw"), drawing).unwrap();
    std::fs::create_dir_all(root.join("exports")).unwrap();
    std::fs::write(root.join("exports/Map.pdf"), "the older file").unwrap();
    let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(root.to_path_buf()), view: None, keys: None }, false);
    let mut dialog = app.note_export_dialog(Path::new("Map.excalidraw")).unwrap();
    dialog.opts.paper = Paper::A4;
    dialog.opts.landscape = false;
    dialog.opts.tiles = Some(Tiles { percent: 100.0, anchor: None, overlap: false });
    (app, root, dialog)
}

fn finished(app: &mut ShaleApp, dialog: &mut ExportDialog) -> Result<std::path::PathBuf, String> {
    let mut done = None;
    poll_until("the PDF", || {
        done = app.note_export_tick(dialog);
        done.is_some()
    });
    done.unwrap()
}

// spec: DRAW-064, DATA-016
#[test]
fn draw_064_a_refused_cancelled_or_too_large_export_in_pages_leaves_the_older_pdf() {
    let (mut app, root, mut dialog) = window();
    let ctx = eframe::egui::Context::default();
    let older = || std::fs::read(root.join("exports/Map.pdf")).unwrap() == b"the older file";
    // the first press on a file that is there is refused
    assert_eq!(app.gate_replace(&mut dialog, DialogResult::Export), DialogResult::Open);
    assert!(dialog.note.is_none() && older());
    assert!(dialog.facts.is_some(), "the window gives the dialog what it counts the pages from");
    // too many pages: the job ends with the reason and there is nothing to save
    dialog.opts.tiles = Some(Tiles { percent: 1000.0, anchor: None, overlap: false });
    dialog.opts.paper = Paper::A5;
    app.start_note_export(&mut dialog, &ctx).unwrap();
    let why = finished(&mut app, &mut dialog).unwrap_err();
    assert!(why.contains("more than 100") && older(), "{why}");
    poll_until("the job ends", || !dialog.busy().is_running(&crate::pdf::book_dialog::PDF_EXPORT));
    // a cancelled export
    dialog.opts.tiles = Some(Tiles { percent: 100.0, anchor: None, overlap: false });
    dialog.opts.paper = Paper::A4;
    app.start_note_export(&mut dialog, &ctx).unwrap();
    dialog.cancel_note();
    assert!(app.note_export_tick(&mut dialog).is_none() && older());
    poll_until("the job ends", || !dialog.busy().is_running(&crate::pdf::book_dialog::PDF_EXPORT));
    assert!(older());
    // the second press replaces it with all the pages
    assert_eq!(app.gate_replace(&mut dialog, DialogResult::Export), DialogResult::Export);
    app.start_note_export(&mut dialog, &ctx).unwrap();
    let out = finished(&mut app, &mut dialog).unwrap();
    let bytes = std::fs::read(out).unwrap();
    assert_eq!(String::from_utf8_lossy(&bytes).matches("/Type /Page /Parent").count(), 2);
}
