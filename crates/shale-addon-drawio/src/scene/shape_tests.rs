use super::paint;
use super::shapes::{self, Args, Fill, Part, Resolved, Xf};
use crate::model::Rect;
use crate::style::Style;
use crate::testkit::{item, render, shape, shape_in};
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

/// The points of the commands, and eleven points along each curve: the control points of a curve may lie outside of the box, the curve may not.
fn samples(cmds: &[PathCmd]) -> Vec<(f64, f64)> {
    let mut out = Vec::new();
    let mut at = (0.0, 0.0);
    for c in cmds {
        match *c {
            PathCmd::Move(x, y) | PathCmd::Line(x, y) => {
                out.push((x, y));
                at = (x, y);
            }
            PathCmd::Quad(cx, cy, x, y) => {
                out.extend((0..=10).map(|k| f64::from(k) / 10.0).map(|t| ((1.0 - t).powi(2) * at.0 + 2.0 * t * (1.0 - t) * cx + t * t * x, (1.0 - t).powi(2) * at.1 + 2.0 * t * (1.0 - t) * cy + t * t * y)));
                at = (x, y);
            }
            PathCmd::Cubic(a, b, c2, d, x, y) => {
                let cube = |t: f64, p0: f64, p1: f64, p2: f64, p3: f64| (1.0 - t).powi(3) * p0 + 3.0 * t * (1.0 - t).powi(2) * p1 + 3.0 * t * t * (1.0 - t) * p2 + t.powi(3) * p3;
                out.extend((0..=10).map(|k| f64::from(k) / 10.0).map(|t| (cube(t, at.0, a, c2, x), cube(t, at.1, b, d, y))));
                at = (x, y);
            }
            PathCmd::Close => {}
        }
    }
    out
}

fn parts_of(name: &str, extra: &str, w: f64, h: f64) -> Vec<Part> {
    let st = style(&format!("shape={name};{extra}"));
    let Resolved::Shape(shape) = shapes::resolve(&st) else { panic!("{name} is not in the table") };
    let xf = Xf::of(Rect { x: 0.0, y: 0.0, width: w, height: h }, &st);
    let (aw, ah) = xf.args_size();
    (shape.build)(&Args::new(&st, aw, ah))
}

// spec: DIO-072, DIO-060, DIO-074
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
                    for (x, y) in samples(&part.cmds) {
                        assert!((-1.0e-9..=1.0 + 1.0e-9).contains(&x) && (-1.0e-9..=1.0 + 1.0e-9).contains(&y), "{name} {extra}: ({x}, {y}) is outside unit space");
                    }
                    for (x, y) in samples(&page) {
                        assert!((10.0 - 1.0e-6..=10.0 + w + 1.0e-6).contains(&x) && (20.0 - 1.0e-6..=20.0 + h + 1.0e-6).contains(&y), "{name} {extra} {w}x{h}: ({x}, {y}) is outside the bounds");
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

// spec: DIO-072, DIO-060, DIO-074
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

// spec: DIO-072, DIO-060, DIO-074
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
    assert!((inset("fixedSize=1;") - 0.2).abs() < 1.0e-9, "fixedSize with no size is 20 pixels");
    assert!((inset("size=0.9;") - 0.5).abs() < 1.0e-9, "a hexagon is held to half");
    let slant = |name: &str| numbers(&parts_of(name, "", 100.0, 40.0)[0].cmds)[0];
    assert!((slant("parallelogram") - 0.2).abs() < 1.0e-9 && (slant("trapezoid") - 0.2).abs() < 1.0e-9);
    assert!((numbers(&parts_of("step", "", 100.0, 40.0)[0].cmds)[2] - 0.8).abs() < 1.0e-9, "a step is 0.2");
    // a rounded rectangle: 15 percent of the shorter side
    let radius = |extra: &str| numbers(&parts_of("rectangle", extra, 100.0, 40.0)[0].cmds)[0];
    assert!((radius("rounded=1;") - 6.0 / 100.0).abs() < 1.0e-9);
    assert!((radius("rounded=1;arcSize=50;") - 20.0 / 100.0).abs() < 1.0e-9);
    assert!((radius("rounded=1;arcSize=8;absoluteArcSize=1;") - 4.0 / 100.0).abs() < 1.0e-9, "an absolute arc is half of arcSize");
    assert!((radius("rounded=1;absoluteArcSize=1;") - 10.0 / 100.0).abs() < 1.0e-9, "and arcSize is 20 then");
    // a swimlane bar of 40 pixels, 23 with startSize
    let bar = |extra: &str| numbers(&parts_of("swimlane", extra, 100.0, 200.0)[0].cmds)[5];
    assert!((bar("") - 40.0 / 200.0).abs() < 1.0e-9, "shape=swimlane has 40; the 23 comes from the style name");
    assert!((bar("startSize=23;") - 23.0 / 200.0).abs() < 1.0e-9);
}

// spec: DIO-075
#[test]
fn dio_075_a_partial_rectangle_draws_only_the_sides_that_are_on() {
    let sides = |extra: &str| parts_of("partialRectangle", extra, 50.0, 50.0).len() - 1;
    assert_eq!(sides(""), 4);
    assert_eq!(sides("top=0;left=0;"), 2);
    assert_eq!(sides("top=0;left=0;bottom=0;right=0;"), 0);
}

// spec: DIO-072, DIO-060, DIO-074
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

// spec: DIO-076, DIO-062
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

// spec: DIO-076, DIO-062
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

// spec: DIO-076, DIO-062
#[test]
fn dio_076_swimlane_line_separator_and_body_options() {
    let r = render(&shape("a", "swimlane;swimlaneLine=0;separatorColor=#ff0000;swimlaneFillColor=#eeeeee;", 0.0, 0.0, 100.0, 100.0));
    let a = item(&r, "a");
    assert_eq!(a.paths.len(), 3, "bar, body and separator");
    assert!(a.paths[1].stroke.is_none(), "the body has no outline with swimlaneLine=0");
    assert_eq!(a.paths[2].stroke.as_ref().map(|s| s.paint.clone()), Some(Paint::Solid(Color::rgb(255, 0, 0))));
}

fn unit_points(name: &str, extra: &str) -> Vec<(f64, f64)> {
    samples(&parts_of(name, extra, 100.0, 100.0)[0].cmds)
}

// spec: DIO-072, DIO-060, DIO-074
#[test]
fn dio_072_the_cube_folder_callout_arrows_and_the_others_have_the_numbers_of_drawio() {
    // a cube: the depth goes to the top left; the outline starts at (0, 0) and the front face is from (size, size)
    let cube = parts_of("cube", "size=20;", 100.0, 100.0);
    assert_eq!(numbers(&cube[0].cmds)[..6], [0.0, 0.0, 0.8, 0.0, 1.0, 0.2]);
    assert_eq!(numbers(&cube[3].cmds)[..2], [0.2, 0.2]);
    // a folder has a rectangular tab on the right, on the left with tabPosition=left
    assert_eq!(numbers(&parts_of("folder", "tabWidth=40;tabHeight=10;", 100.0, 100.0)[0].cmds)[..8], [0.0, 0.1, 0.6, 0.1, 0.6, 0.0, 1.0, 0.0]);
    assert_eq!(numbers(&parts_of("folder", "tabWidth=40;tabHeight=10;tabPosition=left;", 100.0, 100.0)[0].cmds)[..8], [0.0, 0.0, 0.4, 0.0, 0.4, 0.1, 1.0, 0.1]);
    // a callout: the base spans from position to position + base, the tip is at 0.5
    let callout = numbers(&parts_of("callout", "position=0.25;base=20;size=30;", 100.0, 100.0)[0].cmds);
    assert_eq!(callout[4..12], [1.0, 0.7, 0.45, 0.7, 0.5, 1.0, 0.25, 0.7]);
    // arrows: the shaft is 0.3 of the height and the head is arrowSize of the width
    let arrow = numbers(&parts_of("singleArrow", "", 100.0, 100.0)[0].cmds);
    assert!((arrow[1] - 0.35).abs() < 1.0e-9 && (arrow[2] - 0.8).abs() < 1.0e-9);
    let wide = numbers(&parts_of("singleArrow", "", 100.0, 20.0)[0].cmds);
    assert!((wide[2] - 0.8).abs() < 1.0e-9, "the head is a part of the width, not of the shorter side");
    // a manual input has a slant of 30 pixels
    assert!((numbers(&parts_of("manualInput", "", 100.0, 100.0)[0].cmds)[1] - 0.3).abs() < 1.0e-9);
    // stored data: the left side bulges out to the left of the box, the right side is hollow
    let stored = unit_points("dataStorage", "size=0.1;");
    assert!(stored.iter().all(|p| p.0 >= -1.0e-9) && stored.iter().any(|p| p.0 < 1.0e-6 && p.1 > 0.4 && p.1 < 0.6), "the left bulge reaches the left edge in the middle");
    assert!(stored.iter().filter(|p| p.1 > 0.49 && p.1 < 0.51).all(|p| p.0 < 0.95 || p.0 < 1.0 - 1.0e-9) && stored.iter().any(|p| (p.1 - 0.5).abs() < 0.01 && (p.0 - 0.9).abs() < 0.01), "the right side is hollow by `size`");
    // a tape dips down at the left of its top edge and rises at the right
    let tape = unit_points("tape", "");
    assert!(tape[..11].iter().any(|p| p.1 > 0.12) && tape[11..22].iter().all(|p| p.1 < 0.101), "{:?}", &tape[..22]);
}

// spec: DIO-072, DIO-060, DIO-074
#[test]
fn dio_072_the_round_end_of_a_delay_reaches_min_width_and_half_the_height_inwards() {
    let delay = |w: f64, h: f64| numbers(&parts_of("delay", "", w, h)[0].cmds)[2];
    assert!((delay(100.0, 40.0) - 0.8).abs() < 1.0e-9, "20 pixels of 100");
    assert!((delay(10.0, 40.0) - 0.0).abs() < 1.0e-9, "all of a narrow box");
    assert!((numbers(&parts_of("display", "", 100.0, 40.0)[0].cmds)[4] - 0.8).abs() < 1.0e-9);
}

// spec: DIO-074
#[test]
fn dio_074_a_frame_does_not_fill_its_body_and_the_component_and_module_have_their_tabs() {
    let r = render(&shape("f", "shape=umlFrame;fillColor=#ff0000;width=60;height=30;", 0.0, 0.0, 200.0, 100.0));
    let frame = item(&r, "f");
    assert_eq!(frame.paths.len(), 2);
    assert!(frame.paths[0].fill.is_none() && frame.paths[0].stroke.is_some(), "the body has an outline and no fill");
    assert_eq!(frame.paths[1].fill, Some(Paint::Solid(Color::rgb(255, 0, 0))), "the tag has the fill");
    let with_body = render(&shape("f", "shape=umlFrame;swimlaneFillColor=#00ff00;", 0.0, 0.0, 200.0, 100.0));
    assert!(item(&with_body, "f").paths[0].fill.is_some());
    // component: jettyWidth 32 and jettyHeight 12, the tabs centred at 0.3 and 0.7 of the height
    let component = parts_of("component", "", 100.0, 100.0);
    assert_eq!(component.len(), 3);
    let tab = numbers(&component[1].cmds);
    assert!((tab[1] - 0.24).abs() < 1.0e-9 && (tab[5] - 0.36).abs() < 1.0e-9 && (tab[2] - 0.32).abs() < 1.0e-9);
    // module: jettyWidth 20 and jettyHeight 10, the first tab one jettyHeight from the top, the second two below it
    let module = parts_of("module", "", 100.0, 100.0);
    assert!((numbers(&module[1].cmds)[1] - 0.1).abs() < 1.0e-9 && (numbers(&module[2].cmds)[1] - 0.3).abs() < 1.0e-9);
}

fn table(style: &str, rows: usize, columns: usize, extra: &str) -> String {
    let mut cells = shape("t", style, 0.0, 0.0, 300.0, 100.0 * rows as f64 / 2.0);
    for r in 0..rows {
        cells.push_str(&shape_in(&format!("r{r}"), "t", "shape=tableRow;", 0.0, 50.0 * r as f64 + 0.0, 300.0, 50.0));
        for c in 0..columns {
            cells.push_str(&shape_in(&format!("c{r}{c}"), &format!("r{r}"), "shape=partialRectangle;top=0;left=0;bottom=0;right=0;fillColor=none;", 300.0 / columns as f64 * c as f64, 0.0, 300.0 / columns as f64, 50.0));
        }
    }
    cells + extra
}

// spec: DIO-075
#[test]
fn dio_075_a_table_draws_the_lines_between_its_rows_and_columns_itself() {
    let r = render(&table("shape=table;startSize=0;container=1;", 2, 3, ""));
    let t = item(&r, "t");
    assert_eq!(t.paths.len(), 2, "the outline and the grid");
    assert_eq!(t.paths[1].cmds, vec![PathCmd::Move(0.0, 50.0), PathCmd::Line(300.0, 50.0), PathCmd::Move(100.0, 0.0), PathCmd::Line(100.0, 100.0), PathCmd::Move(200.0, 0.0), PathCmd::Line(200.0, 100.0)]);
    assert_eq!(t.kind, shale_source_protocol::ItemKind::Container);
    let no_rows = render(&table("shape=table;startSize=0;rowLines=0;", 2, 3, ""));
    assert_eq!(item(&no_rows, "t").paths[1].cmds.len(), 4, "only the two column lines");
    let no_lines = render(&table("shape=table;startSize=0;rowLines=0;columnLines=0;", 2, 3, ""));
    assert_eq!(item(&no_lines, "t").paths.len(), 1);
    let one = render(&table("shape=table;startSize=0;", 1, 1, ""));
    assert_eq!(item(&one, "t").paths.len(), 1, "one row and one cell have no line between");
}

// spec: DIO-075
#[test]
fn dio_075_a_hidden_row_has_no_line_and_a_table_with_a_title_has_the_label_in_it() {
    let hidden = "<mxCell id=\"gone\" value=\"\" style=\"shape=tableRow;\" vertex=\"1\" parent=\"t\" visible=\"0\"><mxGeometry y=\"100\" width=\"300\" height=\"50\" as=\"geometry\"/></mxCell>";
    let r = render(&table("shape=table;startSize=0;", 2, 1, hidden));
    assert_eq!(item(&r, "t").paths[1].cmds, vec![PathCmd::Move(0.0, 50.0), PathCmd::Line(300.0, 50.0)], "the hidden row is not counted");
    // an ER table: a title of 30 and rows with one cell each
    let er = shape("t", "shape=table;startSize=30;container=1;", 0.0, 0.0, 180.0, 90.0)
        + &shape_in("r1", "t", "shape=tableRow;", 0.0, 30.0, 180.0, 30.0)
        + &shape_in("k1", "r1", "shape=partialRectangle;fillColor=none;", 0.0, 0.0, 180.0, 30.0)
        + &shape_in("r2", "t", "shape=tableRow;", 0.0, 60.0, 180.0, 30.0)
        + &shape_in("k2", "r2", "shape=partialRectangle;fillColor=none;", 0.0, 0.0, 180.0, 30.0);
    let r = render(&er);
    let t = item(&r, "t");
    assert_eq!(t.paths.last().unwrap().cmds, vec![PathCmd::Move(0.0, 60.0), PathCmd::Line(180.0, 60.0)], "one line between the rows and none between columns");
    assert!(t.texts[0].rect.iter().zip([2.0, 2.0, 176.0, 26.0]).all(|(a, b)| (a - b).abs() < 1.0e-9), "the label is in the title: {:?}", t.texts[0].rect);
}

// spec: DIO-071
#[test]
fn dio_071_a_colour_that_is_inherit_is_the_one_of_the_parent_and_the_default_when_there_is_none() {
    let cells = shape("p", "strokeColor=#ff0000;fillColor=#00ff00;", 0.0, 0.0, 100.0, 100.0)
        + &shape_in("c", "p", "strokeColor=inherit;fillColor=inherit;fontColor=inherit;", 0.0, 0.0, 10.0, 10.0)
        + &shape_in("g", "c", "strokeColor=inherit;", 0.0, 0.0, 5.0, 5.0)
        + &shape("lone", "strokeColor=inherit;fillColor=inherit;", 0.0, 0.0, 5.0, 5.0);
    let r = render(&cells);
    let red = Some(Paint::Solid(Color::rgb(255, 0, 0)));
    assert_eq!(item(&r, "c").paths[0].stroke.as_ref().map(|s| s.paint.clone()), red);
    assert_eq!(item(&r, "c").paths[0].fill, Some(Paint::Solid(Color::rgb(0, 255, 0))));
    assert_eq!(item(&r, "g").paths[0].stroke.as_ref().map(|s| s.paint.clone()), red, "a grandchild inherits what its parent inherited");
    assert_eq!(item(&r, "lone").paths[0].stroke.as_ref().map(|s| s.paint.clone()), Some(Paint::Solid(Color::Role(ThemeRole::Line))));
    assert_eq!(item(&r, "lone").paths[0].fill, Some(Paint::Solid(Color::Role(ThemeRole::Surface))));
}

// spec: DIO-077
#[test]
fn dio_077_a_text_with_no_width_does_not_wrap() {
    let flat = render(&shape("z", "whiteSpace=wrap;", 5.0, 5.0, 0.0, 0.0));
    assert!(!item(&flat, "z").texts[0].wrap);
    let wide = render(&shape("w", "whiteSpace=wrap;", 5.0, 5.0, 50.0, 20.0));
    assert!(item(&wide, "w").texts[0].wrap);
}
