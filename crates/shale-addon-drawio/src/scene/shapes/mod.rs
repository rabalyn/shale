//! The shapes (DIO-072 to DIO-076): a table of names to functions, each drawing in **unit space** (x and y from 0 to 1 in the bounds of the
//! cell, y down). Adding a shape is one entry in [`SHAPES`] and one function. A function reads its parameters from the style through
//! [`Args`]; a size in pixels is turned into a fraction of the bounds with [`fr`], which is 0 for a box with no width or height, so a shape never
//! divides by zero. [`Xf`] maps the unit space into the page: the bounds, `direction` (quarter turns in the same bounds) and the flips.
//!
//! The pictures are our own drawings of the shapes of the draw.io library, written from memory of how they look: not copies, and not equal to
//! draw.io's, line for line.

mod basic;
mod container;
mod er;
mod flow;
mod uml;

use crate::geom::fin;
use crate::model::Rect;
use crate::style::Style;
use shale_source_protocol::PathCmd;

/// The kappa of a circle drawn with four cubic curves.
pub const K: f64 = 0.552_284_749_8;

/// What a function of a shape reads: the style and the size of the shape in pixels (with the sides swapped for a direction that turns the
/// shape by a quarter, so that a size in pixels is read along the shape's own axes).
pub struct Args<'a> {
    pub style: &'a Style,
    pub w: f64,
    pub h: f64,
}

impl<'a> Args<'a> {
    pub fn new(style: &'a Style, w: f64, h: f64) -> Args<'a> {
        Args { style, w: w.max(0.0), h: h.max(0.0) }
    }

    /// A number of the style, `default` when the key is missing or not a number.
    pub fn num(&self, key: &str, default: f64) -> f64 {
        self.style.number(key, -1.0e7, 1.0e7).unwrap_or(default)
    }

    /// A flag of the style, `default` when the key is missing.
    pub fn flag(&self, key: &str, default: bool) -> bool {
        self.style.boolean(key).unwrap_or(default)
    }

    /// `size` as a fraction of `dim` between 0 and `max`: `default` (a fraction) when it is missing, and with `fixedSize=1` pixels (20 when missing).
    pub fn size_frac(&self, default: f64, dim: f64, max: f64) -> f64 {
        if self.flag("fixedSize", false) {
            fr(self.num("size", 20.0).max(0.0), dim).min(max)
        } else {
            self.num("size", default).clamp(0.0, max)
        }
    }
}

/// `px` pixels as a fraction of `dim`: 0 when `dim` has no size, never more than 1, never negative.
pub fn fr(px: f64, dim: f64) -> f64 {
    if dim > 1.0e-9 && px.is_finite() {
        (px / dim).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// What the inside of a part is painted with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fill {
    /// Not filled.
    None,
    /// The fill of the style, with its gradient.
    Main,
    /// `swimlaneFillColor`: the body of a swimlane.
    Body,
    /// A faint dark layer over the fill (the side of a cube).
    Shade,
    /// A faint light layer over the fill (the top of a cube).
    Light,
}

/// What the line of a part is painted with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    /// No line.
    None,
    /// The stroke of the style.
    Main,
    /// `separatorColor` when the style has one, else the stroke.
    Separator,
    /// The stroke of the style, dashed (the life line of a lifeline).
    Dashed,
}

/// One path of a shape in unit space, with its paint.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub cmds: Vec<PathCmd>,
    pub fill: Fill,
    pub line: Line,
}

impl Part {
    pub fn new(cmds: Vec<PathCmd>, fill: Fill, line: Line) -> Part {
        Part { cmds, fill, line }
    }

    /// Filled with the fill and drawn with the stroke.
    pub fn fill_stroke(cmds: Vec<PathCmd>) -> Part {
        Part::new(cmds, Fill::Main, Line::Main)
    }

    /// Only the stroke.
    pub fn stroke(cmds: Vec<PathCmd>) -> Part {
        Part::new(cmds, Fill::None, Line::Main)
    }
}

/// A path being built in unit space.
pub struct Pb(Vec<PathCmd>);

impl Default for Pb {
    fn default() -> Self {
        Pb::new()
    }
}

impl Pb {
    pub fn new() -> Pb {
        Pb(Vec::new())
    }

    pub fn m(mut self, x: f64, y: f64) -> Pb {
        self.0.push(PathCmd::Move(x, y));
        self
    }

    pub fn l(mut self, x: f64, y: f64) -> Pb {
        self.0.push(PathCmd::Line(x, y));
        self
    }

    pub fn q(mut self, cx: f64, cy: f64, x: f64, y: f64) -> Pb {
        self.0.push(PathCmd::Quad(cx, cy, x, y));
        self
    }

    pub fn c(mut self, c1x: f64, c1y: f64, c2x: f64, c2y: f64, x: f64, y: f64) -> Pb {
        self.0.push(PathCmd::Cubic(c1x, c1y, c2x, c2y, x, y));
        self
    }

    pub fn z(mut self) -> Pb {
        self.0.push(PathCmd::Close);
        self
    }

    /// A closed polygon through the points.
    pub fn poly(points: &[(f64, f64)]) -> Pb {
        let mut pb = Pb::new();
        for (i, (x, y)) in points.iter().enumerate() {
            pb = if i == 0 { pb.m(*x, *y) } else { pb.l(*x, *y) };
        }
        pb.z()
    }

    /// An open line through the points.
    pub fn open(points: &[(f64, f64)]) -> Pb {
        let mut pb = Pb::new();
        for (i, (x, y)) in points.iter().enumerate() {
            pb = if i == 0 { pb.m(*x, *y) } else { pb.l(*x, *y) };
        }
        pb
    }

    /// A closed rectangle.
    pub fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Pb {
        Pb::poly(&[(x0, y0), (x1, y0), (x1, y1), (x0, y1)])
    }

    /// A closed ellipse of four curves.
    pub fn ellipse(cx: f64, cy: f64, rx: f64, ry: f64) -> Pb {
        Pb::new()
            .m(cx + rx, cy)
            .c(cx + rx, cy + K * ry, cx + K * rx, cy + ry, cx, cy + ry)
            .c(cx - K * rx, cy + ry, cx - rx, cy + K * ry, cx - rx, cy)
            .c(cx - rx, cy - K * ry, cx - K * rx, cy - ry, cx, cy - ry)
            .c(cx + K * rx, cy - ry, cx + rx, cy - K * ry, cx + rx, cy)
            .z()
    }

    /// A closed rectangle with rounded corners of radius `rx` by `ry`.
    pub fn rrect(x0: f64, y0: f64, x1: f64, y1: f64, rx: f64, ry: f64) -> Pb {
        Pb::new()
            .m(x0 + rx, y0)
            .l(x1 - rx, y0)
            .c(x1 - rx + K * rx, y0, x1, y0 + ry - K * ry, x1, y0 + ry)
            .l(x1, y1 - ry)
            .c(x1, y1 - ry + K * ry, x1 - rx + K * rx, y1, x1 - rx, y1)
            .l(x0 + rx, y1)
            .c(x0 + rx - K * rx, y1, x0, y1 - ry + K * ry, x0, y1 - ry)
            .l(x0, y0 + ry)
            .c(x0, y0 + ry - K * ry, x0 + rx - K * rx, y0, x0 + rx, y0)
            .z()
    }

    pub fn done(self) -> Vec<PathCmd> {
        self.0
    }
}

type BuildFn = fn(&Args) -> Vec<Part>;
/// The part of the unit square the label sits in, `[x0, y0, x1, y1]`.
type LabelFn = fn(&Args) -> [f64; 4];

/// A shape of the table.
pub struct Shape {
    pub name: &'static str,
    pub build: BuildFn,
    pub label: Option<LabelFn>,
}

const fn plain(name: &'static str, build: BuildFn) -> Shape {
    Shape { name, build, label: None }
}

const fn labelled(name: &'static str, build: BuildFn, label: LabelFn) -> Shape {
    Shape { name, build, label: Some(label) }
}

/// Every shape this add-on draws, by the name `shape=` has in the style. One entry per shape (DIO-072).
pub static SHAPES: &[Shape] = &[
    plain("rectangle", basic::rectangle),
    plain("rounded", basic::rounded),
    plain("terminator", basic::terminator),
    plain("ellipse", basic::ellipse),
    plain("doubleEllipse", basic::double_ellipse),
    plain("rhombus", basic::rhombus),
    plain("triangle", basic::triangle),
    plain("hexagon", basic::hexagon),
    plain("parallelogram", basic::parallelogram),
    plain("trapezoid", basic::trapezoid),
    plain("cylinder", basic::cylinder),
    plain("cylinder2", basic::cylinder3),
    plain("cylinder3", basic::cylinder3),
    plain("cloud", basic::cloud),
    plain("note", basic::note),
    plain("note2", basic::note),
    plain("card", basic::card),
    plain("callout", basic::callout),
    plain("step", basic::step),
    plain("cube", basic::cube),
    plain("folder", basic::folder),
    plain("package", basic::package),
    plain("line", basic::line),
    plain("singleArrow", basic::single_arrow),
    plain("doubleArrow", basic::double_arrow),
    plain("cross", basic::cross),
    plain("corner", basic::corner),
    plain("tee", basic::tee),
    plain("curlyBracket", basic::curly_bracket),
    plain("actor", basic::actor),
    plain("image", basic::nothing),
    plain("label", basic::rectangle),
    plain("process", flow::process),
    plain("document", flow::document),
    plain("tape", flow::tape),
    plain("dataStorage", flow::data_storage),
    plain("datastore", flow::datastore),
    plain("internalStorage", flow::internal_storage),
    plain("manualInput", flow::manual_input),
    plain("loopLimit", flow::loop_limit),
    plain("offPageConnector", flow::off_page_connector),
    plain("delay", flow::delay),
    plain("display", flow::display),
    plain("or", flow::or_gate),
    plain("xor", flow::xor_gate),
    plain("orEllipse", flow::or_ellipse),
    plain("sumEllipse", flow::sum_ellipse),
    plain("umlActor", uml::uml_actor),
    labelled("umlLifeline", uml::uml_lifeline, uml::lifeline_label),
    labelled("umlFrame", uml::uml_frame, uml::frame_label),
    plain("umlBoundary", uml::uml_boundary),
    plain("umlEntity", uml::uml_entity),
    plain("umlControl", uml::uml_control),
    plain("umlDestroy", uml::uml_destroy),
    plain("component", uml::component),
    plain("module", uml::module),
    plain("lollipop", uml::lollipop),
    plain("requires", uml::requires),
    labelled("swimlane", container::swimlane, container::swimlane_label),
    labelled("table", container::table, container::table_label),
    plain("tableRow", er::partial_rectangle),
    plain("tableCell", er::partial_rectangle),
    plain("partialRectangle", er::partial_rectangle),
];

/// Names of the flowchart library that are one of the shapes above (DIO-073); every other `mxgraph.*` name is not drawn.
static ALIASES: &[(&str, &str)] = &[
    ("rect", "rectangle"),
    ("text", "rectangle"),
    ("mxgraph.flowchart.process", "rectangle"),
    ("mxgraph.flowchart.alternate_process", "rounded"),
    ("mxgraph.flowchart.decision", "rhombus"),
    ("mxgraph.flowchart.terminator", "terminator"),
    ("mxgraph.flowchart.start_1", "terminator"),
    ("mxgraph.flowchart.start_2", "ellipse"),
    ("mxgraph.flowchart.data", "parallelogram"),
    ("mxgraph.flowchart.document", "document"),
    ("mxgraph.flowchart.stored_data", "dataStorage"),
    ("mxgraph.flowchart.predefined_process", "process"),
    ("mxgraph.flowchart.internal_storage", "internalStorage"),
    ("mxgraph.flowchart.manual_input", "manualInput"),
    ("mxgraph.flowchart.delay", "delay"),
    ("mxgraph.flowchart.display", "display"),
    ("mxgraph.flowchart.or", "orEllipse"),
    ("mxgraph.flowchart.summing_function", "sumEllipse"),
    ("mxgraph.flowchart.database", "cylinder3"),
    ("mxgraph.flowchart.direct_data", "cylinder3"),
    ("mxgraph.flowchart.off-page_reference", "offPageConnector"),
    ("mxgraph.flowchart.preparation", "hexagon"),
    ("mxgraph.flowchart.loop_limit", "loopLimit"),
    ("mxgraph.flowchart.paper_tape", "tape"),
    ("mxgraph.flowchart.on-page_reference", "ellipse"),
    ("mxgraph.flowchart.manual_operation", "trapezoid"),
];

/// What a `shape=` value is.
pub enum Resolved {
    /// A shape of the table.
    Shape(&'static Shape),
    /// A shape this add-on does not draw; the text is its name, shortened, for the note.
    Unsupported(String),
}

/// The shape a style names: `shape=` (a stylesheet name sets it too), `rectangle` when there is none.
pub fn resolve(style: &Style) -> Resolved {
    let name = style.get("shape").map(str::trim).filter(|s| !s.is_empty()).unwrap_or("rectangle");
    if let Some(shape) = SHAPES.iter().find(|s| s.name == name) {
        return Resolved::Shape(shape);
    }
    if let Some((_, target)) = ALIASES.iter().find(|(alias, _)| *alias == name) {
        if let Some(shape) = SHAPES.iter().find(|s| s.name == *target) {
            return Resolved::Shape(shape);
        }
    }
    let short = if name.starts_with("stencil(") { "stencil".to_string() } else { name.chars().filter(|c| !c.is_control()).take(60).collect() };
    Resolved::Unsupported(short)
}

/// Quarter turns of `direction`: 0 east (the default), 1 south, 2 west, 3 north.
pub fn quarter_turns(style: &Style) -> u8 {
    match style.get("direction").map(str::trim) {
        Some("south") => 1,
        Some("west") => 2,
        Some("north") => 3,
        _ => 0,
    }
}

/// The map of unit space into the page for one cell.
#[derive(Clone, Copy, Debug)]
pub struct Xf {
    pub rect: Rect,
    pub turns: u8,
    pub flip_h: bool,
    pub flip_v: bool,
}

impl Xf {
    /// The map of a cell with these bounds and this style (`direction`, `flipH`, `flipV`).
    pub fn of(rect: Rect, style: &Style) -> Xf {
        Xf { rect, turns: quarter_turns(style), flip_h: style.boolean("flipH") == Some(true), flip_v: style.boolean("flipV") == Some(true) }
    }

    /// The size a shape function reads: the sides swap for a quarter turn.
    pub fn args_size(&self) -> (f64, f64) {
        if self.turns % 2 == 1 {
            (self.rect.height, self.rect.width)
        } else {
            (self.rect.width, self.rect.height)
        }
    }

    /// A point of unit space in the page.
    pub fn point(&self, u: f64, v: f64) -> (f64, f64) {
        let (a, b) = match self.turns % 4 {
            0 => (u, v),
            1 => (1.0 - v, u),
            2 => (1.0 - u, 1.0 - v),
            _ => (v, 1.0 - u),
        };
        let a = if self.flip_h { 1.0 - a } else { a };
        let b = if self.flip_v { 1.0 - b } else { b };
        (fin(self.rect.x + a * self.rect.width), fin(self.rect.y + b * self.rect.height))
    }

    /// The commands of unit space in the page.
    pub fn cmds(&self, cmds: &[PathCmd]) -> Vec<PathCmd> {
        cmds.iter()
            .map(|c| match *c {
                PathCmd::Move(x, y) => {
                    let p = self.point(x, y);
                    PathCmd::Move(p.0, p.1)
                }
                PathCmd::Line(x, y) => {
                    let p = self.point(x, y);
                    PathCmd::Line(p.0, p.1)
                }
                PathCmd::Quad(cx, cy, x, y) => {
                    let (a, b) = (self.point(cx, cy), self.point(x, y));
                    PathCmd::Quad(a.0, a.1, b.0, b.1)
                }
                PathCmd::Cubic(c1x, c1y, c2x, c2y, x, y) => {
                    let (a, b, c) = (self.point(c1x, c1y), self.point(c2x, c2y), self.point(x, y));
                    PathCmd::Cubic(a.0, a.1, b.0, b.1, c.0, c.1)
                }
                PathCmd::Close => PathCmd::Close,
            })
            .collect()
    }

    /// A rectangle `[x0, y0, x1, y1]` of unit space as a box in the page (the label rectangle of a shape, which does not turn).
    pub fn unit_rect(&self, r: [f64; 4]) -> Rect {
        let x = self.rect.x + r[0] * self.rect.width;
        let y = self.rect.y + r[1] * self.rect.height;
        Rect { x: fin(x), y: fin(y), width: fin(((r[2] - r[0]) * self.rect.width).max(0.0)), height: fin(((r[3] - r[1]) * self.rect.height).max(0.0)) }
    }
}

/// The outline of the shapes whose perimeter is not a rectangle or an ellipse, as a polygon of unit space (DIO-081); none for the others.
pub fn outline(name: &str, a: &Args) -> Option<Vec<(f64, f64)>> {
    match name {
        "rhombus" => Some(basic::rhombus_points()),
        "triangle" => Some(basic::triangle_points()),
        "hexagon" => Some(basic::hexagon_points(a)),
        "parallelogram" => Some(basic::parallelogram_points(a)),
        "trapezoid" => Some(basic::trapezoid_points(a)),
        "step" => Some(basic::step_points(a)),
        _ => None,
    }
}

/// The names of every shape of the table, for the tests.
pub fn names() -> Vec<&'static str> {
    SHAPES.iter().map(|s| s.name).collect()
}
