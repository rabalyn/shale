//! The view zoomed out of an open drawing (DRAW-057): what is painted in place of what, how much is worked out, and that nothing is
//! written by it.

use super::*;
use crate::diagram_canvas::View;
use crate::draw_editor::Document;
use crate::drawing::shape_insert::SetRef;
use crate::drawing::ui_tests::H;
use crate::shapes::tint;
use crate::shapes::{picture_named, shape_file, Origin, Shape as LibraryShape, Way};
use egui::{Event, Modifiers, PointerButton};

fn ctx() -> egui::Context {
    let ctx = egui::Context::default();
    crate::theme::install_fonts(&ctx);
    let mut out = ctx.run_ui(Default::default(), |_| {});
    out.textures_delta.clear();
    ctx
}

fn shape(way: Way, picture: bool) -> LibraryShape {
    let text = r#"format = 1
name = "Demo matrix switcher"
url = "https://example.com/m"
source = "made up"
[[variants]]
article = "M-1"
[[ports]]
id = "in"
kind = "hdmi"
dir = "in"
side = "left"
label = "HDMI in"
[[ports]]
id = "out"
kind = "hdmi"
dir = "out"
side = "right"
label = "Output"
"#;
    let mut shape = shape_file(text, "demo/box/m".into()).unwrap().shape;
    shape.way = way;
    if picture {
        shape.picture = picture_named("display");
    }
    shape
}

/// A drawing with a device of `shape` at each of `places`.
fn drawing(ctx: &egui::Context, shape: &LibraryShape, places: &[f32]) -> DrawingDoc {
    let mut d = DrawingDoc::new(PathBuf::from("a.excalidraw"), "");
    for &x in places {
        d.insert_shape(ctx, shape, &SetRef { origin: &Origin::Vault, version: "1" }, None, Pos2::new(x, 0.0)).unwrap();
    }
    d.ed.selection.clear();
    d
}

fn look(d: &mut DrawingDoc, ctx: &egui::Context, zoom: f32, clip: Rect) {
    d.refresh_far(ctx, &View { origin: Pos2::ZERO, offset: Vec2::ZERO, zoom }, clip);
}

fn all() -> Rect {
    Rect::from_min_max(Pos2::new(-1e6, -1e6), Pos2::new(1e6, 1e6))
}

/// What is painted, as the painter asks for it.
fn painted(d: &DrawingDoc) -> Vec<Element> {
    d.scene.shown().flat_map(|e| instead(d.far.seen(), e).to_vec()).collect()
}

/// The bodies of the devices as painted, in their order.
fn bodies(d: &DrawingDoc) -> Vec<Element> {
    let ids: Vec<String> = d.reading().board.pages[0].devices.iter().map(|device| device.handle.raw().to_string()).collect();
    ids.iter().map(|id| painted(d).into_iter().find(|e| e.id == *id).unwrap()).collect()
}

fn colours(d: &DrawingDoc) -> Vec<String> {
    bodies(d).into_iter().map(|e| e.background_color).collect()
}

fn words(d: &DrawingDoc) -> Vec<String> {
    painted(d).iter().filter(|e| e.kind == "text").filter_map(|e| e.text.clone()).collect()
}

fn scene_text(d: &DrawingDoc) -> String {
    serde_json::to_string(&d.scene).unwrap()
}

// spec: DRAW-057
#[test]
fn draw_057_far_away_a_device_shows_its_picture_and_name_large_and_nothing_is_written() {
    let ctx = ctx();
    let mut d = drawing(&ctx, &shape(Way::Sink, true), &[0.0]);
    let svg = |d: &DrawingDoc| crate::site_export::svg::scene_svg(&d.scene, &Default::default(), &|_| None);
    let (before, history, export) = (scene_text(&d), d.history(), svg(&d));
    assert!(export.is_some());
    look(&mut d, &ctx, 1.0, all());
    assert!(d.far.seen().is_empty(), "near: as the file says");
    look(&mut d, &ctx, 0.25, all());
    let shown = words(&d);
    assert_eq!(shown.len(), 1, "only the name: {shown:?}");
    assert_eq!(shown[0].replace('\n', " "), "Demo matrix switcher");
    let name = painted(&d).into_iter().find(|e| e.kind == "text").unwrap();
    assert!(name.letter_size() > 14.0, "larger than the port texts were: {}", name.letter_size());
    // the picture and the mark are still there, the dots too
    let count = |d: &DrawingDoc| painted(d).iter().filter(|e| e.kind != "text").count();
    let strokes = count(&d);
    look(&mut d, &ctx, 1.0, all());
    // the lines of the headings aside (none here), as many shapes as near
    assert_eq!(count(&d), strokes);
    look(&mut d, &ctx, 0.05, all());
    assert_eq!(scene_text(&d), before, "the file, the clicks and the export are as before");
    assert_eq!(d.history(), history);
    assert_eq!(svg(&d), export);
}

// spec: DRAW-057
#[test]
fn draw_057_a_device_is_laid_out_once_and_only_when_it_is_in_view() {
    let ctx = ctx();
    let mut d = drawing(&ctx, &shape(Way::Sink, true), &[0.0, 5000.0]);
    let left = Rect::from_min_max(Pos2::new(-200.0, -200.0), Pos2::new(200.0, 200.0));
    look(&mut d, &ctx, 0.25, left);
    assert_eq!(d.far.laid_out, 1);
    look(&mut d, &ctx, 0.25, left);
    look(&mut d, &ctx, 0.2, left);
    assert_eq!(d.far.laid_out, 1, "kept while the drawing is the same");
    look(&mut d, &ctx, 0.2, all());
    assert_eq!(d.far.laid_out, 2);
    d.changed();
    look(&mut d, &ctx, 0.2, all());
    assert_eq!(d.far.laid_out, 4, "another state of the drawing");
}

// spec: DRAW-057
#[test]
fn draw_057_a_device_whose_text_is_being_typed_is_shown_as_it_is() {
    let ctx = ctx();
    let mut d = drawing(&ctx, &shape(Way::Sink, true), &[0.0]);
    d.ed.editing_text = d.scene.live().find(|e| e.text.as_deref() == Some("Output (HDMI)")).map(|e| e.id.clone());
    assert!(d.ed.editing_text.is_some());
    look(&mut d, &ctx, 0.25, all());
    assert!(d.far.seen().is_empty());
}

// spec: DRAW-057
#[test]
fn draw_057_a_device_without_a_picture_shows_only_its_name_and_no_picture_is_made_up() {
    let ctx = ctx();
    // as an older drawing has it: no strokes of a picture and no mark
    let mut d = drawing(&ctx, &shape(Way::Both, false), &[0.0]);
    d.scene.elements.retain(|e| !matches!(crate::drawing::board::read_label(e), Some(crate::shapes::label::Label::Text(TextLabel::Picture | TextLabel::Mark))));
    d.changed();
    let before = painted(&d).iter().filter(|e| e.kind != "text").count();
    look(&mut d, &ctx, 0.25, all());
    assert_eq!(words(&d).len(), 1);
    assert_eq!(painted(&d).iter().filter(|e| e.kind != "text").count(), before);
}

/// A right click beside the drawing, and a click on `entry` of its menu.
fn choose_in_the_menu(d: &mut DrawingDoc, entry: &str) {
    let mut h = H::new();
    h.settle(d);
    let at = H::screen(d, Pos2::new(0.0, 300.0));
    h.frame(d, vec![Event::PointerMoved(at)]);
    for pressed in [true, false] {
        h.frame(d, vec![Event::PointerButton { pos: at, button: PointerButton::Secondary, pressed, modifiers: Modifiers::NONE }]);
    }
    h.settle(d);
    h.click(d, entry);
}

// spec: DRAW-057, SHAPE-109
#[test]
fn draw_057_the_switch_takes_the_tints_away_in_the_view_and_the_marks_stay() {
    let ctx = ctx();
    let mut d = drawing(&ctx, &shape(Way::Sink, true), &[0.0]);
    let before = scene_text(&d);
    let strokes = |d: &DrawingDoc| painted(d).len();
    look(&mut d, &ctx, 1.0, all());
    assert_eq!(colours(&d), [tint(Way::Sink)]);
    let with = strokes(&d);
    choose_in_the_menu(&mut d, "menu:SignalTints");
    assert_eq!((d.take_tint_choice(), d.take_tint_choice()), (Some(false), None));
    look(&mut d, &ctx, 1.0, all());
    assert_eq!(colours(&d), [tint(Way::Both)]);
    assert_eq!(strokes(&d), with);
    assert_eq!(scene_text(&d), before);
}

// spec: DRAW-057, SHAPE-109
#[test]
fn draw_057_a_device_that_can_be_either_has_the_mark_and_tint_of_its_cables_in_the_view_only() {
    let ctx = ctx();
    let mut d = drawing(&ctx, &shape(Way::Both, true), &[0.0, 800.0]);
    look(&mut d, &ctx, 1.0, all());
    assert!(d.far.seen().is_empty(), "without cables it is neutral");
    let port = |d: &DrawingDoc, id: &str, n: usize| d.reading().board.pages[0].devices[n].ports.iter().find(|p| p.id.port == id).unwrap().handle.raw().to_string();
    let (from, to) = (port(&d, "out", 0), port(&d, "in", 1));
    let mut cable = d.new_element("arrow", Pos2::ZERO);
    cable.points = vec![[0.0, 0.0], [100.0, 0.0]];
    for (end, id) in [("startBinding", from), ("endBinding", to)] {
        cable.extra.insert(end.into(), serde_json::json!({"elementId": id, "focus": 0, "gap": 0}));
    }
    d.scene.elements.push(cable);
    d.changed();
    let (before, count) = (scene_text(&d), d.scene.live().count());
    look(&mut d, &ctx, 1.0, all());
    let shown = painted(&d);
    assert_eq!(shown.len(), count + 2, "a mark for each");
    assert_eq!(colours(&d), [tint(Way::Source), tint(Way::Sink)]);
    d.toggle_signal_tints();
    look(&mut d, &ctx, 0.25, all());
    let shown = painted(&d);
    assert_eq!(colours(&d), [tint(Way::Both), tint(Way::Both)]);
    assert_eq!(shown.iter().filter(|e| e.kind == "text").count(), 2);
    assert_eq!(scene_text(&d), before);
}

// spec: DRAW-057, DRAW-051, DRAW-056
#[test]
fn draw_057_the_cable_colours_on_the_tints() {
    use crate::diagram_canvas::{dark_variant, parse_color};
    use crate::shapes::{cable_palette, HUE_DEFAULTS};
    // each cable's own colours and the shades of the hues; a cable only touches a tint at a port or crosses it, so 2 to 1 is the floor
    let mut low = Vec::new();
    for way in [Way::Source, Way::Between, Way::Sink, Way::Support, Way::Both] {
        let fill = parse_color(tint(way)).unwrap();
        for (place, [light, dark]) in cable_palette(&HUE_DEFAULTS).into_iter().enumerate() {
            for (on_dark, fill, [r, g, b]) in [(false, fill, light), (true, dark_variant(fill), dark)] {
                let ratio = crate::themes::contrast(Color32::from_rgb(r, g, b), fill);
                if ratio < 2.0 {
                    low.push((on_dark, way as usize, place, ratio));
                }
            }
        }
    }
    assert!(low.is_empty(), "under 2 to 1 (dark canvas, way, place in the palette, contrast): {low:?}");
}
