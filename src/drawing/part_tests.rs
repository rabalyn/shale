//! A part of a device is not taken out of it (DRAW-055): by itself it is not moved, resized, deleted, erased, copied, grouped,
//! reordered or arranged. (A child module of `drawing::ui_tests`, which has the harness.)

use super::*;
use crate::diagram_canvas::resize_corners;
use crate::draw_editor::{commands::Command, Document, Tool};
use crate::drawing::board::read_board;
use crate::drawing::shape_insert::SetRef;
use crate::editor::EditorAction;
use crate::i18n::tr;

/// A switch, inserted and drawn large, and an ordinary rectangle beside it.
struct Scene {
    h: H,
    d: DrawingDoc,
    device: Vec<String>,
    body: String,
    port: String,
    plain: String,
}

fn scene() -> Scene {
    let mut h = H::new();
    let mut d = DrawingDoc::new(PathBuf::from("part.excalidraw"), "");
    h.settle(&mut d);
    let catalogue = crate::shapes::shipped();
    let (set, shape) = catalogue.sets.iter().flat_map(|set| set.families.iter().flat_map(move |f| f.shapes.iter().map(move |s| (set, s)))).find(|(_, s)| s.id.ends_with("/switch-8")).expect("a shipped shape");
    d.insert_shape(&h.ctx, shape, &SetRef { origin: &set.origin, version: &set.version }, None, Pos2::ZERO).unwrap();
    let device = d.ed.selection.clone();
    let found = read_board(&d.scene);
    let first = &found.board.pages[0].devices[0];
    let (body, port) = (first.handle.raw().to_string(), first.ports[0].handle.raw().to_string());
    let right = el(&d, &body).bounds().right();
    let mut e = d.new_element("rectangle", Pos2::new(right + 60.0, 0.0));
    (e.width, e.height, e.background_color) = (60.0, 40.0, "#ffc9c9".into());
    let plain = e.id.clone();
    d.scene.elements.push(e);
    let at = el(&d, &port).bounds().center();
    d.ed.camera.zoom = 3.0;
    d.ed.camera.offset = Vec2::new(500.0, 400.0) / 3.0 - at.to_vec2();
    d.ed.selection.clear();
    d.history = Default::default();
    d.dirty = false;
    h.settle(&mut d);
    Scene { h, d, device, body, port, plain }
}

impl Scene {
    fn at(&self, id: &str) -> Pos2 {
        H::screen(&self.d, el(&self.d, id).bounds().center())
    }

    /// Goes into the device and selects the port, as a double click on it does.
    fn inside(&mut self) {
        let at = self.at(&self.port);
        self.h.double_click_at(&mut self.d, at);
        assert_eq!(self.d.ed.selection, std::slice::from_ref(&self.port));
        self.d.ed.said = None;
        self.h.actions.clear();
    }

    fn bytes(&self) -> String {
        serde_json::to_string(&self.d.scene).unwrap()
    }

    /// The parts of the device as they are written.
    fn parts(&self) -> Vec<String> {
        self.device.iter().map(|id| serde_json::to_string(el(&self.d, id)).unwrap()).collect()
    }

    fn said(&mut self) -> bool {
        let fixed = tr("draw-part-fixed");
        let shown = self.h.actions.iter().any(|a| matches!(a, DrawingAction::Editor(EditorAction::Say(s)) if *s == fixed));
        let held = self.d.ed.said.take() == Some(fixed);
        self.h.actions.clear();
        shown || held
    }

    /// `act` changes nothing, says why and makes no undo step.
    fn refuses(&mut self, what: &str, act: impl FnOnce(&mut Scene)) {
        let was = self.bytes();
        act(self);
        assert_eq!(self.bytes(), was, "{what}");
        assert!(self.said(), "{what}: said");
        assert!(!self.d.history.can_undo() && !self.d.dirty, "{what}: nothing to undo");
    }
}

// spec: DRAW-055
#[test]
fn draw_055_a_part_by_itself_is_not_deleted_copied_reordered_or_moved() {
    let mut s = scene();
    s.inside();
    s.refuses("delete key", |s| s.h.key(&mut s.d, Key::Delete, Modifiers::NONE));
    for c in [Command::Delete, Command::Duplicate, Command::Copy, Command::Cut, Command::ToFront, Command::ToBack] {
        s.refuses(&format!("{c:?}"), |s| {
            c.run(&mut s.d, None);
            // Copy and Cut only ask; the next frame carries them out and says why not
            s.h.settle(&mut s.d);
        });
    }
    s.refuses("drag", |s| {
        let at = s.at(&s.port);
        s.h.drag(&mut s.d, at, at + Vec2::new(60.0, 45.0));
    });
    s.refuses("corner", |s| {
        let (corner, _) = resize_corners(el(&s.d, &s.port).bounds(), s.d.ed.camera.zoom)[3];
        let from = H::screen(&s.d, corner);
        s.h.drag(&mut s.d, from, from + Vec2::new(60.0, 45.0));
    });
    s.refuses("eraser", |s| {
        s.d.ed.tool = Tool::Eraser;
        let at = s.at(&s.port);
        s.h.drag(&mut s.d, at, at + Vec2::new(3.0, 0.0));
    });
}

// spec: DRAW-055
#[test]
fn draw_055_what_is_selected_beside_a_part_is_acted_on() {
    let mut s = scene();
    s.inside();
    let parts = s.parts();
    s.d.ed.selection = vec![s.port.clone(), s.plain.clone()];
    let was = el(&s.d, &s.plain).x;
    s.h.settle(&mut s.d);
    let from = s.at(&s.port);
    s.h.drag(&mut s.d, from, from + Vec2::new(60.0, 0.0));
    assert!(el(&s.d, &s.plain).x > was + 10.0, "the rectangle goes along");
    assert_eq!(s.parts(), parts);
    assert!(s.said());
    Command::Delete.run(&mut s.d, None);
    assert!(el(&s.d, &s.plain).is_deleted);
    assert_eq!(s.parts(), parts);
    assert_eq!(s.d.ed.selection, std::slice::from_ref(&s.port), "the part stays selected");
}

// spec: DRAW-055
#[test]
fn draw_055_only_parts_selected_arrange_nothing() {
    let mut s = scene();
    s.inside();
    s.d.ed.selection = vec![s.port.clone(), s.body.clone()];
    s.refuses("auto arrange", |s| s.d.auto_arrange());
    s.refuses("spread", |s| s.d.spread_shapes(1.5));
}

// spec: DRAW-055
#[test]
fn draw_055_an_emptied_text_of_a_part_keeps_its_words_and_other_words_are_taken() {
    let mut s = scene();
    let text = s.device.iter().find(|id| el(&s.d, id).text.as_ref().is_some_and(|t| !t.is_empty())).unwrap().clone();
    s.inside();
    s.d.ed.selection = vec![text.clone()];
    s.d.edit_text(&text);
    s.d.ed.text_buf.clear();
    s.h.settle(&mut s.d);
    let (words, was) = (el(&s.d, &text).text.clone(), s.bytes());
    s.h.key(&mut s.d, Key::Escape, Modifiers::NONE);
    assert_eq!((el(&s.d, &text).text.clone(), s.bytes()), (words, was.clone()));
    assert!(!s.d.history.can_undo(), "nothing to undo");
    // other words were saved while they were typed, then taken away again: the file must get the kept words back
    // (egui says "lost focus" for two frames after a box closed, so a box reopened at once would close again)
    s.h.settle(&mut s.d);
    s.d.edit_text(&text);
    s.d.ed.text_buf = "half".into();
    s.h.settle(&mut s.d);
    assert_ne!(serde_json::to_string(&*s.d.scene_as_closed()).unwrap(), was, "what a save in between writes");
    s.d.dirty = false;
    s.d.ed.text_buf.clear();
    s.h.settle(&mut s.d);
    s.h.key(&mut s.d, Key::Escape, Modifiers::NONE);
    assert_eq!(serde_json::to_string(&*s.d.scene_as_closed()).unwrap(), was);
    assert!(s.d.dirty, "still to be saved");
    s.h.settle(&mut s.d);
    s.d.edit_text(&text);
    s.d.ed.text_buf = "renamed".into();
    s.h.settle(&mut s.d);
    s.h.key(&mut s.d, Key::Escape, Modifiers::NONE);
    assert_eq!(el(&s.d, &text).text.as_deref(), Some("renamed"));
}

// spec: DRAW-055
#[test]
fn draw_055_ungroup_never_takes_a_device_apart() {
    let mut s = scene();
    s.d.ed.selection = s.device.clone();
    s.h.settle(&mut s.d);
    assert!(!s.d.can_ungroup());
    assert_eq!(Command::Ungroup.why_off(&s.d), Some(tr("draw-part-fixed")));
    // Group is off too, with words of its own; not where something else is picked as well
    assert!(!s.d.can_group());
    assert_eq!(Command::Group.why_off(&s.d), Some(tr("draw-group-device")));
    s.d.ed.selection.push(s.plain.clone());
    assert_eq!(Command::Group.why_off(&s.d), None);
    s.d.ed.selection.pop();
    s.refuses("ungroup", |s| Command::Ungroup.run(&mut s.d, None));
    s.d.ungroup_selection();
    assert_eq!(read_board(&s.d.scene).board.pages[0].devices.len(), 1);
    // a person's group round the device goes, the device stays
    let own = s.parts();
    s.d.ed.selection.push(s.plain.clone());
    s.d.group_selection();
    assert!(s.d.can_ungroup());
    Command::Ungroup.run(&mut s.d, None);
    assert_eq!(read_board(&s.d.scene).board.pages[0].devices.len(), 1);
    assert!(!s.d.can_ungroup());
    assert_eq!(s.parts().len(), own.len());
}

// spec: DRAW-055
#[test]
fn draw_055_a_whole_device_is_moved_and_deleted_as_before() {
    let mut s = scene();
    s.d.ed.selection = s.device.clone();
    s.h.settle(&mut s.d);
    let was = el(&s.d, &s.body).x;
    let from = s.at(&s.port);
    s.h.drag(&mut s.d, from, from + Vec2::new(60.0, 0.0));
    assert!(el(&s.d, &s.body).x > was + 10.0);
    assert!(!s.said());
    Command::Delete.run(&mut s.d, None);
    assert!(s.device.iter().all(|id| el(&s.d, id).is_deleted));
}

// spec: DRAW-055
#[test]
fn draw_055_one_swipe_of_the_eraser_over_an_item_and_a_device_comes_back_with_one_undo() {
    let mut s = scene();
    // both in view beside each other, clear of the panels
    s.d.ed.camera.zoom = 1.0;
    s.d.ed.camera.offset = Vec2::new(580.0, 600.0);
    s.d.ed.tool = Tool::Eraser;
    s.h.settle(&mut s.d);
    let was = s.bytes();
    let (from, to) = (s.at(&s.plain), s.at(&s.port));
    s.h.drag(&mut s.d, from, to);
    assert!(s.device.iter().chain([&s.plain]).all(|id| el(&s.d, id).is_deleted), "the swipe takes both");
    s.h.key(&mut s.d, Key::Z, Modifiers::COMMAND);
    assert_eq!(s.bytes(), was, "one undo brings both back");
    assert!(!s.d.history.can_undo(), "one swipe, one step");
}
