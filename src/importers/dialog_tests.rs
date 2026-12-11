//! EXT-144, EXT-145, EXT-147: the dialog of an importer: what it checks before it starts, the run in a task of the busy list with its steps and
//! its Cancel, what it shows when the run is done, and that it draws.

use super::dialog::{show, ImportDialog, TASK};
use super::start::System;
use super::testkit::{note, Kit, Script};
use crate::busy::Busy;
use crate::extension::app::testkit::{linux, VERSION};
use crate::extension::package::installer::{installer, Kind};
use crate::extension::package::store::Store;
use crate::ui_test_support::poll_until;
use eframe::egui::{self, Pos2, RawInput, Rect, Vec2};
use std::sync::atomic::Ordering;
use std::sync::Arc;

/// A system like the kit's, made on the thread of the run (the job makes its own, as the app's does with the real one).
fn system_of(kit: &Kit) -> impl FnOnce() -> System + Send + 'static {
    let (data, shipped, temp) = (kit.system.data_root.clone(), kit.dir.join("shipped"), kit.system.temp.clone());
    let script: Arc<Script> = Arc::clone(&kit.script);
    let made = Arc::clone(&kit.made);
    move || System { installer: installer(Kind::InApp, Store::new(data.clone()), linux(), VERSION, shipped), launchers: Box::new(super::testkit::FakeLaunchers { script, made }), data_root: data, temp }
}

fn frame(ctx: &egui::Context, d: &mut ImportDialog) -> Option<super::dialog::Act> {
    let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0))), time: Some(0.0), ..Default::default() };
    let mut act = None;
    let mut out = ctx.run_ui(raw, |ui| {
        egui::CentralPanel::default().show(ui, |ui| act = show(ui, d));
    });
    out.textures_delta.clear();
    act
}

// spec: EXT-145, EXT-147
#[test]
fn ext_147_the_dialog_wants_a_new_folder_and_a_source_before_it_starts() {
    let kit = Kit::new("dialog-checks");
    let busy = Busy::default();
    let mut d = ImportDialog::new(kit.importer(), "“z_media/2026/12”".into());
    let try_start = |d: &mut ImportDialog| d.start(kit.vault.clone(), &busy, system_of(&kit), || {});
    assert!(try_start(&mut d).unwrap_err().contains("Name a new folder"));
    d.folder = "Taken".into();
    std::fs::create_dir_all(kit.vault.join("Taken")).unwrap();
    d.source = kit.dir.to_string_lossy().into_owned();
    assert!(try_start(&mut d).unwrap_err().contains("in the vault already"));
    d.folder = "../out".into();
    assert!(try_start(&mut d).unwrap_err().starts_with("The new folder:"), "a folder outside the vault");
    d.folder = "New".into();
    d.source = "  ".into();
    assert!(try_start(&mut d).unwrap_err().contains("Choose the folder or file"));
    assert!(!d.is_running() && kit.made.lock().unwrap().is_empty(), "nothing was started");
}

// spec: EXT-144, EXT-147
#[test]
fn ext_147_the_dialog_runs_the_import_in_a_task_and_shows_what_was_made_and_the_report() {
    let kit = Kit::new("dialog-run");
    kit.script.proposes(vec![note("Wiki.md", "# Wiki"), note("Report.md", "# Report")]);
    kit.script.summary.lock().unwrap().headline = "1 page".into();
    kit.script.summary.lock().unwrap().report = Some("Report.md".into());
    let busy = Busy::default();
    let mut d = ImportDialog::new(kit.importer(), "“z_media/2026/12”".into());
    let source = kit.dir.join("src");
    std::fs::create_dir_all(&source).unwrap();
    d.source = source.to_string_lossy().into_owned();
    d.folder = "Imported".into();
    d.start(kit.vault.clone(), &busy, system_of(&kit), || {}).unwrap();
    assert!(d.is_running(), "the run goes on in a task of the busy list");
    let ctx = egui::Context::default();
    frame(&ctx, &mut d);
    poll_until("the import ends", || d.poll());
    assert!(!d.is_running() && d.error.is_none(), "{:?}", d.error);
    let done = d.done.as_ref().expect("what was made");
    assert_eq!((done.notes, done.media, done.folder.as_str()), (2, 0, "Imported"));
    let report = done.summary.report.clone();
    assert_eq!(std::fs::read_to_string(kit.vault.join("Imported/Wiki.md")).unwrap(), "# Wiki");
    // the dialog draws the result, which offers the report by its path below the new folder
    assert_eq!(frame(&ctx, &mut d), None);
    assert_eq!(report.as_deref(), Some("Report.md"));
}

// spec: EXT-146, EXT-147
#[test]
fn ext_147_cancel_in_the_dialog_stops_the_run_which_writes_nothing_and_a_refusal_is_shown() {
    let kit = Kit::new("dialog-cancel");
    kit.script.hang.store(true, Ordering::SeqCst);
    kit.script.proposes(vec![note("A.md", "x")]);
    let busy = Busy::default();
    let mut d = ImportDialog::new(kit.importer(), String::new());
    let source = kit.dir.join("src");
    std::fs::create_dir_all(&source).unwrap();
    d.source = source.to_string_lossy().into_owned();
    d.folder = "Imported".into();
    d.start(kit.vault.clone(), &busy, system_of(&kit), || {}).unwrap();
    poll_until("the helper says its first step", || !d.step().is_empty());
    d.cancel();
    poll_until("the run ends", || d.poll());
    assert!(d.done.is_none() && d.error.as_deref().is_some_and(|e| e.contains("cancelled")), "{:?}", d.error);
    assert!(!kit.vault.join("Imported").exists(), "a cancelled import writes nothing");
    // the dialog draws the error, and the person can start again
    assert_eq!(frame(&egui::Context::default(), &mut d), None);
    assert!(!busy.is_running(&TASK));
}
