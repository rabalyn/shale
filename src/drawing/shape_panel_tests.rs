//! The shape panel and the picker on a real drawing: each test renders the panel beside the editor as the window does, and uses the
//! real mouse and keys (SHAPE-018 to SHAPE-020, SHAPE-022, SHAPE-024, SHAPE-026, SHAPE-029). (A child module of `drawing`.)

use super::*;
use crate::draw_editor::{Document, ShapePanel};
use crate::shapes::board_file::BoardFile;
use crate::shapes::{shape_file, Catalogue, Family, Origin, Problem, Set};
use eframe::egui::{Event, Key, Modifiers, PointerButton, RawInput};
use test_dir::TestDir;

mod order;
mod update_window;

const LIBRARY: &str = "addon:demo-addon|demo";
const VIDEO: &str = "addon:demo-addon|demo|video";
const ENCODER: &str = "addon:demo-addon|demo/video/nav-e";
const DECODER: &str = "addon:demo-addon|demo/video/nav-d";
const PLATE: &str = "addon:demo-addon|demo/video/plate";

fn device(id: &str, name: &str, body: &str, articles: &[&str]) -> crate::shapes::Shape {
    let port = |id: &str, kind: &str, dir: &str, side: &str| format!("[[ports]]\nid = \"{id}\"\nkind = \"{kind}\"\ndir = \"{dir}\"\nside = \"{side}\"\nlabel = \"{id}\"\n");
    let variants: String = articles.iter().map(|a| format!("[[variants]]\narticle = \"{a}\"\n")).collect();
    let ports = [port("a", "hdmi", "in", "left"), port("b", "hdmi", "in", "left"), port("c", "dtp", "out", "right"), port("d", "ethernet", "both", "bottom")];
    let role = if body == "wallplate" { "role = \"audio-processor\"\n" } else { "" };
    let text = format!("format = 1\n{role}name = \"{name}\"\ndescription = \"Made up {name}\"\nsource = \"made up\"\nbody = \"{body}\"\nurl = \"https://example.com/{id}\"\n{variants}{}", ports.concat());
    shape_file(&text, format!("demo/video/{id}")).unwrap().shape
}

fn catalogue() -> Catalogue {
    let shapes = vec![device("nav-e", "Demo NAV encoder", "box", &["NAV-E1"]), device("nav-d", "Demo NAV decoder", "box", &["NAV-D1", "NAV-D2"]), device("plate", "Demo input plate", "wallplate", &["PLATE-7"])];
    let family = Family { name: "video".into(), title: "Video".into(), order: 0, shapes };
    let set = Set {
        origin: Origin::Addon("demo-addon".into()),
        id: "demo".into(),
        name: "Demo library".into(),
        version: "3".into(),
        licence: "CC0".into(),
        source: "made up".into(),
        description: String::new(),
        maker: String::new(),
        maker_url: None,
        notice: Default::default(),
        families: vec![family],
    };
    Catalogue { sets: vec![set], problems: vec![] }
}

struct H {
    ctx: egui::Context,
    t: f64,
    vault: crate::vault::Vault,
    d: DrawingDoc,
    panel: ShapePanel,
    catalogue: Catalogue,
    revision: u64,
    /// the libraries are still being read
    loading: bool,
    /// which drawing of the window is shown: each one has its own place
    place: u32,
    /// the size of the window
    screen: Vec2,
    /// the texts painted in the last frame
    texts: Vec<String>,
    /// the canvas is dark
    dark: bool,
    /// what the last frame painted
    shapes: Vec<egui::epaint::ClippedShape>,
    /// where the state of the panel is kept
    state: std::path::PathBuf,
    dir: TestDir,
}

impl H {
    fn new(file: &str, text: &str) -> H {
        let dir = TestDir::new("shape-panel");
        let state = dir.join("shape-panel.json");
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let d = DrawingDoc::new(PathBuf::from(file), text);
        let panel = ShapePanel::at(state.clone());
        let mut h = H { ctx, t: 0.0, vault: crate::vault::Vault::default(), d, panel, catalogue: catalogue(), revision: 1, loading: false, place: 0, screen: Vec2::new(1400.0, 1300.0), texts: vec![], dark: true, shapes: vec![], state, dir };
        h.settle();
        h
    }

    /// An empty drawing with the panel open.
    fn open() -> H {
        let mut h = H::new("a.excalidraw", "");
        h.panel.toggle();
        h.settle();
        h
    }

    /// The panel open and the family of the devices unfolded.
    fn unfolded() -> H {
        let mut h = H::open();
        h.click(&format!("head:{VIDEO}"));
        h
    }

    /// The window starts again: a new editor and panel with the same state file.
    fn restart(&mut self) {
        self.d = DrawingDoc::new(PathBuf::from("a.excalidraw"), "");
        self.panel = ShapePanel::at(self.state.clone());
        self.ctx = egui::Context::default();
        crate::theme::install_fonts(&self.ctx);
        self.settle();
    }

    fn frame(&mut self, mut events: Vec<Event>) {
        self.t += 0.05;
        events.insert(0, Event::ModifiersChanged(Modifiers::NONE));
        let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.screen)), time: Some(self.t), events, ..Default::default() };
        let H { ctx, d, panel, vault, catalogue, revision, loading, dark, place, .. } = self;
        let dark = *dark;
        let mut out = ctx.run_ui(raw, |ui| {
            // as the window does at the start of a frame (DRAW-074)
            crate::typed_ahead::bring_back(ui.ctx());
            crate::overlay::begin_frame(ui.ctx());
            egui::CentralPanel::default().show(ui, |ui| {
                ui.push_id(*place, |ui| {
                    panel.show(ui, d, (!*loading).then_some((&*catalogue, *revision)), dark);
                    d.ui(ui, dark, vault);
                });
            });
        });
        out.textures_delta.clear();
        fn walk(s: &egui::Shape, texts: &mut Vec<String>) {
            match s {
                egui::Shape::Text(t) => texts.push(t.galley.job.text.clone()),
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, texts)),
                _ => {}
            }
        }
        self.texts.clear();
        out.shapes.iter().for_each(|c| walk(&c.shape, &mut self.texts));
        self.shapes = out.shapes;
    }

    fn settle(&mut self) {
        for _ in 0..3 {
            self.frame(vec![]);
        }
    }

    fn find(&self, key: &str) -> Option<Rect> {
        self.panel.ui_rects.iter().rev().find(|(k, _)| k == key).map(|r| r.1)
    }

    fn rect(&self, key: &str) -> Rect {
        self.find(key).unwrap_or_else(|| panic!("no control called {key:?}; controls: {:?}", self.panel.ui_rects.iter().map(|r| &r.0).collect::<Vec<_>>()))
    }

    fn button(p: Pos2, pressed: bool) -> Event {
        Event::PointerButton { pos: p, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }
    }

    fn click_at(&mut self, p: Pos2) {
        self.frame(vec![Event::PointerMoved(p)]);
        self.frame(vec![Self::button(p, true)]);
        self.frame(vec![Self::button(p, false)]);
        self.settle();
    }

    fn click(&mut self, key: &str) {
        let at = self.rect(key).center();
        self.click_at(at);
    }

    fn drag(&mut self, from: Pos2, to: Pos2) {
        self.frame(vec![Event::PointerMoved(from)]);
        self.frame(vec![Self::button(from, true)]);
        self.frame(vec![Event::PointerMoved(from.lerp(to, 0.5))]);
        self.frame(vec![Event::PointerMoved(to)]);
        self.frame(vec![Self::button(to, false)]);
        self.settle();
    }

    fn key(&mut self, key: Key, modifiers: Modifiers) {
        self.frame(vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }]);
        self.frame(vec![Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers }]);
        self.settle();
    }

    /// Replaces what stands in the search field.
    fn search(&mut self, text: &str) {
        self.click("search");
        self.key(Key::A, Modifiers::COMMAND);
        self.key(Key::Backspace, Modifiers::NONE);
        if !text.is_empty() {
            self.frame(vec![Event::Text(text.into())]);
        }
        self.settle();
    }

    /// The ids of the devices on the board.
    fn board(&self) -> Vec<String> {
        self.d.board().pages[0].shapes.iter().map(|s| s.shape.clone()).collect()
    }

    fn shown(&self, key: &str) -> bool {
        self.find(&format!("shape:{key}")).is_some()
    }

    /// The middle of the body of the device put last, on screen (the dots and texts of its ports reach beyond it).
    fn last_device_on_screen(&self) -> Pos2 {
        let centre = self.d.device_boxes().last().expect("a device").center();
        self.d.ed.camera.view(self.d.ed.canvas).to_screen(centre)
    }

    fn painted(&self, part: &str) -> bool {
        self.texts.iter().any(|t| t.contains(part))
    }

    /// The control of the editor (toolbar, style panel) called `key`.
    fn on_board(&self, key: &str) -> Rect {
        self.d.ed.ui_rects.iter().find(|(k, _)| k == key).unwrap_or_else(|| panic!("no control called {key:?}")).1
    }

    /// Where the widget with the keyboard is.
    fn focused(&self) -> Option<Rect> {
        self.ctx.memory(|m| m.focused()).and_then(|id| self.ctx.read_response(id)).map(|r| r.rect)
    }

    /// Tab until the keyboard is at `want`, then see that its frame is painted.
    fn tab_to(&mut self, want: Rect) {
        let near = |r: Rect| r.expand(1.0).contains_rect(want) && want.expand(1.0).contains_rect(r);
        for _ in 0..200 {
            self.key(Key::Tab, Modifiers::NONE);
            if self.focused().is_some_and(near) {
                let stroke = self.ctx.global_style().visuals.selection.stroke;
                let framed = |c: &egui::epaint::ClippedShape| matches!(&c.shape, egui::Shape::Rect(r) if r.stroke == stroke && near(r.rect.shrink(1.0)));
                assert!(self.shapes.iter().any(framed), "no frame of the focus at {want:?}");
                return;
            }
        }
        panic!("Tab does not reach {want:?}");
    }
}

// spec: UX-002, SHAPE-018
#[test]
fn ux_002_tab_reaches_a_heading_and_a_shape_of_the_panel_and_enter_does_what_a_click_does() {
    let mut h = H::open();
    let heading = h.rect(&format!("head:{VIDEO}"));
    h.tab_to(heading);
    h.key(Key::Enter, Modifiers::NONE);
    let card = h.rect(&format!("shape:{ENCODER}"));
    h.tab_to(card);
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(h.board(), ["demo/video/nav-e"]);
    // the pointer rests on the board: Enter is still the card's, not "Edit text" of the board
    let over = h.d.ed.canvas.center();
    h.frame(vec![Event::PointerMoved(over)]);
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(h.board().len(), 2);
    assert!(h.d.ed.editing_text.is_none());
}

// spec: UX-002
#[test]
fn ux_002_tab_reaches_the_toolbar_and_the_colour_fields_and_enter_chooses() {
    let mut h = H::new("a.excalidraw", "");
    let tool = h.on_board("tool:Rectangle");
    h.tab_to(tool);
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(h.d.ed.tool, crate::draw_editor::Tool::Rectangle);
    let from = h.d.ed.canvas.center();
    h.drag(from, from + Vec2::new(120.0, 80.0));
    let (key, field) = h.d.ed.ui_rects.iter().filter(|(k, _)| k.starts_with("stroke:")).nth(2).map(|(k, r)| (k.clone(), *r)).expect("colour fields");
    h.tab_to(field);
    h.key(Key::Enter, Modifiers::NONE);
    let colour = key.trim_start_matches("stroke:");
    assert!(h.d.scene.live().any(|e| e.stroke_color.eq_ignore_ascii_case(colour)), "{colour} was not taken");
}

// spec: UX-002, SHAPE-020
#[test]
fn ux_002_tab_reaches_a_line_of_the_picker_and_enter_takes_that_one() {
    let mut h = H::unfolded();
    let over = h.d.ed.canvas.center();
    h.frame(vec![Event::PointerMoved(over)]);
    h.key(Key::I, Modifiers::NONE);
    let line = h.rect(&format!("picker-hit:{PLATE}"));
    h.tab_to(line);
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(h.board(), ["demo/video/plate"]);
}

// spec: DRAW-047
#[test]
fn draw_047_a_shape_from_the_panel_is_put_within_reach() {
    let mut h = H::unfolded();
    h.d.ed.camera.offset = Vec2::splat(-2e7);
    h.click(&format!("shape:{ENCODER}"));
    assert!(h.d.scene.live().count() > 0, "the shape is on the board");
    assert!(h.d.scene.live().all(Element::in_reach), "{:?}", h.d.scene.live().map(Element::bounds).find(|b| b.max.x > 1e7));
}

// spec: SHAPE-018, SHAPE-074
#[test]
fn shape_018_the_panel_is_closed_at_first_and_the_button_of_the_toolbar_opens_and_closes_it() {
    let mut h = H::new("a.excalidraw", "");
    assert_eq!(h.find("panel"), None);
    let button = h.d.ed.ui_rects.iter().find(|(k, _)| k == "shapes").expect("a button").1;
    h.click_at(button.center());
    let panel = h.rect("panel");
    assert!(panel.min.x > h.d.ed.canvas.center().x, "the panel stands at the right: {panel:?}");
    assert!(h.d.ed.canvas.max.x <= panel.min.x + 1.0, "the board is beside it, not below it");
    let button = h.d.ed.ui_rects.iter().find(|(k, _)| k == "shapes").expect("a button").1;
    h.click_at(button.center());
    assert_eq!(h.find("panel"), None);
}

// spec: SHAPE-018, SHAPE-029
#[test]
fn shape_018_a_line_says_the_name_the_description_the_ports_and_the_article() {
    let h = H::unfolded();
    for part in ["Demo NAV encoder", "Made up Demo NAV encoder", "2x HDMI in, DTP out, LAN", "NAV-E1"] {
        assert!(h.painted(part), "{part} is not on screen: {:?}", h.texts);
    }
}

// spec: SHAPE-015, SHAPE-018
#[test]
fn shape_018_a_click_puts_the_shape_on_the_visible_board_and_the_next_one_beside_it() {
    let mut h = H::unfolded();
    h.click(&format!("shape:{DECODER}"));
    assert_eq!(h.board(), ["demo/video/nav-d"]);
    assert!(!h.d.ed.selection.is_empty(), "the new shape is selected");
    let first = h.last_device_on_screen();
    assert!(h.d.ed.canvas.contains(first) && !h.d.ed.props_rect.is_some_and(|r| r.contains(first)), "on the visible board: {first:?}");
    h.click(&format!("shape:{DECODER}"));
    assert_eq!(h.board().len(), 2);
    for _ in 0..3 {
        h.click(&format!("shape:{DECODER}"));
    }
    let boxes = h.d.device_boxes();
    assert_eq!(boxes.len(), 5);
    for (i, a) in boxes.iter().enumerate() {
        assert!(boxes[i + 1..].iter().all(|b| !a.intersects(*b)), "a heap: {boxes:?}");
    }
}

// spec: SHAPE-073
#[test]
fn shape_073_a_shape_that_would_reach_a_neighbour_moves_the_shortest_way_clear_of_it() {
    let mut h = H::new("a.excalidraw", "");
    let put = |h: &mut H, at: Pos2| {
        h.frame(vec![Event::PointerMoved(at)]);
        h.panel.ask_picker();
        h.settle();
        h.frame(vec![Event::Text("decoder".into())]);
        h.settle();
        h.key(Key::Enter, Modifiers::NONE);
    };
    let middle = h.d.ed.canvas.center();
    put(&mut h, middle);
    let first = h.d.device_boxes()[0];
    // free ground right of the device, but the new shape would reach 10 into it
    let at = Pos2::new(first.max.x + first.width() / 2.0 - 10.0, first.center().y);
    let on_screen = h.d.ed.camera.view(h.d.ed.canvas).to_screen(at);
    put(&mut h, on_screen);
    let second = h.d.device_boxes()[1];
    assert!(!first.expand(10.0).intersects(second), "too near: {first:?} {second:?}");
    assert!(second.center().distance(at) < 30.0, "moved far from {at:?}: {second:?}");
    // the box of a device is its body and the dots of its ports, and is what was asked for before it was put
    let size = h.d.shape_size(&h.ctx, h.catalogue.sets.iter().flat_map(|s| &s.families).flat_map(|f| &f.shapes).find(|s| s.id.ends_with("nav-d")).expect("the decoder"), Some("NAV-D1"));
    assert!((size - second.size()).length() < 1.5, "{size:?} {second:?}");
}

// spec: SHAPE-019
#[test]
fn shape_019_the_open_filter_of_the_ports_shows_every_kind() {
    let mut h = H::new("a.excalidraw", "");
    h.catalogue = crate::shapes::shipped();
    h.revision += 1;
    h.panel.toggle();
    h.settle();
    h.click("chip:kind");
    let shapes = h.catalogue.sets.iter().flat_map(|s| &s.families).flat_map(|f| &f.shapes);
    let kinds: std::collections::BTreeSet<&String> = shapes.flat_map(|s| &s.ports).flat_map(|p| std::iter::once(&p.kind).chain(&p.modes)).collect();
    let shown: std::collections::HashSet<&String> = h.panel.ui_rects.iter().map(|r| &r.0).filter(|k| k.starts_with("choice:kind:")).collect();
    assert_eq!(shown.len(), kinds.len(), "{shown:?}");
}

// spec: SHAPE-018
#[test]
fn shape_018_a_dragged_shape_is_put_where_it_is_let_go_and_not_over_the_panel() {
    let mut h = H::unfolded();
    let from = h.rect(&format!("shape:{ENCODER}")).center();
    h.drag(from, from + Vec2::new(10.0, 200.0));
    assert!(h.board().is_empty(), "let go over the panel: nothing");
    let to = h.d.ed.canvas.center() + Vec2::new(120.0, 90.0);
    h.drag(from, to);
    assert_eq!(h.board(), ["demo/video/nav-e"]);
    assert!(h.last_device_on_screen().distance(to) < 3.0, "{:?} instead of {to:?}", h.last_device_on_screen());
}

// spec: SHAPE-015, SHAPE-016
#[test]
fn shape_018_an_inserted_shape_is_saved_read_again_and_one_undo_takes_it_back() {
    let plugin = include_str!("../testdata/shapes/before.excalidraw.md");
    for (file, text) in [("a.excalidraw", ""), ("a.excalidraw.md", plugin)] {
        let mut h = H::new(file, text);
        h.panel.toggle();
        h.settle();
        h.click(&format!("head:{VIDEO}"));
        let before = h.d.scene.live().count();
        h.click(&format!("shape:{ENCODER}"));
        let again = DrawingDoc::new(PathBuf::from(file), &h.d.file_text().unwrap());
        assert_eq!(again.error, None, "{file}");
        let from = Some(Origin::Addon("demo-addon".into()));
        assert!(again.board().pages[0].shapes.iter().any(|s| s.origin == from && s.shape == "demo/video/nav-e"), "{file}");
        h.d.undo();
        assert_eq!(h.d.scene.live().count(), before, "{file}: one step");
    }
}

// spec: SHAPE-018, SHAPE-054, SHAPE-074
#[test]
fn shape_018_a_canvas_offers_no_shape() {
    let mut h = H::new("a.canvas", "{\"nodes\":[],\"edges\":[]}");
    h.panel.toggle();
    h.settle();
    assert!(h.painted("Obsidian canvas cannot keep a device"), "{:?}", h.texts);
    assert_eq!(h.find("search"), None);
    assert_eq!(h.find(&format!("head:{LIBRARY}")), None);
}

// spec: SHAPE-019
#[test]
fn shape_019_the_search_finds_words_article_numbers_and_ports_and_leaves_the_folds() {
    let mut h = H::open();
    assert!(!h.shown(ENCODER), "families are folded at first");
    h.search("nav dec");
    assert!(h.shown(DECODER) && !h.shown(ENCODER) && !h.shown(PLATE));
    h.search("NAV-E1");
    assert!(h.shown(ENCODER) && !h.shown(DECODER));
    h.search("wallplate hdmi");
    assert!(h.shown(PLATE) && !h.shown(ENCODER));
    h.search("no such thing");
    assert!(h.painted("No shape matches"));
    h.search("");
    assert!(!h.shown(ENCODER), "the folds are as they were");
}

// spec: SHAPE-019
#[test]
fn shape_019_typing_the_key_of_the_picker_into_the_search_does_not_open_it() {
    let mut h = H::open();
    h.click("search");
    h.frame(vec![Event::PointerMoved(h.d.ed.canvas.center())]);
    h.key(Key::I, Modifiers::NONE);
    assert_eq!(h.find("picker-search"), None);
}

// spec: SHAPE-020
#[test]
fn shape_020_the_picker_puts_the_shape_at_the_pointer_and_offers_it_first_the_next_time() {
    let mut h = H::new("a.excalidraw", "");
    let at = h.d.ed.canvas.center() + Vec2::new(100.0, 50.0);
    h.frame(vec![Event::PointerMoved(at)]);
    h.key(Key::I, Modifiers::NONE);
    h.rect("picker-search");
    h.frame(vec![Event::Text("decoder".into())]);
    h.settle();
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(h.board(), ["demo/video/nav-d"]);
    assert!(h.last_device_on_screen().distance(at) < 3.0, "{:?} instead of {at:?}", h.last_device_on_screen());
    assert_eq!(h.find("picker-search"), None, "it closes");
    h.frame(vec![Event::PointerMoved(at)]);
    h.key(Key::I, Modifiers::NONE);
    h.key(Key::Enter, Modifiers::NONE);
    assert_eq!(h.board(), ["demo/video/nav-d", "demo/video/nav-d"]);
}

// spec: SHAPE-020
#[test]
fn shape_020_typed_text_orders_the_picker_by_how_near_the_name_is() {
    let mut h = H::new("a.excalidraw", "");
    // in the order of the catalogue the farthest comes first; a second library has the name itself again
    let shapes = vec![device("field", "Demo wall box", "wallplate", &["PLATE-9"]), device("word", "Demo box with plate", "box", &[]), device("starts", "Plate rack", "box", &[]), device("same", "Plate", "box", &[])];
    h.catalogue.sets[0].families[0].shapes = shapes;
    let mut second = h.catalogue.sets[0].clone();
    second.id = "other".into();
    second.families[0].shapes = vec![device("twin", "Plate", "box", &[])];
    h.catalogue.sets.push(second);
    h.revision += 1;
    h.panel.ask_picker();
    h.settle();
    h.frame(vec![Event::Text("plate".into())]);
    h.settle();
    let top = |id: &str| h.rect(&format!("picker-hit:addon:demo-addon|demo/video/{id}")).min.y;
    let order = [top("same"), top("twin"), top("starts"), top("word"), top("field")];
    assert!(order.windows(2).all(|w| w[0] < w[1]), "same, its twin, starts with, a word of the name, another field: {order:?}");
}

// spec: SHAPE-020
#[test]
fn shape_020_a_shipped_shape_typed_by_its_name_is_the_one_enter_puts_in() {
    for (typed, id) in [("Display", "it/devices/display"), ("Loudspeaker", "audio/loudspeakers/loudspeaker"), ("Switch, 8 ports", "it/network/switch-8")] {
        let mut h = H::new("a.excalidraw", "");
        h.catalogue = crate::shapes::shipped();
        h.revision += 1;
        h.panel.ask_picker();
        h.settle();
        h.frame(vec![Event::Text(typed.into())]);
        h.settle();
        h.key(Key::Enter, Modifiers::NONE);
        assert_eq!(h.board(), [id], "typed {typed}");
    }
}

// spec: SHAPE-020
#[test]
fn shape_020_an_article_number_typed_in_full_is_the_one_enter_puts_in() {
    let mut h = H::new("a.excalidraw", "");
    h.panel.ask_picker();
    h.settle();
    h.frame(vec![Event::Text("NAV-D2".into())]);
    h.settle();
    assert!(h.painted("Demo NAV decoder · NAV-D2"), "{:?}", h.texts);
    h.key(Key::Enter, Modifiers::NONE);
    let file = h.d.file_text().unwrap();
    assert!(file.contains("NAV-D2") && !file.contains("NAV-D1"));
}

// spec: SHAPE-020
#[test]
fn shape_020_a_picker_after_one_with_a_single_hit_shows_its_whole_list() {
    let mut h = H::new("a.excalidraw", "");
    h.panel.ask_picker();
    h.settle();
    h.frame(vec![Event::Text("decoder".into())]);
    h.settle();
    h.key(Key::Enter, Modifiers::NONE);
    h.panel.ask_picker();
    h.settle();
    // the last of the list: a click reaches it only when the list shows it
    h.click(&format!("picker-hit:{PLATE}"));
    assert_eq!(h.board(), ["demo/video/nav-d", "demo/video/plate"]);
}

// spec: SHAPE-020
#[test]
fn shape_020_esc_closes_the_picker_and_the_canvas_has_the_keyboard_again() {
    let mut h = H::new("a.excalidraw", "");
    h.panel.ask_picker();
    h.settle();
    h.rect("picker-search");
    h.key(Key::Escape, Modifiers::NONE);
    assert_eq!(h.find("picker-search"), None);
    h.key(Key::R, Modifiers::NONE);
    assert_eq!(h.d.ed.tool, Tool::Rectangle);
    assert!(h.board().is_empty());
}

// spec: SHAPE-022
#[test]
fn shape_022_open_folds_favourites_and_switched_off_libraries_survive_a_restart() {
    let mut h = H::unfolded();
    h.click(&format!("star:{PLATE}"));
    h.restart();
    h.rect("panel");
    assert!(h.painted("Favourites") && h.shown(PLATE) && h.shown(ENCODER), "open, unfolded and starred: {:?}", h.texts);
    h.click(&format!("switch:{LIBRARY}"));
    assert!(!h.shown(ENCODER) && !h.shown(PLATE), "a library that is off offers nothing");
    assert!(h.painted("Every library is switched off"));
    h.restart();
    assert!(!h.shown(ENCODER));
    h.click(&format!("switch:{LIBRARY}"));
    assert!(h.shown(ENCODER));
    assert!(h.dir.join("shape-panel.json").is_file());
}

// spec: SHAPE-022
#[test]
fn shape_022_a_broken_entry_of_the_state_is_dropped_and_the_rest_is_kept() {
    let mut h = H::new("a.excalidraw", "");
    let state = format!("{{\"version\":1,\"open\":true,\"width\":\"wide\",\"favourites\":[5,\"\",\"{PLATE}\"],\"recent\":{{}}}}");
    crate::fsutil::write_atomic(&h.state, state.as_bytes()).unwrap();
    h.restart();
    h.rect("panel");
    assert!(h.shown(PLATE), "the good favourite stays");
}

// spec: SHAPE-022, DRAW-009
#[test]
fn shape_022_opening_the_panel_and_folding_change_no_drawing() {
    let mut h = H::new("a.excalidraw", "");
    let before = h.d.file_text().unwrap();
    let stamp = h.d.stamp();
    h.panel.toggle();
    h.settle();
    h.click(&format!("head:{VIDEO}"));
    assert_eq!(h.d.file_text().unwrap(), before);
    assert_eq!(h.d.stamp(), stamp);
}

// spec: SHAPE-024
#[test]
fn shape_024_a_library_that_goes_away_leaves_an_open_panel_that_says_so() {
    let mut h = H::unfolded();
    h.click(&format!("star:{PLATE}"));
    h.catalogue = Catalogue::default();
    h.revision = 2;
    h.settle();
    assert!(!h.shown(PLATE) && !h.shown(ENCODER));
    assert!(h.painted("There is no shape library"), "{:?}", h.texts);
}

// spec: SHAPE-024
#[test]
fn shape_024_a_library_that_changes_gets_new_lines_in_an_open_panel() {
    let mut h = H::unfolded();
    h.catalogue.sets[0].families[0].shapes.insert(0, device("amp", "Demo amp", "box", &[]));
    h.revision = 2;
    h.settle();
    for id in ["addon:demo-addon|demo/video/amp", ENCODER, DECODER, PLATE] {
        assert!(h.shown(id), "{id} has no line: the lines of the old library are still shown");
    }
}

// spec: SHAPE-026
#[test]
fn shape_026_files_that_could_not_be_read_are_one_line_that_unfolds() {
    let mut h = H::open();
    h.catalogue.problems.push(Problem { origin: Origin::Vault, file: "bad/x.toml".into(), line: Some(3), reason: "has no name".into() });
    h.revision = 2;
    h.settle();
    assert!(h.painted("1 file could not be read") && !h.painted("bad/x.toml"));
    h.click("head:problems");
    assert!(h.painted("bad/x.toml, line 3: has no name"), "{:?}", h.texts);
}

// spec: SHAPE-029
#[test]
fn shape_029_the_lines_are_made_when_something_changes_and_not_in_every_frame() {
    let mut h = H::unfolded();
    let made = h.panel.builds;
    for _ in 0..10 {
        h.frame(vec![]);
    }
    assert_eq!(h.panel.builds, made);
    h.search("nav");
    assert!(h.panel.builds > made);
}

// spec: SHAPE-019
#[test]
fn shape_019_the_filters_say_the_names_of_the_lines_in_their_order_and_roles_as_words() {
    let mut h = H::open();
    h.click("chip:kind");
    let at = |h: &H, name: &str| h.texts.iter().position(|t| t == name).unwrap_or_else(|| panic!("{name} is not offered: {:?}", h.texts));
    let (dtp, hdmi, lan) = (at(&h, "DTP"), at(&h, "HDMI"), at(&h, "LAN"));
    assert!(dtp < hdmi && hdmi < lan, "sorted by the shown name");
    assert!(!h.painted("ethernet"));
    h.key(Key::Escape, Modifiers::NONE);
    h.click("chip:role");
    assert!(h.painted("Audio processor") && !h.painted("audio-processor"), "{:?}", h.texts);
}

// spec: SHAPE-019
#[test]
fn shape_019_lan_in_the_search_finds_the_devices_with_ethernet_ports() {
    let mut h = H::open();
    let port = "[[ports]]\nid = \"a\"\nkind = \"hdmi\"\ndir = \"in\"\nside = \"left\"\nlabel = \"a\"\n";
    let amp = shape_file(&format!("format = 1\nname = \"Demo amp\"\n{port}"), "demo/video/amp".into()).unwrap().shape;
    h.catalogue.sets[0].families[0].shapes.push(amp);
    h.revision = 2;
    h.search("lan");
    assert!(h.shown(ENCODER) && !h.shown("addon:demo-addon|demo/video/amp"));
}

// spec: SHAPE-020
#[test]
fn shape_020_a_click_outside_closes_the_picker_and_draws_nothing() {
    let mut h = H::new("a.excalidraw", "");
    h.frame(vec![Event::PointerMoved(Pos2::new(700.0, 650.0))]);
    h.key(Key::R, Modifiers::NONE);
    assert_eq!(h.d.ed.tool, Tool::Rectangle);
    h.panel.ask_picker();
    h.settle();
    h.rect("picker-search");
    let count = h.d.scene.live().count();
    let from = h.d.ed.canvas.center() + Vec2::new(-250.0, -200.0);
    let to = from + Vec2::new(100.0, 80.0);
    h.drag(from, to);
    assert_eq!(h.find("picker-search"), None);
    assert_eq!(h.d.scene.live().count(), count, "that drag drew nothing");
    h.drag(from, to);
    assert_eq!(h.d.scene.live().count(), count + 1, "the next one draws");
}

// spec: SHAPE-020
#[test]
fn shape_020_the_picker_shows_and_puts_the_article_chosen_in_the_panel() {
    let mut h = H::unfolded();
    h.click(&format!("article:{DECODER}"));
    h.click("article-choice:NAV-D2");
    h.panel.ask_picker();
    h.settle();
    h.frame(vec![Event::Text("decoder".into())]);
    h.settle();
    assert!(h.painted("Demo NAV decoder · NAV-D2"), "{:?}", h.texts);
    h.key(Key::Enter, Modifiers::NONE);
    let file = h.d.file_text().unwrap();
    assert!(file.contains("NAV-D2") && !file.contains("NAV-D1"));
}

/// Asks for the picker: it says `why`, has no search field, and Esc closes it.
fn picker_says(h: &mut H, why: &str) {
    h.panel.ask_picker();
    h.settle();
    h.rect("picker-why");
    assert_eq!(h.find("picker-search"), None);
    assert!(h.painted(why), "{why}: {:?}", h.texts);
    h.key(Key::Escape, Modifiers::NONE);
    assert_eq!(h.find("picker-why"), None);
}

// spec: SHAPE-020, SHAPE-054
#[test]
fn shape_020_a_picker_without_shapes_says_why() {
    let mut h = H::new("a.excalidraw", "");
    h.loading = true;
    picker_says(&mut h, "still being read");
    h.loading = false;
    h.catalogue = Catalogue::default();
    h.revision = 2;
    picker_says(&mut h, "There is no shape library");

    let mut h = H::open();
    h.click(&format!("switch:{LIBRARY}"));
    h.panel.toggle();
    h.settle();
    picker_says(&mut h, "Every library is switched off");

    let mut h = H::new("a.canvas", "{\"nodes\":[],\"edges\":[]}");
    picker_says(&mut h, "Obsidian canvas cannot keep a device");
}

// spec: SHAPE-104
#[test]
fn shape_104_the_panel_folds_the_notice_below_the_library_and_shows_no_line_without_one() {
    let about = format!("about:{LIBRARY}|_about");
    let mut h = H::open();
    assert_eq!(h.find(&about), None);
    assert!(!h.painted("About these shapes"));
    h.catalogue.sets[0].notice.insert("en".into(), "These names are theirs.".into());
    h.catalogue.sets[0].maker_url = Some("https://example.com/maker".into());
    h.revision += 1;
    h.settle();
    assert!(h.painted("About these shapes") && !h.painted("These names are theirs."), "folded at first");
    h.click(&about);
    assert!(h.painted("These names are theirs.") && h.painted("Source: made up"), "{:?}", h.texts);
    assert!(h.find("about-link").is_some() && h.painted("https://example.com/maker"));
    h.click(&about);
    assert!(!h.painted("These names are theirs."));
}

// spec: SHAPE-104
#[test]
fn shape_104_the_tooltip_of_a_shape_names_its_source() {
    let mut h = H::unfolded();
    assert!(!h.painted("Source: made up"));
    let at = h.rect(&format!("shape:{ENCODER}")).center();
    h.frame(vec![Event::PointerMoved(at)]);
    for _ in 0..30 {
        h.frame(vec![]);
    }
    assert!(h.painted("Source: made up"), "{:?}", h.texts);
}

// spec: SHAPE-020, SHAPE-026
#[test]
fn shape_026_a_picker_opened_while_the_libraries_are_read_fills_by_itself() {
    let mut h = H::new("a.excalidraw", "");
    h.loading = true;
    h.panel.ask_picker();
    h.settle();
    h.rect("picker-why");
    assert!(h.painted("still being read"), "{:?}", h.texts);
    h.loading = false;
    h.settle();
    h.rect("picker-search");
    assert_eq!(h.find("picker-why"), None);
}

/// Two boxes far apart, so the arrange bar has something to move.
const TWO_BOXES: &str = r#"{"type":"excalidraw","version":2,"source":"test","elements":[
{"id":"a","type":"rectangle","x":0,"y":0,"width":100,"height":60},
{"id":"b","type":"rectangle","x":300,"y":200,"width":100,"height":60}],"appState":{},"files":{}}"#;

/// Every button of the toolbar and of the two bottom bars.
const BUTTONS: [&str; 21] = [
    "lock",
    "tool:Hand",
    "tool:Select",
    "tool:Rectangle",
    "tool:Diamond",
    "tool:Ellipse",
    "tool:Arrow",
    "tool:Line",
    "tool:Draw",
    "tool:Text",
    "tool:Eraser",
    "shapes",
    "zoom-out",
    "zoom-reset",
    "zoom-in",
    "fit",
    "undo",
    "redo",
    "pull",
    "spread",
    "arrange",
];

impl H {
    /// A control of the editor, outside the shape panel.
    fn control(&self, key: &str) -> Rect {
        let found = self.d.ed.ui_rects.iter().rev().find(|(k, _)| k == key);
        found.unwrap_or_else(|| panic!("no control called {key:?}")).1
    }

    fn press(&mut self, key: &str) {
        let at = self.control(key).center();
        self.click_at(at);
    }

    /// Bars and buttons lie on the canvas, no two over each other and none over a panel.
    fn assert_bars_apart(&self, when: &str) {
        let canvas = self.d.ed.canvas.expand(0.5);
        let panels: Vec<Rect> = self.find("panel").into_iter().chain(self.d.ed.props_rect).collect();
        for names in [&["bar:tools", "bar:zoom", "bar:arrange"][..], &BUTTONS[..]] {
            for (i, name) in names.iter().enumerate() {
                let r = self.control(name);
                assert!(canvas.contains_rect(r), "{when}: {name} {r:?} is not on the canvas {canvas:?}");
                for panel in &panels {
                    assert!(!panel.shrink(0.5).intersects(r.shrink(0.5)), "{when}: {name} {r:?} is under a panel {panel:?}");
                }
                for other in &names[i + 1..] {
                    let o = self.control(other);
                    assert!(!o.shrink(0.5).intersects(r.shrink(0.5)), "{when}: {name} {r:?} and {other} {o:?} overlap");
                }
            }
        }
    }

    /// Where the elements of the drawing lie.
    fn places(&self) -> String {
        self.d.scene.live().map(|e| format!("{:.1},{:.1};", e.x, e.y)).collect()
    }

    /// Presses a button of the arrange bar and says whether it did something.
    fn arranges(&mut self, key: &str) -> bool {
        self.d.ed.layout_msg = None;
        self.press(key);
        self.d.ed.layout_msg.is_some()
    }
}

/// Every button of the three bars does its work (DRAW-048).
fn every_button_works(h: &mut H, when: &str) {
    use crate::draw_editor::Tool;
    let tools = [
        ("tool:Hand", Tool::Hand),
        ("tool:Rectangle", Tool::Rectangle),
        ("tool:Diamond", Tool::Diamond),
        ("tool:Ellipse", Tool::Ellipse),
        ("tool:Arrow", Tool::Arrow),
        ("tool:Line", Tool::Line),
        ("tool:Draw", Tool::Draw),
        ("tool:Text", Tool::Text),
        ("tool:Eraser", Tool::Eraser),
        ("tool:Select", Tool::Select),
    ];
    for (key, tool) in tools {
        h.press(key);
        assert!(h.d.ed.tool == tool, "{when}: {key}");
        h.assert_bars_apart(&format!("{when}, {key}"));
    }
    let locked = h.d.ed.tool_locked;
    h.press("lock");
    assert_ne!(h.d.ed.tool_locked, locked, "{when}: lock");
    let open = h.find("panel").is_some();
    h.press("shapes");
    assert_ne!(h.find("panel").is_some(), open, "{when}: shapes");
    h.press("shapes");
    assert_eq!(h.find("panel").is_some(), open, "{when}: shapes again");
    let zoom = h.d.ed.camera.zoom;
    h.press("zoom-in");
    assert!(h.d.ed.camera.zoom > zoom, "{when}: zoom-in");
    let zoom = h.d.ed.camera.zoom;
    h.press("zoom-out");
    assert!(h.d.ed.camera.zoom < zoom, "{when}: zoom-out");
    h.press("zoom-in");
    h.press("zoom-in");
    h.press("zoom-reset");
    assert!((h.d.ed.camera.zoom - 1.0).abs() < 1e-3, "{when}: zoom-reset");
    for _ in 0..6 {
        h.press("zoom-in");
    }
    let zoom = h.d.ed.camera.zoom;
    h.press("fit");
    assert!(h.d.ed.camera.zoom < zoom, "{when}: fit");
    let start = h.places();
    assert!(h.arranges("spread"), "{when}: spread");
    let spread = h.places();
    assert_ne!(spread, start, "{when}: spread");
    h.press("undo");
    assert_eq!(h.places(), start, "{when}: undo");
    h.press("redo");
    assert_eq!(h.places(), spread, "{when}: redo");
    assert!(h.arranges("pull"), "{when}: pull");
    assert_ne!(h.places(), spread, "{when}: pull");
    assert!(h.arranges("arrange"), "{when}: arrange");
    h.assert_bars_apart(&format!("{when}, at the end"));
}

// spec: DRAW-048
#[test]
fn draw_048_the_bars_stay_on_the_canvas_apart_and_every_button_works_in_a_narrow_window() {
    for width in [1400.0, 700.0, 460.0] {
        for open in [false, true] {
            let when = format!("width {width}, panel open {open}");
            let mut h = H::new("a.excalidraw", TWO_BOXES);
            h.screen = Vec2::new(width, 900.0);
            if open {
                h.panel.toggle();
            }
            h.settle();
            h.assert_bars_apart(&when);
            every_button_works(&mut h, &when);
        }
    }
    legend_and_cable_button_fit();
}

/// The cable button with its arrow and the legend of the hues (DRAW-056) beside the bars at 1280, with the shape panel open.
fn legend_and_cable_button_fit() {
    let mut h = H::new("a.excalidraw", "");
    h.d = super::cable_colours::hues_tests::two_kinds().0;
    h.screen = Vec2::new(1280.0, 900.0);
    h.panel.toggle();
    h.settle();
    h.assert_bars_apart("width 1280 with the legend");
    let canvas = h.d.ed.canvas.expand(0.5);
    let panel = h.find("panel").unwrap();
    let (legend, button, arrow) = (h.control("legend"), h.control("cable-colours"), h.control("cable-colours:arrow"));
    for (name, r) in [("legend", legend), ("button", button), ("arrow", arrow)] {
        assert!(canvas.contains_rect(r) && !panel.shrink(0.5).intersects(r.shrink(0.5)), "{name} {r:?} in {canvas:?} beside {panel:?}");
    }
    for bar in ["bar:tools", "bar:zoom", "bar:arrange"] {
        assert!(!legend.shrink(0.5).intersects(h.control(bar).shrink(0.5)), "the legend and {bar}");
    }
    assert!(!button.shrink(0.5).intersects(arrow.shrink(0.5)) && h.control("bar:zoom").expand(0.5).contains_rect(arrow));
}

// spec: SHAPE-099, DRAW-037
#[test]
fn shape_099_one_state_of_a_drawing_is_read_once_for_all_who_ask() {
    let mut h = H::unfolded();
    h.click(&format!("shape:{ENCODER}"));
    h.d.toggle_cable_colours();
    h.settle();
    let start = h.d.board().pages[0].devices[0].area;
    let at = h.last_device_on_screen();
    let to = |step: f32| at + Vec2::new(20.0 * step, 0.0);
    h.frame(vec![Event::PointerMoved(at)]);
    h.frame(vec![H::button(at, true)]);
    for step in [1.0, 2.0, 3.0] {
        h.frame(vec![Event::PointerMoved(to(step))]);
    }
    let (read, stamp) = (h.d.reads.get(), h.d.stamp());
    h.frame(vec![Event::PointerMoved(to(4.0))]);
    assert_ne!(h.d.stamp(), stamp, "the drag writes the scene");
    assert_eq!(h.d.reads.get(), read + 1, "one frame of a drag, one reading");
    h.frame(vec![H::button(to(4.0), false)]);
    h.settle();
    let read = h.d.reads.get();
    h.frame(vec![]);
    h.frame(vec![]);
    let moved = h.d.board().pages[0].devices[0].area;
    let _ = h.d.find_snap(Pos2::ZERO, None);
    assert_eq!(h.d.reads.get(), read, "nothing changed, nothing read");
    assert_ne!(moved, start);
    h.d.undo();
    assert_eq!(h.d.board().pages[0].devices[0].area, start, "after an undo the new reading, never the old one");
    // the file was changed outside: the window reads it as another drawing
    let old = h.d.stamp();
    h.d = DrawingDoc::new(PathBuf::from("a.excalidraw"), "");
    h.settle();
    assert_ne!(h.d.stamp(), old);
    assert!(h.d.board().pages[0].devices.is_empty());
}

// spec: SHAPE-099
#[test]
fn shape_099_every_write_of_a_scene_gives_another_stamp() {
    let mut h = H::new("a.excalidraw", "");
    let mut last = h.d.stamp();
    let mut other = |d: &DrawingDoc, what: &str| {
        assert_ne!(d.stamp(), last, "{what}");
        last = d.stamp();
    };
    let shape = h.d.begin_item(crate::draw_editor::Tool::Rectangle, Pos2::ZERO);
    other(&h.d, "a new item");
    h.d.edit_label(&shape);
    other(&h.d, "a new label");
    h.d.type_in_box_for_test("x");
    other(&h.d, "typing");
    h.d.ed.text_buf = "xy".into();
    h.d.put_typed_text_in_scene();
    other(&h.d, "the typed text put into the scene");
    h.d.drop_box();
    h.d.start_text(Pos2::new(300.0, 300.0), None);
    other(&h.d, "a new text");
    h.d.drop_box();
    let line = h.d.begin_item(crate::draw_editor::Tool::Arrow, Pos2::new(500.0, 500.0));
    other(&h.d, "a new line");
    h.d.set_binding(&line, true, Some((shape, [0.5, 0.5])));
    other(&h.d, "a binding");
    // a frame that has nothing to write leaves the stamp; one that tidies writes: a label whose shape is gone goes
    h.settle();
    let still = h.d.stamp();
    h.frame(vec![]);
    assert_eq!(h.d.stamp(), still, "a frame that writes nothing");
    let mut orphan = h.d.new_element("text", Pos2::ZERO);
    orphan.extra.insert("containerId".into(), json!("gone"));
    h.d.scene.elements.push(orphan);
    h.frame(vec![]);
    assert_ne!(h.d.stamp(), still, "a label without its shape");
}

/// `top` (premultiplied, as egui paints) over `under`.
fn blend(top: Color32, under: Color32) -> Color32 {
    let keep = u16::from(255 - top.a());
    let channel = |t: u8, u: u8| t.saturating_add((u16::from(u) * keep / 255) as u8);
    Color32::from_rgb(channel(top.r(), under.r()), channel(top.g(), under.g()), channel(top.b(), under.b()))
}

/// The colour that lies at `at` under what is painted next: the fills before it of rects at least `from` wide and high.
fn ground(before: &[(Rect, Color32)], at: Pos2, canvas: Color32, from: f32) -> Color32 {
    before.iter().filter(|(r, _)| r.contains(at) && r.width() >= from && r.height() >= from).fold(canvas, |under, (_, fill)| blend(*fill, under))
}

/// The colours a painted text really has.
fn inks(t: &egui::epaint::TextShape) -> Vec<Color32> {
    let mut out: Vec<Color32> = vec![];
    for v in t.galley.rows.iter().flat_map(|r| &r.row.visuals.mesh.vertices) {
        let c = t.override_text_color.unwrap_or(v.color);
        let c = if c == Color32::PLACEHOLDER { t.fallback_color } else { c }.gamma_multiply(t.opacity_factor);
        if !out.contains(&c) {
            out.push(c);
        }
    }
    out
}

/// The smallest side of what a button of the toolbar is painted on; anything smaller inside it is its icon.
const BUTTON: f32 = 30.0;

/// Whether something painted later hides `at`: the dots of the canvas grid lie under the bars, and nobody sees them there.
fn covered(later: &[(Rect, &egui::Shape)], at: Pos2) -> bool {
    later.iter().any(|(clip, s)| matches!(s, egui::Shape::Rect(r) if r.blur_width == 0.0 && r.fill.a() == 255 && r.rect.width() >= BUTTON && r.rect.height() >= BUTTON && r.rect.contains(at) && clip.contains(at)))
}

#[derive(Default)]
struct Read {
    /// what is too faint
    bad: Vec<String>,
    /// where a text or an icon was looked at, and whether it was faded (off, or a hint)
    texts: Vec<(Pos2, bool)>,
    icons: Vec<Pos2>,
    /// the words of the texts looked at
    said: Vec<String>,
}

impl Read {
    /// A text has 4.5:1 and an icon 3:1; what egui fades (switched off, hints and weak lines) is held to 1.6:1 (DRAW-052).
    fn hold(&mut self, what: &str, at: Pos2, ink: Color32, under: Color32, min: f32) {
        if ink.a() == 0 {
            return;
        }
        let min = if ink.a() < 255 { 1.6 } else { min };
        let got = crate::themes::contrast(blend(ink, under), under);
        if got < min {
            self.bad.push(format!("{what} at {at:?}: {got:.2} < {min} ({ink:?} on {under:?})"));
        }
    }

    /// Everything painted inside `bars`; `buttons` are the icon buttons of the toolbar.
    fn of(&mut self, shapes: &[egui::epaint::ClippedShape], canvas: Color32, bars: &[Rect], buttons: &[Rect]) {
        let mut fills: Vec<(Rect, Color32)> = vec![];
        let mut flat: Vec<(Rect, &egui::Shape)> = vec![];
        fn flatten<'a>(clip: Rect, s: &'a egui::Shape, out: &mut Vec<(Rect, &'a egui::Shape)>) {
            match s {
                egui::Shape::Vec(v) => v.iter().for_each(|s| flatten(clip, s, out)),
                s => out.push((clip, s)),
            }
        }
        shapes.iter().for_each(|c| flatten(c.clip_rect, &c.shape, &mut flat));
        for (n, &(clip, shape)) in flat.iter().enumerate() {
            let at = shape.visual_bounding_rect().center();
            let seen = clip.contains(at) && bars.iter().any(|b| b.contains(at));
            let icon = seen && buttons.iter().any(|b| b.contains(at));
            let line = match shape {
                egui::Shape::Text(t) if seen => {
                    let under = ground(&fills, at, canvas, 0.0);
                    // the star of a favourite is an icon that happens to be a letter
                    let min = if t.galley.job.text == "★" { 3.0 } else { 4.5 };
                    self.said.push(t.galley.job.text.clone());
                    for ink in inks(t) {
                        self.hold(&format!("the text {:?}", t.galley.job.text), at, ink, under, min);
                        self.texts.push((at, ink.a() < 255));
                    }
                    None
                }
                egui::Shape::Rect(r) if r.blur_width == 0.0 && r.rect.width() >= BUTTON && r.rect.height() >= BUTTON => {
                    fills.push((r.rect, r.fill));
                    None
                }
                egui::Shape::Rect(r) if r.blur_width == 0.0 => {
                    fills.push((r.rect, r.fill));
                    Some(if r.fill.a() > 0 { r.fill } else { r.stroke.color })
                }
                egui::Shape::LineSegment { stroke, .. } => Some(stroke.color),
                egui::Shape::Circle(c) => Some(if c.fill.a() > 0 { c.fill } else { c.stroke.color }),
                egui::Shape::Path(p) => match &p.stroke.color {
                    egui::epaint::ColorMode::Solid(c) if p.stroke.width > 0.0 => Some(*c),
                    _ => Some(p.fill),
                },
                _ => None,
            };
            if let Some(ink) = line.filter(|_| icon && !covered(&flat[n + 1..], at)) {
                self.hold("an icon", at, ink, ground(&fills, at, canvas, BUTTON), 3.0);
                self.icons.push(at);
            }
        }
    }
}

impl H {
    /// Looks at the bars, the style panel, the shape panel and, when it is open, the picker.
    fn read(&mut self) -> Read {
        self.settle();
        let editor = &self.d.ed.ui_rects;
        let mut bars: Vec<Rect> = editor.iter().filter(|(k, _)| k.starts_with("bar:")).map(|r| r.1).chain(self.d.ed.props_rect).chain(self.find("panel")).collect();
        if let Some(field) = self.find("picker-search") {
            bars.push(self.panel.ui_rects.iter().filter(|(k, _)| k.starts_with("picker-hit:")).fold(field, |all, r| all.union(r.1)));
        }
        let buttons: Vec<Rect> = editor.iter().filter(|(k, _)| k.starts_with("tool:") || k == "lock" || k == "shapes").map(|r| r.1).collect();
        let mut read = Read::default();
        read.of(&self.shapes, crate::diagram_canvas::canvas_background(self.dark), &bars, &buttons);
        read
    }
}

// spec: DRAW-052
#[test]
fn draw_052_the_bars_read_in_every_theme_over_a_dark_and_over_a_light_canvas() {
    let themes = crate::themes::Themes::load(None).list;
    assert!(themes.iter().any(|t| t.palette.dark) && themes.iter().any(|t| !t.palette.dark), "a dark and a light theme");
    let mut bad = vec![];
    // what is painted on the canvas itself follows the canvas
    for dark in [true, false] {
        assert!(crate::themes::contrast(crate::diagram_canvas::canvas_ink(dark), crate::diagram_canvas::canvas_background(dark)) >= 4.5);
    }
    for theme in &themes {
        for dark in [true, false] {
            crate::theme::set_palette(theme.palette);
            let mut h = H::unfolded();
            crate::theme::apply_palette(&h.ctx, &theme.palette);
            h.dark = dark;
            h.settle();
            // a chosen device brings up the style panel, with chosen and other choices; nothing was undone, so Redo is off
            h.click(&format!("shape:{DECODER}"));
            // a favourite; then the state of the panel cannot be written any more, and the panel says so
            h.click(&format!("star:{ENCODER}"));
            std::fs::remove_file(&h.state).expect("the state was written");
            std::fs::create_dir(&h.state).expect("a folder in the way");
            h.click(&format!("star:{PLATE}"));
            let read = h.read();
            assert!(read.said.iter().any(|t| t == "★"), "the star of a favourite was looked at");
            assert!(read.said.iter().any(|t| t.contains("not kept")), "the message of the library was looked at: {:?}", read.said);
            let redo = h.d.ed.ui_rects.iter().rev().find(|(k, _)| k == "redo").expect("redo").1;
            assert!(read.texts.iter().any(|(at, off)| *off && redo.contains(*at)), "the button that is off was looked at");
            assert!(h.d.ed.props_rect.is_some_and(|p| read.texts.iter().filter(|(at, _)| p.contains(*at)).count() > 5), "the style panel was looked at");
            assert!(read.icons.len() > crate::draw_editor::Tool::ALL.len(), "the icons were looked at");
            let mut all = read.bad;
            // the picker, with a text in its field
            h.key(Key::Escape, Modifiers::NONE);
            h.frame(vec![Event::PointerMoved(h.d.ed.canvas.center())]);
            h.key(Key::I, Modifiers::NONE);
            h.frame(vec![Event::Text("decoder".into())]);
            let read = h.read();
            let field = h.rect("picker-search");
            assert!(read.texts.iter().any(|(at, off)| !*off && field.contains(*at)), "the text field was looked at");
            all.extend(read.bad);
            bad.extend(all.into_iter().map(|f| format!("{}, {} canvas: {f}", theme.name, if dark { "dark" } else { "light" })));
        }
    }
    crate::theme::set_palette(crate::theme::Palette::shale());
    assert!(bad.is_empty(), "{} are too faint:\n{}", bad.len(), bad.join("\n"));
}

/// The makers the labels of the saved file keep, one for each device: the name and the address.
fn saved_makers(d: &DrawingDoc) -> Vec<(Option<String>, Option<String>)> {
    let again = DrawingDoc::new(PathBuf::from("a.excalidraw"), &d.file_text().unwrap());
    let mut kept: Vec<_> = crate::drawing::board::maker_marks(&again.scene).into_iter().map(|m| (m.maker, m.url)).collect();
    kept.sort();
    kept
}

// spec: SHAPE-111
#[test]
fn shape_111_placing_writes_the_maker_of_the_library_and_copies_keep_it() {
    let mut h = H::unfolded();
    h.click(&format!("shape:{ENCODER}"));
    let nobody = (Some(String::new()), None);
    assert_eq!(saved_makers(&h.d), std::slice::from_ref(&nobody), "a library without a maker is kept as naming nobody");
    h.catalogue.sets[0].maker = "Acme".into();
    h.catalogue.sets[0].maker_url = Some("https://acme.example".into());
    h.revision += 1;
    h.settle();
    h.click(&format!("shape:{DECODER}"));
    let acme = (Some("Acme".to_string()), Some("https://acme.example".to_string()));
    assert_eq!(saved_makers(&h.d), [nobody.clone(), acme.clone()]);
    h.d.ed.selection = h.d.scene.live().map(|e| e.id.clone()).collect();
    crate::draw_editor::Document::duplicate_selection(&mut h.d);
    assert_eq!(saved_makers(&h.d), [nobody.clone(), nobody.clone(), acme.clone(), acme.clone()], "duplicated");
    h.d.ed.selection = h.d.scene.live().map(|e| e.id.clone()).collect();
    let copied = Document::copy(&h.d, &h.vault).unwrap();
    let mut other = DrawingDoc::new(PathBuf::from("b.excalidraw"), "");
    Document::paste(&mut other, &copied.text, &copied.kept, Pos2::ZERO).unwrap();
    assert_eq!(saved_makers(&other), saved_makers(&h.d), "pasted");
}

// spec: SHAPE-111
#[test]
fn shape_111_a_drawing_of_general_shapes_names_nobody_without_any_library() {
    let mut h = H::unfolded();
    h.click(&format!("shape:{ENCODER}"));
    let mut again = DrawingDoc::new(PathBuf::from("a.excalidraw"), &h.d.file_text().unwrap());
    let marks = crate::drawing::board::maker_marks(&again.scene);
    assert_eq!(marks.len(), 1);
    assert!(crate::shapes::makers::list(&marks, &Default::default()).is_empty());
    let mut ui = crate::drawing::ui_tests::H::new();
    ui.settle(&mut again);
    assert!(!again.ed.ui_rects.iter().any(|(k, _)| k == "makers"), "no line");
}

/// Two cables of two kinds and the legend of their hues, in a window of `screen`.
fn with_legend(screen: Vec2, dark: bool) -> (H, String) {
    let mut h = H::new("a.excalidraw", "");
    let (d, hdmi, _) = super::cable_colours::hues_tests::two_kinds();
    h.d = d;
    (h.screen, h.dark) = (screen, dark);
    h.settle();
    (h, hdmi)
}

// spec: DRAW-056
#[test]
fn draw_056_the_legend_and_the_style_panel_scroll_each_for_itself() {
    let (mut h, hdmi) = with_legend(Vec2::new(1400.0, 900.0), true);
    h.ctx.options_mut(|o| o.warn_on_id_clash = true);
    h.d.ed.selection = vec![hdmi];
    h.settle();
    assert!(h.d.ed.props_rect.is_some() && !h.control("legend").is_negative());
    assert!(!h.painted("use of"), "{:?}", h.texts.iter().filter(|t| t.contains("use of")).collect::<Vec<_>>());
}

// spec: DRAW-056
#[test]
fn draw_056_the_lines_of_the_legend_lie_on_the_ground_of_the_canvas() {
    for dark in [false, true] {
        let (h, _) = with_legend(Vec2::new(1400.0, 900.0), dark);
        let legend = h.control("legend");
        let ground = crate::diagram_canvas::canvas_background(dark);
        let grounds: Vec<Rect> = h
            .shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::Rect(r) if r.fill == ground && legend.contains_rect(r.rect) => Some(r.rect),
                _ => None,
            })
            .collect();
        let lines = h.d.line_legend(dark);
        assert_eq!((lines.len(), grounds.len()), (2, 2), "dark {dark}");
        for (colour, words) in lines {
            assert!(crate::themes::contrast(colour, ground) >= 3.0, "{words}, dark {dark}");
        }
    }
}

// spec: DRAW-056
#[test]
fn draw_056_fit_leaves_the_room_of_the_legend_free() {
    let (mut h, _) = with_legend(Vec2::new(900.0, 900.0), true);
    let under = |h: &H| {
        let (legend, view) = (h.control("legend"), h.d.ed.camera.view(h.d.ed.canvas));
        h.d.scene.live().map(Element::bounds).filter(|b| view.to_screen(b.max).x > legend.min.x).count()
    };
    assert_eq!(under(&h), 0, "as opened");
    h.press("fit");
    assert_eq!(under(&h), 0, "after Fit");
}

// spec: DRAW-069
#[test]
fn draw_069_typing_in_the_shape_search_leaves_the_ring() {
    let mut h = H::open();
    let mut e = h.d.new_element("rectangle", Pos2::ZERO);
    e.width = 100.0;
    e.height = 60.0;
    h.d.scene.elements.push(e);
    h.d.changed();
    h.settle();
    let canvas = h.d.ed.ui_rects.iter().rev().find(|r| r.0 == "canvas").expect("canvas").1;
    h.click_at(canvas.center() + Vec2::new(0.0, 200.0));
    h.key(Key::ArrowRight, Modifiers::NONE);
    assert!(h.d.ed.ring.ringed().is_some());
    h.click("search");
    let searches = h.d.ed.ring.searches;
    for key in [Key::ArrowLeft, Key::Space, Key::Tab] {
        h.key(key, Modifiers::NONE);
    }
    assert_eq!(h.d.ed.ring.searches, searches);
    assert!(h.d.ed.selection.is_empty());
}
