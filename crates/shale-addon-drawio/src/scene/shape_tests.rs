use super::paint;
use super::shapes::{self, Args, Fill, Part, Resolved, Xf};
use crate::model::Rect;
use crate::style::Style;
use crate::testkit::{item, render, shape};
use shale_source_protocol::{Color, GradientDirection, Paint, PathCmd, ThemeRole};

fn style(text: &str) -> Style {
    Style::parse(text).with_defaults(crate::model::CellKind::Vertex)
}

/// Every number of the commands.
fn numbers(cmds: &[PathCmd]) -> Vec<f64> {
    cmds.iter()
        .flat_map(|c| match *c {
            PathCmd::Move(x, y) | PathCmd::Line(x, y) => vec![x, y],
            PathCmd::Quad(a, b, x, y) => vec![a, b, x, y],
            PathCmd::Cubic(a, b, c, d, x, y) => vec![a, b, c, d, x, y],
            PathCmd::Close => vec![],
        })
        .collect()
}

fn parts_of(name: &str, extra: &str, w: f64, h: f64) -> Vec<Part> {
    let st = style(&format!("shape={name};{extra}"));
    let Resolved::Shape(shape) = shapes::resolve(&st) else { panic!("{name} is not in the table") };
    let xf = Xf::of(Rect { x: 0.0, y: 0.0, width: w, height: h }, &st);
    let (aw, ah) = xf.args_size();
    (shape.build)(&Args::new(&st, aw, ah))
}

// spec: DIO-072
#[test]
fn dio_072_every_shape_gives_closed_finite_paths_inside_its_bounds_also_at_no_width_or_height() {
    let sizes = [(80.0, 40.0), (0.0, 40.0), (40.0, 0.0), (0.0, 0.0), (1.0, 1.0), (7.0, 300.0)];
    let turns = ["", "direction=south;", "direction=west;", "direction=north;", "flipH=1;flipV=1;"];
    for name in shapes::names() {
        for (w, h) in sizes {
            for extra in turns {
                let st = style(&format!("shape={name};{extra}"));
                let rect = Rect { x: 10.0, y: 20.0, width: w, height: h };
                let xf = Xf::of(rect, &st);
                let (aw, ah) = xf.args_size();
                let Resolved::Shape(shape) = shapes::resolve(&st) else { panic!("{name}") };
                for part in (shape.build)(&Args::new(&st, aw, ah)) {
                    let page = xf.cmds(&part.cmds);
                    for v in numbers(&part.cmds) {
                        assert!(v.is_finite() && (-1.0e-9..=1.0 + 1.0e-9).contains(&v), "{name} {extra}: {v} is outside unit space");
                    }
                    for (n, v) in numbers(&page).iter().enumerate() {
                        let (lo, hi) = if n % 2 == 0 { (10.0, 10.0 + w) } else { (20.0, 20.0 + h) };
                        assert!((lo - 1.0e-6..=hi + 1.0e-6).contains(v), "{name} {extra} {w}x{h}: {v} is outside the bounds");
                    }
                    assert!(matches!(part.cmds.first(), Some(PathCmd::Move(..))) || part.cmds.is_empty(), "{name} does not start with a move");
                    if part.fill != Fill::None {
                        assert_eq!(part.cmds.last(), Some(&PathCmd::Close), "{name}: a filled path is closed");
                    }
                }
            }
        }
    }
}

// spec: DIO-072
#[test]
fn dio_072_the_table_has_every_shape_of_the_list_and_each_name_once() {
    let names = shapes::names();
    for wanted in [
        "rectangle",
        "rounded",
        "ellipse",
        "doubleEllipse",
        "rhombus",
        "triangle",
        "hexagon",
        "parallelogram",
        "trapezoid",
        "cylinder",
        "cylinder2",
        "cylinder3",
        "cloud",
        "process",
        "document",
        "note",
        "note2",
        "card",
        "callout",
        "step",
        "tape",
        "dataStorage",
        "datastore",
        "internalStorage",
        "cube",
        "folder",
        "manualInput",
        "loopLimit",
        "offPageConnector",
        "delay",
        "display",
        "or",
        "xor",
        "orEllipse",
        "sumEllipse",
        "line",
        "singleArrow",
        "doubleArrow",
        "cross",
        "corner",
        "tee",
        "curlyBracket",
        "actor",
        "image",
        "label",
        "umlActor",
        "umlLifeline",
        "umlFrame",
        "umlBoundary",
        "umlEntity",
        "umlControl",
        "umlDestroy",
        "component",
        "module",
        "lollipop",
        "requires",
        "package",
        "swimlane",
        "table",
        "tableRow",
        "tableCell",
        "partialRectangle",
    ] {
        assert!(names.contains(&wanted), "{wanted} is missing");
    }
    let mut sorted = names.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(sorted.len(), names.len(), "a name is in the table twice");
}

// spec: DIO-073
#[test]
fn dio_073_flowchart_names_that_equal_a_shape_are_that_shape_and_the_rest_is_unsupported() {
    let name = |s: &str| match shapes::resolve(&style(&format!("shape={s}"))) {
        Resolved::Shape(shape) => shape.name.to_string(),
        Resolved::Unsupported(kind) => format!("unsupported:{kind}"),
    };
    assert_eq!(name("mxgraph.flowchart.decision"), "rhombus");
    assert_eq!(name("mxgraph.flowchart.data"), "parallelogram");
    assert_eq!(name("mxgraph.flowchart.document"), "document");
    assert_eq!(name("mxgraph.aws4.lambda"), "unsupported:mxgraph.aws4.lambda");
    assert_eq!(name("stencil(AAAA)"), "unsupported:stencil");
    assert_eq!(name("noSuchShape"), "unsupported:noSuchShape");
    assert_eq!(shapes::resolve(&style("")).name_for_test(), "rectangle");
    assert_eq!(shapes::resolve(&style("ellipse;")).name_for_test(), "ellipse");
}

impl Resolved {
    fn name_for_test(&self) -> &str {
        match self {
            Resolved::Shape(s) => s.name,
            Resolved::Unsupported(k) => k,
        }
    }
}

// spec: DIO-072
#[test]
fn dio_072_parameters_are_read_with_their_defaults() {
    // a note folds a corner of 30 pixels, 10 with size=10
    let corner = |extra: &str| {
        let part = &parts_of("note", extra, 100.0, 100.0)[0];
        numbers(&part.cmds)[2]
    };
    assert!((corner("") - 0.7).abs() < 1.0e-9);
    assert!((corner("size=10;") - 0.9).abs() < 1.0e-9);
    // a hexagon insets 0.25 of the width, 0.1 with size=0.1, 10 pixels with fixedSize
    let inset = |extra: &str| numbers(&parts_of("hexagon", extra, 100.0, 40.0)[0].cmds)[0];
    assert!((inset("") - 0.25).abs() < 1.0e-9);
    assert!((inset("size=0.1;") - 0.1).abs() < 1.0e-9);
    assert!((inset("size=10;fixedSize=1;") - 0.1).abs() < 1.0e-9);
    // a rounded rectangle: 15 percent of the shorter side
    let radius = |extra: &str| numbers(&parts_of("rectangle", extra, 100.0, 40.0)[0].cmds)[0];
    assert!((radius("rounded=1;") - 6.0 / 100.0).abs() < 1.0e-9);
    assert!((radius("rounded=1;arcSize=50;") - 20.0 / 100.0).abs() < 1.0e-9);
    assert!((radius("rounded=1;arcSize=8;absoluteArcSize=1;") - 8.0 / 100.0).abs() < 1.0e-9);
    // a swimlane bar of 23 pixels, 40 with startSize
    let bar = |extra: &str| numbers(&parts_of("swimlane", extra, 100.0, 200.0)[0].cmds)[5];
    assert!((bar("") - 23.0 / 200.0).abs() < 1.0e-9);
    assert!((bar("startSize=40;") - 0.2).abs() < 1.0e-9);
}

// spec: DIO-075
#[test]
fn dio_075_a_partial_rectangle_draws_only_the_sides_that_are_on() {
    let sides = |extra: &str| parts_of("partialRectangle", extra, 50.0, 50.0).len() - 1;
    assert_eq!(sides(""), 4);
    assert_eq!(sides("top=0;left=0;"), 2);
    assert_eq!(sides("top=0;left=0;bottom=0;right=0;"), 0);
}

// spec: DIO-072
#[test]
fn dio_072_direction_turns_the_shape_in_the_same_bounds_and_flips_mirror_it() {
    let tip = |extra: &str| {
        let st = style(&format!("shape=triangle;{extra}"));
        let xf = Xf::of(Rect { x: 0.0, y: 0.0, width: 100.0, height: 100.0 }, &st);
        let parts = parts_of("triangle", extra, 100.0, 100.0);
        let page = xf.cmds(&parts[0].cmds);
        let pts = numbers(&page);
        (pts[2], pts[3])
    };
    assert_eq!(tip(""), (100.0, 50.0));
    assert_eq!(tip("direction=north;"), (50.0, 0.0));
    assert_eq!(tip("direction=south;"), (50.0, 100.0));
    assert_eq!(tip("direction=west;"), (0.0, 50.0));
    assert_eq!(tip("flipH=1;"), (0.0, 50.0));
    assert_eq!(tip("flipV=1;"), (100.0, 50.0));
}

// spec: DIO-071
#[test]
fn dio_071_default_colours_are_roles_of_the_theme_and_none_paints_nothing() {
    let look = paint::look_of(&style(""));
    assert_eq!(look.fill, Some(Paint::Solid(Color::Role(ThemeRole::Surface))));
    assert_eq!(look.stroke.as_ref().map(|s| s.paint.clone()), Some(Paint::Solid(Color::Role(ThemeRole::Line))));
    assert_eq!(look.stroke.as_ref().map(|s| s.width), Some(1.0));
    let none = paint::look_of(&style("fillColor=none;strokeColor=none;"));
    assert!(none.fill.is_none() && none.stroke.is_none());
    let edge = paint::edge_look_of(&Style::parse("").with_defaults(crate::model::CellKind::Edge));
    assert!(edge.fill.is_none() && edge.stroke.is_some());
}

// spec: DIO-071
#[test]
fn dio_071_a_gradient_goes_south_by_default_and_opacities_make_alpha() {
    let look = paint::look_of(&style("fillColor=#ff0000;gradientColor=#0000ff;"));
    let Some(Paint::Gradient(g)) = look.fill else { panic!("a gradient") };
    assert_eq!((g.color, g.to, g.direction), (Color::rgb(255, 0, 0), Color::rgb(0, 0, 255), GradientDirection::Down));
    let east = paint::look_of(&style("fillColor=#ff0000;gradientColor=#0000ff;gradientDirection=east;"));
    assert!(matches!(east.fill, Some(Paint::Gradient(ref g)) if g.direction == GradientDirection::Right));
    let faint = paint::look_of(&style("fillColor=#ff0000;fillOpacity=50;strokeColor=#00ff00;strokeOpacity=0;opacity=40;"));
    assert_eq!(faint.fill, Some(Paint::Solid(Color::Rgba(255, 0, 0, 128))));
    assert_eq!(faint.stroke.map(|s| s.paint), Some(Paint::Solid(Color::Rgba(0, 255, 0, 0))));
    assert!((faint.opacity - 0.4).abs() < 1.0e-9);
}

// spec: DIO-071
#[test]
fn dio_071_dashes_are_3_3_times_the_stroke_width_unless_fix_dash() {
    assert_eq!(paint::dash_of(&style("dashed=1;"), 1.0), vec![3.0, 3.0]);
    assert_eq!(paint::dash_of(&style("dashed=1;"), 2.0), vec![6.0, 6.0]);
    assert_eq!(paint::dash_of(&style("dashed=1;dashPattern=8 4;"), 2.0), vec![16.0, 8.0]);
    assert_eq!(paint::dash_of(&style("dashed=1;dashPattern=8 4;fixDash=1;"), 2.0), vec![8.0, 4.0]);
    assert!(paint::dash_of(&style("dashed=0;dashPattern=8 4;"), 2.0).is_empty());
    assert_eq!(paint::dash_of(&style("dashed=1;dashPattern=0 0;"), 1.0), vec![3.0, 3.0]);
    assert!(paint::dash_of(&style("dashed=1;dashPattern=1 1 1 1 1 1 1 1 1 1 1 1 1 1 1 1 1 1 1 1;"), 1.0).len() <= 16);
}

// spec: DIO-071
#[test]
fn dio_071_shadow_glass_sketch_and_comic_change_nothing() {
    let plain = render(&shape("a", "rounded=1;", 0.0, 0.0, 80.0, 40.0));
    let fancy = render(&shape("a", "rounded=1;shadow=1;glass=1;sketch=1;comic=1;", 0.0, 0.0, 80.0, 40.0));
    assert_eq!(item(&plain, "a").paths, item(&fancy, "a").paths);
}

// spec: DIO-076
#[test]
fn dio_076_a_swimlane_has_a_bar_a_body_and_its_label_in_the_bar() {
    let r = render(&shape("lane", "swimlane;startSize=30;swimlaneFillColor=#eeeeee;fillColor=#dddddd;", 10.0, 20.0, 200.0, 100.0));
    let lane = item(&r, "lane");
    assert_eq!(lane.kind, shale_source_protocol::ItemKind::Container);
    assert_eq!(lane.paths.len(), 2);
    assert_eq!(lane.paths[0].fill, Some(Paint::Solid(Color::rgb(0xdd, 0xdd, 0xdd))));
    assert_eq!(lane.paths[1].fill, Some(Paint::Solid(Color::rgb(0xee, 0xee, 0xee))));
    assert_eq!(lane.texts.len(), 1);
    let [x, y, w, h] = lane.texts[0].rect;
    assert!((x - 12.0).abs() < 1.0e-9 && (y - 22.0).abs() < 1.0e-9 && (w - 196.0).abs() < 1.0e-9 && (h - 26.0).abs() < 1.0e-9, "{:?}", lane.texts[0].rect);
    assert_eq!(lane.texts[0].rotation, 0.0);
}

// spec: DIO-076
#[test]
fn dio_076_a_swimlane_with_horizontal_0_has_its_bar_on_the_left_with_a_title_turned_by_minus_90() {
    let r = render(&shape("lane", "swimlane;horizontal=0;startSize=30;", 10.0, 20.0, 200.0, 100.0));
    let lane = item(&r, "lane");
    let bar = &lane.paths[0].cmds;
    assert_eq!(bar[1], PathCmd::Line(40.0, 20.0));
    assert_eq!(bar[2], PathCmd::Line(40.0, 120.0));
    let text = &lane.texts[0];
    assert_eq!(text.rotation, -90.0);
    // the box is turned a quarter: as long as the bar is high
    assert!((text.rect[2] - 96.0).abs() < 1.0e-9 && (text.rect[3] - 26.0).abs() < 1.0e-9, "{:?}", text.rect);
    let c = (text.rect[0] + text.rect[2] / 2.0, text.rect[1] + text.rect[3] / 2.0);
    assert!((c.0 - 25.0).abs() < 1.0e-9 && (c.1 - 70.0).abs() < 1.0e-9, "{c:?}");
}

// spec: DIO-076
#[test]
fn dio_076_swimlane_line_separator_and_body_options() {
    let r = render(&shape("a", "swimlane;swimlaneLine=0;separatorColor=#ff0000;swimlaneFillColor=#eeeeee;", 0.0, 0.0, 100.0, 100.0));
    let a = item(&r, "a");
    assert_eq!(a.paths.len(), 3, "bar, body and separator");
    assert!(a.paths[1].stroke.is_none(), "the body has no outline with swimlaneLine=0");
    assert_eq!(a.paths[2].stroke.as_ref().map(|s| s.paint.clone()), Some(Paint::Solid(Color::rgb(255, 0, 0))));
}
