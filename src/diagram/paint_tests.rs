use super::paint::frame_shapes;
use super::stroke::{dash_pattern, stroke_part, StrokeSpec, MAX_DASHES_PER_PART};
use super::test_pages::text_box;
use super::test_pages::{filled_rect, line_color, line_stroke, page, path, path_fills, points, poly_cmds, rect_cmds, rgb, role, screen, shape, shapes_of, shapes_with, view1};
use super::{fit_page, page_shapes, paint_page, Look, PageIndex, PageView, PictureState};
use eframe::egui::{self, Color32, Pos2, Rect, Shape, Vec2};
use shale_source_protocol as proto;
use std::collections::HashSet;

const RED: Color32 = Color32::from_rgb(255, 0, 0);
const BLUE: Color32 = Color32::from_rgb(0, 0, 255);

fn bbox(pts: &[Pos2]) -> Rect {
    let mut r = Rect::NOTHING;
    for p in pts {
        r.extend_with(*p);
    }
    r
}

fn no_hidden() -> HashSet<String> {
    HashSet::new()
}

fn none(_: &proto::Picture) -> PictureState {
    PictureState::Failed
}

// spec: EXT-368, EXT-345
#[test]
fn ext_368_items_are_painted_in_the_order_of_the_list_over_the_ground_of_the_page() {
    let p = page(vec![filled_rect("a", [10.0, 10.0, 100.0, 100.0], rgb(255, 0, 0)), filled_rect("b", [60.0, 60.0, 100.0, 100.0], rgb(0, 0, 255))]);
    let fills = path_fills(&shapes_of(&p));
    assert_eq!(fills, vec![Look::dark().page, RED, BLUE], "the ground, then the back item, then the front one");
    let swapped = page(vec![filled_rect("b", [60.0, 60.0, 100.0, 100.0], rgb(0, 0, 255)), filled_rect("a", [10.0, 10.0, 100.0, 100.0], rgb(255, 0, 0))]);
    assert_eq!(path_fills(&shapes_of(&swapped))[1..], [BLUE, RED]);
}

// spec: EXT-368, EXT-345
#[test]
fn ext_368_a_layer_hidden_by_the_page_or_by_the_person_paints_nothing() {
    let mut a = filled_rect("a", [10.0, 10.0, 50.0, 50.0], rgb(255, 0, 0));
    let mut b = filled_rect("b", [100.0, 10.0, 50.0, 50.0], rgb(0, 0, 255));
    a.layer = "l1".into();
    b.layer = "l2".into();
    let mut p = page(vec![a, b]);
    assert_eq!(path_fills(&shapes_of(&p)).len(), 3);
    let person: HashSet<String> = ["l1".to_string()].into();
    let shown = path_fills(&shapes_with(&p, &Look::dark(), &person, view1(), screen(), &none));
    assert_eq!(shown[1..], [BLUE], "the person hid l1");
    p.layers[1].visible = false;
    let shown = path_fills(&shapes_of(&p));
    assert_eq!(shown[1..], [RED], "the page hides l2 by its own flag");
    let both = path_fills(&shapes_with(&p, &Look::dark(), &person, view1(), screen(), &none));
    assert_eq!(both.len(), 1, "only the ground is left");
}

// spec: EXT-368, EXT-345
#[test]
fn ext_368_an_item_whose_box_is_off_the_screen_is_not_made() {
    let p = page(vec![filled_rect("near", [10.0, 10.0, 50.0, 50.0], rgb(255, 0, 0)), filled_rect("far", [5000.0, 5000.0, 50.0, 50.0], rgb(0, 0, 255)), filled_rect("edge", [-30.0, 100.0, 40.0, 40.0], rgb(0, 255, 0))]);
    let fills = path_fills(&shapes_of(&p));
    assert!(fills.contains(&RED) && !fills.contains(&BLUE), "{fills:?}");
    assert!(fills.contains(&Color32::from_rgb(0, 255, 0)), "an item that reaches into the screen is made");
    // a wide stroke on the screen's edge counts: the box is grown by the width of the line
    let line = shape("w", [-20.0, 100.0, 10.0, 0.0], vec![path(vec![proto::PathCmd::Move(-20.0, 100.0), proto::PathCmd::Line(-10.0, 100.0)], None, Some(line_stroke(40.0, rgb(1, 2, 3))))]);
    let n_wide = shapes_of(&page(vec![line])).len();
    let n_none = shapes_of(&page(vec![])).len();
    assert_eq!(n_wide, n_none + 1, "the thick line reaches the screen");
}

// spec: EXT-368, EXT-345
#[test]
fn ext_368_two_n_items_make_twice_the_shapes_of_n_items() {
    let grid = |n: usize| page((0..n).map(|i| filled_rect(&format!("i{i}"), [(i % 20) as f64 * 15.0, (i / 20) as f64 * 15.0, 10.0, 10.0], rgb((i % 250) as u8, 1, 1))).collect());
    let base = shapes_of(&grid(0)).len();
    let (n, twice) = (shapes_of(&grid(60)).len(), shapes_of(&grid(120)).len());
    assert_eq!(n - base, 60);
    assert_eq!(twice - base, 2 * (n - base));
}

// spec: EXT-368, EXT-345
#[test]
fn ext_368_an_item_is_turned_about_the_centre_of_its_bounds() {
    let mut it = filled_rect("r", [100.0, 100.0, 100.0, 20.0], rgb(255, 0, 0));
    it.rotation = 90.0;
    let shapes = shapes_of(&page(vec![it]));
    let fill = shapes.iter().find_map(|s| if let Shape::Path(p) = s { (p.fill == RED).then(|| p.points.clone()) } else { None }).expect("the fill");
    let b = bbox(&fill);
    assert!((b.min.x - 140.0).abs() < 0.01 && (b.max.x - 160.0).abs() < 0.01, "{b:?}");
    assert!((b.min.y - 60.0).abs() < 0.01 && (b.max.y - 160.0).abs() < 0.01, "{b:?}");
}

// spec: EXT-369
#[test]
fn ext_369_the_theme_roles_follow_the_look_and_explicit_colours_stay_in_both() {
    let mut it = shape("c", [10.0, 10.0, 100.0, 50.0], vec![path(rect_cmds(10.0, 10.0, 100.0, 50.0), Some(role(proto::ThemeRole::Surface)), Some(line_stroke(2.0, role(proto::ThemeRole::Line))))]);
    it.paths.push(path(rect_cmds(20.0, 20.0, 10.0, 10.0), Some(rgb(10, 20, 30)), None));
    let p = page(vec![it]);
    for look in [Look::dark(), Look::light(), Look::paper()] {
        let shapes = shapes_with(&p, &look, &no_hidden(), view1(), screen(), &none);
        let fills = path_fills(&shapes);
        assert_eq!(fills, vec![look.page, look.surface, Color32::from_rgb(10, 20, 30)], "the page, the card and the explicit colour");
        let line = shapes.iter().find(|s| matches!(s, Shape::Path(p) if p.stroke.width == 2.0)).expect("the outline");
        assert_eq!(line_color(line), Some(look.line));
    }
    assert_ne!(Look::dark().surface, Look::paper().surface);
    assert_eq!(Look::paper().text, Color32::BLACK);
    assert_eq!((Look::paper().line, Look::paper().surface), (Color32::BLACK, Color32::WHITE));
}

// spec: EXT-369
#[test]
fn ext_369_the_page_is_painted_in_its_own_colour_or_the_ground_of_the_look_and_the_role_surface_on_it_is_the_ground() {
    let mut p = page(vec![]);
    assert_eq!(path_fills(&shapes_of(&p)), vec![Look::dark().page], "no background is the ground of the look");
    p.background = Some(rgb(250, 240, 230));
    assert_eq!(path_fills(&shapes_of(&p)), vec![Color32::from_rgb(250, 240, 230)], "an explicit colour stays in dark mode");
    p.background = Some(role(proto::ThemeRole::Surface));
    assert_eq!(path_fills(&shapes_of(&p)), vec![Look::dark().page], "the role surface on the page is the ground, not the colour of a card");
    p.size = [0.0, 0.0];
    assert!(shapes_of(&p).is_empty(), "a page with no size has no ground");
}

// spec: EXT-369
#[test]
fn ext_369_the_opacity_of_an_item_is_multiplied_into_its_colours_and_none_at_all_paints_nothing() {
    let mut it = filled_rect("a", [10.0, 10.0, 50.0, 50.0], rgb(200, 100, 50));
    it.opacity = 0.5;
    let fills = path_fills(&shapes_of(&page(vec![it.clone()])));
    assert_eq!(fills[1], Color32::from_rgb(200, 100, 50).gamma_multiply(0.5));
    it.opacity = 0.0;
    assert_eq!(path_fills(&shapes_of(&page(vec![it]))).len(), 1, "an item with no opacity is not made");
    let mut with_alpha = filled_rect("b", [10.0, 10.0, 50.0, 50.0], proto::Paint::Solid(proto::Color::Rgba(255, 0, 0, 128)));
    with_alpha.opacity = 0.5;
    assert_eq!(path_fills(&shapes_of(&page(vec![with_alpha])))[1], Color32::from_rgba_unmultiplied(255, 0, 0, 128).gamma_multiply(0.5), "the alpha of the colour and the opacity of the item multiply");
}

// spec: EXT-369
#[test]
fn ext_369_an_unknown_gradient_direction_is_the_first_colour_alone() {
    let g = proto::Paint::Gradient(proto::GradientPaint { color: proto::Color::rgb(255, 0, 0), to: proto::Color::rgb(0, 0, 255), direction: proto::GradientDirection::Other("sideways".into()) });
    let shapes = shapes_of(&page(vec![filled_rect("a", [10.0, 10.0, 50.0, 50.0], g)]));
    assert_eq!(path_fills(&shapes)[1], RED);
}

// spec: EXT-368, EXT-345
#[test]
fn ext_368_a_placeholder_and_a_kind_nobody_knows_are_a_dashed_box_with_no_fill() {
    let mut a = filled_rect("p", [10.0, 10.0, 120.0, 60.0], rgb(255, 0, 0));
    a.kind = proto::ItemKind::Placeholder;
    let mut b = a.clone();
    b.kind = proto::ItemKind::Other("hologram".into());
    let (sa, sb) = (shapes_of(&page(vec![a])), shapes_of(&page(vec![b])));
    assert_eq!(sa.len(), sb.len());
    assert_eq!(path_fills(&sa), vec![Look::dark().page], "the paths of a placeholder are not painted");
    let dashes = sa.iter().filter(|s| matches!(s, Shape::Path(p) if p.points.len() == 2 && p.stroke.width == 1.0)).count();
    assert!(dashes >= 10, "the outline is dashed: {dashes} dashes");
    // a picture item with no picture is the same box
    let mut c = proto::DisplayItem::new("c", "l1", proto::ItemKind::Picture, [10.0, 10.0, 120.0, 60.0]);
    c.picture = None;
    assert_eq!(shapes_of(&page(vec![c])).len(), sa.len());
}

// spec: EXT-372
#[test]
fn ext_372_the_width_is_times_the_zoom_with_a_floor_and_no_width_is_no_line() {
    let line = |w: f64| shape("l", [10.0, 10.0, 100.0, 0.0], vec![path(vec![proto::PathCmd::Move(10.0, 10.0), proto::PathCmd::Line(110.0, 10.0)], None, Some(line_stroke(w, rgb(9, 9, 9))))]);
    let width_of = |w: f64, zoom: f32| {
        let v = crate::diagram_canvas::View { origin: Pos2::ZERO, offset: Vec2::ZERO, zoom };
        let shapes = shapes_with(&page(vec![line(w)]), &Look::dark(), &no_hidden(), v, screen(), &none);
        shapes.iter().filter_map(|s| if let Shape::Path(p) = s { (p.points.len() == 2).then_some(p.stroke.width) } else { None }).next()
    };
    assert_eq!(width_of(3.0, 2.0), Some(6.0));
    assert_eq!(width_of(0.1, 1.0), Some(0.6), "never thinner than a hair");
    assert_eq!(width_of(0.0, 1.0), None, "a width of 0 is no line");
}

fn spec(dash: Vec<f32>) -> StrokeSpec {
    StrokeSpec { color: RED, width_px: 1.0, dash_px: dash }
}

// spec: EXT-372
#[test]
fn ext_372_a_dash_pattern_is_scaled_floored_and_a_tiny_one_is_solid() {
    assert_eq!(dash_pattern(&[10.0, 5.0], 2.0), vec![20.0, 10.0]);
    assert_eq!(dash_pattern(&[4.0], 1.0), vec![4.0, 4.0], "an odd count is repeated");
    assert_eq!(dash_pattern(&[4.0, 2.0, 1.0], 1.0), vec![4.0, 2.0, 1.0, 4.0, 2.0, 1.0]);
    assert!(dash_pattern(&[], 1.0).is_empty());
    assert!(dash_pattern(&[0.0, 0.0], 1.0).is_empty(), "no dash at all is solid");
    assert_eq!(dash_pattern(&[0.0, 5.0], 1.0), vec![1.0, 5.0], "a dash of 0 is at least a pixel");
}

// spec: EXT-372
#[test]
fn ext_372_a_line_is_cut_into_dashes_and_a_tiny_dash_on_a_huge_path_is_a_solid_line() {
    let line = |len: f32| [Pos2::new(0.0, 0.0), Pos2::new(len, 0.0)];
    let mut out = Vec::new();
    let mut budget = 1_000usize;
    stroke_part(&line(100.0), false, &spec(vec![10.0, 10.0]), &mut budget, &mut out);
    assert_eq!(out.len(), 5, "dashes at 0, 20, 40, 60 and 80");
    assert_eq!(budget, 995);
    let first = points(&out[..1]);
    assert_eq!((first[0].x, first[1].x), (0.0, 10.0));
    // far more dashes than the cap of a part: one solid line, and the budget is not touched
    let mut out = Vec::new();
    let mut budget = 1_000_000usize;
    stroke_part(&line(10_000.0), false, &spec(vec![1.0, 1.0]), &mut budget, &mut out);
    assert_eq!((out.len(), budget), (1, 1_000_000), "{MAX_DASHES_PER_PART} dashes are the most of a part");
    // the budget of the page
    let mut out = Vec::new();
    let mut budget = 3usize;
    stroke_part(&line(100.0), false, &spec(vec![10.0, 10.0]), &mut budget, &mut out);
    assert_eq!(out.len(), 1, "a page that has used its dashes draws solid lines");
    // a closed part is dashed round its closing segment, and a corner stays in one dash
    let square = [Pos2::new(0.0, 0.0), Pos2::new(20.0, 0.0), Pos2::new(20.0, 20.0), Pos2::new(0.0, 20.0)];
    let mut out = Vec::new();
    stroke_part(&square, true, &spec(vec![30.0, 10.0]), &mut 1_000, &mut out);
    assert!(out.len() >= 2 && out.iter().any(|s| matches!(s, Shape::Path(p) if p.points.len() > 2)), "a dash goes round the corner: {out:?}");
}

fn edge_item(head: Option<proto::Head>, start: Option<proto::Head>) -> proto::DisplayItem {
    let mut e = proto::DisplayItem::new("e", "l1", proto::ItemKind::Edge, [10.0, 100.0, 200.0, 0.0]);
    e.paths = vec![path(vec![proto::PathCmd::Move(10.0, 100.0), proto::PathCmd::Line(210.0, 100.0)], None, Some(line_stroke(2.0, rgb(1, 2, 3))))];
    e.edge = Some(proto::EdgeEnds { from: None, to: None, waypoints: vec![], start_head: start, end_head: head });
    e
}

// spec: EXT-372
#[test]
fn ext_372_the_heads_of_an_edge_sit_at_its_ends_and_an_unknown_head_is_an_arrow() {
    let count = |s: &[Shape]| s.iter().filter(|x| matches!(x, Shape::LineSegment { .. })).count();
    let none_ = shapes_of(&page(vec![edge_item(None, None)]));
    assert_eq!(count(&none_), 0);
    let arrow = shapes_of(&page(vec![edge_item(Some(proto::Head::Arrow), None)]));
    assert_eq!(count(&arrow), 2, "an open arrowhead is two strokes");
    let weird = shapes_of(&page(vec![edge_item(Some(proto::Head::Other("fancy".into())), None)]));
    assert_eq!(count(&weird), 2, "a head nobody knows is an arrow");
    let tri = shapes_of(&page(vec![edge_item(Some(proto::Head::Triangle), None)]));
    assert_eq!(path_fills(&tri).len(), 2, "a filled triangle is a polygon filled with the line colour");
    let tip = points(&tri[tri.len() - 1..]);
    assert!((tip[0].x - 210.0).abs() < 0.01 && (tip[0].y - 100.0).abs() < 0.01, "the end head's tip is at the end of the line: {tip:?}");
    let start = shapes_of(&page(vec![edge_item(None, Some(proto::Head::Triangle))]));
    let start_tip = points(&start[start.len() - 1..]);
    assert!((start_tip[0].x - 10.0).abs() < 0.01, "the start head is at the start of the line: {start_tip:?}");
    assert!(start_tip[1].x > 10.0 && start_tip[2].x > 10.0, "and points outwards");
}

// spec: EXT-368, EXT-345
#[test]
fn ext_368_the_bounds_of_a_page_hold_its_size_and_its_items_and_fit_the_view() {
    let p = page(vec![filled_rect("a", [500.0, 400.0, 50.0, 50.0], rgb(1, 2, 3))]);
    let index = PageIndex::new(&p);
    assert_eq!(index.bounds(), Rect::from_min_max(Pos2::ZERO, Pos2::new(550.0, 450.0)));
    let v = fit_page(&index, Rect::from_min_size(Pos2::ZERO, Vec2::new(1100.0, 900.0)), 10.0);
    assert!(v.zoom > 1.8 && v.zoom < 1.9, "{}", v.zoom);
    let empty = PageIndex::new(&page(vec![]));
    assert_eq!(empty.bounds().size(), Vec2::new(400.0, 300.0));
    let mut turned = filled_rect("t", [-80.0, 100.0, 100.0, 20.0], rgb(1, 2, 3));
    turned.rotation = 90.0;
    let b = PageIndex::new(&page(vec![turned])).bounds();
    assert!((b.min.x + 40.0).abs() < 0.01, "the item turned reaches 40 to the left of the page, not 80: {b:?}");
}

// spec: EXT-368, EXT-345
#[test]
fn ext_368_paint_page_adds_the_shapes_to_the_painter() {
    let p = page(vec![filled_rect("a", [10.0, 10.0, 50.0, 50.0], rgb(255, 0, 0))]);
    let index = PageIndex::new(&p);
    let ctx = egui::Context::default();
    let (mut before, mut after) = (0usize, 0usize);
    ctx.run_ui(egui::RawInput::default(), |ui| {
        ui.painter().for_each_shape(|_| before += 1);
        let hidden = no_hidden();
        paint_page(ui.painter(), &PageView { page: &p, index: &index, view: view1(), look: &Look::dark(), hidden_layers: &hidden, pictures: &none });
        ui.painter().for_each_shape(|_| after += 1);
    })
    .textures_delta
    .clear();
    assert!(after >= before + 3, "the ground, its edge and the item: {before} to {after}");
    let rect_shapes = {
        let mut n = 0;
        ctx.run_ui(egui::RawInput::default(), |ui| {
            n = page_shapes(ui.painter(), &PageView { page: &p, index: &index, view: view1(), look: &Look::dark(), hidden_layers: &no_hidden(), pictures: &none }, screen()).len();
        })
        .textures_delta
        .clear();
        n
    };
    assert_eq!(rect_shapes, 3);
}

// spec: EXT-368, EXT-345
#[test]
fn ext_368_a_polygon_that_is_not_convex_is_painted_as_a_mesh_by_the_page() {
    let l = poly_cmds(&[(10.0, 10.0), (60.0, 10.0), (60.0, 60.0), (110.0, 60.0), (110.0, 110.0), (10.0, 110.0)]);
    let it = shape("l", [10.0, 10.0, 100.0, 100.0], vec![path(l, Some(rgb(255, 0, 0)), None)]);
    let shapes = shapes_of(&page(vec![it]));
    assert!(shapes.iter().any(|s| matches!(s, Shape::Mesh(_))));
    assert!(!super::test_pages::covers(&shapes[1..], Pos2::new(90.0, 30.0)), "the notch of the L is not covered");
    assert!(super::test_pages::covers(&shapes[1..], Pos2::new(30.0, 90.0)));
}

fn edge_on(cmds: Vec<proto::PathCmd>, b: [f64; 4], start: Option<proto::Head>, end: Option<proto::Head>) -> proto::DisplayItem {
    let mut e = proto::DisplayItem::new("e", "l1", proto::ItemKind::Edge, b);
    e.paths = vec![path(cmds, None, Some(line_stroke(2.0, rgb(1, 2, 3))))];
    e.edge = Some(proto::EdgeEnds { from: None, to: None, waypoints: vec![], start_head: start, end_head: end });
    e
}

/// The x range of the open lines of width 2 (the line of the edge, not a closed head).
fn line_span(shapes: &[Shape]) -> Option<(f32, f32)> {
    let pts: Vec<Pos2> = shapes.iter().filter_map(|s| if let Shape::Path(p) = s { (!p.closed && p.stroke.width == 2.0).then(|| p.points.clone()) } else { None }).flatten().collect();
    (!pts.is_empty()).then(|| (pts.iter().map(|p| p.x).fold(f32::MAX, f32::min), pts.iter().map(|p| p.x).fold(f32::MIN, f32::max)))
}

fn straight(len: f64, start: Option<proto::Head>, end: Option<proto::Head>) -> Vec<Shape> {
    shapes_of(&page(vec![edge_on(vec![proto::PathCmd::Move(10.0, 100.0), proto::PathCmd::Line(10.0 + len, 100.0)], [10.0, 100.0, len, 0.0], start, end)]))
}

// spec: EXT-372
#[test]
fn ext_372_a_curved_edge_gets_a_head_as_big_as_a_straight_one_of_its_length() {
    let base_width = |shapes: &[Shape]| {
        let tip = points(&shapes[shapes.len() - 1..]);
        (tip[1] - tip[2]).length()
    };
    let curve = vec![proto::PathCmd::Move(10.0, 100.0), proto::PathCmd::Cubic(20.0, 120.0, 30.0, 80.0, 40.0, 100.0)];
    let curved = shapes_of(&page(vec![edge_on(curve, [10.0, 80.0, 30.0, 40.0], None, Some(proto::Head::Triangle))]));
    // the length of the curve itself, which is longer than the 30 between its ends
    let at = |t: f64| {
        let u = 1.0 - t;
        let bez = |p: [f64; 4]| u * u * u * p[0] + 3.0 * u * u * t * p[1] + 3.0 * u * t * t * p[2] + t * t * t * p[3];
        (bez([10.0, 20.0, 30.0, 40.0]), bez([100.0, 120.0, 80.0, 100.0]))
    };
    let length: f64 = (0..1000).map(|i| (at(f64::from(i) / 1000.0), at(f64::from(i + 1) / 1000.0))).map(|(p, q)| (q.0 - p.0).hypot(q.1 - p.1)).sum();
    let flat = straight(length, None, Some(proto::Head::Triangle));
    let (a, b) = (base_width(&curved), base_width(&flat));
    assert!(b > 10.0, "the straight head is 45% of the length: {b}");
    assert!((a - b).abs() < 0.15 * b, "{a} against {b}");
}

// spec: EXT-372
#[test]
fn ext_372_a_hollow_head_cuts_the_line_back_at_each_end_and_a_filled_head_does_not() {
    let hollow = proto::Head::TriangleOutline;
    let span = |s: Option<proto::Head>, e: Option<proto::Head>| line_span(&straight(200.0, s, e)).expect("a line");
    assert_eq!(span(None, Some(proto::Head::Triangle)), (10.0, 210.0), "a filled head leaves the line alone");
    assert_eq!(span(None, None), (10.0, 210.0));
    let (lo, hi) = span(None, Some(hollow.clone()));
    assert!(lo == 10.0 && (hi - 190.0).abs() < 0.01, "the end is cut by the size 20: {lo} {hi}");
    let (lo, hi) = span(Some(hollow.clone()), None);
    assert!((lo - 30.0).abs() < 0.01 && hi == 210.0, "{lo} {hi}");
    let (lo, hi) = span(Some(hollow.clone()), Some(proto::Head::DiamondOutline));
    assert!((lo - 30.0).abs() < 0.01 && (hi - 190.0).abs() < 0.01);
    let (_, hi) = span(None, Some(proto::Head::CircleOutline));
    assert!((hi - 198.0).abs() < 0.01, "a circle of radius 6 is 12 long: {hi}");
    // the head itself is still at the tip of the whole line
    let tri = straight(200.0, None, Some(hollow));
    let head = points(&tri[tri.len() - 1..]);
    assert!((head[0].x - 210.0).abs() < 0.01);
}

// spec: EXT-372
#[test]
fn ext_372_a_line_shorter_than_its_hollow_heads_is_cut_to_nothing_and_never_turned_round() {
    let both = |len: f64| straight(len, Some(proto::Head::CircleOutline), Some(proto::Head::CircleOutline));
    assert!(line_span(&both(3.0)).is_none(), "nothing is left of a line of 3 between two circles");
    for len in [0.5, 1.0, 5.0, 12.0, 24.0, 100.0] {
        if let Some((lo, hi)) = line_span(&both(len)) {
            assert!(lo <= hi && lo >= 10.0 && hi <= 10.0 + len as f32, "{len}: {lo} {hi}");
        }
    }
    let (lo, hi) = line_span(&both(100.0)).expect("a long line keeps its middle");
    assert!(lo > 10.0 && hi < 110.0);
}

// spec: EXT-372
#[test]
fn ext_372_trimming_a_line_follows_the_corners() {
    use super::heads::trim;
    let l = [Pos2::new(0.0, 0.0), Pos2::new(10.0, 0.0), Pos2::new(10.0, 10.0)];
    assert_eq!(trim(&l, 0.0, 0.0), l.to_vec());
    assert_eq!(trim(&l, 5.0, 5.0), vec![Pos2::new(5.0, 0.0), Pos2::new(10.0, 0.0), Pos2::new(10.0, 5.0)]);
    assert_eq!(trim(&l, 12.0, 0.0), vec![Pos2::new(10.0, 2.0), Pos2::new(10.0, 10.0)]);
    assert!(trim(&l, 10.0, 10.0).is_empty() && trim(&l, 15.0, 15.0).is_empty());
}

// spec: EXT-360, EXT-368
#[test]
fn ext_360_a_frame_lays_out_a_bounded_number_of_characters_and_says_when_it_leaves_texts_out() {
    let p = |n: usize| {
        let items = (0..n)
            .map(|i| {
                let mut it = filled_rect(&format!("t{i}"), [10.0, 10.0, 50.0, 50.0], rgb(255, 0, 0));
                it.texts = vec![text_box([10.0, 10.0, 50.0, 50.0], &"x".repeat(10_000), 12.0)];
                it
            })
            .collect();
        page(items)
    };
    let drawn = |n: usize| {
        let p = p(n);
        let index = PageIndex::new(&p);
        let ctx = egui::Context::default();
        let (mut texts, mut left_out, mut painted) = (0usize, false, 0usize);
        ctx.run_ui(egui::RawInput::default(), |ui| {
            let hidden = no_hidden();
            let pv = PageView { page: &p, index: &index, view: view1(), look: &Look::dark(), hidden_layers: &hidden, pictures: &none };
            let (shapes, out) = frame_shapes(ui.painter(), &pv, screen());
            texts = shapes.iter().filter(|s| matches!(s, Shape::Text(_))).count();
            left_out = out;
            paint_page(ui.painter(), &pv);
            ui.painter().for_each_shape(|s| painted += usize::from(matches!(s.shape, Shape::Text(_))));
        })
        .textures_delta
        .clear();
        (texts, left_out, painted)
    };
    assert_eq!(drawn(20), (20, false, 20));
    // one more than fits: it is left out, and the line that says so is painted instead
    assert_eq!(drawn(21), (20, true, 21));
    assert_eq!(drawn(25), (20, true, 21));
}
