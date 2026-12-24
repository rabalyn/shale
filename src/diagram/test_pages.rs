//! Builders for the tests of the painter: small valid pages, and the shapes of a page made inside an egui pass (the text needs the fonts).

use super::{page_shapes, PageIndex, PageView, PictureState};
use crate::diagram::Look;
use crate::diagram_canvas::View;
use eframe::egui::epaint::ColorMode;
use eframe::egui::{self, Color32, Pos2, Rect, Shape, Vec2};
use shale_source_protocol as proto;
use shale_source_protocol::validate::Validate;
use std::collections::HashSet;

impl Look {
    /// The dark screen: light text and lines, a card a little lighter than the dark ground.
    pub fn dark() -> Look {
        Look { text: Color32::from_rgb(218, 218, 218), line: Color32::from_rgb(218, 218, 218), surface: Color32::from_rgb(38, 38, 38), page: crate::diagram_canvas::canvas_background(true) }
    }

    /// The light screen: dark text and lines on white.
    pub fn light() -> Look {
        Look { text: Color32::from_rgb(30, 30, 30), line: Color32::from_rgb(30, 30, 30), surface: Color32::WHITE, page: crate::diagram_canvas::canvas_background(false) }
    }
}

pub fn rgb(r: u8, g: u8, b: u8) -> proto::Paint {
    proto::Paint::Solid(proto::Color::rgb(r, g, b))
}

pub fn role(role: proto::ThemeRole) -> proto::Paint {
    proto::Paint::Solid(proto::Color::Role(role))
}

pub fn rect_cmds(x: f64, y: f64, w: f64, h: f64) -> Vec<proto::PathCmd> {
    use proto::PathCmd::{Close, Line, Move};
    vec![Move(x, y), Line(x + w, y), Line(x + w, y + h), Line(x, y + h), Close]
}

/// A closed polygon through the points.
pub fn poly_cmds(pts: &[(f64, f64)]) -> Vec<proto::PathCmd> {
    let mut v: Vec<proto::PathCmd> = pts.iter().enumerate().map(|(i, p)| if i == 0 { proto::PathCmd::Move(p.0, p.1) } else { proto::PathCmd::Line(p.0, p.1) }).collect();
    v.push(proto::PathCmd::Close);
    v
}

pub fn line_stroke(width: f64, paint: proto::Paint) -> proto::Stroke {
    proto::Stroke { paint, width, dash: vec![] }
}

pub fn path(cmds: Vec<proto::PathCmd>, fill: Option<proto::Paint>, stroke: Option<proto::Stroke>) -> proto::PathShape {
    proto::PathShape { cmds, fill, stroke }
}

/// A shape on layer `l1` whose bounds are `b`, with the paths.
pub fn shape(id: &str, b: [f64; 4], paths: Vec<proto::PathShape>) -> proto::DisplayItem {
    let mut it = proto::DisplayItem::new(id, "l1", proto::ItemKind::Shape, b);
    it.paths = paths;
    it
}

/// A filled rectangle that is its own bounds.
pub fn filled_rect(id: &str, b: [f64; 4], paint: proto::Paint) -> proto::DisplayItem {
    shape(id, b, vec![path(rect_cmds(b[0], b[1], b[2], b[3]), Some(paint), None)])
}

pub fn run(text: &str, size: f64) -> proto::Run {
    proto::Run { text: text.to_string(), bold: false, italic: false, underline: false, strike: false, size, paint: None, mono: false }
}

pub fn text_box(rect: [f64; 4], text: &str, size: f64) -> proto::TextBox {
    proto::TextBox { rect, rotation: 0.0, align: proto::TextAlign::Center, valign: proto::VerticalAlign::Middle, wrap: false, background: None, runs: vec![run(text, size)] }
}

/// A valid page of 400 by 300 with the layers `l1` and `l2` and the items.
pub fn page(items: Vec<proto::DisplayItem>) -> proto::DisplayPage {
    let p = proto::DisplayPage { version: 1, id: "p".into(), name: "P".into(), size: [400.0, 300.0], background: None, layers: vec![proto::DisplayLayer::new("l1", "One"), proto::DisplayLayer::new("l2", "Two")], items };
    p.validate().expect("the test page is valid");
    p
}

pub fn view1() -> View {
    View { origin: Pos2::ZERO, offset: Vec2::ZERO, zoom: 1.0 }
}

pub fn screen() -> Rect {
    Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 300.0))
}

/// The shapes of the page in an egui pass.
pub fn shapes_with(page: &proto::DisplayPage, look: &Look, hidden: &HashSet<String>, view: View, visible: Rect, pictures: &dyn Fn(&proto::Picture) -> PictureState) -> Vec<Shape> {
    let ctx = egui::Context::default();
    crate::theme::install_fonts(&ctx);
    let index = PageIndex::new(page);
    let mut out = Vec::new();
    ctx.run_ui(egui::RawInput::default(), |ui| {
        let pv = PageView { page, index: &index, view, look, hidden_layers: hidden, pictures };
        out = page_shapes(ui.painter(), &pv, visible);
    })
    .textures_delta
    .clear();
    out
}

/// The shapes of the page at zoom 1 with the dark look, no hidden layer and no picture.
pub fn shapes_of(page: &proto::DisplayPage) -> Vec<Shape> {
    shapes_with(page, &Look::dark(), &HashSet::new(), view1(), screen(), &|_| PictureState::Failed)
}

/// The points of every path and mesh of the shapes.
pub fn points(shapes: &[Shape]) -> Vec<Pos2> {
    let mut out = Vec::new();
    for s in shapes {
        match s {
            Shape::Path(p) => out.extend(p.points.iter().copied()),
            Shape::Mesh(m) => out.extend(m.vertices.iter().map(|v| v.pos)),
            _ => {}
        }
    }
    out
}

/// The fill colours of the filled paths (the convex polygons) in order.
pub fn path_fills(shapes: &[Shape]) -> Vec<Color32> {
    shapes.iter().filter_map(|s| if let Shape::Path(p) = s { (p.fill != Color32::TRANSPARENT).then_some(p.fill) } else { None }).collect()
}

/// The colour of the line of a path shape.
pub fn line_color(s: &Shape) -> Option<Color32> {
    match s {
        Shape::Path(p) => match &p.stroke.color {
            ColorMode::Solid(c) => Some(*c),
            _ => None,
        },
        _ => None,
    }
}

fn tri_area(a: Pos2, b: Pos2, c: Pos2) -> f32 {
    ((b - a).x * (c - a).y - (b - a).y * (c - a).x).abs() / 2.0
}

/// The area of the meshes and of the filled paths together.
pub fn area(shapes: &[Shape]) -> f32 {
    let mut total = 0.0;
    for s in shapes {
        match s {
            Shape::Mesh(m) => total += m.triangles().map(|t| tri_area(m.vertices[t[0] as usize].pos, m.vertices[t[1] as usize].pos, m.vertices[t[2] as usize].pos)).sum::<f32>(),
            Shape::Path(p) if p.fill != Color32::TRANSPARENT && p.points.len() >= 3 => {
                total += (1..p.points.len() - 1).map(|i| tri_area(p.points[0], p.points[i], p.points[i + 1])).sum::<f32>();
            }
            _ => {}
        }
    }
    total
}

fn in_triangle(p: Pos2, a: Pos2, b: Pos2, c: Pos2) -> bool {
    let side = |u: Pos2, v: Pos2| (v.x - u.x) * (p.y - u.y) - (v.y - u.y) * (p.x - u.x);
    let (d1, d2, d3) = (side(a, b), side(b, c), side(c, a));
    !((d1 < 0.0 || d2 < 0.0 || d3 < 0.0) && (d1 > 0.0 || d2 > 0.0 || d3 > 0.0))
}

/// Whether a mesh or filled path of the shapes covers the point.
pub fn covers(shapes: &[Shape], p: Pos2) -> bool {
    shapes.iter().any(|s| match s {
        Shape::Mesh(m) => m.triangles().any(|t| in_triangle(p, m.vertices[t[0] as usize].pos, m.vertices[t[1] as usize].pos, m.vertices[t[2] as usize].pos)),
        Shape::Path(pa) if pa.fill != Color32::TRANSPARENT && pa.points.len() >= 3 => (1..pa.points.len() - 1).any(|i| in_triangle(p, pa.points[0], pa.points[i], pa.points[i + 1])),
        _ => false,
    })
}
