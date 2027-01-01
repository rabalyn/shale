//! A point of a line of an open drawing while another program changes the file (DRAW-066, DATA-002, DATA-003): a drawing with
//! an unsaved drag is kept and saved beside the file, one that only has a point picked is read again, and no line is changed
//! that was not.

use super::*;
use crate::diagram_canvas::View as Seen;
use crate::drawing::{DrawingDoc, Scene};
use crate::ui_test_support::Headless;
use eframe::egui::{self, Event, Key, Modifiers, Pos2};

const REL: &str = "L.excalidraw";

/// A file with one arrow of two pieces, its second point at `bend`.
fn file(bend: &str) -> String {
    let common = r##""strokeColor":"#1e1e1e","backgroundColor":"transparent","fillStyle":"solid","strokeWidth":2,"strokeStyle":"solid","roughness":0,"opacity":100,"seed":1,"version":1,"versionNonce":1,"isDeleted":false"##;
    format!(r##"{{"type":"excalidraw","version":2,"source":"shale","elements":[{{"id":"l","type":"arrow","x":0,"y":0,"width":200,"height":100,"angle":0,"points":[[0,0],{bend},[200,0]],{common}}}],"appState":{{}},"files":{{}}}}"##)
}

/// The window with the arrow selected, and where its second point is on the screen.
fn opened(tag: &str) -> (ShaleApp, Headless, test_dir::TestDir, Pos2) {
    let d = test_dir::TestDir::new(&format!("drawpoints-{tag}"));
    crate::fsutil::write_atomic(&d.join(REL), file("[100,100]").as_bytes()).unwrap();
    let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(d.to_path_buf()), view: None, keys: None }, false);
    app.recovery.root = d.join("recovery-root");
    let mut hl = Headless::new_held();
    hl.settle(&mut app);
    app.open(Path::new(REL), false);
    doc(&mut app).ed.selection = vec!["l".into()];
    hl.frames(&mut app, 3);
    let ed = &doc(&mut app).ed;
    let canvas = ed.ui_rects.iter().rev().find(|(k, _)| k == "canvas").expect("the canvas").1;
    let at = Seen { origin: canvas.min, offset: ed.camera.offset, zoom: ed.camera.zoom }.to_screen(Pos2::new(100.0, 100.0));
    (app, hl, d, at)
}

fn doc(app: &mut ShaleApp) -> &mut DrawingDoc {
    app.drawings.get_mut(Path::new(REL)).expect("the drawing is open")
}

fn bend_in(text: &str) -> [f64; 2] {
    Scene::parse(text).unwrap().elements[0].points[1]
}

fn key(hl: &mut Headless, app: &mut ShaleApp, key: Key) {
    for pressed in [true, false] {
        hl.frame(app, vec![Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE }]);
    }
    hl.frames(app, 2);
}

// spec: DRAW-066, DATA-002, DATA-003
#[test]
fn draw_066_a_file_changed_while_a_point_is_dragged_keeps_its_version_and_the_drag_goes_into_a_copy() {
    let (mut app, mut hl, d, at) = opened("drag");
    let to = at + egui::vec2(30.0, 40.0);
    hl.press_and_move(&mut app, at, &Headless::steps(at, to, 4));
    let theirs = file("[50,-70]");
    crate::fsutil::write_atomic(&d.join(REL), theirs.as_bytes()).unwrap();
    app.rescan();
    let mine = doc(&mut app).scene.elements[0].points[1];
    assert!(doc(&mut app).dirty && mine != [100.0, 100.0] && mine != [50.0, -70.0], "the drag is kept: {mine:?}");
    hl.release(&mut app, to);
    // the held window also holds the autosave wait: that long has passed
    doc(&mut app).last_edit = std::time::Instant::now() - std::time::Duration::from_secs(5);
    crate::scheduler::advance(autosave_wait());
    app.autosave();
    let copies: Vec<PathBuf> = std::fs::read_dir(&*d).unwrap().map(|e| e.unwrap().path()).filter(|p| p.file_name().unwrap().to_string_lossy().starts_with("L (conflict ")).collect();
    assert_eq!(copies.len(), 1, "{copies:?}");
    assert_eq!(bend_in(&crate::fsutil::read_to_string(&copies[0]).unwrap()), mine);
    assert_eq!(crate::fsutil::read_to_string(d.join(REL)).unwrap(), theirs, "the other program's version stays");
    hl.frames(&mut app, 3);
    assert_eq!(doc(&mut app).scene.elements[0].points[1], [50.0, -70.0]);
}

// spec: DRAW-066, DATA-002
#[test]
fn draw_066_a_file_changed_while_a_point_is_picked_is_read_again_and_the_keys_change_nothing() {
    let (mut app, mut hl, d, at) = opened("picked");
    hl.click(&mut app, at, egui::PointerButton::Primary);
    assert_eq!(doc(&mut app).ed.picked_point, Some(("l".into(), 1)));
    let theirs = file("[50,-70]");
    crate::fsutil::write_atomic(&d.join(REL), theirs.as_bytes()).unwrap();
    app.rescan();
    hl.frames(&mut app, 3);
    for k in [Key::ArrowRight, Key::Delete] {
        key(&mut hl, &mut app, k);
    }
    assert_eq!((doc(&mut app).ed.picked_point.clone(), doc(&mut app).dirty), (None, false));
    assert_eq!(doc(&mut app).scene.elements[0].points, [[0.0, 0.0], [50.0, -70.0], [200.0, 0.0]]);
    assert_eq!(crate::fsutil::read_to_string(d.join(REL)).unwrap(), theirs);
}
