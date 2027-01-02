//! Resizing a device or a picture with the pointer keeps its proportions, and a device resized freely stays a device (DRAW-054).
//! (A child module of `drawing::ui_tests`, which has the harness.)

use super::*;
use crate::diagram_canvas::resize_corners;
use crate::drawing::board::{read_board, read_label};
use crate::drawing::shape_insert::SetRef;
use crate::shapes::label::{Label, TextLabel};
use crate::shapes::{shape_file, Origin};

const CROSSPOINT: &str = "/dtp-crosspoint-84-4k";
const SWITCH: &str = "/switch-8";
const FRAME: &str = "/xtp-ii-crosspoint-1600";

fn put(h: &H, d: &mut DrawingDoc, shape: &str, at: Pos2) -> Vec<String> {
    let catalogue = crate::shapes::shipped();
    let (set, shape) = catalogue.sets.iter().flat_map(|set| set.families.iter().flat_map(move |f| f.shapes.iter().map(move |s| (set, s)))).find(|(_, s)| s.id.ends_with(shape)).expect("a shipped shape");
    d.insert_shape(&h.ctx, shape, &SetRef { origin: &set.origin, version: &set.version }, None, at).unwrap();
    d.ed.selection.clone()
}

fn element(d: &mut DrawingDoc, kind: &str, x: f64, y: f64, w: f64, height: f64) -> String {
    let mut e = d.new_element(kind, Pos2::new(x as f32, y as f32));
    (e.width, e.height) = (w, height);
    let id = e.id.clone();
    d.scene.elements.push(e);
    id
}

/// An empty drawing with `make`'s elements, all of them in view and selected.
fn drawing(make: impl FnOnce(&H, &mut DrawingDoc) -> Vec<String>) -> (H, DrawingDoc) {
    let mut h = H::new();
    let mut d = DrawingDoc::new(PathBuf::from("resize.excalidraw"), "");
    h.settle(&mut d);
    let ids = make(&h, &mut d);
    let all = box_of(&d, &ids);
    let zoom = (600.0 / all.width()).min(600.0 / all.height()).min(1.0);
    d.ed.camera.zoom = zoom;
    d.ed.camera.offset = Vec2::new(350.0, 250.0) / zoom - all.min.to_vec2();
    d.ed.selection = ids;
    h.settle(&mut d);
    (h, d)
}

fn box_of(d: &DrawingDoc, ids: &[String]) -> Rect {
    d.scene.live().filter(|e| ids.contains(&e.id)).map(Element::bounds).fold(Rect::NOTHING, Rect::union)
}

/// The press point on corner `n` of the selection (top left, top right, bottom left, bottom right) and the pointer that asks for
/// the factors `kx`, `ky` there.
fn grip(d: &DrawingDoc, n: usize, kx: f32, ky: f32) -> (Pos2, Pos2) {
    let b = box_of(d, &d.ed.selection);
    let (corner, anchor) = resize_corners(b, d.ed.camera.zoom)[n];
    let far = b.min + b.max.to_vec2() - anchor.to_vec2();
    let to = anchor + (far - anchor) * Vec2::new(kx, ky);
    (H::screen(d, corner), H::screen(d, to))
}

fn resize(h: &mut H, d: &mut DrawingDoc, n: usize, kx: f32, ky: f32) {
    let (from, to) = grip(d, n, kx, ky);
    h.drag(d, from, to);
}

/// The bodies of the devices, with what reading the board says of each.
fn bodies(d: &DrawingDoc) -> Vec<Rect> {
    let read = read_board(&d.scene);
    read.board.pages[0].devices.iter().map(|v| Rect::from_min_size(Pos2::new(v.area.x, v.area.y), Vec2::new(v.area.w, v.area.h))).collect()
}

/// The devices as their shapes and port ids, and the cables that join them.
fn read(d: &DrawingDoc) -> String {
    let read = read_board(&d.scene);
    let page = &read.board.pages[0];
    let devices: Vec<String> = page.devices.iter().map(|v| format!("{} {:?}", v.shape.shape, v.ports.iter().map(|p| &p.id).collect::<Vec<_>>())).collect();
    format!("{devices:?} {:?} {} loose", page.cables.iter().map(|c| (&c.from, &c.to)).collect::<Vec<_>>(), page.loose.len())
}

fn form(r: Rect) -> f32 {
    r.width() / r.height()
}

/// Every port is round and has its middle on an edge of its body.
fn ports_sit(d: &DrawingDoc) {
    for device in &read_board(&d.scene).board.pages[0].devices {
        let b = Rect::from_min_size(Pos2::new(device.area.x, device.area.y), Vec2::new(device.area.w, device.area.h));
        for p in &device.ports {
            assert!((p.area.w - p.area.h).abs() < 0.01, "a port is round: {:?}", p.area);
            let c = Pos2::new(p.area.x + p.area.w / 2.0, p.area.y + p.area.h / 2.0);
            let off = (c.x - b.min.x).abs().min((c.x - b.max.x).abs()).min((c.y - b.min.y).abs()).min((c.y - b.max.y).abs());
            assert!(off < 0.6, "a port is on its edge: {off}");
        }
    }
}

fn texts_apart(d: &DrawingDoc) {
    let texts: Vec<&Element> = d.scene.live().filter(|e| e.kind == "text").collect();
    for (n, a) in texts.iter().enumerate() {
        for b in &texts[n + 1..] {
            let both = a.bounds().shrink(0.05).intersect(b.bounds().shrink(0.05));
            assert!(!both.is_positive(), "{:?} touches {:?}", a.text, b.text);
        }
    }
}

// spec: DRAW-054
#[test]
fn draw_054_a_device_keeps_its_proportions_from_every_corner_and_shift_frees_it() {
    for n in 0..4 {
        let (mut h, mut d) = drawing(|h, d| put(h, d, SWITCH, Pos2::new(0.0, 0.0)));
        let was = bodies(&d)[0];
        resize(&mut h, &mut d, n, 1.6, 1.1);
        let now = bodies(&d)[0];
        assert!(now.width() > was.width() * 1.4, "corner {n}: {was:?} {now:?}");
        assert!((form(now) - form(was)).abs() < 0.02, "corner {n}: {was:?} {now:?}");
        ports_sit(&d);
    }
    let (mut h, mut d) = drawing(|h, d| put(h, d, SWITCH, Pos2::new(0.0, 0.0)));
    let was = bodies(&d)[0];
    let size = d.scene.live().find_map(|e| e.font_size).unwrap();
    h.mods = Modifiers::SHIFT;
    resize(&mut h, &mut d, 3, 2.0, 1.0);
    let now = bodies(&d)[0];
    assert!(now.width() > was.width() * 1.8 && (now.height() - was.height()).abs() < was.height() * 0.1, "free with Shift: {was:?} {now:?}");
    let after = d.scene.live().find_map(|e| e.font_size).unwrap();
    assert!((after - size).abs() < size * 0.05, "texts follow the smaller factor, so none is stretched: {size} {after}");
    ports_sit(&d);
}

// spec: DRAW-054
#[test]
fn draw_054_the_corner_opposite_the_dragged_one_stays_when_a_device_is_resized_freely() {
    // the ports stick out of the body and grow by the smaller factor only, so the box would creep
    for n in 0..4 {
        for (kx, ky) in [(2.0, 1.0), (1.0, 2.0)] {
            let (mut h, mut d) = drawing(|h, d| put(h, d, SWITCH, Pos2::new(0.0, 0.0)));
            let fixed = |b: Rect| [b.right_bottom(), b.left_bottom(), b.right_top(), b.left_top()][n];
            let was = fixed(box_of(&d, &d.ed.selection));
            h.mods = Modifiers::SHIFT;
            resize(&mut h, &mut d, n, kx, ky);
            let now = fixed(box_of(&d, &d.ed.selection));
            assert!(now.distance(was) < 0.5, "corner {n}, factors {kx} {ky}: {was:?} {now:?}");
        }
    }
}

// spec: DRAW-054
#[test]
fn draw_054_a_picture_keeps_its_proportions_a_shape_is_free_and_one_picture_is_enough_for_all() {
    let (mut h, mut d) = drawing(|_, d| vec![element(d, "image", 0.0, 0.0, 200.0, 100.0)]);
    resize(&mut h, &mut d, 3, 2.0, 1.2);
    let r = box_of(&d, &d.ed.selection);
    assert!((form(r) - 2.0).abs() < 0.02 && r.width() > 380.0, "{r:?}");

    let (mut h, mut d) = drawing(|_, d| vec![element(d, "rectangle", 0.0, 0.0, 200.0, 100.0)]);
    resize(&mut h, &mut d, 3, 2.0, 1.2);
    let r = box_of(&d, &d.ed.selection);
    assert!((r.width() - 400.0).abs() < 8.0 && (r.height() - 120.0).abs() < 8.0, "an ordinary shape is free: {r:?}");
    h.mods = Modifiers::SHIFT;
    let was = form(r);
    resize(&mut h, &mut d, 3, 1.5, 1.0);
    assert!((form(box_of(&d, &d.ed.selection)) - was).abs() < 0.05, "and keeps them with Shift");

    let mixed = |_: &H, d: &mut DrawingDoc| vec![element(d, "rectangle", 0.0, 0.0, 100.0, 100.0), element(d, "image", 200.0, 0.0, 100.0, 100.0)];
    let (mut h, mut d) = drawing(mixed);
    resize(&mut h, &mut d, 3, 2.0, 1.0);
    for e in d.scene.live() {
        assert!((e.width - e.height).abs() < 0.5 && e.width > 180.0, "{} {} {}", e.kind, e.width, e.height);
    }
}

// spec: DRAW-054
#[test]
fn draw_054_shift_pressed_or_let_go_during_the_drag_changes_the_resize_at_once() {
    let (mut h, mut d) = drawing(|h, d| put(h, d, SWITCH, Pos2::new(0.0, 0.0)));
    let was = bodies(&d)[0];
    let (from, to) = grip(&d, 3, 2.0, 1.0);
    h.frame(&mut d, vec![Event::PointerMoved(from)]);
    h.frame(&mut d, vec![H::button(from, PointerButton::Primary, true, Modifiers::NONE)]);
    for k in 1..=6 {
        h.frame(&mut d, vec![Event::PointerMoved(from + (to - from) * (k as f32 / 6.0))]);
    }
    assert!((form(bodies(&d)[0]) - form(was)).abs() < 0.02);
    h.mods = Modifiers::SHIFT;
    h.frame(&mut d, vec![]);
    assert!(form(bodies(&d)[0]) > form(was) * 1.5, "free while Shift is held: {:?}", bodies(&d)[0]);
    h.mods = Modifiers::NONE;
    h.frame(&mut d, vec![]);
    assert!((form(bodies(&d)[0]) - form(was)).abs() < 0.02, "and kept again");
    h.frame(&mut d, vec![H::button(to, PointerButton::Primary, false, Modifiers::NONE)]);
}

// spec: DRAW-054
#[test]
fn draw_054_a_device_stops_at_its_least_size_and_is_never_mirrored() {
    for shape in [FRAME, CROSSPOINT, SWITCH] {
        let (mut h, mut d) = drawing(|h, d| put(h, d, shape, Pos2::new(0.0, 0.0)));
        let (was, around) = (bodies(&d)[0], box_of(&d, &d.ed.selection));
        texts_apart(&d);
        // past the opposite corner
        resize(&mut h, &mut d, 3, -0.5, -0.5);
        let now = bodies(&d)[0];
        let smallest = d.scene.live().filter_map(|e| e.font_size).fold(f64::INFINITY, f64::min);
        assert!((smallest - 4.0).abs() < 0.05, "{shape}: {smallest}");
        assert!(now.width() > 0.0 && now.width() < was.width() / 2.0, "{shape}: {was:?} {now:?}");
        assert!((form(now) - form(was)).abs() < 0.05, "{shape}: {was:?} {now:?}");
        // the corner of the whole device, the mark on the body included, stays
        assert!((box_of(&d, &d.ed.selection).min - around.min).length() < 8.0, "{shape}: the far corner stays, nothing is mirrored: {was:?} {now:?}");
        texts_apart(&d);
        ports_sit(&d);
    }
}

// spec: DRAW-054
#[test]
fn draw_054_a_resized_device_keeps_its_cables_and_reads_as_before_and_one_undo_gives_the_bytes_back() {
    let (mut h, mut d) = drawing(|h, d| {
        let mut ids = put(h, d, SWITCH, Pos2::new(0.0, 0.0));
        ids.extend(put(h, d, CROSSPOINT, Pos2::new(900.0, 0.0)));
        ids
    });
    let dot = |d: &DrawingDoc, device: usize| {
        let a = read_board(&d.scene).board.pages[0].devices[device].ports[0].area;
        H::screen(d, Pos2::new(a.x + a.w / 2.0, a.y + a.h / 2.0))
    };
    let (from, to) = (dot(&d, 0), dot(&d, 1));
    d.ed.selection.clear();
    d.ed.tool = Tool::Arrow;
    h.settle(&mut d);
    h.drag(&mut d, from, to);
    let arrow = d.scene.live().find(|e| e.kind == "arrow").unwrap().id.clone();
    d.ed.tool = Tool::Select;
    d.ed.selection = d.scene.live().map(|e| e.id.clone()).collect();
    h.settle(&mut d);
    let (bytes, before) = (d.scene.to_json(), read(&d));
    resize(&mut h, &mut d, 3, 1.5, 1.5);
    assert_ne!(d.scene.to_json(), bytes);
    assert_eq!(read(&d), before, "the same devices, ports and cables");
    ports_sit(&d);
    let line = d.scene.live().find(|e| e.id == arrow).unwrap();
    let start = Pos2::new((line.x + line.points[0][0]) as f32, (line.y + line.points[0][1]) as f32);
    let a = read_board(&d.scene).board.pages[0].devices[0].ports[0].area;
    assert!(start.distance(Pos2::new(a.x + a.w / 2.0, a.y + a.h / 2.0)) < a.w, "the cable is still at its port: {start:?} {a:?}");
    h.key(&mut d, Key::Z, Modifiers::COMMAND);
    assert_eq!(d.scene.to_json(), bytes);
}

// spec: DRAW-054, DRAW-055
#[test]
fn draw_054_a_part_of_a_device_one_has_gone_into_is_not_resized() {
    let (mut h, mut d) = drawing(|h, d| put(h, d, SWITCH, Pos2::new(0.0, 0.0)));
    let body = read_board(&d.scene).board.pages[0].devices[0].handle.raw().to_string();
    d.ed.selection = vec![body.clone()];
    h.settle(&mut d);
    let was = serde_json::to_string(&d.scene).unwrap();
    resize(&mut h, &mut d, 3, 2.0, 1.0);
    assert_eq!(serde_json::to_string(&d.scene).unwrap(), was);
    assert_eq!(d.ed.selection, [body]);
}

// spec: DRAW-054, SHAPE-110
#[test]
fn draw_054_a_freely_resized_device_keeps_the_form_of_its_picture_clear_of_ports_and_texts() {
    let of = |d: &DrawingDoc, mark: bool| -> Vec<Element> {
        let part = if mark { TextLabel::Mark } else { TextLabel::Picture };
        d.scene.live().filter(|e| read_label(e) == Some(Label::Text(part.clone()))).cloned().collect()
    };
    let around = |d: &DrawingDoc| of(d, false).iter().map(Element::bounds).fold(Rect::NOTHING, Rect::union);
    // wider only, higher only, and smaller by unlike factors
    for (kx, ky) in [(2.0, 1.0), (1.0, 2.0), (0.8, 0.6)] {
        let (mut h, mut d) = drawing(|h, d| put(h, d, SWITCH, Pos2::new(0.0, 0.0)));
        let was = around(&d);
        h.mods = Modifiers::SHIFT;
        resize(&mut h, &mut d, 3, kx, ky);
        let (now, body) = (around(&d), bodies(&d)[0]);
        assert!((form(now) - form(was)).abs() < 0.02 * form(was), "{kx} {ky}: {was:?} {now:?}");
        assert!(body.contains_rect(now), "{kx} {ky}: {body:?} {now:?}");
        for e in d.scene.live().filter(|e| e.kind == "text" || matches!(read_label(e), Some(Label::Port(_) | Label::Text(TextLabel::Run { .. })))) {
            assert!(!now.intersect(e.bounds()).is_positive(), "{kx} {ky}: the picture meets {:?}", e.text);
        }
        let marks = of(&d, true);
        assert!(marks.len() == 1 && (marks[0].bounds().center() - body.min).length() < 0.6, "{kx} {ky}: the mark at its corner");
        ports_sit(&d);
    }
}

/// A wide device with a run of twelve ports on `side`, inserted and all of it selected.
fn with_run(side: &'static str) -> (H, DrawingDoc) {
    let ports: String = (1..=12).map(|n| format!("[[ports]]\nid = \"p{n}\"\nkind = \"hdmi\"\ndir = \"in\"\nside = \"{side}\"\nlabel = \"In {n}\"\n")).collect();
    let shape = shape_file(&format!("format = 1\nname = \"Run\"\n{ports}"), "demo/box/run".into()).unwrap().shape;
    drawing(|h, d| {
        d.insert_shape(&h.ctx, &shape, &SetRef { origin: &Origin::Vault, version: "1" }, None, Pos2::ZERO).unwrap();
        d.ed.selection.clone()
    })
}

/// The heading of the run, its line, and the middles of the dots of its first and last port.
fn run_of(d: &DrawingDoc) -> (Rect, Rect, Pos2, Pos2) {
    let run = Label::Text(TextLabel::Run { port: "p1".into(), slot: None });
    let part = |kind: &str| d.scene.live().find(|e| e.kind == kind && read_label(e) == Some(run.clone())).expect("a part of the run").bounds();
    let dot = |id: &str| d.scene.live().find(|e| matches!(read_label(e), Some(Label::Port(p)) if p.port == id)).expect("a dot").bounds().center();
    (part("text"), part("line"), dot("p1"), dot("p12"))
}

// spec: DRAW-054, SHAPE-102
#[test]
fn draw_054_the_heading_and_line_of_a_run_on_the_top_or_bottom_stay_over_it_when_the_width_changes() {
    for side in ["top", "bottom"] {
        for kx in [2.0, 0.6] {
            let (mut h, mut d) = with_run(side);
            let (_, line, first, last) = run_of(&d);
            let beyond = (first.x - line.min.x, line.max.x - last.x);
            h.mods = Modifiers::SHIFT;
            resize(&mut h, &mut d, 3, kx, 1.0);
            let (heading, line, first, last) = run_of(&d);
            assert!((heading.center().x - (first.x + last.x) / 2.0).abs() < 1.5, "{side} {kx}: {heading:?} {first:?} {last:?}");
            assert!(line.min.x < first.x && line.max.x > last.x, "{side} {kx}: {line:?}");
            assert!((first.x - line.min.x - beyond.0 * kx).abs() < 1.5 && (line.max.x - last.x - beyond.1 * kx).abs() < 1.5, "{side} {kx}: {line:?}");
            let picture = d.scene.live().filter(|e| read_label(e) == Some(Label::Text(TextLabel::Picture))).map(Element::bounds).fold(Rect::NOTHING, Rect::union);
            assert!(picture.is_positive() && !picture.intersects(heading) && !picture.intersects(line), "{side} {kx}: {picture:?} {heading:?} {line:?}");
            ports_sit(&d);
        }
    }
}

// spec: DRAW-054, SHAPE-102
#[test]
fn draw_054_the_heading_of_a_run_on_a_side_stays_with_its_first_port() {
    let (mut h, mut d) = with_run("left");
    let (heading, line, first, _) = run_of(&d);
    h.mods = Modifiers::SHIFT;
    resize(&mut h, &mut d, 3, 2.0, 1.0);
    let (heading_now, line_now, first_now, _) = run_of(&d);
    for (was, now) in [(heading, heading_now), (line, line_now)] {
        assert!(((now.center() - first_now) - (was.center() - first)).length() < 0.6 && (now.width() - was.width()).abs() < 0.6, "{was:?} {now:?}");
    }
}
