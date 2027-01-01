//! The pointer on the drawing canvas (DRAW-019): real press, move and release events drive
//! `begin_drag`, `continue_drag`, `end_drag` and `click`; the tests look at the scene.
//! (A child module of `drawing::ui_tests`, which has the harness.)

use super::*;

impl H {
    pub(super) fn button(p: Pos2, b: PointerButton, pressed: bool, modifiers: Modifiers) -> Event {
        Event::PointerButton { pos: p, button: b, pressed, modifiers }
    }

    /// Press the primary button at `from`, move in steps to `to` and let go there.
    pub(super) fn drag(&mut self, d: &mut DrawingDoc, from: Pos2, to: Pos2) {
        let m = self.mods;
        self.frame(d, vec![Event::PointerMoved(from)]);
        self.frame(d, vec![Self::button(from, PointerButton::Primary, true, m)]);
        for k in 1..=6 {
            self.frame(d, vec![Event::PointerMoved(from + (to - from) * (k as f32 / 6.0))]);
        }
        self.frame(d, vec![Self::button(to, PointerButton::Primary, false, m)]);
        self.settle(d);
    }

    /// A double click at `p`: two quick clicks.
    pub(super) fn double_click_at(&mut self, d: &mut DrawingDoc, p: Pos2) {
        for _ in 0..8 {
            self.frame(d, vec![]);
        }
        self.frame(d, vec![Event::PointerMoved(p)]);
        for _ in 0..2 {
            self.frame(d, vec![Self::button(p, PointerButton::Primary, true, self.mods)]);
            self.frame(d, vec![Self::button(p, PointerButton::Primary, false, self.mods)]);
        }
        self.settle(d);
    }

    /// The same by world points `(x, y)`, worked out where the drawing is now.
    fn drag_w(&mut self, d: &mut DrawingDoc, from: (f32, f32), to: (f32, f32)) {
        let (a, b) = (Self::at(d, from.0, from.1), Self::at(d, to.0, to.1));
        self.drag(d, a, b);
    }

    fn click_at_w(&mut self, d: &mut DrawingDoc, p: (f32, f32)) {
        let p = Self::at(d, p.0, p.1);
        self.click_at(d, p);
    }

    fn double_click_at_w(&mut self, d: &mut DrawingDoc, p: (f32, f32)) {
        let p = Self::at(d, p.0, p.1);
        self.double_click_at(d, p);
    }

    /// Where the world point (x, y) is on screen.
    fn at(d: &DrawingDoc, x: f32, y: f32) -> Pos2 {
        Self::screen(d, Pos2::new(x, y))
    }
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.6
}

fn count(d: &DrawingDoc) -> usize {
    d.scene.live().count()
}

/// The sample drawing (rectangle s1 "Idea", arrow s3, ellipse s4 "Note") with nothing selected.
fn plain() -> (H, DrawingDoc) {
    let (mut h, mut d) = setup();
    d.ed.selection.clear();
    h.settle(&mut d);
    (h, d)
}

/// A drawing of one scribble "f" and one free text "t", nothing selected.
fn scribble_and_text() -> (H, DrawingDoc) {
    let scene = r##"{"type":"excalidraw","version":2,"source":"shale","elements":[
      {"id":"f","type":"freedraw","x":100,"y":100,"width":100,"height":50,"points":[[0,0],[50,50],[100,0]],"strokeColor":"#1e1e1e","backgroundColor":"transparent","fillStyle":"solid","strokeWidth":2,"strokeStyle":"solid","roughness":0,"opacity":100,"seed":1,"version":1,"versionNonce":1,"isDeleted":false,"angle":0},
      {"id":"t","type":"text","x":400,"y":100,"width":80,"height":25,"text":"Hello","originalText":"Hello","fontSize":20,"fontFamily":1,"textAlign":"left","verticalAlign":"top","strokeColor":"#1e1e1e","backgroundColor":"transparent","fillStyle":"solid","strokeWidth":1,"strokeStyle":"solid","roughness":0,"opacity":100,"seed":2,"version":1,"versionNonce":1,"isDeleted":false,"angle":0,"lineHeight":1.25,"containerId":null}
    ],"appState":{"viewBackgroundColor":"#ffffff"},"files":{}}"##;
    let mut h = H::new();
    let mut d = DrawingDoc::new(PathBuf::from("ui.excalidraw"), scene);
    h.settle(&mut d);
    (h, d)
}

fn tool(h: &mut H, d: &mut DrawingDoc, t: Tool) {
    d.ed.tool = t;
    h.settle(d);
}

// spec: DRAW-019
#[test]
fn pointer_click_selects_toggles_and_clears() {
    let (mut h, mut d) = plain();
    let s1 = H::at(&d, 45.0, 90.0);
    let s4 = H::at(&d, 425.0, 95.0);
    let nothing = H::at(&d, 300.0, 300.0);
    h.click_at(&mut d, s1);
    assert_eq!(d.ed.selection, ["s1"]);
    h.mods = Modifiers::SHIFT;
    h.click_at(&mut d, s4);
    assert_eq!(d.ed.selection, ["s1", "s4"], "Shift adds");
    h.settle(&mut d);
    h.click_at(&mut d, nothing);
    assert_eq!(d.ed.selection, ["s1", "s4"], "Shift on empty canvas keeps the selection");
    h.click_at(&mut d, s4);
    assert_eq!(d.ed.selection, ["s1"], "Shift on a selected shape removes it");
    h.mods = Modifiers::NONE;
    h.click_at(&mut d, s4);
    assert_eq!(d.ed.selection, ["s4"], "a plain click replaces the selection");
    h.click_at_w(&mut d, (340.0, 95.0));
    assert_eq!(d.ed.selection, ["s3"], "the arrow is picked on its line");
    h.click_at(&mut d, nothing);
    assert!(d.ed.selection.is_empty(), "empty canvas clears");
    assert!(!d.dirty, "selecting changes nothing");
}

// spec: DRAW-019
#[test]
fn pointer_drag_moves_the_selection_with_labels_and_connections() {
    let (mut h, mut d) = setup();
    let from = H::at(&d, 45.0, 90.0);
    h.drag(&mut d, from, from + Vec2::new(100.0, 50.0));
    assert!(near(el(&d, "s1").x, 140.0) && near(el(&d, "s1").y, 90.0), "moved by the drag: {} {}", el(&d, "s1").x, el(&d, "s1").y);
    let (l, s) = (el(&d, "s2").bounds().center().x, el(&d, "s1").bounds().center().x);
    assert!(near(l as f64, s as f64), "the label stays centred in its rectangle: {l} {s}");
    let arrow = el(&d, "s3");
    assert!(arrow.x > 350.0 && arrow.x < 380.0, "the arrow stays on the rectangle's edge: {}", arrow.x);
    assert!(d.dirty);
    d.undo();
    assert!(near(el(&d, "s1").x, 40.0), "one undo takes the whole drag back");
}

// spec: DRAW-019
#[test]
fn pointer_drag_after_zoom_moves_by_world_distance() {
    let (mut h, mut d) = setup();
    d.ed.camera.zoom = 2.0;
    h.settle(&mut d);
    let from = H::at(&d, 45.0, 90.0);
    h.drag(&mut d, from, from + Vec2::new(100.0, 0.0));
    assert!(near(el(&d, "s1").x, 90.0), "100 screen pixels at zoom 2 are 50 world units: {}", el(&d, "s1").x);
    // and a shape is still picked where it is on screen
    d.ed.selection.clear();
    h.click_at_w(&mut d, (100.0, 95.0));
    assert_eq!(d.ed.selection, ["s1"]);
}

// spec: DRAW-019
#[test]
fn pointer_drag_on_a_shape_selects_it_first_and_ctrl_extends() {
    let (mut h, mut d) = plain();
    let from = H::at(&d, 425.0, 95.0);
    h.drag(&mut d, from, from + Vec2::new(0.0, 60.0));
    assert_eq!(d.ed.selection, ["s4"], "dragging an unselected shape selects it");
    assert!(near(el(&d, "s4").y, 100.0));
    assert!(near(el(&d, "s1").y, 40.0));
    // Shift-drag is DRAW-059's and takes one shape; Ctrl (Cmd) adds
    h.mods = Modifiers::COMMAND;
    let a = H::at(&d, 45.0, 90.0);
    h.drag(&mut d, a, a + Vec2::new(0.0, 20.0));
    assert_eq!(d.ed.selection, ["s4", "s1"], "Ctrl-drag adds to the selection");
    assert!(near(el(&d, "s4").y, 120.0) && near(el(&d, "s1").y, 60.0), "both move together");
}

// spec: DRAW-019
#[test]
fn pointer_drag_on_empty_canvas_selects_with_a_frame() {
    let (mut h, mut d) = setup();
    let from = H::at(&d, -10.0, -10.0);
    let to = H::at(&d, 275.0, 165.0);
    h.drag(&mut d, from, to);
    assert_eq!(d.ed.selection, ["s1", "s2"], "the frame takes what it fully contains, not the older selection");
    assert!(d.ed.marquee.is_none());
    h.mods = Modifiers::SHIFT;
    h.drag_w(&mut d, (400.0, 20.0), (600.0, 170.0));
    assert!(["s1", "s2", "s4", "s5"].iter().all(|id| d.ed.selection.iter().any(|s| s == id)), "Shift keeps the old selection: {:?}", d.ed.selection);
    h.mods = Modifiers::NONE;
    h.drag_w(&mut d, (300.0, 300.0), (350.0, 350.0));
    assert!(d.ed.selection.is_empty(), "a frame around nothing clears the selection");
}

// spec: DRAW-019
#[test]
fn pointer_corner_handles_resize_a_shape() {
    let (mut h, mut d) = setup();
    // bottom right corner, 4 outside the shape
    h.drag_w(&mut d, (264.0, 154.0), (364.0, 204.0));
    let e = el(&d, "s1");
    assert!(near(e.x, 40.0) && near(e.y, 40.0) && near(e.width, 324.0) && near(e.height, 164.0), "{} {} {} {}", e.x, e.y, e.width, e.height);
    assert!(el(&d, "s2").x > 100.0, "the label is centred again");
    // the top left corner moves the origin and keeps the far corner
    let be = el(&d, "s1").bounds();
    h.drag_w(&mut d, (be.min.x - 4.0, be.min.y - 4.0), (0.0, 0.0));
    let e = el(&d, "s1");
    assert!(near(e.x, 0.0) && near(e.y, 0.0) && near(e.width + e.x, 364.0) && near(e.height + e.y, 204.0), "{} {} {} {}", e.x, e.y, e.width, e.height);
    // past the opposite side: the shape turns over and keeps a positive size
    let be = el(&d, "s1").bounds();
    h.drag_w(&mut d, (be.max.x + 4.0, be.max.y + 4.0), (-50.0, -30.0));
    let e = el(&d, "s1");
    assert!(e.width > 0.0 && e.height > 0.0 && near(e.x, -50.0) && near(e.y, -30.0), "{} {} {} {}", e.x, e.y, e.width, e.height);
    d.undo();
    assert!(near(el(&d, "s1").width, 364.0), "one undo takes back one resize");
}

// spec: DRAW-019
#[test]
fn pointer_corner_handles_resize_text_and_scribbles() {
    let (mut h, mut d) = scribble_and_text();
    // free text: the font grows with the height
    d.ed.selection = vec!["t".into()];
    h.settle(&mut d);
    let b = el(&d, "t").bounds();
    let before = el(&d, "t").font_size.unwrap();
    h.drag_w(&mut d, (b.max.x + 4.0, b.max.y + 4.0), (b.max.x + 4.0, b.min.y + (b.height() * 2.0)));
    assert!(el(&d, "t").font_size.unwrap() > before * 1.5, "font {} -> {:?}", before, el(&d, "t").font_size);
    // a scribble: its points are scaled
    d.ed.selection = vec!["f".into()];
    h.settle(&mut d);
    let b = el(&d, "f").bounds();
    h.drag_w(&mut d, (b.max.x + 4.0, b.max.y + 4.0), (b.max.x + 100.0, b.max.y + 4.0));
    let f = el(&d, "f");
    assert!(near(f.width, 200.0), "{}", f.width);
    assert!(near(f.points[2][0], 200.0), "the far point moved with the corner: {:?}", f.points);
    // and turned over by dragging the corner across
    let b = el(&d, "f").bounds();
    h.drag_w(&mut d, (b.max.x + 4.0, b.max.y + 4.0), (b.min.x - 40.0, b.min.y - 40.0));
    let f = el(&d, "f");
    assert!(f.width > 0.0 && f.points.iter().all(|p| p[0] >= -0.01 && p[1] >= -0.01), "{:?}", f.points);
}

/// A drawing of one scribble "f" at (100, 100) with the given points, selected.
fn lone_scribble(points: &str) -> (H, DrawingDoc) {
    let scene = format!(
        r##"{{"type":"excalidraw","version":2,"source":"shale","elements":[
      {{"id":"f","type":"freedraw","x":100,"y":100,"width":100,"height":50,"points":{points},"strokeColor":"#1e1e1e","backgroundColor":"transparent","fillStyle":"solid","strokeWidth":2,"strokeStyle":"solid","roughness":0,"opacity":100,"seed":1,"version":1,"versionNonce":1,"isDeleted":false,"angle":0}}
    ],"appState":{{"viewBackgroundColor":"#ffffff"}},"files":{{}}}}"##
    );
    let mut h = H::new();
    let mut d = DrawingDoc::new(PathBuf::from("ui.excalidraw"), &scene);
    d.ed.selection = vec!["f".into()];
    h.settle(&mut d);
    (h, d)
}

/// The scribble's points in world coordinates.
fn world_points(d: &DrawingDoc) -> Vec<(f64, f64)> {
    let f = el(d, "f");
    f.points.iter().map(|p| (f.x + p[0], f.y + p[1])).collect()
}

fn assert_points(d: &DrawingDoc, want: &[(f64, f64)], what: &str) {
    let got = world_points(d);
    assert_eq!(got.len(), want.len(), "{what}");
    for (g, w) in got.iter().zip(want) {
        assert!(near(g.0, w.0) && near(g.1, w.1), "{what}: {got:?} != {want:?}");
    }
}

// spec: DRAW-019
#[test]
fn pointer_each_corner_scales_a_scribble_around_the_opposite_corner() {
    // the scribble spans (100,100)-(200,150); its handles sit 4 outside each corner
    let (lt, rt, lb, rb) = ((96.0, 96.0), (204.0, 96.0), (96.0, 154.0), (204.0, 154.0));
    // (handle, drop point, the points afterwards): the opposite corner stays where it is
    let cases = [
        (rb, (300.0, 200.0), [(100.0, 100.0), (200.0, 200.0), (300.0, 100.0)], "bottom right, grown to 200 x 100"),
        (lt, (50.0, 75.0), [(50.0, 75.0), (125.0, 150.0), (200.0, 75.0)], "top left, grown to 150 x 75"),
        (rt, (150.0, 125.0), [(100.0, 125.0), (125.0, 150.0), (150.0, 125.0)], "top right, shrunk to 50 x 25"),
        (lb, (140.0, 200.0), [(140.0, 100.0), (170.0, 200.0), (200.0, 100.0)], "bottom left, 60 x 100"),
    ];
    for (handle, to, want, what) in cases {
        let (mut h, mut d) = lone_scribble("[[0,0],[50,50],[100,0]]");
        h.drag_w(&mut d, handle, to);
        assert_points(&d, &want, what);
        d.undo();
        assert_points(&d, &[(100.0, 100.0), (150.0, 150.0), (200.0, 100.0)], "one undo takes the resize back");
    }
}

// spec: DRAW-019
#[test]
fn pointer_dragging_a_scribble_corner_past_the_opposite_corner_mirrors_it() {
    // bottom right corner dragged to the left of and above the top left anchor (100, 100)
    let (mut h, mut d) = lone_scribble("[[0,0],[50,50],[100,0]]");
    h.drag_w(&mut d, (204.0, 154.0), (60.0, 70.0));
    // 40 x 30 box at (60, 70), turned over both ways around the anchor
    assert_points(&d, &[(100.0, 100.0), (80.0, 70.0), (60.0, 100.0)], "mirrored both ways");
    let f = el(&d, "f");
    assert!(near(f.x, 60.0) && near(f.y, 70.0) && near(f.width, 40.0) && near(f.height, 30.0), "{} {} {} {}", f.x, f.y, f.width, f.height);
    // and the top left corner dragged past the bottom right anchor of the new box
    let b = el(&d, "f").bounds();
    h.drag_w(&mut d, (b.min.x - 4.0, b.min.y - 4.0), (130.0, 130.0));
    let f = el(&d, "f");
    assert!(f.width > 0.0 && f.height > 0.0, "{} {}", f.width, f.height);
    assert!(f.points.iter().all(|p| p[0] >= -0.01 && p[1] >= -0.01 && p[0] <= f.width + 0.01 && p[1] <= f.height + 0.01), "{:?}", f.points);
}

// spec: DRAW-019
#[test]
fn pointer_a_flat_scribble_resizes_without_nan() {
    // a vertical stroke (no width), a horizontal one (no height), a dot (neither), and a
    // vertical stroke dragged across its anchor
    for (points, handle, to) in
        [("[[0,0],[0,50],[0,100]]", (104.0, 204.0), (164.0, 204.0)), ("[[0,0],[50,0],[100,0]]", (204.0, 104.0), (204.0, 164.0)), ("[[0,0]]", (104.0, 104.0), (154.0, 154.0)), ("[[0,0],[0,50],[0,100]]", (104.0, 204.0), (40.0, 100.0))]
    {
        let (mut h, mut d) = lone_scribble(points);
        h.drag_w(&mut d, handle, to);
        let f = el(&d, "f");
        let all = [f.x, f.y, f.width, f.height].into_iter().chain(f.points.iter().flatten().copied());
        assert!(all.into_iter().all(f64::is_finite), "{points}: {} {} {} {} {:?}", f.x, f.y, f.width, f.height, f.points);
        assert!(f.width >= 0.0 && f.height >= 0.0, "{points}");
    }
    // the flat dimension stays flat while the other one scales
    let (mut h, mut d) = lone_scribble("[[0,0],[0,50],[0,100]]");
    h.drag_w(&mut d, (104.0, 204.0), (160.0, 300.0));
    assert_points(&d, &[(100.0, 100.0), (100.0, 200.0), (100.0, 300.0)], "a vertical stroke scaled to twice its height");
}

// spec: DRAW-019
#[test]
fn pointer_lines_and_arrows_get_end_handles_and_no_resize_box() {
    // a single line or arrow is changed by its ends only: dragging a corner of its bounds is
    // not a resize (#99 keeps it so; several elements resize as a group: DRAW-020)
    let (mut h, mut d) = plain();
    // make the arrow diagonal, so that the corners of its bounds are far from its ends
    let a = d.scene.elements.iter_mut().find(|e| e.id == "s3").unwrap();
    a.points = vec![[0.0, 0.0], [160.0, 100.0]];
    a.extra.remove("startBinding");
    a.extra.remove("endBinding");
    d.ed.selection = vec!["s3".into()];
    h.settle(&mut d);
    let before = el(&d, "s3").points.clone();
    let b = el(&d, "s3").bounds();
    h.drag_w(&mut d, (b.max.x + 4.0, b.min.y - 4.0), (b.max.x + 80.0, b.min.y - 80.0));
    assert_eq!(el(&d, "s3").points, before, "the points are not scaled");
}

// spec: DRAW-019
#[test]
fn pointer_ends_of_an_arrow_move_and_attach() {
    let (mut h, mut d) = plain();
    h.click_at_w(&mut d, (340.0, 95.0));
    assert_eq!(d.ed.selection, ["s3"]);
    h.settle(&mut d);
    // the head leaves the ellipse: free end, no binding
    // the arrow of the sample stands as its file has it, from 270 to 410 (DRAW-003)
    h.drag_w(&mut d, (410.0, 95.0), (500.0, 300.0));
    assert!(binding_of(el(&d, "s3"), "endBinding").is_none(), "{:?}", el(&d, "s3").extra.get("endBinding"));
    let a = el(&d, "s3");
    assert!(near(a.x + a.points[1][0], 500.0) && near(a.y + a.points[1][1], 300.0), "{} {} {:?}", a.x, a.y, a.points);
    assert!(binding_of(a, "startBinding").is_some(), "the other end stays attached");
    // and back onto the ellipse's left side
    h.drag_w(&mut d, (500.0, 300.0), (424.0, 97.0));
    assert_eq!(binding_of(el(&d, "s3"), "endBinding").map(|b| b.0), Some("s4".to_string()));
    // the tail with Shift is locked to 45 degree steps
    h.mods = Modifiers::SHIFT;
    h.drag_w(&mut d, (270.0, 95.0), (340.0, 190.0));
    let a = el(&d, "s3");
    let (s, e) = (Pos2::new((a.x + a.points[0][0]) as f32, (a.y + a.points[0][1]) as f32), Pos2::new((a.x + a.points[1][0]) as f32, (a.y + a.points[1][1]) as f32));
    let v = e - s;
    assert!(binding_of(a, "startBinding").is_none());
    assert!((v.x.abs() - v.y.abs()).abs() < 1.0 || v.x.abs() < 1.0 || v.y.abs() < 1.0, "a multiple of 45 degrees: {v:?}");
}

// spec: DRAW-019
#[test]
fn pointer_shape_tools_draw_by_dragging() {
    let (mut h, mut d) = plain();
    let n = count(&d);
    tool(&mut h, &mut d, Tool::Rectangle);
    h.drag_w(&mut d, (300.0, 200.0), (400.0, 260.0));
    assert_eq!(count(&d), n + 1);
    let r = d.scene.elements.last().unwrap();
    assert_eq!(r.kind, "rectangle");
    assert!(near(r.x, 300.0) && near(r.y, 200.0) && near(r.width, 100.0) && near(r.height, 60.0), "{} {} {} {}", r.x, r.y, r.width, r.height);
    assert_eq!(d.ed.selection, std::slice::from_ref(&r.id));
    assert_eq!(d.ed.tool, Tool::Select, "the tool goes back to Select");
    // dragging up and to the left still gives a positive size, Shift makes it square
    tool(&mut h, &mut d, Tool::Ellipse);
    h.mods = Modifiers::SHIFT;
    h.drag_w(&mut d, (600.0, 400.0), (500.0, 370.0));
    let e = d.scene.elements.last().unwrap();
    assert_eq!(e.kind, "ellipse");
    assert!(near(e.width, 100.0) && near(e.height, 100.0) && near(e.x, 500.0) && near(e.y, 300.0), "{} {} {} {}", e.x, e.y, e.width, e.height);
    h.mods = Modifiers::NONE;
    // a locked tool stays
    h.click(&mut d, "lock");
    tool(&mut h, &mut d, Tool::Diamond);
    h.drag_w(&mut d, (300.0, 400.0), (340.0, 440.0));
    assert_eq!(d.scene.elements.last().unwrap().kind, "diamond");
    assert_eq!(d.ed.tool, Tool::Diamond, "locked");
    h.drag_w(&mut d, (300.0, 500.0), (340.0, 540.0));
    assert_eq!(count(&d), n + 4);
}

// spec: DRAW-019
#[test]
fn pointer_a_click_or_tiny_drag_with_a_tool_drops_a_default_shape() {
    let (mut h, mut d) = plain();
    let n = count(&d);
    tool(&mut h, &mut d, Tool::Rectangle);
    h.click_at_w(&mut d, (300.0, 300.0));
    let r = d.scene.elements.last().unwrap();
    assert!(near(r.width, 100.0) && near(r.height, 70.0) && near(r.x, 250.0) && near(r.y, 265.0), "{} {} {} {}", r.x, r.y, r.width, r.height);
    assert_eq!(d.ed.tool, Tool::Select);
    tool(&mut h, &mut d, Tool::Arrow);
    h.click_at_w(&mut d, (300.0, 500.0));
    let a = d.scene.elements.last().unwrap();
    assert!(a.kind == "arrow" && near(a.width, 100.0) && a.points.len() == 2, "{:?}", a.points);
    tool(&mut h, &mut d, Tool::Draw);
    h.click_at_w(&mut d, (600.0, 500.0));
    assert_eq!(d.scene.elements.last().unwrap().kind, "freedraw");
    assert_eq!(d.ed.tool, Tool::Draw, "the pencil stays");
    assert_eq!(count(&d), n + 3);
    // a drag of a pixel or two is a click too
    tool(&mut h, &mut d, Tool::Ellipse);
    let p = H::at(&d, 700.0, 300.0);
    h.drag(&mut d, p, p + Vec2::new(1.0, 1.0));
    let e = d.scene.elements.last().unwrap();
    assert!(near(e.width, 100.0) && near(e.height, 70.0), "{} {}", e.width, e.height);
    tool(&mut h, &mut d, Tool::Line);
    let p = H::at(&d, 700.0, 600.0);
    h.drag(&mut d, p, p + Vec2::new(1.0, 1.0));
    let l = d.scene.elements.last().unwrap();
    assert!(l.kind == "line" && near(l.points[1][0], 100.0), "{:?}", l.points);
}

// spec: DRAW-019
#[test]
fn pointer_arrows_and_lines_snap_to_shapes_and_lock_to_45_degrees() {
    let (mut h, mut d) = plain();
    tool(&mut h, &mut d, Tool::Arrow);
    // from the middle of the rectangle's lower edge to the ellipse's lower edge
    h.drag_w(&mut d, (150.0, 152.0), (505.0, 152.0));
    let a = d.scene.elements.last().unwrap();
    assert_eq!(a.kind, "arrow");
    assert_eq!(binding_of(a, "startBinding").map(|b| b.0), Some("s1".to_string()));
    assert_eq!(binding_of(a, "endBinding").map(|b| b.0), Some("s4".to_string()));
    // a line with Shift: 11 degrees becomes 0
    tool(&mut h, &mut d, Tool::Line);
    h.mods = Modifiers::SHIFT;
    h.drag_w(&mut d, (300.0, 300.0), (400.0, 320.0));
    let l = d.scene.elements.last().unwrap();
    assert!(l.kind == "line" && l.height < 1.0 && l.width > 95.0, "{} {}", l.width, l.height);
    assert!(binding_of(l, "startBinding").is_none());
}

// spec: DRAW-019
#[test]
fn pointer_the_pencil_draws_a_scribble() {
    let (mut h, mut d) = plain();
    tool(&mut h, &mut d, Tool::Draw);
    let n = count(&d);
    h.drag_w(&mut d, (300.0, 300.0), (400.0, 360.0));
    assert_eq!(count(&d), n + 1);
    let f = d.scene.elements.last().unwrap();
    assert_eq!(f.kind, "freedraw");
    assert!(f.points.len() >= 4, "a point per step: {:?}", f.points);
    assert!(f.width > 90.0 && f.height > 50.0, "{} {}", f.width, f.height);
}

// spec: DRAW-019
#[test]
fn pointer_the_eraser_removes_what_it_passes_and_what_it_clicks() {
    let (mut h, mut d) = plain();
    tool(&mut h, &mut d, Tool::Eraser);
    h.drag_w(&mut d, (480.0, 95.0), (560.0, 95.0));
    assert!(!d.scene.live().any(|e| e.id == "s4"), "the ellipse is gone");
    assert!(d.scene.live().any(|e| e.id == "s1"));
    assert_eq!(d.ed.tool, Tool::Eraser, "the eraser stays");
    h.click_at_w(&mut d, (45.0, 90.0));
    assert!(!d.scene.live().any(|e| e.id == "s1"), "a click erases too");
    d.undo();
    assert!(d.scene.live().any(|e| e.id == "s1"), "undo brings it back");
}

// spec: DRAW-019
#[test]
fn pointer_the_hand_and_the_space_bar_pan_the_view() {
    let (mut h, mut d) = plain();
    let before = d.scene.elements.iter().map(|e| (e.x, e.y)).collect::<Vec<_>>();
    tool(&mut h, &mut d, Tool::Hand);
    let o = d.ed.camera.offset;
    h.drag_w(&mut d, (300.0, 300.0), (400.0, 340.0));
    assert!(near(d.ed.camera.offset.x as f64, (o.x + 100.0) as f64) && near(d.ed.camera.offset.y as f64, (o.y + 40.0) as f64), "{:?} -> {:?}", o, d.ed.camera.offset);
    tool(&mut h, &mut d, Tool::Select);
    let o = d.ed.camera.offset;
    let key = |pressed| Event::Key { key: egui::Key::Space, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
    h.frame(&mut d, vec![key(true)]);
    h.drag_w(&mut d, (45.0, 90.0), (25.0, 90.0));
    h.frame(&mut d, vec![key(false)]);
    assert!(d.ed.camera.offset.x < o.x - 10.0, "Space and drag pan: {:?} -> {:?}", o, d.ed.camera.offset);
    assert_eq!(before, d.scene.elements.iter().map(|e| (e.x, e.y)).collect::<Vec<_>>(), "panning moves nothing");
    assert!(!d.dirty);
}

// spec: DRAW-019
#[test]
fn pointer_double_clicks_edit_labels_and_texts() {
    let (mut h, mut d) = plain();
    h.double_click_at_w(&mut d, (45.0, 90.0));
    assert_eq!(d.ed.editing_text.as_deref(), Some("s2"), "a double click on a shape edits its label");
    // a click elsewhere ends the editing
    h.click_at_w(&mut d, (300.0, 400.0));
    assert!(d.ed.editing_text.is_none());
    // empty canvas: new text
    let n = count(&d);
    h.double_click_at_w(&mut d, (300.0, 250.0));
    assert_eq!(count(&d), n + 1);
    let id = d.ed.editing_text.clone().expect("editing the new text");
    assert_eq!(d.ed.selection, std::slice::from_ref(&id));
    // dragging elsewhere ends it as well
    h.drag_w(&mut d, (300.0, 500.0), (350.0, 520.0));
    assert!(d.ed.editing_text.is_none());
    // the text tool: a click makes text
    tool(&mut h, &mut d, Tool::Text);
    h.click_at_w(&mut d, (700.0, 500.0));
    assert!(d.ed.editing_text.is_some());
    assert_eq!(d.ed.tool, Tool::Select);
    // a double click on free text edits it, and so does the text tool
    let (mut h2, mut d2) = scribble_and_text();
    h2.double_click_at_w(&mut d2, (410.0, 112.0));
    assert_eq!(d2.ed.editing_text.as_deref(), Some("t"), "a double click on free text edits it");
    h2.click_at_w(&mut d2, (300.0, 400.0));
    tool(&mut h2, &mut d2, Tool::Text);
    h2.click_at_w(&mut d2, (410.0, 112.0));
    assert_eq!(d2.ed.editing_text.as_deref(), Some("t"), "the text tool on text edits it");
}

/// The middle of a line's or arrow's path, where its label sits.
fn path_middle(d: &DrawingDoc, id: &str) -> Pos2 {
    let a = el(d, id);
    let abs: Vec<Pos2> = a.points.iter().map(|p| Pos2::new((a.x + p[0]) as f32, (a.y + p[1]) as f32)).collect();
    path_midpoint(&abs).unwrap()
}

fn label_centre(d: &DrawingDoc, id: &str) -> Pos2 {
    el(d, id).bounds().center()
}

/// Label the arrow s3 of `plain()` with "flows" by a double click on it; the label's id.
fn label_the_arrow(h: &mut H, d: &mut DrawingDoc) -> String {
    h.double_click_at_w(d, (340.0, 95.0));
    let l = d.ed.editing_text.clone().expect("editing a label of the arrow");
    assert_eq!(container_of(el(d, &l)).as_deref(), Some("s3"), "a double click on an arrow edits a label bound to it");
    assert!(el(d, "s3").extra["boundElements"].as_array().unwrap().iter().any(|b| b["id"] == l.as_str() && b["type"] == "text"));
    d.ed.text_buf = "flows".into();
    // a click elsewhere ends the editing
    h.click_at_w(d, (300.0, 400.0));
    assert!(d.ed.editing_text.is_none());
    assert_eq!(el(d, &l).text.as_deref(), Some("flows"));
    h.settle(d);
    l
}

// spec: DRAW-021
#[test]
fn pointer_an_arrow_label_stays_in_the_middle_of_its_arrow() {
    let (mut h, mut d) = plain();
    let l = label_the_arrow(&mut h, &mut d);
    let on_middle = |d: &DrawingDoc| {
        let (c, m) = (label_centre(d, &l), path_middle(d, "s3"));
        assert!((c - m).length() < 1.0, "label {c:?} on the middle of the arrow {m:?}");
        m
    };
    let before = on_middle(&d);
    // a shape the arrow is attached to moves: the arrow follows it, and the label the arrow
    h.drag_w(&mut d, (430.0, 95.0), (430.0, 295.0));
    let after = on_middle(&d);
    assert!(after.y > before.y + 20.0, "the middle moved: {before:?} to {after:?}");
    // an end of the arrow is dragged away
    h.click_at_w(&mut d, (after.x, after.y));
    assert_eq!(d.ed.selection, ["s3"]);
    let end = el(&d, "s3");
    let tip = Pos2::new((end.x + end.points[1][0]) as f32, (end.y + end.points[1][1]) as f32);
    // to open canvas, so that the middle of the arrow is on no shape
    h.drag_w(&mut d, (tip.x, tip.y), (900.0, 100.0));
    let moved = on_middle(&d);
    assert!((moved - after).length() > 20.0, "the middle moved again");
    // the arrow itself moves (let go of its shapes first, so that nothing pulls it back)
    {
        let a = d.scene.elements.iter_mut().find(|e| e.id == "s3").unwrap();
        a.extra.remove("startBinding");
        a.extra.remove("endBinding");
    }
    h.settle(&mut d);
    let m = on_middle(&d);
    h.click_at_w(&mut d, (m.x, m.y));
    assert_eq!(d.ed.selection, ["s3"]);
    h.drag_w(&mut d, (m.x, m.y), (m.x, m.y - 60.0));
    let up = on_middle(&d);
    assert!(near(up.y as f64, (m.y - 60.0) as f64) && near(up.x as f64, m.x as f64), "moved with the arrow: {m:?} to {up:?}");
    // deleting the arrow deletes its label, and undo brings both back
    d.ed.selection = vec!["s3".into()];
    d.delete_selection();
    h.settle(&mut d);
    assert!(el(&d, "s3").is_deleted && el(&d, &l).is_deleted);
    d.undo();
    h.settle(&mut d);
    assert!(!el(&d, "s3").is_deleted && !el(&d, &l).is_deleted);
    on_middle(&d);
}

// spec: DRAW-021
#[test]
fn pointer_enter_labels_the_selected_arrow_and_a_double_click_on_the_label_edits_it() {
    let (mut h, mut d) = plain();
    h.click_at_w(&mut d, (340.0, 95.0));
    assert_eq!(d.ed.selection, ["s3"]);
    h.key(&mut d, egui::Key::Enter, Modifiers::NONE);
    let l = d.ed.editing_text.clone().expect("Enter edits the label of the arrow");
    assert_eq!(container_of(el(&d, &l)).as_deref(), Some("s3"));
    d.ed.text_buf = "a rather long label".into();
    h.click_at_w(&mut d, (300.0, 400.0));
    assert!(d.ed.editing_text.is_none());
    h.settle(&mut d);
    // a double click on the label, away from the line (near the top of the text), edits it
    let t = el(&d, &l).bounds();
    let n = count(&d);
    h.double_click_at_w(&mut d, (t.center().x, t.min.y + 2.0));
    assert_eq!(d.ed.editing_text.as_deref(), Some(l.as_str()), "the label of the arrow is edited, no new text");
    assert_eq!(count(&d), n);
    assert_eq!(d.ed.selection, ["s3"]);
    // the same inside a shape: a double click on its label edits it
    h.click_at_w(&mut d, (300.0, 400.0));
    let s2 = el(&d, "s2").bounds().center();
    h.double_click_at_w(&mut d, (s2.x, s2.y));
    assert_eq!(d.ed.editing_text.as_deref(), Some("s2"));
}

// spec: DRAW-021
#[test]
fn pointer_a_line_label_follows_its_line_and_the_shapes_it_is_attached_to() {
    let (mut h, mut d) = plain();
    // a line along y = 150, from the lower edge of the rectangle to that of the ellipse
    tool(&mut h, &mut d, Tool::Line);
    h.drag_w(&mut d, (150.0, 152.0), (505.0, 152.0));
    let line = d.scene.elements.last().unwrap();
    assert_eq!(line.kind, "line");
    assert_eq!(binding_of(line, "startBinding").map(|b| b.0), Some("s1".to_string()));
    assert_eq!(binding_of(line, "endBinding").map(|b| b.0), Some("s4".to_string()));
    let id = line.id.clone();
    // a double click on its middle, which is between the two shapes
    let m = path_middle(&d, &id);
    h.double_click_at_w(&mut d, (m.x, m.y));
    let l = d.ed.editing_text.clone().expect("editing a label of the line");
    assert_eq!(container_of(el(&d, &l)).as_deref(), Some(id.as_str()), "a double click on a line edits a label bound to it");
    d.ed.text_buf = "flows".into();
    h.click_at_w(&mut d, (300.0, 400.0));
    assert!(d.ed.editing_text.is_none());
    h.settle(&mut d);
    let on_middle = |d: &DrawingDoc| {
        let (c, m) = (label_centre(d, &l), path_middle(d, &id));
        assert!((c - m).length() < 1.0, "label {c:?} on the middle of the line {m:?}");
        m
    };
    let before = on_middle(&d);
    // a shape the line is attached to moves: the line follows it, and the label the line
    h.drag_w(&mut d, (430.0, 95.0), (430.0, 295.0));
    assert_eq!(binding_of(el(&d, &id), "endBinding").map(|b| b.0), Some("s4".to_string()));
    let after = on_middle(&d);
    assert!((after - before).length() > 10.0, "the middle moved: {before:?} to {after:?}");
    // Enter on the selected line edits the same label
    h.click_at_w(&mut d, (after.x, after.y));
    assert_eq!(d.ed.selection, std::slice::from_ref(&id));
    h.key(&mut d, egui::Key::Enter, Modifiers::NONE);
    assert_eq!(d.ed.editing_text.as_deref(), Some(l.as_str()));
    h.click_at_w(&mut d, (300.0, 600.0));
    h.settle(&mut d);
    // the line itself moves (which lets go of the shapes that stay)
    h.click_at_w(&mut d, (after.x, after.y));
    assert_eq!(d.ed.selection, std::slice::from_ref(&id));
    // grabbed a quarter along: a drag of the mark in the middle would add a point there (DRAW-066)
    let grab = {
        let l = el(&d, &id);
        let at = |i: usize| Pos2::new((l.x + l.points[i][0]) as f32, (l.y + l.points[i][1]) as f32);
        at(0) + (at(1) - at(0)) * 0.25
    };
    h.drag_w(&mut d, (grab.x, grab.y), (grab.x, grab.y + 120.0));
    let moved = on_middle(&d);
    assert!(near(moved.x as f64, after.x as f64) && near(moved.y as f64, (after.y + 120.0) as f64), "moved with the line: {after:?} to {moved:?}");
    // the eraser takes the label with the line, and undo brings both back
    tool(&mut h, &mut d, Tool::Eraser);
    h.click_at_w(&mut d, (moved.x, moved.y));
    h.settle(&mut d);
    assert!(el(&d, &id).is_deleted && el(&d, &l).is_deleted);
    d.undo();
    h.settle(&mut d);
    assert!(!el(&d, &id).is_deleted && !el(&d, &l).is_deleted);
    on_middle(&d);
}

fn union_of(d: &DrawingDoc, ids: &[&str]) -> Rect {
    ids.iter().map(|i| el(d, i).bounds()).reduce(|a, b| a.union(b)).unwrap()
}

/// Select the elements by id, wait a frame, and drag the corner of their box (`corner` 0..4:
/// top left, top right, bottom left, bottom right) to the world point `to`.
fn drag_box_corner(h: &mut H, d: &mut DrawingDoc, ids: &[&str], corner: usize, to: (f32, f32)) {
    d.ed.selection = ids.iter().map(|s| s.to_string()).collect();
    h.settle(d);
    let u = d.selection_bounds().unwrap().expand(4.0);
    let c = [u.left_top(), u.right_top(), u.left_bottom(), u.right_bottom()][corner];
    h.drag_w(d, (c.x, c.y), to);
}

// spec: DRAW-020
#[test]
fn pointer_multi_each_corner_scales_around_the_opposite_corner() {
    // two shapes, union (40, 40) - (590, 150); a corner dragged to 1.5 times the size
    for corner in 0..4 {
        let (mut h, mut d) = plain();
        let u = union_of(&d, &["s1", "s4"]);
        let (grab, fixed) = [(u.left_top(), u.right_bottom()), (u.right_top(), u.left_bottom()), (u.left_bottom(), u.right_top()), (u.right_bottom(), u.left_top())][corner];
        let to = (fixed.x + (grab.x - fixed.x) * 1.5, fixed.y + (grab.y - fixed.y) * 1.5);
        drag_box_corner(&mut h, &mut d, &["s1", "s4"], corner, to);
        let n = union_of(&d, &["s1", "s4"]);
        assert!(near(n.width() as f64, u.width() as f64 * 1.5) && near(n.height() as f64, u.height() as f64 * 1.5), "corner {corner}: {n:?}");
        let nfixed = [n.right_bottom(), n.left_bottom(), n.right_top(), n.left_top()][corner];
        assert!(near(nfixed.x as f64, fixed.x as f64) && near(nfixed.y as f64, fixed.y as f64), "corner {corner}: the opposite corner stays: {nfixed:?} vs {fixed:?}");
        // each shape scaled in place relative to the box: s1 is 220 wide, s4 170
        assert!(near(el(&d, "s1").width, 330.0) && near(el(&d, "s4").width, 255.0), "{} {}", el(&d, "s1").width, el(&d, "s4").width);
        assert!(near(el(&d, "s1").height, 165.0), "{}", el(&d, "s1").height);
    }
}

// spec: DRAW-020
#[test]
fn pointer_multi_resize_scales_scribble_points_and_text_and_stays_valid_excalidraw() {
    let (mut h, mut d) = scribble_and_text();
    // union (100, 100) - (480, 150): twice as big from the top left
    drag_box_corner(&mut h, &mut d, &["f", "t"], 3, (100.0 + 760.0, 100.0 + 100.0));
    let f = el(&d, "f");
    assert!(near(f.x, 100.0) && near(f.y, 100.0), "{} {}", f.x, f.y);
    assert_eq!(f.points.first(), Some(&[0.0, 0.0]), "points stay relative to x, y");
    assert_points(&d, &[(100.0, 100.0), (200.0, 200.0), (300.0, 100.0)], "the scribble's points double around the fixed corner");
    assert!(near(f.width, 200.0) && near(f.height, 100.0), "{} {}", f.width, f.height);
    let t = el(&d, "t");
    assert!(near(t.font_size.unwrap(), 40.0), "font {:?}", t.font_size);
    assert!(near(t.width, 160.0) && near(t.x, 700.0), "the text is scaled around its centre: {} {}", t.width, t.x);
    // what is written reads back to the same scene
    let back = Scene::parse(&d.file_text().unwrap()).unwrap();
    let bf = back.elements.iter().find(|e| e.id == "f").unwrap();
    assert_eq!(bf.points, f.points);
    assert!(near(bf.x, f.x) && near(bf.width, f.width));
    d.undo();
    assert_points(&d, &[(100.0, 100.0), (150.0, 150.0), (200.0, 100.0)], "one undo takes the whole resize back");
    assert!(near(el(&d, "t").font_size.unwrap(), 20.0));
}

// spec: DRAW-020
#[test]
fn pointer_multi_resize_scales_lines_with_the_shapes_and_frees_outside_ends() {
    let (mut h, mut d) = plain();
    // s1 and the arrow s3 (start on s1, end on s4, which is not selected); double the size
    let u = union_of(&d, &["s1", "s3"]);
    drag_box_corner(&mut h, &mut d, &["s1", "s3"], 3, (u.min.x + u.width() * 2.0, u.min.y + u.height() * 2.0));
    assert!(near(el(&d, "s1").width, 440.0), "{}", el(&d, "s1").width);
    assert!(binding_of(el(&d, "s3"), "startBinding").is_some(), "the end on a selected shape stays attached");
    assert!(binding_of(el(&d, "s3"), "endBinding").is_none(), "the end on a shape outside the selection let go");
    let a = el(&d, "s3");
    assert!(a.points.len() == 2 && near(a.points[0][0], 0.0), "{:?}", a.points);
    assert!(near(el(&d, "s4").x, 420.0), "the shape outside is untouched");
}

// spec: DRAW-020
#[test]
fn pointer_multi_resize_mirrors_past_the_opposite_corner_and_keeps_a_minimum_size() {
    let (mut h, mut d) = scribble_and_text();
    // bottom right corner dragged over the top left one: mirrored, still positive sizes
    drag_box_corner(&mut h, &mut d, &["f", "t"], 3, (100.0 - 380.0, 100.0 - 50.0));
    let u = union_of(&d, &["f", "t"]);
    assert!(near(u.min.x as f64, -280.0) && near(u.max.x as f64, 100.0) && near(u.max.y as f64, 100.0), "{u:?}");
    assert!(el(&d, "t").x < el(&d, "f").x, "the left-to-right order is turned over");
    assert!(el(&d, "t").width > 0.0 && el(&d, "t").height > 0.0);
    // dragging onto the fixed corner leaves a box of at least 4 x 4 and no NaN
    let (mut h, mut d) = scribble_and_text();
    drag_box_corner(&mut h, &mut d, &["f", "t"], 3, (100.0, 100.0));
    let u = union_of(&d, &["f", "t"]);
    assert!(u.width() >= 3.9 && u.height() >= 3.9, "{u:?}");
    assert!(el(&d, "f").points.iter().all(|p| p[0].is_finite() && p[1].is_finite()));
}

// spec: DRAW-037, DRAW-003
#[test]
fn draw_037_a_dragged_arrow_takes_the_ports_and_follows_the_moved_device() {
    use crate::drawing::board::write_label as write;
    use crate::shapes::label::{DeviceLabel, Label, PortLabel};
    use crate::shapes::{Cables, Dir};
    let mut h = H::new();
    let mut d = DrawingDoc::new(PathBuf::from("ui.excalidraw"), "");
    let mut ports = Vec::new();
    let mut bodies = Vec::new();
    // two devices 120 by 80 with one port each, facing each other
    for (group, x, port_x) in [("g1", 40.0, 154.0), ("g2", 340.0, 334.0)] {
        let body = Label::Device(DeviceLabel { device: "demo/box".into(), article: None, set: "1".into(), origin: None, maker: None, maker_url: None, details: None, object: None });
        let port = Label::Port(PortLabel { port: "p".into(), label: None, kinds: vec!["hdmi".into()], dir: Dir::Both, cables: Cables::One, protocol: None, slot: None, object: None });
        for (kind, at, size, label) in [("rectangle", (x, 40.0), (120.0, 80.0), body), ("ellipse", (port_x, 74.0), (12.0, 12.0), port)] {
            let mut e = d.new_element(kind, Pos2::new(at.0, at.1));
            (e.width, e.height) = size;
            e.background_color = "#ffffff".into();
            e.fill_style = "solid".into();
            e.extra.insert("groupIds".into(), serde_json::json!([group]));
            assert!(write(&mut e, &label));
            let list = if kind == "ellipse" { &mut ports } else { &mut bodies };
            list.push(e.id.clone());
            d.scene.elements.push(e);
        }
    }
    h.settle(&mut d);
    d.ed.tool = Tool::Arrow;
    h.drag_w(&mut d, (150.0, 85.0), (350.0, 85.0));
    let cable = d.scene.live().find(|e| e.kind == "arrow").expect("an arrow was drawn").id.clone();
    let bound = |d: &DrawingDoc, key: &str| el(d, &cable).extra[key]["elementId"].clone();
    assert_eq!((bound(&d, "startBinding"), bound(&d, "endBinding")), (serde_json::json!(ports[0]), serde_json::json!(ports[1])));
    let end = |d: &DrawingDoc| {
        let e = el(d, &cable);
        let p = e.points[e.points.len() - 1];
        (e.x + p[0], e.y + p[1])
    };
    assert!(near(end(&d).0, 334.0) && near(end(&d).1, 80.0), "{:?}", end(&d));
    // drag the second device down: its body takes the whole group, and the cable goes along
    d.ed.tool = Tool::Select;
    d.ed.selection.clear();
    h.drag_w(&mut d, (430.0, 60.0), (430.0, 160.0));
    assert!(near(el(&d, &bodies[1]).y, 140.0), "{}", el(&d, &bodies[1]).y);
    assert!(near(end(&d).0, 334.0) && near(end(&d).1, 180.0), "{:?}", end(&d));
}
