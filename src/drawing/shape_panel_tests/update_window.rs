//! The preview of "Update shapes" in the window, used by keys alone (SHAPE-017, SHAPE-119): a shape of the catalogue gets newer and
//! the devices that were put from it take it over. (A child module of `shape_panel_tests`.)

use super::*;
use crate::draw_editor::commands::Command;
use crate::draw_editor::cost::{COMPARED, PLANS};
use crate::shapes::board_file::{Edit, PlacedShape, Point, Step};
use crate::shapes::{Shape, Side};

const TITLE: &str = "Update shapes";

impl H {
    /// A drawing with one device of each of `ids`, side by side.
    fn placed(ids: &[&str]) -> H {
        let mut h = H::new("a.excalidraw", "");
        for (i, id) in ids.iter().enumerate() {
            h.put(id, i as f32 * 600.0);
        }
        h.settle();
        h
    }

    fn put(&mut self, id: &str, x: f32) {
        let set = &self.catalogue.sets[0];
        let shape = set.families[0].shapes.iter().find(|s| s.id.ends_with(id)).expect("the shape").clone();
        let shape = PlacedShape::of(set, &shape, None);
        let board = self.d.board();
        let step = Step { on: board.stamp, edits: vec![Edit::Place { page: board.pages[0].handle.clone(), shape, at: Point { x, y: 0.0 } }] };
        let measure = Document::measure(&self.d, &self.ctx);
        self.d.apply_step(&step, &*measure).unwrap();
        Document::clear_selection(&mut self.d);
    }

    /// The set gets a newer version, with every shape of it changed by `change`.
    fn newer(&mut self, change: impl Fn(&mut Shape)) {
        let set = &mut self.catalogue.sets[0];
        set.version = "4".into();
        set.families[0].shapes.iter_mut().for_each(change);
        self.revision += 1;
        self.settle();
    }

    fn ask(&mut self) {
        self.panel.ask_update();
        self.settle();
    }

    fn said(&self, part: &str) -> bool {
        self.texts.iter().any(|t| t.contains(part))
    }

    /// The number of ports of each device.
    fn ports(&self) -> Vec<usize> {
        self.d.board().pages[0].devices.iter().map(|d| d.ports.len()).collect()
    }

    fn tap(&mut self, key: Key) {
        self.key(key, Modifiers::NONE);
    }

    /// One frame in which the key goes down, with nothing before the next one.
    fn down(&mut self, key: Key) {
        self.frame(vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
    }

    /// The middle of the painted text that is `words`.
    fn where_is(&self, words: &str) -> Pos2 {
        fn walk(s: &egui::Shape, words: &str) -> Option<Pos2> {
            match s {
                egui::Shape::Text(t) if t.galley.job.text == words => Some(t.pos + t.galley.size() / 2.0),
                egui::Shape::Vec(v) => v.iter().find_map(|s| walk(s, words)),
                _ => None,
            }
        }
        self.shapes.iter().find_map(|c| walk(&c.shape, words)).unwrap_or_else(|| panic!("{words:?} is not painted: {:?}", self.texts))
    }

    /// A right click on the empty board.
    fn open_menu(&mut self) {
        let at = Pos2::new(40.0, 600.0);
        self.frame(vec![Event::PointerMoved(at)]);
        for pressed in [true, false] {
            self.frame(vec![Event::PointerButton { pos: at, button: PointerButton::Secondary, pressed, modifiers: Modifiers::NONE }]);
        }
        self.settle();
    }

    /// A tool key works with the pointer nowhere: the canvas has the keys.
    fn canvas_has_the_keys(&mut self) -> bool {
        self.frame(vec![Event::PointerGone]);
        self.d.ed.tool = Tool::Select;
        self.tap(Key::R);
        self.d.ed.tool == Tool::Rectangle
    }
}

/// One more port on the right.
fn with_port(shape: &mut Shape) {
    let mut port = shape.ports.iter().find(|p| p.side == Side::Right).expect("a port on the right").clone();
    (port.id, port.label) = ("e".into(), "e".into());
    shape.ports.push(port);
}

fn without_port_c(shape: &mut Shape) {
    shape.ports.retain(|p| p.id != "c");
}

// spec: SHAPE-017, SHAPE-119
#[test]
fn shape_119_enter_updates_the_ticked_devices_as_one_step() {
    let mut h = H::placed(&["nav-e", "nav-d"]);
    h.newer(with_port);
    h.ask();
    assert!(h.said(TITLE) && h.said("Port e is added") && h.said("Update ticked devices (2)"), "{:?}", h.texts);
    assert_eq!(h.ports(), [4, 4], "the preview changes nothing");
    h.tap(Key::Enter);
    assert!(!h.said(TITLE));
    assert_eq!(h.ports(), [5, 5]);
    Document::undo(&mut h.d);
    assert_eq!(h.ports(), [4, 4], "one undo step");
}

/// Two devices that differ from their library in the manufacturer alone, in a drawing as if it was just opened: nothing unsaved,
/// nothing to undo.
fn other_maker() -> H {
    let mut h = H::placed(&["nav-e", "nav-d"]);
    let text = h.d.file_text().unwrap();
    h.d = DrawingDoc::new(PathBuf::from("a.excalidraw"), &text);
    let set = &mut h.catalogue.sets[0];
    (set.maker, set.maker_url) = ("Made Maker".into(), Some("https://maker.example".into()));
    h.revision += 1;
    h.settle();
    h
}

/// What the autosave and undo go by, and the bytes of the file.
fn kept(d: &DrawingDoc) -> (String, bool, u64, Option<(bool, bool)>) {
    (d.file_text().unwrap(), d.dirty, d.revision, Document::history(d))
}

const ONLY: &str = "Only the manufacturer's name and web address are added to its data: Made Maker. Nothing you see on the device changes.";

// spec: SHAPE-017, SHAPE-116, SHAPE-119
#[test]
fn shape_119_looking_at_the_preview_and_leaving_it_writes_nothing() {
    let mut h = other_maker();
    let before = kept(&h.d);
    assert!(!before.1);
    h.ask();
    assert!(h.said(ONLY) && h.said("Update ticked devices (2)"), "{:?}", h.texts);
    for key in [Key::ArrowDown, Key::Space, Key::ArrowUp, Key::Space, Key::A, Key::N, Key::P, Key::Escape] {
        h.tap(key);
    }
    assert!(!h.said(TITLE));
    assert_eq!(kept(&h.d), before, "not dirty, so the autosave has nothing to write, and no undo step");
}

// spec: SHAPE-111, SHAPE-116, SHAPE-119
#[test]
fn shape_119_only_enter_or_the_button_takes_over_the_maker_as_one_step() {
    for by_button in [false, true] {
        let mut h = other_maker();
        let before = h.d.file_text().unwrap();
        h.ask();
        if by_button {
            let at = h.where_is("Update ticked devices (2)");
            h.click_at(at);
        } else {
            h.tap(Key::Enter);
        }
        let text = h.d.file_text().unwrap();
        assert!(h.d.dirty && text.contains("Made Maker") && text.contains("https://maker.example"), "{text}");
        h.ask();
        assert!(!h.said(TITLE), "a second update finds nothing");
        Document::undo(&mut h.d);
        assert_eq!(h.d.file_text().unwrap(), before, "one undo step");
    }
}

// spec: SHAPE-119
#[test]
fn shape_119_space_and_the_arrows_choose_which_device_is_left_out() {
    let mut h = H::placed(&["nav-e", "nav-d"]);
    h.newer(with_port);
    h.ask();
    h.tap(Key::ArrowDown);
    h.tap(Key::Space);
    assert!(h.said("Update ticked devices (1)"), "{:?}", h.texts);
    h.tap(Key::Enter);
    assert_eq!(h.ports(), [5, 4]);
}

// spec: SHAPE-017, SHAPE-119
#[test]
fn shape_119_without_new_ports_and_escape_leave_the_drawing_as_it_is() {
    let mut h = H::placed(&["nav-e"]);
    h.newer(with_port);
    let before = h.d.file_text().unwrap();
    h.ask();
    h.tap(Key::N);
    assert!(h.said("With this choice nothing changes.") && h.said("Update ticked devices (0)"), "{:?}", h.texts);
    h.tap(Key::Enter);
    assert!(h.said(TITLE), "with nothing ticked Enter does nothing");
    h.tap(Key::N);
    assert!(h.said("Port e is added"));
    h.tap(Key::Escape);
    assert!(!h.said(TITLE));
    assert_eq!(h.d.file_text().unwrap(), before);
}

// spec: SHAPE-017
#[test]
fn shape_017_a_locked_device_is_listed_without_a_tick() {
    let mut h = H::placed(&["nav-e"]);
    h.d.scene.elements.iter_mut().for_each(|e| {
        e.extra.insert("locked".into(), true.into());
    });
    h.d.changed();
    h.newer(with_port);
    h.ask();
    assert!(h.said("Locked, so it is not ticked at first.") && h.said("Update ticked devices (0)"), "{:?}", h.texts);
    h.tap(Key::A);
    assert!(h.said("Update ticked devices (0)"), "A leaves a locked device alone");
    h.tap(Key::Space);
    assert!(h.said("Update ticked devices (1)"), "Space ticks it: {:?}", h.texts);
    h.tap(Key::Enter);
    assert_eq!(h.ports(), [5]);
}

// spec: SHAPE-119
#[test]
fn shape_119_a_gone_port_is_named_and_a_missing_shape_is_greyed_with_the_reason() {
    let mut h = H::placed(&["nav-e", "nav-d"]);
    h.catalogue.sets[0].families[0].shapes.retain(|s| !s.id.ends_with("nav-d"));
    h.newer(without_port_c);
    h.ask();
    assert!(h.said("Port c is no longer in the shape") && h.said("No library has its shape."), "{:?}", h.texts);
    let gone = h.texts.iter().position(|t| t.contains("Port c is no longer")).unwrap();
    let missing = h.texts.iter().position(|t| t.contains("No library")).unwrap();
    assert!(gone < missing);
}

// spec: SHAPE-017
#[test]
fn shape_017_with_a_device_selected_only_that_one_is_listed() {
    let mut h = H::placed(&["nav-e", "nav-d"]);
    h.newer(with_port);
    let body = h.d.board().pages[0].devices[1].handle.raw().to_string();
    h.d.ed.selection = vec![body];
    h.ask();
    assert!(h.said("Update ticked devices (1)"), "{:?}", h.texts);
    h.tap(Key::Enter);
    assert_eq!(h.ports(), [4, 5]);
}

// spec: SHAPE-017, SHAPE-099
#[test]
fn shape_017_a_drawing_changed_while_the_preview_is_open_makes_the_list_anew() {
    let mut h = H::placed(&["nav-e"]);
    h.newer(with_port);
    h.ask();
    h.put("nav-d", 600.0);
    h.settle();
    assert!(h.said("the list was made again") && h.said("Update ticked devices (1)"), "the new device is up to date: {:?}", h.texts);
}

// spec: SHAPE-119
#[test]
fn shape_119_with_nothing_to_update_the_menu_entry_is_off_and_no_window_opens() {
    let mut h = H::placed(&["nav-e"]);
    h.ask();
    assert!(!h.said(TITLE));
    let at = Pos2::new(40.0, 600.0);
    h.frame(vec![Event::PointerMoved(at)]);
    for pressed in [true, false] {
        h.frame(vec![Event::PointerButton { pos: at, button: PointerButton::Secondary, pressed, modifiers: Modifiers::NONE }]);
    }
    h.settle();
    let entry = h.d.ed.ui_rects.iter().rev().find(|(k, _)| k == "menu:UpdateShapes").expect("the entry").1;
    assert!(!Command::UpdateShapes.enabled(&h.d, None));
    h.click_at(entry.center());
    // the menu stays open with its entry, which carries the window's title: the window is told by its button
    assert!(!h.said("Update ticked devices"), "{:?}", h.texts);
}

// spec: SHAPE-017, SHAPE-099
#[test]
fn shape_017_a_key_of_the_frame_that_makes_the_list_anew_updates_nothing() {
    let mut h = H::placed(&["nav-e"]);
    h.newer(with_port);
    h.ask();
    h.put("nav-d", 600.0);
    h.tap(Key::Enter);
    assert!(h.said("the list was made again"), "{:?}", h.texts);
    assert_eq!(h.ports(), [4, 5], "nobody has seen the new list");
    h.tap(Key::Enter);
    assert_eq!(h.ports(), [5, 5]);
}

// spec: SHAPE-017, SHAPE-099
#[test]
fn shape_017_a_step_refused_for_a_device_that_is_gone_makes_the_list_anew() {
    let mut h = H::placed(&["nav-e", "nav-d"]);
    h.newer(with_port);
    h.ask();
    // the body goes away without the drawing saying so: only the step itself can notice
    let body = h.d.board().pages[0].devices[1].handle.raw().to_string();
    h.d.scene.elements.iter_mut().filter(|e| e.id == body).for_each(|e| e.is_deleted = true);
    h.down(Key::Enter);
    h.down(Key::A);
    h.settle();
    assert!(h.said("the list was made again") && !h.said("place for this shape"), "{:?}", h.texts);
    assert!(h.said("Update ticked devices (1)"), "the A of the frame after the refusal is not for the new list: {:?}", h.texts);
}

// spec: SHAPE-119
#[test]
fn shape_119_however_the_preview_closes_the_canvas_has_the_keys_again() {
    type Way = (&'static str, fn(&mut H));
    let ways: [Way; 6] = [
        ("Esc", |h| h.tap(Key::Escape)),
        ("applied", |h| h.tap(Key::Enter)),
        ("Cancel", |h| {
            let at = h.where_is("Cancel");
            h.click_at(at);
        }),
        ("the libraries are read again", |h| {
            h.loading = true;
            h.settle();
            h.loading = false;
        }),
        ("nothing is left to update", |h| {
            h.catalogue = catalogue();
            h.revision += 1;
            h.settle();
        }),
        ("another drawing", |h| {
            h.place = 1;
            h.settle();
        }),
    ];
    for (way, close) in ways {
        let mut h = H::placed(&["nav-e"]);
        h.newer(with_port);
        assert!(!h.canvas_has_the_keys(), "a tool key needs the pointer over the board at first");
        h.ask();
        assert!(h.said(TITLE));
        close(&mut h);
        h.settle();
        assert!(!h.said(TITLE), "{way}");
        assert!(h.canvas_has_the_keys(), "{way}");
    }
}

// spec: SHAPE-017
#[test]
fn shape_017_a_selected_part_of_a_device_counts_as_the_device() {
    let mut h = H::placed(&["nav-e", "nav-d"]);
    h.newer(with_port);
    let body = h.d.board().pages[0].devices[1].handle.raw().to_string();
    let part = h.d.scene.live().last().expect("an element").id.clone();
    assert_ne!(part, body);
    h.d.ed.selection = vec![part];
    h.ask();
    assert!(h.said("Update ticked devices (1)"), "{:?}", h.texts);
    h.tap(Key::Enter);
    assert_eq!(h.ports(), [4, 5]);
}

/// Eight more ports on the right: the box of the device grows.
fn with_many_ports(shape: &mut Shape) {
    let port = shape.ports.iter().find(|p| p.side == Side::Right).expect("a port on the right").clone();
    shape.ports.extend((0..8).map(|i| {
        let mut new = port.clone();
        (new.id, new.label) = (format!("e{i}"), format!("e{i}"));
        new
    }));
}

/// The plans and the comparisons of one new list, after a choice was made for every device when `chosen`.
fn cost_of_a_new_list(devices: usize, change: fn(&mut Shape), chosen: bool) -> (usize, usize) {
    let mut h = H::placed(&vec!["nav-e"; devices]);
    h.newer(change);
    h.ask();
    let choices = if chosen { devices } else { 0 };
    for _ in 0..choices {
        h.tap(Key::P);
        h.tap(Key::ArrowDown);
    }
    PLANS.set(0);
    COMPARED.set(0);
    h.revision += 1;
    h.settle();
    assert!(h.said("the list was made again"), "{:?}", h.texts);
    (PLANS.get(), COMPARED.get())
}

// spec: SHAPE-119
#[test]
fn shape_119_a_new_list_plans_a_device_twice_at_most_and_compares_the_boxes_once_for_each_time() {
    for n in [3, 6] {
        // once as the list is made, once for the choice kept; the same for the boxes
        assert_eq!(cost_of_a_new_list(n, with_many_ports, true), (2 * n, 2 * n * (n - 1)), "{n} devices whose boxes grow");
        assert_eq!(cost_of_a_new_list(n, with_port, true).1, 0, "{n} devices whose boxes stay");
        assert_eq!(cost_of_a_new_list(n, with_port, false).0, n, "{n} devices nobody chose anything for are planned once");
    }
}

// spec: SHAPE-119
#[test]
fn shape_119_the_menu_plans_the_drawing_once_for_each_state_of_it() {
    let mut h = H::placed(&["nav-e", "nav-d"]);
    h.newer(with_port);
    PLANS.set(0);
    h.settle();
    assert_eq!(PLANS.get(), 0, "no menu is open");
    h.open_menu();
    for _ in 0..5 {
        h.settle();
    }
    assert_eq!(PLANS.get(), 2, "once while the menu stays open");
    h.tap(Key::Escape);
    h.open_menu();
    assert_eq!(PLANS.get(), 2, "the drawing is as it was");
    h.tap(Key::Escape);
    h.put("nav-d", 1200.0);
    h.settle();
    assert_eq!(PLANS.get(), 2, "no menu is open");
    h.open_menu();
    assert_eq!(PLANS.get(), 5);
}

// spec: SHAPE-017, SHAPE-119
#[test]
fn shape_017_of_two_libraries_with_one_shape_the_one_switched_off_is_left_out() {
    let mut h = H::placed(&["nav-e"]);
    h.newer(with_port);
    let mut second = h.catalogue.sets[0].clone();
    second.origin = Origin::Vault;
    h.catalogue.sets.push(second);
    // a label that names no library
    for e in &mut h.d.scene.elements {
        if let Some(crate::shapes::label::Label::Device(mut label)) = crate::drawing::board::read_label(e) {
            label.origin = None;
            crate::drawing::board::write_label(e, &crate::shapes::label::Label::Device(label));
        }
    }
    h.d.forget_reading();
    h.ask();
    assert!(h.said("Switch off all but one of them"), "{:?}", h.texts);
    h.tap(Key::Escape);
    std::fs::write(&h.state, format!(r#"{{"version":1,"off":["{LIBRARY}"]}}"#)).unwrap();
    h.panel = ShapePanel::at(h.state.clone());
    h.ask();
    assert!(h.said("Update ticked devices (1)"), "{:?}", h.texts);
}
