use super::path::Spin;
use super::test_pages::{rgb, run, text_box, view1};
use super::text::{galley_offset, largest_run, placement, text_shapes, TextEnv, MAX_FONT_PX};
use super::Look;
use crate::diagram_canvas::View;
use eframe::egui::{self, Color32, FontFamily, Pos2, Shape, Vec2};
use shale_source_protocol as proto;

fn close(a: Pos2, x: f32, y: f32) -> bool {
    (a.x - x).abs() < 0.01 && (a.y - y).abs() < 0.01
}

/// The shapes of the text box in an egui pass.
fn shapes_for(tb: &proto::TextBox, view: View, spin: Spin, opacity: f64) -> Vec<Shape> {
    let ctx = egui::Context::default();
    crate::theme::install_fonts(&ctx);
    let mut out = Vec::new();
    ctx.run_ui(egui::RawInput::default(), |ui| {
        let look = Look::dark();
        let env = TextEnv { painter: ui.painter(), view, look: &look, spin, opacity };
        text_shapes(&env, tb, &mut out);
    })
    .textures_delta
    .clear();
    out
}

fn galley_of(shapes: &[Shape]) -> std::sync::Arc<egui::Galley> {
    match shapes.iter().find_map(|s| if let Shape::Text(t) = s { Some(t.galley.clone()) } else { None }) {
        Some(g) => g,
        None => panic!("a text shape in {shapes:?}"),
    }
}

fn text_shape(shapes: &[Shape]) -> egui::epaint::TextShape {
    match shapes.iter().find_map(|s| if let Shape::Text(t) = s { Some(t.clone()) } else { None }) {
        Some(t) => t,
        None => panic!("a text shape in {shapes:?}"),
    }
}

// spec: EXT-373
#[test]
fn ext_373_the_lines_sit_in_the_box_by_the_alignment_and_a_larger_text_overflows_evenly() {
    let mut tb = text_box([100.0, 100.0, 200.0, 60.0], "x", 12.0);
    let place = |tb: &proto::TextBox, h: f32| placement(tb, &view1(), &Spin::none(), h);
    tb.align = proto::TextAlign::Start;
    tb.valign = proto::VerticalAlign::Top;
    let (pos, angle) = place(&tb, 20.0);
    assert!(close(pos, 100.0, 100.0) && angle == 0.0, "{pos:?}");
    tb.align = proto::TextAlign::Center;
    tb.valign = proto::VerticalAlign::Middle;
    assert!(close(place(&tb, 20.0).0, 200.0, 120.0));
    tb.align = proto::TextAlign::End;
    tb.valign = proto::VerticalAlign::Bottom;
    assert!(close(place(&tb, 20.0).0, 300.0, 140.0));
    tb.valign = proto::VerticalAlign::Middle;
    assert!(close(place(&tb, 100.0).0, 300.0, 80.0), "a text 100 high in a box of 60 reaches 20 above it and 20 below");
    tb.align = proto::TextAlign::Other("justify".into());
    tb.valign = proto::VerticalAlign::Other("baseline".into());
    assert!(close(place(&tb, 20.0).0, 200.0, 120.0), "an unknown alignment is the centre and the middle");
    assert_eq!(galley_offset(&proto::TextAlign::Start, &proto::VerticalAlign::Top, Vec2::new(10.0, 10.0), 4.0), Vec2::new(-5.0, -5.0));
}

// spec: EXT-373
#[test]
fn ext_373_a_text_turns_about_the_centre_of_its_box_by_its_own_rotation_and_the_items() {
    let mut tb = text_box([100.0, 100.0, 200.0, 60.0], "x", 12.0);
    tb.align = proto::TextAlign::Start;
    tb.valign = proto::VerticalAlign::Top;
    tb.rotation = 90.0;
    let (pos, angle) = placement(&tb, &view1(), &Spin::none(), 20.0);
    assert!(close(pos, 230.0, 30.0), "the corner (-100, -30) from the centre (200, 130) turned a quarter clockwise: {pos:?}");
    assert!((angle - std::f32::consts::FRAC_PI_2).abs() < 1e-5);
    // the item turns the centre of the box about its own centre, and adds its angle
    tb.rotation = 0.0;
    let item = Spin::new(Pos2::ZERO, 90.0);
    let (pos, angle) = placement(&tb, &view1(), &item, 20.0);
    assert!(close(pos, -100.0, 100.0), "the centre goes to (-130, 200), the corner is 30 right and 100 up from it: {pos:?}");
    assert!((angle - std::f32::consts::FRAC_PI_2).abs() < 1e-5);
    tb.rotation = 90.0;
    assert!((placement(&tb, &view1(), &item, 20.0).1 - std::f32::consts::PI).abs() < 1e-5, "the angles add");
    // the zoom and the origin of the view scale the box and move the centre
    let zoomed = View { origin: Pos2::new(10.0, 10.0), offset: Vec2::ZERO, zoom: 2.0 };
    tb.rotation = 0.0;
    assert!(close(placement(&tb, &zoomed, &Spin::none(), 40.0).0, 210.0, 210.0));
}

// spec: EXT-373
#[test]
fn ext_373_the_galley_is_where_the_placement_says_and_turned_about_its_own_origin() {
    let mut tb = text_box([100.0, 100.0, 200.0, 60.0], "Hello", 14.0);
    tb.rotation = 90.0;
    let shapes = shapes_for(&tb, view1(), Spin::none(), 1.0);
    let t = text_shape(&shapes);
    let h = t.galley.rect.height();
    assert!(h > 5.0, "a laid-out row has a height: {h}");
    assert!((t.angle - std::f32::consts::FRAC_PI_2).abs() < 1e-5);
    assert!(close(t.pos, 200.0 + h / 2.0, 130.0), "the middle of a turned text stays on the centre of the box: {:?}", t.pos);
    assert!(t.galley.rect.center().x.abs() < 1.0, "a centred galley has its origin in the middle: {:?}", t.galley.rect);
    assert_eq!(t.galley.job.text, "Hello");
}

// spec: EXT-373
#[test]
fn ext_373_a_text_under_three_pixels_is_not_painted_and_zoom_counts() {
    let small = text_box([0.0, 0.0, 100.0, 20.0], "tiny", 2.0);
    assert!(shapes_for(&small, view1(), Spin::none(), 1.0).is_empty());
    assert_eq!(shapes_for(&small, View { origin: Pos2::ZERO, offset: Vec2::ZERO, zoom: 2.0 }, Spin::none(), 1.0).len(), 1, "at zoom 2 it is 4 pixels");
    assert_eq!(shapes_for(&text_box([0.0, 0.0, 100.0, 20.0], "ok", 3.0), view1(), Spin::none(), 1.0).len(), 1);
    assert!(shapes_for(&text_box([0.0, 0.0, 100.0, 20.0], "", 12.0), view1(), Spin::none(), 1.0).is_empty(), "no text, no shape");
    let mut mixed = text_box([0.0, 0.0, 100.0, 20.0], "big", 12.0);
    mixed.runs.insert(0, run("s", 1.0));
    assert_eq!(shapes_for(&mixed, view1(), Spin::none(), 1.0).len(), 1, "the largest run counts");
    assert_eq!(largest_run(&mixed), 12.0);
}

// spec: EXT-373
#[test]
fn ext_373_line_breaks_are_rows_a_tab_is_four_spaces_and_wrap_follows_the_width_of_the_box() {
    let rows = |tb: &proto::TextBox| galley_of(&shapes_for(tb, view1(), Spin::none(), 1.0)).rows.len();
    assert_eq!(rows(&text_box([0.0, 0.0, 300.0, 50.0], "one\ntwo\nthree", 14.0)), 3);
    let mut tb = text_box([0.0, 0.0, 60.0, 50.0], "alpha beta gamma delta epsilon", 14.0);
    assert_eq!(rows(&tb), 1, "no wrap, one row however wide");
    tb.wrap = true;
    assert!(rows(&tb) > 2, "wrapped at the box width: {}", rows(&tb));
    let tabbed = text_box([0.0, 0.0, 300.0, 50.0], "a\tb", 14.0);
    assert_eq!(galley_of(&shapes_for(&tabbed, view1(), Spin::none(), 1.0)).job.text, "a    b");
}

// spec: EXT-373
#[test]
fn ext_373_the_runs_keep_their_look_size_colour_and_the_opacity_of_the_item() {
    let mut tb = text_box([0.0, 0.0, 300.0, 50.0], "", 10.0);
    let mut bold = run("B", 10.0);
    bold.bold = true;
    let mut italic = run("I", 10.0);
    italic.italic = true;
    italic.underline = true;
    let mut mono = run("M", 10.0);
    mono.mono = true;
    mono.strike = true;
    let mut red = run("R", 10.0);
    red.paint = Some(rgb(255, 0, 0));
    tb.runs = vec![run("P", 10.0), bold, italic, mono, red];
    let g = galley_of(&shapes_for(&tb, View { origin: Pos2::ZERO, offset: Vec2::ZERO, zoom: 2.0 }, Spin::none(), 1.0));
    let f = |i: usize| g.job.sections[i].format.clone();
    assert_eq!(g.job.sections.len(), 5);
    assert_eq!(f(0).font_id.size, 20.0, "the size is the size of the run times the zoom");
    assert_eq!(f(0).color, Look::dark().text, "no colour is the colour of the role text");
    assert!(crate::fonts::is_shale_bold(&f(1).font_id.family) && f(1).extra_letter_spacing == 0.0 && !f(1).italics, "bold is the bold face");
    assert!(f(2).italics && f(2).underline.width > 0.0 && f(2).strikethrough.width == 0.0);
    assert_eq!(f(3).font_id.family, FontFamily::Monospace);
    assert!(f(3).strikethrough.width > 0.0);
    assert_eq!(f(4).color, Color32::from_rgb(255, 0, 0));
    let faded = galley_of(&shapes_for(&tb, view1(), Spin::none(), 0.5));
    assert_eq!(faded.job.sections[4].format.color, Color32::from_rgb(255, 0, 0).gamma_multiply(0.5));
    let mut huge = text_box([0.0, 0.0, 300.0, 50.0], "H", 10_000.0);
    huge.wrap = true;
    assert_eq!(galley_of(&shapes_for(&huge, view1(), Spin::none(), 1.0)).job.sections[0].format.font_id.size, MAX_FONT_PX, "the size handed to the fonts is capped");
}

// spec: EXT-373
#[test]
fn ext_373_a_background_is_painted_behind_the_laid_out_text_only_and_turns_with_it() {
    let mut tb = text_box([100.0, 100.0, 400.0, 60.0], "label", 14.0);
    tb.background = Some(rgb(10, 200, 30));
    let shapes = shapes_for(&tb, view1(), Spin::none(), 1.0);
    assert_eq!(shapes.len(), 2, "the background, then the text");
    let Shape::Path(bg) = &shapes[0] else { panic!("a polygon first") };
    assert_eq!(bg.fill, Color32::from_rgb(10, 200, 30));
    let (min_x, max_x) = bg.points.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| (lo.min(p.x), hi.max(p.x)));
    assert!(max_x - min_x < 150.0, "it hugs the text, not the 400 wide box: {}", max_x - min_x);
    assert!((min_x + max_x) / 2.0 > 290.0 && (min_x + max_x) / 2.0 < 310.0, "and sits on the middle of the box");
    tb.rotation = 90.0;
    let turned = shapes_for(&tb, view1(), Spin::none(), 1.0);
    let Shape::Path(bg) = &turned[0] else { panic!("a polygon first") };
    let (min_y, max_y) = bg.points.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| (lo.min(p.y), hi.max(p.y)));
    assert!(max_y - min_y > max_x - min_x - 1.0, "turned a quarter, the long side is vertical: {}", max_y - min_y);
}
