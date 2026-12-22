//! What reads, sends, converts, moves or replaces the vault's files does not start while text is only in memory (DATA-039): for each caller of
//! [`ShaleApp::flush_all`] that must stop, the lock is held or a save fails, the action is run, and after the cause is gone it works.

use super::{Options, ShaleApp};
use crate::git::TreeGuard;
use std::path::Path;
use std::time::Duration;
use test_dir::TestDir;

const NOTE: &str = "A.md";

fn window(tag: &str) -> (ShaleApp, TestDir) {
    let root = TestDir::new(&format!("unsaved-{tag}"));
    std::fs::write(root.join(NOTE), "disk\n").unwrap();
    let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(root.to_path_buf()), view: None, keys: None }, false);
    // the writers that wait give up at once: a test never waits out the time limit (DEV-130)
    app.sync.tree_wait = Some(Duration::from_millis(50));
    (app, root)
}

fn typed(app: &mut ShaleApp) {
    app.ensure_buffer(Path::new(NOTE));
    let doc = app.notes.get_mut(Path::new(NOTE)).unwrap();
    doc.text = "typed\n".to_string().into();
    doc.dirty = true;
}

/// A window with typed text while somebody else has the files.
fn busy(tag: &str) -> (ShaleApp, TestDir, TreeGuard) {
    let (mut app, d) = window(tag);
    typed(&mut app);
    let lock = app.sync.tree.try_hold().expect("the files are free");
    app.toasts.clear();
    (app, d, lock)
}

fn dirty(app: &ShaleApp) -> bool {
    app.notes[Path::new(NOTE)].dirty
}

fn said() -> String {
    crate::i18n::tr("flush-busy")
}

fn toasted(app: &ShaleApp) -> bool {
    app.toasts.iter().any(|(m, _)| *m == said())
}

fn saved(d: &TestDir) -> bool {
    crate::fsutil::read_to_string(d.join(NOTE)).unwrap().ends_with("typed\n")
}

// spec: DATA-039
#[test]
fn data_039_the_save_of_everything_says_that_the_files_are_busy_and_names_what_it_left() {
    let (mut app, d, lock) = busy("result");
    let left = app.flush_all().unwrap_err();
    assert!(left.busy);
    assert_eq!(left.files, vec![Path::new(NOTE).to_path_buf()]);
    assert_eq!(left.message(), said());
    drop(lock);
    assert!(app.flush_all().is_ok());
    assert!(saved(&d) && !dirty(&app));
}

// spec: DATA-039, DATA-009
#[test]
fn data_039_a_save_that_fails_is_reported_too_and_names_the_file() {
    let (mut app, d) = window("write-error");
    typed(&mut app);
    // a folder where the file was: no system can write the note over it
    std::fs::remove_file(d.join(NOTE)).unwrap();
    std::fs::create_dir(d.join(NOTE)).unwrap();
    let left = app.flush_all().unwrap_err();
    assert!(!left.busy);
    assert_eq!(left.message(), crate::i18n::tr_args("flush-failed", &[("name", NOTE)]));
    assert!(dirty(&app));
}

// spec: DATA-039
#[test]
fn data_039_no_word_export_starts_while_text_is_unsaved() {
    let (mut app, d, lock) = busy("docx");
    let ctx = eframe::egui::Context::default();
    let pandoc = d.join("no-pandoc");
    let mut dialog = crate::docx_export::dialog::DocxDialog::new(NOTE.into(), "A".into(), d.join("A.docx"), Some(pandoc), None, false, false);
    assert_eq!(app.start_docx_export(&mut dialog, &ctx), Err(said()));
    assert!(!dialog.working() && dirty(&app));
    drop(lock);
    assert!(app.start_docx_export(&mut dialog, &ctx).is_ok());
    assert!(saved(&d));
}

// spec: DATA-039, PDF-001
#[test]
fn data_039_no_pdf_book_or_latex_export_starts_while_text_is_unsaved() {
    let (mut app, d, lock) = busy("pdf");
    let ctx = eframe::egui::Context::default();
    let mut note = app.note_export_dialog(Path::new(NOTE)).unwrap();
    let mut book = app.folder_export_dialog(Path::new("")).unwrap();
    assert_eq!(app.start_note_export(&mut note, &ctx), Err(said()));
    assert_eq!(app.start_book_export(&mut book, &ctx), Err(said()));
    assert_eq!(app.start_tex_export(&mut note, &ctx), Err(said()));
    assert!(note.note.is_none() && dirty(&app));
    drop(lock);
    assert_ne!(app.start_tex_export(&mut note, &ctx), Err(said()));
    assert!(saved(&d) && !dirty(&app));
}

// spec: DATA-039, EXT-133
#[test]
fn data_039_no_push_starts_while_text_is_unsaved() {
    let (mut app, d, lock) = busy("push");
    app.start_sink_push("nobody", "nowhere", false, None, None);
    assert!(toasted(&app), "{:?}", app.toasts);
    assert!(app.toasts.len() <= 2 && dirty(&app), "{:?}", app.toasts);
    drop(lock);
    app.toasts.clear();
    app.start_sink_push("nobody", "nowhere", false, None, None);
    // the push goes on to look for the sink, which there is none of
    assert!(!toasted(&app) && !app.toasts.is_empty(), "{:?}", app.toasts);
    assert!(saved(&d) && !dirty(&app));
}

// spec: DATA-039, XWIKI-184
#[test]
fn data_039_a_review_does_not_send_while_text_is_unsaved() {
    let (mut app, d, lock) = busy("review");
    assert_eq!(app.save_open_notes(), Err(said()));
    assert!(dirty(&app));
    drop(lock);
    assert_eq!(app.save_open_notes(), Ok(()));
    assert!(saved(&d));
}

// spec: DATA-039, SYNC-013
#[test]
fn data_039_no_sync_starts_while_the_files_are_busy_and_text_is_unsaved() {
    let (mut app, d, lock) = busy("sync");
    assert!(!app.start_sync_with(app.sync.git.clone()));
    assert!(app.sync.job.is_none() && toasted(&app) && dirty(&app));
    drop(lock);
    assert!(app.start_sync_with(app.sync.git.clone()));
    assert!(saved(&d));
}

// spec: DATA-039, SYNC-017, SYNC-100
#[test]
fn data_039_git_lfs_converts_nothing_while_text_is_unsaved() {
    let (mut app, d, lock) = busy("lfs");
    app.start_lfs_setup();
    assert!(app.sync.lfs_job.is_none() && toasted(&app));
    app.toasts.clear();
    app.sync.tree_told = false;
    app.start_lfs_convert();
    assert!(app.sync.convert.job.is_none() && toasted(&app) && dirty(&app));
    drop(lock);
    app.start_lfs_convert();
    assert!(app.sync.convert.job.is_some());
    assert!(saved(&d));
}

// spec: DATA-039, SYNC-063, SYNC-072
#[test]
fn data_039_the_repository_is_not_moved_or_joined_while_text_is_unsaved() {
    let (mut app, d, lock) = busy("move-repo");
    let root = app.vault.as_ref().unwrap().root.clone();
    app.start_moveout();
    assert!(!app.sync.setup.moveout.running() && toasted(&app));
    app.toasts.clear();
    app.start_join(root.clone(), "nowhere".into());
    assert!(app.sync.setup.joining.job.is_none() && toasted(&app) && dirty(&app));
    drop(lock);
    app.start_join(root, "nowhere".into());
    assert!(app.sync.setup.joining.job.is_some());
    assert!(saved(&d));
}

// spec: DATA-039, SYNC-038
#[test]
fn data_039_no_version_is_restored_over_text_that_is_unsaved() {
    let (mut app, d, lock) = busy("restore");
    app.history.on = true;
    let version = crate::git::history::Version { commit: "c".into(), time: 0, meta: Default::default(), path: NOTE.into(), lines: None, binary: false };
    app.history_restore_version(Path::new(NOTE), &version);
    assert!(app.history.queued() == 0 && toasted(&app) && dirty(&app), "{:?}", app.toasts);
    drop(lock);
    app.history_restore_version(Path::new(NOTE), &version);
    assert_eq!(app.history.queued(), 1);
    assert!(saved(&d));
}
