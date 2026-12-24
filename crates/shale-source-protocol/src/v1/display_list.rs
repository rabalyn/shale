//! The display list (#1435, ADR-0083 decision 3, EXT-345 to EXT-348, EXT-360): what a file-format add-on returns for one page of a diagram, as **plain data**.
//! The host paints it with its own painter; the add-on draws nothing and the list holds no code. The protocol crate does no I/O (EXT-073): a list
//! is read from bytes ([`DisplayPage::parse`]) and checked ([`DisplayPage::validate`]) here, and written to the output folder by the helper.
//!
//! **Units.** Page units, one unit is one point at zoom 1; the y axis points down, the origin is the top left of the page. Rotation is in degrees, clockwise,
//! about the centre of `bounds`. The coordinates of the commands of a path are page coordinates **before** the rotation of their item.
//!
//! **Order.** `items` is the paint order, first is the back. The parent of an item is another item of the page (a container or a group); the
//! parent does not change the paint order, it is what moves together in the editing, and it carries **no transform**: `bounds` and every
//! coordinate are already page coordinates, the add-on resolves nesting and rotated parents. Within an item the host paints the paths, then the
//! picture, then the texts; the heads of an edge belong to the last and the first stroked path. `opacity` is of the item **alone**, not of its
//! children (draw.io does it so); an add-on whose format inherits opacity multiplies it itself.
//!
//! **Colours.** [`Color`] is `#rrggbb`, `#rrggbbaa` or a theme role (`text`, `line`, `surface`), so a diagram with its default colours follows dark mode
//! (EXT-347). A [`Paint`] is a colour or a gradient between two colours.
//!
//! **Text** is plain runs (EXT-347): the add-on reduces HTML labels and no markup reaches the host, which lays the text out. A line break is `\n`.
//!
//! **What is open.** Unknown fields are ignored (EXT-006). The words of [`ItemKind`], [`TextAlign`], [`VerticalAlign`], [`GradientDirection`], [`Head`] and
//! the `kind` of a [`Port`] are open: a word this Shale does not know does not refuse the list; the host paints an unknown item kind as a `placeholder`, an
//! unknown alignment as `center` or `middle`, an unknown gradient direction as the first colour alone, an unknown head as `arrow` (what `paint_head` of
//! `src/diagram_canvas/stroke.rs` does with a name it does not know) and an unknown port kind as no kind (SHAPE-010: a kind is added without a new format
//! number). Closed are what the host cannot guess: the version, a theme role, the media type of a picture and the letter of a path command; a list that
//! has one it does not know is refused whole.

use super::engine::check_entry;
use super::importers::plain_part;
use crate::validate::{check_id, check_len, fail, Validate, ValidationError};
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::{HashMap, HashSet};

/// The version of the display list that this code writes and reads (EXT-348); a list of another version is refused.
pub const DISPLAY_VERSION: u32 = 1;
/// The most items of one page (EXT-360).
pub const MAX_DISPLAY_ITEMS: usize = 20_000;
/// The most path commands of one page, all items together (EXT-360).
pub const MAX_DISPLAY_COMMANDS: usize = 500_000;
/// The most characters all texts of one page may have together.
pub const MAX_PAGE_TEXT_CHARS: usize = 1_000_000;
/// The most characters of one text, all its runs together (EXT-360).
pub const MAX_TEXT_CHARS: usize = 10_000;
/// The deepest nesting of parents: an item with 64 ancestors is the deepest (EXT-348).
pub const MAX_DISPLAY_DEPTH: usize = 64;
/// The largest number a coordinate, a size or a width may be, in either direction (EXT-348).
pub const MAX_DISPLAY_COORD: f64 = 10_000_000.0;
/// The largest display list of one page as a file, in bytes (EXT-360).
pub const MAX_DISPLAY_LIST_BYTES: u64 = 64 << 20;
/// The largest picture file, in bytes (EXT-360 allows 64 MiB of pictures for a whole file; the host adds them up).
pub const MAX_PICTURE_BYTES: u64 = 64 << 20;
/// The most layers of a page.
pub const MAX_DISPLAY_LAYERS: usize = 256;
/// The most paths, texts, runs of one text, ports or waypoints of one item.
pub const MAX_ITEM_PARTS: usize = 1000;
/// The most numbers of a dash pattern.
pub const MAX_DASH: usize = 16;
/// The longest name of a page or a layer, in characters.
pub const MAX_NAME_CHARS: usize = 200;
/// The longest link of an item, in characters.
pub const MAX_LINK_CHARS: usize = 2048;
/// The longest tooltip of an item, in characters.
pub const MAX_TOOLTIP_CHARS: usize = 1000;

/// The limits [`DisplayPage::validate_with`] applies. [`DisplayLimits::STANDARD`] holds the ones of EXT-360; a test passes smaller ones to meet a limit without
/// building a page of the full size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplayLimits {
    pub items: usize,
    pub commands: usize,
    pub text_chars: usize,
    pub page_text_chars: usize,
}

impl DisplayLimits {
    /// 20,000 items, 500,000 path commands, 10,000 characters per text and 1,000,000 per page (EXT-360).
    pub const STANDARD: DisplayLimits = DisplayLimits { items: MAX_DISPLAY_ITEMS, commands: MAX_DISPLAY_COMMANDS, text_chars: MAX_TEXT_CHARS, page_text_chars: MAX_PAGE_TEXT_CHARS };
}

open_enum! {
    /// A role of the theme, a colour that follows light and dark mode (EXT-347). A word that is not listed here is refused by the checks.
    ThemeRole {
        /// The colour of text.
        Text = "text",
        /// The colour of lines and outlines.
        Line = "line",
        /// The colour of a filled surface (a card, the page).
        Surface = "surface",
    }
}

/// A colour: red, green, blue and alpha, or a theme role. On the wire a string: `#rrggbb`, `#rrggbbaa` or the name of the role.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Color {
    Rgba(u8, u8, u8, u8),
    Role(ThemeRole),
}

impl Color {
    /// An opaque colour.
    pub fn rgb(r: u8, g: u8, b: u8) -> Color {
        Color::Rgba(r, g, b, 255)
    }

    /// The colour of a text on the wire: `#rrggbb` (any case), `#rrggbbaa`, or the name of a role (which may be one this version does not know).
    pub fn parse(text: &str) -> Result<Color, String> {
        if let Some(hex) = text.strip_prefix('#') {
            if !(hex.len() == 6 || hex.len() == 8) || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(format!("{text:?} is not #rrggbb or #rrggbbaa"));
            }
            let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).map_err(|_| format!("{text:?} is not #rrggbb or #rrggbbaa"));
            let alpha = if hex.len() == 8 { byte(6)? } else { 255 };
            return Ok(Color::Rgba(byte(0)?, byte(2)?, byte(4)?, alpha));
        }
        let word_ok = !text.is_empty() && text.len() <= 32 && text.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_');
        if !word_ok {
            return Err(format!("{text:?} is neither a colour nor the name of a theme role"));
        }
        Ok(Color::Role(match text {
            "text" => ThemeRole::Text,
            "line" => ThemeRole::Line,
            "surface" => ThemeRole::Surface,
            other => ThemeRole::Other(other.to_string()),
        }))
    }

    /// The text of the colour on the wire, in lower case; an opaque colour has no alpha.
    pub fn to_text(&self) -> String {
        match self {
            Color::Rgba(r, g, b, 255) => format!("#{r:02x}{g:02x}{b:02x}"),
            Color::Rgba(r, g, b, a) => format!("#{r:02x}{g:02x}{b:02x}{a:02x}"),
            Color::Role(role) => role.as_str().to_string(),
        }
    }
}

impl Serialize for Color {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_text())
    }
}

impl<'de> Deserialize<'de> for Color {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = String::deserialize(d)?;
        Color::parse(&text).map_err(D::Error::custom)
    }
}

open_enum! {
    /// The direction of a gradient, from the first colour to the second; `radial` goes from the centre outwards. Another word paints the first colour alone.
    GradientDirection {
        Down = "down",
        Up = "up",
        Right = "right",
        Left = "left",
        Radial = "radial",
    }
}

/// A gradient between two colours.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GradientPaint {
    pub color: Color,
    pub to: Color,
    pub direction: GradientDirection,
}

/// What a surface or a line is painted with (EXT-347): a [`Color`], which is a plain string on the wire, or a [`GradientPaint`], which is an object.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Paint {
    Solid(Color),
    Gradient(GradientPaint),
}

/// The outline of a path (EXT-346).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Stroke {
    pub paint: Paint,
    /// The width in points, not negative.
    pub width: f64,
    /// The lengths of dash and gap in points, in turn; empty is a solid line. At most [`MAX_DASH`] numbers, none negative.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dash: Vec<f64>,
}

/// One command of a path (EXT-346). On the wire `{"M":[x,y]}`, `{"L":[x,y]}`, `{"Q":[cx,cy,x,y]}`, `{"C":[c1x,c1y,c2x,c2y,x,y]}` and `"Z"`. The coordinates
/// are page coordinates before the rotation of the item.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum PathCmd {
    /// Start a new part of the path at a point.
    #[serde(rename = "M")]
    Move(f64, f64),
    /// A straight line to a point.
    #[serde(rename = "L")]
    Line(f64, f64),
    /// A quadratic curve: the control point, then the end point.
    #[serde(rename = "Q")]
    Quad(f64, f64, f64, f64),
    /// A cubic curve: the two control points, then the end point.
    #[serde(rename = "C")]
    Cubic(f64, f64, f64, f64, f64, f64),
    /// Close the part with a line to its start.
    #[serde(rename = "Z")]
    Close,
}

impl PathCmd {
    /// Whether every number of the command is finite and within [`MAX_DISPLAY_COORD`].
    fn in_range(&self) -> bool {
        match *self {
            PathCmd::Move(a, b) | PathCmd::Line(a, b) => in_range(a) && in_range(b),
            PathCmd::Quad(a, b, c, d) => [a, b, c, d].into_iter().all(in_range),
            PathCmd::Cubic(a, b, c, d, e, f) => [a, b, c, d, e, f].into_iter().all(in_range),
            PathCmd::Close => true,
        }
    }
}

/// One path of an item: its commands, and how the inside and the line are painted (none: not filled, no line).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PathShape {
    pub cmds: Vec<PathCmd>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill: Option<Paint>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stroke: Option<Stroke>,
}

open_enum! {
    /// Where a text sits in its box along the line (EXT-346). Another word is `center`.
    TextAlign {
        Start = "start",
        Center = "center",
        End = "end",
    }
}

open_enum! {
    /// Where a text sits in its box across the lines (EXT-346). Another word is `middle`.
    VerticalAlign {
        Top = "top",
        Middle = "middle",
        Bottom = "bottom",
    }
}

/// A part of a text with one look (EXT-347). The text may hold `\n` and tabs and no other control character.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Run {
    pub text: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bold: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub italic: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub underline: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub strike: bool,
    /// The size in points, more than 0.
    pub size: f64,
    /// The colour of the text; none: the theme role `text`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paint: Option<Paint>,
    /// A monospaced font.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mono: bool,
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

/// A text of an item: the box it is laid out in and its runs (EXT-346).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextBox {
    /// `[x, y, w, h]` in page coordinates before the rotation of the item.
    pub rect: [f64; 4],
    /// Degrees, clockwise, about the centre of `rect`, on top of the rotation of the item (a vertical title of a swimlane); 0 is not written.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub rotation: f64,
    pub align: TextAlign,
    pub valign: VerticalAlign,
    /// Whether the host breaks lines to the width of the box.
    #[serde(default)]
    pub wrap: bool,
    /// Painted behind the laid-out text only, not behind the whole `rect` (the label of an edge, whose size the add-on cannot know).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<Paint>,
    pub runs: Vec<Run>,
}

open_enum! {
    /// What an item is (EXT-346). Another word is painted as a `placeholder`.
    ItemKind {
        /// A drawn shape, with paths and texts.
        Shape = "shape",
        /// A connector; its `edge` says where it is attached.
        Edge = "edge",
        /// A shape that holds other items (its children name it as `parent`).
        Container = "container",
        /// A picture.
        Picture = "picture",
        /// What the add-on cannot draw: a dashed box with its label, the original stays in the file (EXT-347).
        Placeholder = "placeholder",
    }
}

open_enum! {
    /// The media type of a picture (EXT-346): only these are known; any other is refused.
    PictureMedia {
        Png = "png",
        Jpeg = "jpeg",
        Svg = "svg",
        Webp = "webp",
        Gif = "gif",
    }
}

/// A picture of an item: a file of the session's output folder (EXT-346). A remote picture is never named here (EXT-361); it is a placeholder.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Picture {
    /// A plain file name inside the session's `out_dir`.
    pub file: String,
    /// The size of the file in bytes, at most [`MAX_PICTURE_BYTES`].
    pub bytes: u64,
    pub media: PictureMedia,
    /// `[x, y, w, h]` in page coordinates before the rotation of the item; none: the `bounds` of the item (a shape can hold an icon smaller than itself).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rect: Option<[f64; 4]>,
}

/// A connection point of an item (EXT-346, SHAPE-010).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Port {
    /// Unique within the item.
    pub id: String,
    /// `[x, y]` as fractions of the bounds of the item, each 0 to 1, y down.
    pub pos: [f64; 2],
    /// A port kind of SHAPE-010 (`hdmi`, `ethernet`, ...), a plain word; the host knows the list and treats another word as no kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
}

/// The end of an edge that is attached to an item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EdgeEnd {
    /// An item of the page.
    pub item: String,
    /// A port of that item; none: the edge ends at the item itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<String>,
}

open_enum! {
    /// The end of a line (EXT-346). The names are those of `paint_head` in `src/diagram_canvas/stroke.rs`; no end is `None` in the field. Another word is `arrow`.
    /// The draw.io heads map onto these (`classic` and `block` to `triangle`, `open` to `arrow`, `oval` to `circle`, `diamondThin` to `diamond`); the
    /// list grows only when a format needs a head these cannot draw.
    Head {
        /// An open arrowhead.
        Arrow = "arrow",
        /// A filled triangle.
        Triangle = "triangle",
        TriangleOutline = "triangle_outline",
        Bar = "bar",
        Circle = "circle",
        CircleOutline = "circle_outline",
        Diamond = "diamond",
        DiamondOutline = "diamond_outline",
    }
}

/// What makes an item an edge (EXT-346): where it is attached and the points it passes. The path of the edge in `paths` is what is painted; this is
/// what the host needs to move the ends along with the items.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EdgeEnds {
    /// The start; none: a free end at the first point of the first path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<EdgeEnd>,
    /// The end; none: a free end at the last point of the last path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<EdgeEnd>,
    /// The points the line passes between its ends, in page coordinates.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waypoints: Vec<[f64; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_head: Option<Head>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_head: Option<Head>,
}

fn full_opacity() -> f64 {
    1.0
}

/// One item of a page (EXT-346).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DisplayItem {
    /// Unique on the page.
    pub id: String,
    /// The id of another item of the page that holds this one; none: it is on the page itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// The id of a layer of the page.
    pub layer: String,
    pub kind: ItemKind,
    /// `[x, y, w, h]` in page coordinates before the rotation; the width and the height are not negative.
    pub bounds: [f64; 4],
    /// Degrees, clockwise, about the centre of `bounds`.
    #[serde(default)]
    pub rotation: f64,
    /// 0 (clear) to 1 (opaque); of this item alone, not of its children.
    #[serde(default = "full_opacity")]
    pub opacity: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<PathShape>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub texts: Vec<TextBox>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<Picture>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ports: Vec<Port>,
    /// A link as written in the file (a note name, an address); opened only on a click (EXT-361).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tooltip: Option<String>,
    /// Only an item of the kind `edge` has it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edge: Option<EdgeEnds>,
    /// What the add-on does not change of this item (EXT-511).
    #[serde(default, skip_serializing_if = "Fixed::is_free")]
    pub fixed: Fixed,
}

/// What of an item cannot be changed: the host offers none of it, and the add-on refuses it (EXT-511).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Fixed {
    /// The text: the file locks it, or it has more than the text shows (formatting, placeholders, a cut).
    pub text: bool,
    pub place: bool,
    pub size: bool,
    pub style: bool,
    pub removal: bool,
}

impl Fixed {
    pub fn is_free(&self) -> bool {
        *self == Fixed::default()
    }
}

impl DisplayItem {
    /// An item with no paint, text, port or link, opaque and not rotated.
    pub fn new(id: &str, layer: &str, kind: ItemKind, bounds: [f64; 4]) -> DisplayItem {
        DisplayItem {
            id: id.to_string(),
            parent: None,
            layer: layer.to_string(),
            kind,
            bounds,
            rotation: 0.0,
            opacity: 1.0,
            paths: Vec::new(),
            texts: Vec::new(),
            picture: None,
            ports: Vec::new(),
            link: None,
            tooltip: None,
            edge: None,
            fixed: Fixed::default(),
        }
    }
}

fn visible_by_default() -> bool {
    true
}

/// A layer of a page: items name it, and the host hides or locks an item with its layer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisplayLayer {
    pub id: String,
    pub name: String,
    #[serde(default = "visible_by_default")]
    pub visible: bool,
    #[serde(default)]
    pub locked: bool,
}

impl DisplayLayer {
    /// A visible, unlocked layer.
    pub fn new(id: &str, name: &str) -> DisplayLayer {
        DisplayLayer { id: id.to_string(), name: name.to_string(), visible: true, locked: false }
    }
}

/// One page of a diagram as the add-on returns it for `diagram/page` (EXT-345).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DisplayPage {
    /// [`DISPLAY_VERSION`]; a list of another version is refused.
    pub version: u32,
    pub id: String,
    pub name: String,
    /// `[width, height]` of the page in points, not negative.
    pub size: [f64; 2],
    /// The colour of the page; none: the theme role `surface`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<Paint>,
    /// At least one when there is an item; every item names one.
    #[serde(default)]
    pub layers: Vec<DisplayLayer>,
    /// In paint order, the back first.
    #[serde(default)]
    pub items: Vec<DisplayItem>,
}

/// Whether a number is finite and within [`MAX_DISPLAY_COORD`] (NaN and the infinities are not).
fn in_range(v: f64) -> bool {
    v.is_finite() && v.abs() <= MAX_DISPLAY_COORD
}

/// Plain text of at most `max` characters without a control character; with `lines` the line break and the tab are allowed. It reads at most `max + 1`
/// characters for the length.
pub(super) fn check_chars(field: &str, text: &str, max: usize, lines: bool) -> Result<(), ValidationError> {
    if text.chars().take(max.saturating_add(1)).count() > max {
        return Err(fail(field, format!("is longer than {max} characters")));
    }
    if text.chars().any(|c| c.is_control() && !(lines && matches!(c, '\n' | '\t'))) {
        return Err(fail(field, "has a control character"));
    }
    Ok(())
}

/// Whether `[x, y, w, h]` is four numbers in range with a width and a height that are not negative.
fn rect_ok(r: &[f64; 4]) -> bool {
    r.iter().all(|v| in_range(*v)) && r[2] >= 0.0 && r[3] >= 0.0
}

/// What is wrong with a paint, or none: only a theme role this Shale does not know.
fn paint_problem(paint: &Paint) -> Option<String> {
    let colors: [Option<&Color>; 2] = match paint {
        Paint::Solid(c) => [Some(c), None],
        Paint::Gradient(g) => [Some(&g.color), Some(&g.to)],
    };
    colors.into_iter().flatten().find_map(|c| match c {
        Color::Role(ThemeRole::Other(word)) => Some(format!("the theme role {word:?} is not text, line or surface")),
        _ => None,
    })
}

/// What is wrong with a stroke, or none.
fn stroke_problem(stroke: &Stroke) -> Option<String> {
    if !in_range(stroke.width) || stroke.width < 0.0 {
        return Some("has a width that is not between 0 and 10000000".to_string());
    }
    if stroke.dash.len() > MAX_DASH || !stroke.dash.iter().all(|d| in_range(*d) && *d >= 0.0) {
        return Some(format!("has a dash pattern of more than {MAX_DASH} numbers or with a number that is negative or not finite"));
    }
    paint_problem(&stroke.paint)
}

impl DisplayItem {
    /// The error of this item: the field is `items[<id>].<what>`.
    fn problem(&self, what: &str, why: impl Into<String>) -> ValidationError {
        fail(&format!("items[{}].{what}", self.id), why)
    }

    fn check_geometry(&self) -> Result<(), ValidationError> {
        if !rect_ok(&self.bounds) {
            return Err(self.problem("bounds", "is not four finite numbers within 10000000 with a width and a height that are not negative"));
        }
        if !in_range(self.rotation) {
            return Err(self.problem("rotation", "is not a finite number within 10000000"));
        }
        if !(0.0..=1.0).contains(&self.opacity) {
            return Err(self.problem("opacity", "is not between 0 and 1"));
        }
        Ok(())
    }

    /// The paths; `commands` is the count of the page so far, which the limit is for (EXT-360).
    fn check_paths(&self, limits: &DisplayLimits, commands: &mut usize) -> Result<(), ValidationError> {
        if self.paths.len() > MAX_ITEM_PARTS {
            return Err(self.problem("paths", format!("are more than {MAX_ITEM_PARTS}")));
        }
        for (n, path) in self.paths.iter().enumerate() {
            *commands += path.cmds.len();
            if *commands > limits.commands {
                return Err(self.problem("paths", format!("take the page over {} path commands", limits.commands)));
            }
            if path.cmds.first().is_some_and(|c| !matches!(c, PathCmd::Move(..))) {
                return Err(self.problem(&format!("paths[{n}]"), "does not start with a move"));
            }
            if !path.cmds.iter().all(PathCmd::in_range) {
                return Err(self.problem(&format!("paths[{n}]"), "has a number that is not finite or beyond 10000000"));
            }
            if let Some(why) = path.fill.as_ref().and_then(paint_problem) {
                return Err(self.problem(&format!("paths[{n}].fill"), why));
            }
            if let Some(why) = path.stroke.as_ref().and_then(stroke_problem) {
                return Err(self.problem(&format!("paths[{n}].stroke"), why));
            }
        }
        Ok(())
    }

    fn check_texts(&self, limits: &DisplayLimits) -> Result<usize, ValidationError> {
        let mut all = 0usize;
        if self.texts.len() > MAX_ITEM_PARTS {
            return Err(self.problem("texts", format!("are more than {MAX_ITEM_PARTS}")));
        }
        for (n, text) in self.texts.iter().enumerate() {
            let field = || format!("texts[{n}]");
            if !rect_ok(&text.rect) {
                return Err(self.problem(&field(), "has a rect that is not four finite numbers with a width and a height that are not negative"));
            }
            if !in_range(text.rotation) {
                return Err(self.problem(&field(), "has a rotation that is not a finite number within 10000000"));
            }
            if let Some(why) = text.background.as_ref().and_then(paint_problem) {
                return Err(self.problem(&field(), why));
            }
            if text.runs.len() > MAX_ITEM_PARTS {
                return Err(self.problem(&field(), format!("has more than {MAX_ITEM_PARTS} runs")));
            }
            let mut chars = 0usize;
            for run in &text.runs {
                if !in_range(run.size) || run.size <= 0.0 {
                    return Err(self.problem(&field(), "has a run with a size that is not more than 0"));
                }
                if let Some(why) = run.paint.as_ref().and_then(paint_problem) {
                    return Err(self.problem(&field(), why));
                }
                for c in run.text.chars() {
                    chars += 1;
                    if chars > limits.text_chars {
                        return Err(self.problem(&field(), format!("is longer than {} characters", limits.text_chars)));
                    }
                    if c.is_control() && !matches!(c, '\n' | '\t') {
                        return Err(self.problem(&field(), "has a control character"));
                    }
                }
            }
            all = all.saturating_add(chars);
        }
        Ok(all)
    }

    /// The picture, the ports, the link, the tooltip and the waypoints of an edge.
    fn check_parts(&self) -> Result<(), ValidationError> {
        if let Some(p) = &self.picture {
            check_entry("picture.file", &p.file).map_err(|e| self.problem("picture.file", e.reason))?;
            if p.bytes > MAX_PICTURE_BYTES {
                return Err(self.problem("picture.bytes", format!("is more than {MAX_PICTURE_BYTES}")));
            }
            if p.rect.is_some_and(|r| !rect_ok(&r)) {
                return Err(self.problem("picture.rect", "is not four finite numbers with a width and a height that are not negative"));
            }
            if let PictureMedia::Other(word) = &p.media {
                return Err(self.problem("picture.media", format!("{word:?} is not png, jpeg, svg, webp or gif")));
            }
        }
        if self.ports.len() > MAX_ITEM_PARTS {
            return Err(self.problem("ports", format!("are more than {MAX_ITEM_PARTS}")));
        }
        let mut seen = HashSet::with_capacity(self.ports.len());
        for port in &self.ports {
            check_id("port.id", &port.id).map_err(|e| self.problem("ports.id", e.reason))?;
            if !seen.insert(port.id.as_str()) {
                return Err(self.problem("ports.id", format!("{:?} is used twice", port.id)));
            }
            if !port.pos.iter().all(|v| (0.0..=1.0).contains(v)) {
                return Err(self.problem("ports.pos", format!("of {:?} is not two numbers between 0 and 1", port.id)));
            }
            if let Some(kind) = &port.kind {
                plain_part("port.kind", kind).map_err(|e| self.problem("ports.kind", e.reason))?;
            }
        }
        if let Some(link) = &self.link {
            check_chars("link", link, MAX_LINK_CHARS, false).map_err(|e| self.problem("link", e.reason))?;
        }
        if let Some(tip) = &self.tooltip {
            check_chars("tooltip", tip, MAX_TOOLTIP_CHARS, true).map_err(|e| self.problem("tooltip", e.reason))?;
        }
        match (&self.edge, &self.kind) {
            (Some(_), kind) if *kind != ItemKind::Edge => Err(self.problem("edge", "is only for an item of the kind edge")),
            (Some(edge), _) if edge.waypoints.len() > MAX_ITEM_PARTS || !edge.waypoints.iter().all(|p| in_range(p[0]) && in_range(p[1])) => {
                Err(self.problem("edge.waypoints", format!("are more than {MAX_ITEM_PARTS} or have a number that is not finite or beyond 10000000")))
            }
            _ => Ok(()),
        }
    }
}

impl DisplayPage {
    /// The display list in `bytes` (the JSON file of the output folder), read and checked with the limits of EXT-360. Any fault refuses the whole list; a number
    /// such as `1e400` is not a number of a list (it does not fit a double) and is refused by the reader.
    ///
    /// **The memory is bounded while it is read** (#1438): the bytes are counted first (`display_scan.rs`), and a list with more items, path commands or parts than the limits
    /// allow is refused before serde makes a single value of it, so 64 MiB of tiny commands never become a gigabyte.
    pub fn parse(bytes: &[u8]) -> Result<DisplayPage, ValidationError> {
        DisplayPage::parse_with(bytes, &DisplayLimits::STANDARD)
    }

    /// [`DisplayPage::parse`] with the limits `limits` (a test meets a limit with a small list).
    pub fn parse_with(bytes: &[u8], limits: &DisplayLimits) -> Result<DisplayPage, ValidationError> {
        if bytes.len() as u64 > MAX_DISPLAY_LIST_BYTES {
            return Err(fail("display_list", format!("is longer than {MAX_DISPLAY_LIST_BYTES} bytes")));
        }
        super::display_scan::scan(bytes, limits)?;
        let page: DisplayPage = serde_json::from_slice(bytes).map_err(|e| fail("display_list", format!("is not a display list: {e}")))?;
        page.validate_with(limits)?;
        Ok(page)
    }

    /// The checks of EXT-348 with the limits `limits`, in linear time and with no recursion over the input: finite numbers within 10 million, unique ids, layers
    /// and parents that exist, no cycle of parents, a depth of at most [`MAX_DISPLAY_DEPTH`], opacity 0 to 1, sizes that are not negative, plain picture names,
    /// the limits of EXT-360, ports 0 to 1, edge ends that name items and ports that exist, and a known version. The first fault is returned and names the item.
    pub fn validate_with(&self, limits: &DisplayLimits) -> Result<(), ValidationError> {
        if self.version != DISPLAY_VERSION {
            return Err(fail("display.version", format!("is {}, which this Shale does not know (it knows {DISPLAY_VERSION})", self.version)));
        }
        check_id("display.id", &self.id)?;
        check_chars("display.name", &self.name, MAX_NAME_CHARS, false)?;
        if !self.size.iter().all(|v| (0.0..=MAX_DISPLAY_COORD).contains(v)) {
            return Err(fail("display.size", "is not two numbers between 0 and 10000000"));
        }
        if let Some(why) = self.background.as_ref().and_then(paint_problem) {
            return Err(fail("display.background", why));
        }
        let layers = self.check_layers()?;
        check_len("display.items", self.items.len(), limits.items)?;
        let index = self.index_items()?;
        self.check_parents(&index)?;
        // every port of every item once, so that an edge end is checked in constant time
        let ports: HashSet<(usize, &str)> = self.items.iter().enumerate().flat_map(|(i, it)| it.ports.iter().map(move |p| (i, p.id.as_str()))).collect();
        let mut commands = 0usize;
        let mut chars = 0usize;
        for item in &self.items {
            if !layers.contains(item.layer.as_str()) {
                return Err(item.problem("layer", format!("{:?} is not a layer of the page", item.layer)));
            }
            item.check_geometry()?;
            item.check_paths(limits, &mut commands)?;
            chars = chars.saturating_add(item.check_texts(limits)?);
            if chars > limits.page_text_chars {
                return Err(item.problem("texts", format!("make the texts of the page longer than {} characters", limits.page_text_chars)));
            }
            item.check_parts()?;
            Self::check_ends(item, &index, &ports)?;
        }
        Ok(())
    }

    /// The layer ids, after the checks of the layers.
    fn check_layers(&self) -> Result<HashSet<&str>, ValidationError> {
        check_len("display.layers", self.layers.len(), MAX_DISPLAY_LAYERS)?;
        let mut ids = HashSet::with_capacity(self.layers.len());
        for l in &self.layers {
            check_id("display.layers.id", &l.id)?;
            check_chars("display.layers.name", &l.name, MAX_NAME_CHARS, false)?;
            if !ids.insert(l.id.as_str()) {
                return Err(fail("display.layers.id", format!("{:?} is used twice", l.id)));
            }
        }
        Ok(ids)
    }

    /// The place of every item by its id, after the checks of the ids.
    fn index_items(&self) -> Result<HashMap<&str, usize>, ValidationError> {
        let mut index = HashMap::with_capacity(self.items.len());
        for (i, item) in self.items.iter().enumerate() {
            check_id("item.id", &item.id).map_err(|e| fail(&format!("items[{i}].id"), e.reason))?;
            if index.insert(item.id.as_str(), i).is_some() {
                return Err(fail(&format!("items[{i}].id"), format!("{:?} is used twice", item.id)));
            }
        }
        Ok(index)
    }

    /// Every parent exists, no chain of parents is a cycle and none is deeper than [`MAX_DISPLAY_DEPTH`]. Each item is resolved once: a chain is walked up to an item
    /// whose depth is known and then given its depths on the way down, so the work is linear and the stack never grows with the input.
    fn check_parents(&self, index: &HashMap<&str, usize>) -> Result<(), ValidationError> {
        let mut depth: Vec<Option<usize>> = vec![None; self.items.len()];
        let mut walking = vec![false; self.items.len()];
        let mut chain: Vec<usize> = Vec::new();
        for start in 0..self.items.len() {
            if depth[start].is_some() {
                continue;
            }
            chain.clear();
            let mut at = start;
            // the depth of the last item of the chain
            let top = loop {
                if walking[at] {
                    return Err(self.items[at].problem("parent", "is part of a cycle of parents"));
                }
                walking[at] = true;
                chain.push(at);
                let Some(parent) = &self.items[at].parent else { break 0 };
                let Some(&up) = index.get(parent.as_str()) else {
                    return Err(self.items[at].problem("parent", format!("{parent:?} is not an item of the page")));
                };
                if let Some(d) = depth[up] {
                    break d + 1;
                }
                at = up;
            };
            for (step, &i) in chain.iter().rev().enumerate() {
                depth[i] = Some(top + step);
                if top + step > MAX_DISPLAY_DEPTH {
                    return Err(self.items[i].problem("parent", format!("is nested deeper than {MAX_DISPLAY_DEPTH} parents")));
                }
            }
        }
        Ok(())
    }

    /// The ends of an edge name items of the page, and the port of an end is a port of that item.
    fn check_ends(item: &DisplayItem, index: &HashMap<&str, usize>, ports: &HashSet<(usize, &str)>) -> Result<(), ValidationError> {
        let Some(edge) = &item.edge else { return Ok(()) };
        for (what, end) in [("edge.from", &edge.from), ("edge.to", &edge.to)] {
            let Some(end) = end else { continue };
            let Some(&at) = index.get(end.item.as_str()) else {
                return Err(item.problem(what, format!("names the item {:?}, which is not on the page", end.item)));
            };
            if let Some(port) = &end.port {
                if !ports.contains(&(at, port.as_str())) {
                    return Err(item.problem(what, format!("names the port {port:?}, which item {:?} does not have", end.item)));
                }
            }
        }
        Ok(())
    }
}

impl Validate for DisplayPage {
    /// The checks of [`DisplayPage::validate_with`] with the limits of EXT-360.
    fn validate(&self) -> Result<(), ValidationError> {
        self.validate_with(&DisplayLimits::STANDARD)
    }
}

#[cfg(test)]
#[path = "display_list_tests.rs"]
mod tests;
