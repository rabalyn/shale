//! A shape inserted into an open drawing is an edit like any other (SHAPE-015, DATA-002, DATA-003, DATA-009): it is written by the
//! drawing's own save, a file that another program changed meanwhile is not written over, and a save that is refused loses nothing.

use super::*;
use crate::drawing::board::read_board;
use crate::drawing::shape_insert::SetRef;
use crate::drawing::{DrawingDoc, Scene, SAMPLE_SCENE};
use crate::shapes::{shape_file, Origin};
use crate::ui_test_support::HeldClock;
use shale_fsio::fault::{self, Fault, Step};

const REL: &str = "D.excalidraw";

/// A window with the sample drawing open and a device just inserted, not saved.
fn inserted(tag: &str) -> (ShaleApp, test_dir::TestDir) {
    let d = test_dir::TestDir::new(&format!("drawshape-{tag}"));
    crate::fsutil::write_atomic(&d.join(REL), SAMPLE_SCENE.as_bytes()).unwrap();
    let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(d.to_path_buf()), view: None, keys: None }, false);
    app.recovery.root = d.join("recovery-root");
    app.open(Path::new(REL), false);
    let ctx = egui::Context::default();
    crate::theme::install_fonts(&ctx);
    let mut out = ctx.run_ui(Default::default(), |_| {});
    out.textures_delta.clear();
    let shape = shape_file("format = 1\nname = \"TX\"\n[[ports]]\nid = \"in\"\nkind = \"hdmi\"\ndir = \"in\"\nside = \"left\"\nlabel = \"HDMI in\"\n", "a/b/tx".into()).unwrap().shape;
    doc(&mut app).insert_shape(&ctx, &shape, &SetRef { origin: &Origin::Vault, version: "1" }, None, egui::pos2(800.0, 0.0)).unwrap();
    assert!(doc(&mut app).dirty);
    (app, d)
}

fn doc(app: &mut ShaleApp) -> &mut DrawingDoc {
    app.drawings.get_mut(Path::new(REL)).expect("the drawing is open")
}

fn devices_in(path: &Path) -> usize {
    read_board(&Scene::from_file_text(path, &crate::fsutil::read_to_string(path).unwrap()).unwrap()).page().devices.len()
}

// spec: SHAPE-015, DATA-002, DATA-003, DATA-009
#[test]
fn shape_015_a_file_changed_outside_keeps_its_version_and_the_device_goes_into_a_conflict_copy() {
    let _held = HeldClock::new();
    let (mut app, d) = inserted("outside");
    let mut theirs = Scene::parse(SAMPLE_SCENE).unwrap();
    theirs.elements.truncate(3);
    let theirs = theirs.to_json();
    crate::fsutil::write_atomic(&d.join(REL), theirs.as_bytes()).unwrap();
    app.rescan();
    assert!(doc(&mut app).dirty && doc(&mut app).scene.elements.len() > 5, "the drawing was not replaced");
    crate::scheduler::advance(autosave_wait());
    app.autosave();
    let copies: Vec<PathBuf> = std::fs::read_dir(&*d).unwrap().map(|e| e.unwrap().path()).filter(|p| p.file_name().unwrap().to_string_lossy().starts_with("D (conflict ")).collect();
    assert_eq!(copies.len(), 1, "{copies:?}");
    assert_eq!(devices_in(&copies[0]), 1);
    assert_eq!(crate::fsutil::read_to_string(d.join(REL)).unwrap(), theirs, "the other program's version stays");
}

// spec: SHAPE-015, DATA-009
#[test]
fn shape_015_a_refused_save_keeps_the_file_and_the_device_stays_until_it_can_be_written() {
    let _held = HeldClock::new();
    let (mut app, d) = inserted("refused");
    let full = fault::arm(Step::Write, 0, Fault::NoSpace);
    for hit in 1..8 {
        fault::also(Step::Write, hit, Fault::NoSpace);
    }
    app.save_drawing(crate::git::TreeGuard::shared_test(), Path::new(REL));
    drop(full);
    let open = doc(&mut app);
    assert!(open.dirty && open.save_error.is_some() && read_board(&open.scene).page().devices.len() == 1);
    assert_eq!(crate::fsutil::read_to_string(d.join(REL)).unwrap(), SAMPLE_SCENE);
    app.save_drawing(crate::git::TreeGuard::shared_test(), Path::new(REL));
    assert!(!doc(&mut app).dirty);
    assert_eq!(devices_in(&d.join(REL)), 1);
}

// spec: SHAPE-116, DATA-009
#[test]
fn shape_116_a_refused_save_after_an_update_keeps_the_file_and_the_update_stays() {
    use crate::draw_editor::Document;
    use crate::shapes::board_file::{BoardFile, Edit, PlacedShape, Step as Edits};
    use crate::shapes::update::Choice;
    let _held = HeldClock::new();
    let (mut app, d) = inserted("update");
    app.save_drawing(crate::git::TreeGuard::shared_test(), Path::new(REL));
    let written = crate::fsutil::read_to_string(d.join(REL)).unwrap();
    let ctx = egui::Context::default();
    crate::theme::install_fonts(&ctx);
    let mut out = ctx.run_ui(Default::default(), |_| {});
    out.textures_delta.clear();
    let text = "format = 1\nname = \"TX\"\n[[ports]]\nid = \"in\"\nkind = \"hdmi\"\ndir = \"in\"\nside = \"left\"\nlabel = \"Main in\"\n";
    let shape = shape_file(text, "a/b/tx".into()).unwrap().shape;
    let open = doc(&mut app);
    let device = open.board().pages[0].devices[0].handle.clone();
    let edit = Edit::Update { device, shape: PlacedShape { shape, origin: Origin::Vault, version: "2".into(), article: None, maker: None, maker_url: None, link: None, name: None }, choice: Choice { picture: true, new_ports: true } };
    let measure = Document::measure(open, &ctx);
    open.apply_step(&Edits { on: open.stamp(), edits: vec![edit] }, &*measure).unwrap();
    let full = fault::arm(Step::Write, 0, Fault::NoSpace);
    for hit in 1..8 {
        fault::also(Step::Write, hit, Fault::NoSpace);
    }
    app.save_drawing(crate::git::TreeGuard::shared_test(), Path::new(REL));
    drop(full);
    assert!(doc(&mut app).dirty && doc(&mut app).save_error.is_some());
    assert_eq!(crate::fsutil::read_to_string(d.join(REL)).unwrap(), written);
    app.save_drawing(crate::git::TreeGuard::shared_test(), Path::new(REL));
    let saved = crate::fsutil::read_to_string(d.join(REL)).unwrap();
    assert!(!doc(&mut app).dirty && saved.contains("Main in") && devices_in(&d.join(REL)) == 1);
}

// spec: DRAW-051
#[test]
fn draw_051_the_command_switches_the_colours_and_leaves_the_drawing_as_it_is() {
    use crate::draw_editor::{Document, LineColouring};
    let _held = HeldClock::new();
    let (mut app, _d) = inserted("colours");
    let ctx = egui::Context::default();
    let open = doc(&mut app);
    let before = (open.file_text().unwrap(), open.dirty, Document::history(open));
    for on in [true, false] {
        app.extra_global_keys(&ctx, Some(crate::keys::Action::CableColours));
        let open = doc(&mut app);
        assert_eq!(open.cable_colouring() != LineColouring::Off, on);
        assert_eq!((open.file_text().unwrap(), open.dirty, Document::history(open)), before);
    }
    // a read-only drawing is looked at like any other
    doc(&mut app).read_only = Some("read-only".into());
    app.extra_global_keys(&ctx, Some(crate::keys::Action::CableColours));
    assert!(doc(&mut app).cable_colouring() != LineColouring::Off);
}

// spec: DRAW-056
#[test]
fn draw_056_the_way_last_chosen_is_written_to_the_settings() {
    use crate::draw_editor::{Document, LineColouring};
    let _held = HeldClock::new();
    let file = crate::config::testing::TestConfig::new("cable-choice");
    let (mut app, _d) = inserted("choice");
    app.config_kept = true;
    let ctx = egui::Context::default();
    app.extra_global_keys(&ctx, Some(crate::keys::Action::CableColoursByKind));
    assert_eq!((app.cfg.interface.cable_colours, app.cfg.interface.cable_colours_by_kind), (true, true));
    let written = crate::fsutil::read_to_string(file.file()).unwrap();
    assert!(written.contains("cable_colours = true") && written.contains("cable_colours_by_kind = true"), "{written}");
    app.extra_global_keys(&ctx, Some(crate::keys::Action::CableColoursOff));
    assert_eq!((app.cfg.interface.cable_colours, app.cfg.interface.cable_colours_by_kind), (false, true));
    assert_eq!(doc(&mut app).cable_colouring(), LineColouring::Off);
    assert!(Document::history(doc(&mut app)).is_some());
}
