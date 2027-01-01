//! UI tests for every button and control of the drawing editor: each test renders the real
//! editor with egui, moves the pointer onto a control, presses and releases the mouse button,
//! and checks that the drawing changed. (A child module of `drawing`.)

use super::*;
use eframe::egui::{Event, Key, Modifiers, PointerButton, RawInput};

pub(super) struct H {
    ctx: egui::Context,
    t: f64,
    /// the vault the drawing lives in (for links and the `[[` / `[!` helpers)
    vault: crate::vault::Vault,
    /// what the drawing view asked the app to do
    actions: Vec<DrawingAction>,
    /// modifier keys held down
    mods: Modifiers,
    /// the texts painted in the last frame (tooltips included)
    texts: Vec<String>,
    /// the size of the window
    size: Vec2,
}

impl H {
    pub(super) fn new() -> Self {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        H { ctx, t: 0.0, vault: crate::vault::Vault::default(), actions: vec![], mods: Modifiers::NONE, texts: vec![], size: Vec2::new(1400.0, 1300.0) }
    }

    pub(super) fn frame(&mut self, d: &mut DrawingDoc, mut events: Vec<Event>) {
        self.t += 0.05;
        events.insert(0, Event::ModifiersChanged(self.mods));
        let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)), time: Some(self.t), events, ..Default::default() };
        let vault = &self.vault;
        let mut asked = None;
        let mut out = self.ctx.run_ui(raw, |ui| {
            // as the window does at the start of a frame (DRAW-074)
            crate::typed_ahead::bring_back(ui.ctx());
            crate::overlay::begin_frame(ui.ctx());
            egui::CentralPanel::default().show(ui, |ui| {
                asked = d.ui(ui, true, vault);
            });
        });
        self.actions.extend(asked);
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
    }

    pub(super) fn settle(&mut self, d: &mut DrawingDoc) {
        for _ in 0..3 {
            self.frame(d, vec![]);
        }
    }

    fn rect(d: &DrawingDoc, key: &str) -> Rect {
        d.ed.ui_rects.iter().rev().find(|(k, _)| k == key).map(|r| r.1).unwrap_or_else(|| {
            let have: Vec<&String> = d.ed.ui_rects.iter().map(|r| &r.0).collect();
            panic!("no control called {key:?} on screen; controls: {have:?}")
        })
    }

    pub(super) fn click_at(&mut self, d: &mut DrawingDoc, p: Pos2) {
        let m = self.mods;
        let btn = |pressed| Event::PointerButton { pos: p, button: PointerButton::Primary, pressed, modifiers: m };
        self.frame(d, vec![Event::PointerMoved(p)]);
        self.frame(d, vec![btn(true)]);
        self.frame(d, vec![btn(false)]);
        self.frame(d, vec![]);
    }

    /// Press a key (with modifiers) for one frame.
    pub(super) fn key(&mut self, d: &mut DrawingDoc, key: egui::Key, modifiers: Modifiers) {
        self.frame(d, vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }]);
        self.frame(d, vec![Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers }]);
    }

    fn type_text(&mut self, d: &mut DrawingDoc, text: &str) {
        self.frame(d, vec![Event::Text(text.into())]);
        self.frame(d, vec![]);
    }

    /// Where the world point `p` is on screen right now.
    pub(super) fn screen(d: &DrawingDoc, p: Pos2) -> Pos2 {
        View { origin: Self::rect(d, "canvas").min, offset: d.ed.camera.offset, zoom: d.ed.camera.zoom }.to_screen(p)
    }

    /// Click the control named `key` (as recorded in `ui_rects`).
    pub(super) fn click(&mut self, d: &mut DrawingDoc, key: &str) {
        let r = Self::rect(d, key);
        self.click_at(d, r.center());
    }
}

/// The sample drawing with the rectangle "Idea" (s1, label s2) selected.
fn setup() -> (H, DrawingDoc) {
    let mut h = H::new();
    let mut d = DrawingDoc::new(PathBuf::from("ui.excalidraw"), SAMPLE_SCENE);
    h.settle(&mut d);
    d.ed.selection = vec!["s1".into()];
    h.settle(&mut d);
    (h, d)
}

fn el<'a>(d: &'a DrawingDoc, id: &str) -> &'a Element {
    d.scene.elements.iter().find(|e| e.id == id).unwrap()
}

// spec: DRAW-005
#[test]
fn stroke_color_buttons() {
    let (mut h, mut d) = setup();
    for c in STROKE_COLORS.iter().rev() {
        h.click(&mut d, &format!("stroke:{c}"));
        assert_eq!(el(&d, "s1").stroke_color, *c, "stroke color button {c}");
    }
}

// spec: DRAW-005
#[test]
fn shape_background_buttons() {
    let (mut h, mut d) = setup();
    for c in BG_COLORS.iter().rev() {
        h.click(&mut d, &format!("bg:{c}"));
        assert_eq!(el(&d, "s1").background_color, *c, "background button {c}");
    }
}

// spec: DRAW-005
#[test]
fn fill_buttons() {
    let (mut h, mut d) = setup();
    for (label, value) in [("Solid", "solid"), ("Cross", "cross-hatch"), ("Hatch", "hachure")] {
        h.click(&mut d, &format!("fill:{label}"));
        assert_eq!(el(&d, "s1").fill_style, value, "fill button {label}");
    }
}

// spec: DRAW-005
#[test]
fn stroke_width_buttons_and_slider() {
    let (mut h, mut d) = setup();
    for (label, value) in [("Thin", 1.0), ("Extra", 4.0), ("Bold", 2.0)] {
        h.click(&mut d, &format!("width:{label}"));
        assert_eq!(el(&d, "s1").stroke_width, value, "width button {label}");
    }
    let r = H::rect(&d, "width-slider");
    h.click_at(&mut d, Pos2::new(r.min.x + 4.0, r.center().y));
    assert!(el(&d, "s1").stroke_width < 1.0, "slider at the left end sets a thin line, got {}", el(&d, "s1").stroke_width);
}

// spec: DRAW-005
#[test]
fn outline_pattern_dropdown() {
    let (mut h, mut d) = setup();
    for (value, label) in STROKE_STYLES.iter().rev() {
        h.click(&mut d, "pattern");
        h.click(&mut d, &format!("pattern:{label}"));
        assert_eq!(el(&d, "s1").stroke_style, *value, "pattern {label}");
    }
}

// spec: DRAW-005
#[test]
fn sloppiness_buttons() {
    let (mut h, mut d) = setup();
    for (label, value) in [("Neat", 0.0), ("Wobbly", 2.0), ("Sketchy", 1.0)] {
        h.click(&mut d, &format!("rough:{label}"));
        assert_eq!(el(&d, "s1").roughness, value, "sloppiness {label}");
    }
}

// spec: DRAW-005
#[test]
fn corner_buttons() {
    let (mut h, mut d) = setup();
    h.click(&mut d, "corners:Sharp");
    assert!(el(&d, "s1").extra["roundness"].is_null());
    h.click(&mut d, "corners:Round");
    assert_eq!(el(&d, "s1").extra["roundness"]["type"], 3);
}

// spec: DRAW-005
#[test]
fn label_font_buttons() {
    let (mut h, mut d) = setup();
    for (label, value) in [("Normal", 2), ("Code", 3), ("Hand-drawn", 1)] {
        h.click(&mut d, &format!("font:{label}"));
        assert_eq!(el(&d, "s2").extra["fontFamily"], value, "font {label}");
    }
}

// spec: DRAW-005
#[test]
fn label_size_buttons() {
    let (mut h, mut d) = setup();
    for (label, value) in [("S", 16.0), ("L", 28.0), ("XL", 36.0), ("M", 20.0)] {
        h.click(&mut d, &format!("size:{label}"));
        assert_eq!(el(&d, "s2").font_size, Some(value), "size {label}");
    }
}

// spec: DRAW-005
#[test]
fn label_text_color_buttons() {
    let (mut h, mut d) = setup();
    for c in STROKE_COLORS.iter().rev() {
        h.click(&mut d, &format!("textcolor:{c}"));
        assert_eq!(el(&d, "s2").stroke_color, *c, "text color {c}");
    }
}

// spec: DRAW-005
#[test]
fn label_background_buttons() {
    let (mut h, mut d) = setup();
    for c in BG_COLORS.iter().rev() {
        h.click(&mut d, &format!("labelbg:{c}"));
        assert_eq!(el(&d, "s2").background_color, *c, "label background {c}");
    }
}

// spec: DRAW-005
#[test]
fn label_align_buttons() {
    let (mut h, mut d) = setup();
    for (label, value) in [("Left", "left"), ("Right", "right"), ("Center", "center")] {
        h.click(&mut d, &format!("align:{label}"));
        assert_eq!(el(&d, "s2").extra["textAlign"], value, "align {label}");
    }
}

// spec: DRAW-005
#[test]
fn opacity_slider() {
    let (mut h, mut d) = setup();
    let r = H::rect(&d, "opacity-slider");
    h.click_at(&mut d, Pos2::new(r.min.x + 4.0, r.center().y));
    assert!(el(&d, "s1").opacity < 50.0, "opacity slider moved to the left end, got {}", el(&d, "s1").opacity);
}

// spec: DRAW-005
#[test]
fn action_to_front_and_to_back() {
    let (mut h, mut d) = setup();
    let pos = |d: &DrawingDoc, id: &str| d.scene.elements.iter().position(|e| e.id == id).unwrap();
    h.click(&mut d, "action:To front");
    assert!(pos(&d, "s1") > pos(&d, "s4"), "rectangle in front of the ellipse");
    assert!(pos(&d, "s2") > pos(&d, "s1"), "label stays on top of its shape");
    h.click(&mut d, "action:To back");
    assert_eq!(pos(&d, "s1"), 0, "rectangle at the back");
}

// spec: DRAW-005
#[test]
fn action_duplicate() {
    let (mut h, mut d) = setup();
    let before = d.scene.live().count();
    h.click(&mut d, "action:Duplicate");
    assert_eq!(d.scene.live().count(), before + 2, "shape and its label are copied");
    assert_ne!(d.ed.selection, vec!["s1".to_string()], "the copy is selected");
}

// spec: DRAW-005
#[test]
fn action_remove() {
    let (mut h, mut d) = setup();
    h.click(&mut d, "action:Remove");
    assert!(el(&d, "s1").is_deleted);
    assert!(el(&d, "s2").is_deleted, "its label goes too");
}

// spec: DRAW-005
#[test]
fn action_edit_label() {
    let (mut h, mut d) = setup();
    h.click(&mut d, "action:Edit label");
    assert_eq!(d.ed.editing_text.as_deref(), Some("s2"));
}

// spec: DRAW-005
#[test]
fn line_end_dropdowns() {
    let (mut h, mut d) = setup();
    d.ed.selection = vec!["s3".into()];
    h.settle(&mut d);
    for (value, label) in HEADS {
        h.click(&mut d, "start-head");
        h.click(&mut d, &format!("start-head:{label}"));
        assert_eq!(el(&d, "s3").arrowhead("startArrowhead").as_deref(), value, "line start {label}");
        h.click(&mut d, "end-head");
        h.click(&mut d, &format!("end-head:{label}"));
        assert_eq!(el(&d, "s3").arrowhead("endArrowhead").as_deref(), value, "line end {label}");
    }
}

// spec: DRAW-005
#[test]
fn clicking_the_panel_background_keeps_the_selection() {
    let (mut h, mut d) = setup();
    let panel = d.ed.props_rect.expect("panel on screen");
    h.click_at(&mut d, Pos2::new(panel.max.x - 6.0, panel.min.y + 6.0));
    assert_eq!(d.ed.selection, vec!["s1".to_string()], "a click on the panel must not reach the canvas");
}

// spec: DRAW-005
#[test]
fn toolbar_buttons() {
    let (mut h, mut d) = setup();
    for t in Tool::ALL.iter().rev() {
        h.click(&mut d, &format!("tool:{t:?}"));
        assert_eq!(d.ed.tool, *t, "toolbar button {t:?}");
    }
    assert!(!d.ed.tool_locked);
    h.click(&mut d, "lock");
    assert!(d.ed.tool_locked, "lock button");
    h.click(&mut d, "lock");
    assert!(!d.ed.tool_locked);
}

// spec: DRAW-005
#[test]
fn zoom_buttons() {
    let (mut h, mut d) = setup();
    h.click(&mut d, "zoom-reset");
    assert!((d.ed.camera.zoom - 1.0).abs() < 1e-3, "reset to 100%");
    h.click(&mut d, "zoom-in");
    assert!(d.ed.camera.zoom > 1.1, "zoom in");
    h.click(&mut d, "zoom-out");
    h.click(&mut d, "zoom-out");
    assert!(d.ed.camera.zoom < 1.0, "zoom out");
    d.ed.camera.offset += Vec2::new(5000.0, 0.0);
    h.click(&mut d, "fit");
    let b = d.scene.bounds().unwrap();
    let view = View { origin: Pos2::ZERO, offset: d.ed.camera.offset, zoom: d.ed.camera.zoom };
    assert!(view.to_screen(b.center()).x < 1400.0, "fit brings the drawing back into view");
}

// spec: DRAW-005
#[test]
fn undo_and_redo_buttons() {
    let (mut h, mut d) = setup();
    h.click(&mut d, "stroke:#e03131");
    assert_eq!(el(&d, "s1").stroke_color, "#e03131");
    h.click(&mut d, "undo");
    assert_ne!(el(&d, "s1").stroke_color, "#e03131", "undo button");
    h.click(&mut d, "redo");
    assert_eq!(el(&d, "s1").stroke_color, "#e03131", "redo button");
}

// spec: DRAW-005
#[test]
fn arrange_buttons() {
    let (mut h, mut d) = setup();
    d.ed.selection.clear();
    h.settle(&mut d);
    let centre_gap = |d: &DrawingDoc| el(d, "s4").bounds().center().x - el(d, "s1").bounds().center().x;
    let before = centre_gap(&d);
    h.click(&mut d, "spread");
    assert!(centre_gap(&d) > before + 10.0, "spread out");
    let spread = centre_gap(&d);
    h.click(&mut d, "pull");
    assert!(centre_gap(&d) < spread - 10.0, "pull together");
    h.click(&mut d, "arrange");
    assert!(d.ed.layout_msg.as_deref().unwrap_or("").starts_with("Arranged"), "auto arrange: {:?}", d.ed.layout_msg);
}

// spec: DRAW-008, DRAW-009
#[test]
fn opening_a_drawing_changes_nothing_until_it_is_edited() {
    let mut h = H::new();
    // Shale's own format and an Obsidian plugin drawing (with an arrow bound to two shapes)
    for (name, text) in [("ui.excalidraw", SAMPLE_SCENE), ("Plan.excalidraw.md", include_str!("../testdata/plugin-drawing.excalidraw.md"))] {
        let mut d = DrawingDoc::new(PathBuf::from(name), text);
        assert!(d.error.is_none(), "{name}: {:?}", d.error);
        h.settle(&mut d);
        assert!(!d.dirty, "{name}: just looking at it must not count as a change");
        // a real edit does, and the plugin drawing is saved in the plugin's layout
        let shape = d.scene.live().find(|e| e.kind == "rectangle").unwrap().id.clone();
        d.ed.selection = vec![shape.clone()];
        h.settle(&mut d);
        h.click(&mut d, "stroke:#e03131");
        assert!(d.dirty, "{name}: an edit is a change");
        let saved = d.file_text().unwrap();
        let back = Scene::from_file_text(Path::new(name), &saved).unwrap();
        assert_eq!(back.live().find(|e| e.id == shape).unwrap().stroke_color, "#e03131");
        if name.ends_with(".md") {
            assert!(saved.starts_with("---\n\nexcalidraw-plugin: parsed") && saved.contains("## Text Elements\nrectangle ^"));
        }
    }
}

const CANVAS: &str = r#"{
  "nodes":[
    {"id":"a","type":"text","text":"devices","x":0,"y":0,"width":250,"height":60},
    {"id":"b","type":"file","file":"Notes and links.md","x":0,"y":200,"width":250,"height":60},
    {"id":"c","type":"text","text":"camera","x":400,"y":200,"width":250,"height":60}
  ],
  "edges":[{"id":"e","fromNode":"a","fromSide":"bottom","toNode":"b","toSide":"top"}]
}"#;

// spec: DRAW-011, DRAW-012, DRAW-015, EDIT-184
#[test]
fn a_canvas_is_shown_read_only() {
    let mut h = H::new();
    let mut d = DrawingDoc::new(PathBuf::from("Map.canvas"), CANVAS);
    assert!(d.error.is_none() && d.read_only.is_some());
    h.settle(&mut d);
    let before = d.scene.elements.clone();
    // no tools, styles or undo: only zoom and the way to an editable copy
    let names: Vec<&str> = d.ed.ui_rects.iter().map(|r| r.0.as_str()).collect();
    assert!(names.contains(&"convert") && names.contains(&"zoom-in"), "{names:?}");
    assert!(!names.iter().any(|n| n.starts_with("tool") || n.starts_with("stroke:") || *n == "undo"), "{names:?}");
    // clicking, double-clicking and keys change nothing
    let card = H::screen(&d, Pos2::new(525.0, 230.0));
    h.click_at(&mut d, card);
    h.click_at(&mut d, card);
    for k in [egui::Key::R, egui::Key::Delete, egui::Key::Enter] {
        h.key(&mut d, k, Modifiers::NONE);
    }
    h.key(&mut d, egui::Key::A, Modifiers::COMMAND);
    h.key(&mut d, egui::Key::Delete, Modifiers::NONE);
    assert!(d.ed.selection.is_empty() && d.ed.editing_text.is_none());
    assert!(h.actions.is_empty(), "a card without a link does nothing");
    // dragging pans the view
    let offset = d.ed.camera.offset;
    let from = H::screen(&d, Pos2::new(300.0, 120.0));
    let btn = |p, pressed| Event::PointerButton { pos: p, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    h.frame(&mut d, vec![Event::PointerMoved(from), btn(from, true)]);
    for i in 1..6 {
        h.frame(&mut d, vec![Event::PointerMoved(from + Vec2::new(20.0 * i as f32, 0.0))]);
    }
    h.frame(&mut d, vec![btn(from + Vec2::new(100.0, 0.0), false)]);
    assert!(d.ed.camera.offset.x > offset.x + 20.0, "dragging pans: {:?} -> {:?}", offset, d.ed.camera.offset);
    // nothing changed, nothing is written
    assert_eq!(d.scene.elements.iter().map(|e| (&e.id, e.x, e.y, &e.text)).collect::<Vec<_>>(), before.iter().map(|e| (&e.id, e.x, e.y, &e.text)).collect::<Vec<_>>());
    assert!(!d.dirty && d.file_text().is_err());
    // the file card is a link: a plain click follows it here
    let file_card = H::screen(&d, Pos2::new(125.0, 230.0));
    h.click_at(&mut d, file_card);
    assert!(matches!(h.actions.as_slice(), [DrawingAction::Editor(crate::editor::EditorAction::OpenLink { target, new_tab: false, .. })] if target == "Notes and links"), "file card follows its link");
    h.actions.clear();
    h.click(&mut d, "convert");
    assert!(matches!(h.actions.as_slice(), [DrawingAction::ConvertCanvas]));
}

/// A vault on disk (the user guide) for the `[[` helpers, and the sample drawing in edit mode
/// on the label of the rectangle "Idea", with the cursor at the end.
fn editing_label(tag: &str) -> (H, DrawingDoc, test_dir::TestDir) {
    let dir = test_dir::TestDir::new(&format!("draw-links-{tag}"));
    crate::userguide::write_demo_vault(&dir).unwrap();
    let (mut h, mut d) = setup();
    h.vault = crate::vault::Vault::open(&dir).unwrap();
    // keys reach the drawing while the pointer is over it
    let over = H::rect(&d, "canvas").center();
    h.frame(&mut d, vec![Event::PointerMoved(over)]);
    h.key(&mut d, egui::Key::Enter, Modifiers::NONE);
    assert_eq!(d.ed.editing_text.as_deref(), Some("s2"), "Enter edits the label");
    h.key(&mut d, egui::Key::End, Modifiers::COMMAND);
    (h, d, dir)
}

// spec: DRAW-014, DRAW-015
#[test]
fn double_brackets_in_a_drawing_suggest_notes_and_the_link_can_be_followed() {
    let (mut h, mut d, _dir) = editing_label("notes");
    h.type_text(&mut d, " [[Notes and l");
    assert!(d.ed.assist.ac_active, "typing [[ in a label opens the suggestions");
    h.key(&mut d, egui::Key::Enter, Modifiers::NONE);
    assert_eq!(d.ed.text_buf, "Idea [[Notes and links]]", "Enter picks the note and closes the link");
    assert!(d.ed.editing_text.is_some(), "picking does not end the editing");
    h.key(&mut d, egui::Key::Escape, Modifiers::NONE);
    assert!(d.ed.editing_text.is_none());
    assert_eq!(el(&d, "s2").text.as_deref(), Some("Idea [[Notes and links]]"));
    h.settle(&mut d);
    // the rectangle now carries a link mark; clicking it follows the link (Shift: new tab)
    let mark = d.links_on_screen(&View { origin: H::rect(&d, "canvas").min, offset: d.ed.camera.offset, zoom: d.ed.camera.zoom }).into_iter().find(|l| l.0 == "s1").expect("a link mark on the shape").2;
    h.mods = Modifiers::SHIFT;
    h.click_at(&mut d, mark.center());
    h.mods = Modifiers::NONE;
    assert!(matches!(h.actions.as_slice(), [DrawingAction::Editor(crate::editor::EditorAction::OpenLink { target, new_tab: true, .. })] if target == "Notes and links"), "the mark follows the link");
    // a plain click and a Ctrl+click on the shape only select; the mark is the way (DRAW-015, DRAW-058)
    h.actions.clear();
    let centre = H::screen(&d, el(&d, "s1").bounds().center());
    h.click_at(&mut d, centre);
    assert!(h.actions.is_empty() && d.ed.selection == vec!["s1".to_string()]);
    d.ed.selection.clear();
    h.mods = Modifiers::COMMAND;
    for _ in 0..8 {
        h.frame(&mut d, vec![]);
    }
    h.click_at(&mut d, centre);
    h.mods = Modifiers::NONE;
    assert!(h.actions.is_empty() && d.ed.selection == vec!["s1".to_string()]);
}

// spec: DRAW-015
#[test]
fn draw_015_hovering_a_link_mark_shows_where_it_goes() {
    let (mut h, mut d, _dir) = editing_label("hover");
    h.type_text(&mut d, " [[Notes and l");
    h.key(&mut d, egui::Key::Enter, Modifiers::NONE);
    h.key(&mut d, egui::Key::Escape, Modifiers::NONE);
    h.settle(&mut d);
    let view = View { origin: H::rect(&d, "canvas").min, offset: d.ed.camera.offset, zoom: d.ed.camera.zoom };
    let mark = d.links_on_screen(&view).into_iter().find(|l| l.0 == "s1").expect("a link mark on the shape").2;
    // away from the mark: no tooltip
    let corner = H::rect(&d, "canvas").min + Vec2::new(2.0, 2.0);
    h.frame(&mut d, vec![Event::PointerMoved(corner)]);
    h.settle(&mut d);
    assert!(!h.texts.iter().any(|t| t.contains("Open")), "{:?}", h.texts);
    // on the mark, and still: the tooltip names the target and says how to follow it
    h.frame(&mut d, vec![Event::PointerMoved(mark.center())]);
    for _ in 0..30 {
        h.frame(&mut d, vec![]);
    }
    assert!(h.texts.iter().any(|t| t == "Open “Notes and links”"), "{:?}", h.texts);
    assert!(h.texts.iter().any(|t| t.starts_with("Click to follow")), "{:?}", h.texts);
}

// spec: EDIT-168
#[test]
fn edit_168_the_pointer_on_the_mark_of_a_link_to_a_note_reports_the_hover_and_off_the_mark_it_does_not() {
    let (mut h, mut d, _dir) = editing_label("hover-peek");
    h.type_text(&mut d, " [[Notes and l");
    h.key(&mut d, egui::Key::Enter, Modifiers::NONE);
    h.key(&mut d, egui::Key::Escape, Modifiers::NONE);
    h.settle(&mut d);
    let view = View { origin: H::rect(&d, "canvas").min, offset: d.ed.camera.offset, zoom: d.ed.camera.zoom };
    let mark = d.links_on_screen(&view).into_iter().find(|l| l.0 == "s1").expect("a link mark on the shape").2;
    let corner = H::rect(&d, "canvas").min + Vec2::new(2.0, 2.0);
    h.frame(&mut d, vec![Event::PointerMoved(corner)]);
    h.settle(&mut d);
    assert!(crate::link_preview::take_hover(&h.ctx).is_none(), "off the mark nothing is reported");
    h.frame(&mut d, vec![Event::PointerMoved(mark.center())]);
    h.frame(&mut d, vec![]);
    let hover = crate::link_preview::take_hover(&h.ctx).expect("on the mark the link is reported");
    assert!(matches!(&hover.target, crate::link_preview::Target::Link { target, .. } if target == "Notes and links"), "{hover:?}");
    assert!(hover.anchor.contains(mark.center()), "the preview hangs at the mark");
}

// spec: DRAW-014, EDIT-001, LINK-005
#[test]
fn draw_014_the_create_entry_of_the_list_asks_for_the_note_and_the_link_is_rewritten_to_its_name_in_one_undo_step() {
    let (mut h, mut d, _dir) = editing_label("create-link");
    h.type_text(&mut d, " [[Brand new idea");
    assert!(d.ed.assist.ac_labels.iter().any(|l| l.contains("Create “Brand new idea”")), "{:?}", d.ed.assist.ac_labels);
    h.key(&mut d, egui::Key::Enter, Modifiers::NONE);
    assert_eq!(d.ed.text_buf, "Idea [[Brand new idea]]");
    let cursor = "Idea [[Brand new idea]]".chars().count();
    assert!(matches!(h.actions.as_slice(), [DrawingAction::Editor(crate::editor::EditorAction::CreateLinkedNote { name, cursor: c })] if name == "Brand new idea" && *c == cursor), "{:?}", h.actions.len());
    let steps = d.history.undo_len();
    // the window made the note under another name (the date prefix): the link in the box follows it
    assert!(d.relink_text("Brand new idea", "240101_Brand new idea"));
    assert_eq!(d.ed.text_buf, "Idea [[240101_Brand new idea|Brand new idea]]");
    assert_eq!(d.history.undo_len(), steps, "the edit's own undo step covers it");
    assert!(!d.relink_text("Unknown", "x"), "no link to the name, nothing changes");
    h.key(&mut d, egui::Key::Escape, Modifiers::NONE);
    h.key(&mut d, egui::Key::Escape, Modifiers::NONE);
    assert!(d.ed.editing_text.is_none());
    assert_eq!(el(&d, "s2").text.as_deref(), Some("Idea [[240101_Brand new idea|Brand new idea]]"));
    d.undo();
    assert_eq!(el(&d, "s2").text.as_deref(), Some("Idea"), "one Ctrl+Z takes the whole edit back");
}

// spec: DRAW-014, EDIT-001
#[test]
fn draw_014_a_link_in_a_text_that_is_not_edited_is_rewritten_as_one_undo_step() {
    let (_h, mut d) = setup();
    d.scene.elements.iter_mut().find(|e| e.id == "s5").unwrap().text = Some("see [[Plan]]".into());
    assert!(d.relink_text("Plan", "240101_Plan"));
    assert_eq!(el(&d, "s5").text.as_deref(), Some("see [[240101_Plan|Plan]]"));
    assert!(d.dirty);
    d.undo();
    assert_eq!(el(&d, "s5").text.as_deref(), Some("see [[Plan]]"));
}

// spec: DRAW-014
#[test]
fn people_and_the_file_picker_in_a_drawing() {
    let (mut h, mut d, _dir) = editing_label("people");
    h.type_text(&mut d, " [[p Anna");
    assert!(d.ed.assist.ac_labels.iter().any(|l| l.contains("New contact “Anna”")), "{:?}", d.ed.assist.ac_labels);
    h.key(&mut d, egui::Key::Enter, Modifiers::NONE);
    assert_eq!(d.ed.text_buf, "Idea [[Anna]]");
    assert!(matches!(h.actions.as_slice(), [DrawingAction::Editor(crate::editor::EditorAction::CreatePerson(n))] if n == "Anna"));
    // `[!` opens the file picker; Esc closes it and keeps editing
    h.type_text(&mut d, " [!");
    assert!(d.ed.assist.picker_visible(), "[! opens the file picker");
    h.key(&mut d, egui::Key::Escape, Modifiers::NONE);
    assert!(!d.ed.assist.picker_visible());
    assert!(d.ed.editing_text.is_some(), "the first Esc only closes the picker");
}

// spec: DRAW-014
#[test]
fn the_list_has_drawings_too_the_first_esc_closes_it_and_the_next_ends_editing_and_double_bracket_bang_opens_the_picker() {
    let (mut h, mut d, _dir) = editing_label("esc");
    h.type_text(&mut d, " [[How notes c");
    assert!(d.ed.assist.ac_active && d.ed.assist.ac_labels.iter().any(|l| l.contains("How notes connect")), "a drawing is listed: {:?}", d.ed.assist.ac_labels);
    h.key(&mut d, egui::Key::Escape, Modifiers::NONE);
    assert!(!d.ed.assist.ac_active, "the first Esc closes the list");
    assert!(d.ed.editing_text.is_some(), "and keeps editing");
    h.key(&mut d, egui::Key::Escape, Modifiers::NONE);
    assert!(d.ed.editing_text.is_none(), "the next one ends editing");
    // [[! is the file picker as well
    let (mut h, mut d, _dir) = editing_label("bang");
    h.type_text(&mut d, " [[!");
    assert!(d.ed.assist.picker_visible(), "[[! opens the file picker");
}

#[path = "add_tests.rs"]
mod add;
#[path = "clip_tests.rs"]
mod clip;
#[path = "connect_ui_tests.rs"]
mod connect_ui;
#[path = "empty_box_tests.rs"]
mod empty_box;
#[path = "credits_tests.rs"]
mod makers;
#[path = "menu_tests.rs"]
mod menu;
#[path = "order_ui_tests.rs"]
mod order;
#[path = "place_ui_tests.rs"]
mod place_ui;
#[path = "pointer_tests.rs"]
mod pointer;
#[path = "points_ui_tests.rs"]
mod points_ui;
#[path = "ring_ui_tests.rs"]
mod ring;
#[path = "straight_ui_tests.rs"]
mod straight;
#[path = "style_ui_tests.rs"]
mod style;
#[path = "written_bytes_tests.rs"]
mod written_bytes;

/// The text of `id` in what the drawing would write now, and whether the element is deleted there.
fn written(d: &DrawingDoc, id: &str) -> (Option<String>, bool) {
    let back = Scene::from_file_text(&d.rel, &d.file_text().unwrap()).unwrap();
    let e = back.elements.iter().find(|e| e.id == id).unwrap_or_else(|| panic!("{id} is not written"));
    (e.text.clone(), e.is_deleted)
}

// spec: DATA-031, DATA-001
#[test]
fn data_031_typing_in_a_label_box_is_an_unsaved_edit_from_the_first_key_and_the_box_goes_on() {
    let (mut h, mut d, _dir) = editing_label("data031-label");
    h.settle(&mut d);
    assert!(!d.dirty, "a box that was opened and not changed marks nothing");
    assert!(matches!(d.scene_as_closed(), std::borrow::Cow::Borrowed(_)), "and writes nothing of its own");
    h.type_text(&mut d, " more");
    assert!(d.dirty, "the first key is an unsaved edit");
    let selection = d.ed.selection.clone();
    assert_eq!(written(&d, "s2"), (Some("Idea more".into()), false), "the file text has the typed text");
    assert_eq!(el(&d, "s2").text.as_deref(), Some("Idea"), "the scene is not changed by writing");
    assert_eq!((d.ed.editing_text.as_deref(), d.ed.text_buf.as_str(), &d.ed.selection), (Some("s2"), "Idea more", &selection), "the box, its text and the selection stay");
    // the box goes on working after the writes
    h.type_text(&mut d, "!");
    assert_eq!(written(&d, "s2").0.as_deref(), Some("Idea more!"));
    h.key(&mut d, egui::Key::Escape, Modifiers::NONE);
    assert!(d.ed.editing_text.is_none());
    assert_eq!(el(&d, "s2").text.as_deref(), Some("Idea more!"));
    assert_eq!(written(&d, "s2").0.as_deref(), Some("Idea more!"));
    // the whole box is one undo step, however often it was written
    d.undo();
    assert_eq!(el(&d, "s2").text.as_deref(), Some("Idea"));
    assert!(!d.history.can_undo(), "no other step");
}

// spec: DATA-031
#[test]
fn data_031_what_is_written_has_the_size_that_closing_the_box_gives() {
    let (mut h, mut d) = setup();
    d.start_text(Pos2::ZERO, Some("s5".into()));
    h.settle(&mut d);
    assert!(!d.dirty);
    h.type_text(&mut d, " and a much longer text");
    assert!(d.dirty);
    let back = Scene::from_file_text(&d.rel, &d.file_text().unwrap()).unwrap();
    let before = back.elements.iter().find(|e| e.id == "s5").unwrap().clone();
    assert_eq!(before.text, Some(d.ed.text_buf.clone()));
    assert!(before.width > el(&d, "s5").width, "the longer text is wider");
    h.key(&mut d, egui::Key::Escape, Modifiers::NONE);
    let closed = el(&d, "s5");
    assert_eq!((closed.width, closed.height, &closed.text), (before.width, before.height, &before.text), "writing and closing give the same element");
    assert_eq!(closed.extra.get("originalText"), before.extra.get("originalText"));
}

// spec: DATA-031
#[test]
fn data_031_a_box_that_is_emptied_is_written_as_closing_it_would_and_goes_on_working() {
    let (mut h, mut d, _dir) = editing_label("data031-empty");
    d.ed.text_buf.clear();
    h.settle(&mut d);
    assert!(d.dirty, "taking the text out is an edit");
    assert_eq!(written(&d, "s2"), (Some("Idea".into()), true), "written as a closed empty box: the label is deleted");
    let back = Scene::from_file_text(&d.rel, &d.file_text().unwrap()).unwrap();
    let list = back.elements.iter().find(|e| e.id == "s1").unwrap().extra["boundElements"].to_string();
    assert!(!list.contains("\"s2\"") && list.contains("\"s3\""), "the shape lets go of the label: {list}");
    assert!(!el(&d, "s2").is_deleted && d.ed.editing_text.as_deref() == Some("s2"), "the box and the label are still there");
    h.type_text(&mut d, "back");
    assert_eq!(written(&d, "s2"), (Some("back".into()), false), "typing on works after a write");
    h.key(&mut d, egui::Key::Escape, Modifiers::NONE);
    assert_eq!((el(&d, "s2").text.as_deref(), el(&d, "s2").is_deleted), (Some("back"), false));
    assert!(el(&d, "s1").extra["boundElements"].to_string().contains("\"s2\""));
}

// spec: DATA-031
#[test]
fn data_031_a_new_empty_text_is_not_written_as_a_leftover_and_the_typed_text_is() {
    let (mut h, mut d) = setup();
    let live = d.scene.live().count();
    d.start_text(Pos2::new(300.0, 300.0), None);
    h.settle(&mut d);
    assert!(!d.dirty, "a box that was opened and not changed marks nothing");
    d.dirty = true; // something else was changed
    assert_eq!(Scene::from_file_text(&d.rel, &d.file_text().unwrap()).unwrap().live().count(), live, "no empty text in the file");
    assert_eq!(d.scene.live().count(), live + 1, "the box has its element");
    h.type_text(&mut d, "hello");
    let back = Scene::from_file_text(&d.rel, &d.file_text().unwrap()).unwrap();
    let new = back.live().find(|e| e.text.as_deref() == Some("hello")).expect("the typed text is written");
    assert!(new.width > 10.0 && back.live().count() == live + 1);
}

// spec: DATA-031
#[test]
fn data_031_undo_takes_the_open_box_back_and_no_box_points_at_an_element_that_is_gone() {
    let (mut h, mut d, _dir) = editing_label("data031-undo");
    h.type_text(&mut d, " more");
    assert_eq!(written(&d, "s2").0.as_deref(), Some("Idea more"));
    d.undo();
    assert!(d.ed.editing_text.is_none() && d.ed.text_buf.is_empty(), "the undo took the whole box back");
    assert!(d.dirty, "so the file follows");
    assert_eq!(written(&d, "s2").0.as_deref(), Some("Idea"));
    d.redo();
    assert_eq!(written(&d, "s2").0.as_deref(), Some("Idea more"), "a redo brings the typed text back, though the box was never closed");
    d.undo();
    // a new text, undone: the element is gone and so is the box
    d.start_text(Pos2::new(300.0, 300.0), None);
    h.settle(&mut d);
    d.undo();
    h.settle(&mut d);
    assert!(d.ed.editing_text.is_none());
}

// spec: DATA-031, DRAW-008
#[test]
fn data_031_a_text_of_an_obsidian_plugin_drawing_is_written_in_its_layout_while_the_box_is_open() {
    let mut h = H::new();
    let mut d = DrawingDoc::new(PathBuf::from("Plan.excalidraw.md"), include_str!("../testdata/plugin-drawing.excalidraw.md"));
    h.settle(&mut d);
    let id = d.scene.live().find(|e| e.text.as_deref() == Some("circle")).unwrap().id.clone();
    d.start_text(Pos2::ZERO, Some(id.clone()));
    d.type_in_box_for_test("Kreis box");
    assert!(d.dirty);
    let saved = d.file_text().unwrap();
    assert!(saved.starts_with("---\n\nexcalidraw-plugin: parsed") && saved.contains("Kreis box ^"), "the section of the text elements has it");
    assert_eq!(Scene::from_file_text(&d.rel, &saved).unwrap().live().find(|e| e.id == id).unwrap().text.as_deref(), Some("Kreis box"));
    assert_eq!(el(&d, &id).text.as_deref(), Some("circle"), "the scene is not changed by writing");
}

// spec: DATA-031, DRAW-011
#[test]
fn data_031_a_canvas_has_no_text_box_and_no_unsaved_edit() {
    let mut h = H::new();
    let mut d = DrawingDoc::new(PathBuf::from("Map.canvas"), CANVAS);
    h.settle(&mut d);
    let card = H::screen(&d, Pos2::new(125.0, 30.0));
    h.click_at(&mut d, card);
    h.click_at(&mut d, card);
    h.type_text(&mut d, "typed");
    assert!(d.ed.editing_text.is_none() && !d.dirty && d.file_text().is_err(), "a canvas is shown, never edited or written");
}

#[test]
fn draw_024_ctrl_g_groups_a_click_then_takes_both_and_ctrl_shift_g_takes_the_group_away() {
    let (mut h, mut d) = setup();
    let ids: Vec<String> = d.scene.live().filter(|e| container_of(e).is_none()).map(|e| e.id.clone()).collect();
    d.ed.selection = ids.clone();
    let at = H::screen(&d, el(&d, "s1").bounds().left_center());
    // the keys are the canvas's while the pointer is over it
    h.frame(&mut d, vec![Event::PointerMoved(at)]);
    h.key(&mut d, egui::Key::G, Modifiers::COMMAND);
    d.ed.selection.clear();
    h.settle(&mut d);
    h.click_at(&mut d, at);
    assert_eq!(d.ed.selection.len(), ids.len());
    h.key(&mut d, egui::Key::G, Modifiers::COMMAND | Modifiers::SHIFT);
    d.ed.selection.clear();
    h.settle(&mut d);
    h.click_at(&mut d, at);
    assert_eq!(d.ed.selection, ["s1"]);
}

// spec: DRAW-036
#[test]
fn draw_036_a_new_drawing_takes_the_tool_keys_before_the_canvas_was_clicked() {
    let key = |key| Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
    let dir = test_dir::TestDir::new("new-drawing-keys");
    let mut app = crate::app::ShaleApp::build(crate::app::Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
    app.cfg.date_prefix_new_notes = false;
    let mut hl = crate::ui_test_support::Headless::new();
    hl.frames(&mut app, 4);
    app.new_drawing(Path::new(""), None);
    hl.frames(&mut app, 3);
    hl.frame(&mut app, vec![key(Key::Num3)]);
    assert_eq!(app.drawings[Path::new("Drawing.excalidraw")].ed.tool, Tool::Rectangle);
    // after a press somewhere else the keys need the pointer on the canvas again
    let at = Pos2::new(1.0, 1.0);
    let press = |pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    hl.frame(&mut app, vec![Event::PointerMoved(at), press(true)]);
    hl.frame(&mut app, vec![press(false)]);
    hl.frame(&mut app, vec![key(Key::Num5)]);
    assert_eq!(app.drawings[Path::new("Drawing.excalidraw")].ed.tool, Tool::Rectangle);
}

// spec: DRAW-036, NAV-032
// the break: in `keyboard_of_canvas` take the `if ed.keys_elsewhere` return out
#[test]
fn draw_036_keys_of_another_pane_change_nothing_in_a_drawing() {
    let key = |key| Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
    let dir = test_dir::TestDir::new("drawing-pane-keys");
    let mut app = crate::app::ShaleApp::build(crate::app::Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
    app.cfg.date_prefix_new_notes = false;
    let mut hl = crate::ui_test_support::Headless::new();
    hl.frames(&mut app, 4);
    app.new_drawing(Path::new(""), None);
    hl.frames(&mut app, 3);
    let rel = Path::new("Drawing.excalidraw");
    app.open_in_split_right(crate::app::View::calendar());
    app.focus_pane(0);
    hl.frames(&mut app, 3);
    // a rectangle drawn with the pointer: it stays selected
    let middle = app.panes.rects[0].center();
    hl.frame(&mut app, vec![Event::PointerMoved(middle)]);
    hl.frame(&mut app, vec![key(Key::Num3)]);
    // (the tool opens the style panel, which lies over the middle of a pane this narrow: drawn beside it)
    let (panel, canvas) = (app.drawings[rel].ed.props_rect.expect("the style panel"), app.drawings[rel].ed.canvas);
    let from = Pos2::new(panel.max.x + 40.0, canvas.center().y);
    let to = from + Vec2::new(70.0, 50.0);
    assert!(canvas.contains(to), "room beside the panel");
    hl.press_and_move(&mut app, from, &crate::ui_test_support::Headless::steps(from, to, 4));
    hl.release(&mut app, to);
    hl.frames(&mut app, 2);
    assert_eq!(app.drawings[rel].scene.live().count(), 1);
    assert_eq!(app.drawings[rel].ed.selection.len(), 1);
    app.focus_pane(1);
    hl.frames(&mut app, 3);
    // the pointer over the canvas of the pane that has not the focus
    hl.frame(&mut app, vec![key(Key::Delete)]);
    hl.frames(&mut app, 2);
    assert_eq!(app.drawings[rel].scene.live().count(), 1, "the pointer gives no keys to a pane without the focus");
    // a drawing that still takes the keys without the pointer, the pointer elsewhere
    app.drawings.get_mut(rel).unwrap().ed.take_keys = true;
    let beside = app.panes.rects[1].center();
    hl.frame(&mut app, vec![Event::PointerMoved(beside)]);
    hl.frame(&mut app, vec![key(Key::Delete)]);
    hl.frames(&mut app, 2);
    assert_eq!(app.drawings[rel].scene.live().count(), 1);
    assert!(app.drawings[rel].ed.take_keys, "the drawing keeps it for when the person comes back");
    app.focus_pane(0);
    hl.frame(&mut app, vec![Event::PointerMoved(from)]);
    // the file list browsed: its keys are not the canvas's
    app.focus_sidebar(hl.ctx());
    assert!(app.tree.sel.is_some());
    hl.frame(&mut app, vec![key(Key::Num5)]);
    assert_eq!(app.drawings[rel].ed.tool, Tool::Select);
    assert!(app.tree.sel.is_some(), "the file list still has the keyboard");
    app.tree.sel = None;
    hl.frames(&mut app, 2);
    hl.frame(&mut app, vec![key(Key::Delete)]);
    hl.frames(&mut app, 2);
    assert_eq!(app.drawings[rel].scene.live().count(), 0, "with its pane focused the key deletes");
}
#[path = "part_tests.rs"]
mod part_of_a_device;
#[path = "resize_tests.rs"]
mod resize_form;
