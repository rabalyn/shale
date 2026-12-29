//! The checked model of a file (DIO-030 to DIO-038): pages of cells with their geometry, as the file holds them, after every rule below
//! has made the data safe to walk. A file in the wild is messy, so the reader repairs and counts instead of refusing; what it repaired is in
//! [`Page::repairs`] and in plain sentences from [`Diagram::notes`]. Nothing here panics on input, nothing recurses, and no loop runs longer
//! than the limits allow.
//!
//! **The tolerant rules.**
//!
//! - *The root cell* is the first cell without a `parent`; it is not in [`Page::cells`]. Its `id` (normally `0`) is [`Page::root_id`]. A page
//!   with no such cell works as if it had one. *Layers* are the cells whose parent is the root cell, whatever their kind ([`Page::layers`]).
//! - *Cells* are the children of `<root>` named `mxCell`, `object`, `UserObject` or `XmlObject`, in document order; other elements are
//!   skipped and counted. An `object` wraps an `mxCell` and carries the label and the user data ([`Wrapper`]).
//! - *Missing or empty id*: the cell stays, nothing can refer to it. *Duplicate id*: the first cell has the id for every reference
//!   (parent, source, target), the later ones stay as cells without being referred to.
//! - *Parent that is missing or names no cell*: the cell moves to the first layer, or below the root cell when there is no layer. *Parent chains
//!   that loop or are deeper than [`Limits::parent_depth`]*: the cell where this is found moves to the first layer.
//! - *Source or target that names no cell*: the edge stays with that end free ([`Cell::source_cell`] is `None`, the id is kept).
//! - *Numbers* in a geometry, a point or the settings must be finite and at most [`MAX_COORD`] in size (`NaN`, `inf`, `1e400`, text and such
//!   are not). A missing number is `0` (draw.io leaves out a zero); a bad one is `0` too and counted; a point with a bad coordinate is dropped.
//! - *Cells* are limited per page ([`Limits::cells_per_page`]) and for the whole file ([`Limits::cells_per_file`]); the second is checked while
//!   the pages are built.
//! - *Labels* (`value`, `label`) longer than [`Limits::label_source_chars`] and other texts longer than [`Limits::text_chars`] are cut; a style longer than [`Limits::style_chars`] is dropped (empty).
//! - *A cell that is both `vertex` and `edge`* is an edge. `visible="0"` hides a cell, `collapsed="1"` collapses it.
//! - *Ids for the protocol*: [`Cell::item_id`] and [`Page::item_id`] are safe to hand on (at most [`MAX_ID_BYTES`] bytes, no control
//!   character): the id of the file when it is safe and the first of its kind, else `cell-<n>` or `page-<n>` with the position, made unique.

use crate::container::{self, is_element, Container, Kind, RawPage};
use crate::error::Error;
use crate::limits::Limits;
use crate::xml::{self, Tally};
use roxmltree::Node;
use std::collections::{HashMap, HashSet};

/// The largest size a coordinate may have (DIO-036): far beyond any drawing, small enough that sums of coordinates stay exact.
pub const MAX_COORD: f64 = 1.0e9;

/// The longest id in bytes that [`Cell::item_id`] and [`Page::item_id`] may have (the limit of the protocol).
pub const MAX_ID_BYTES: usize = 256;

/// What a cell is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellKind {
    /// `vertex="1"`: a shape, a text or a container.
    Vertex,
    /// `edge="1"`: a connector.
    Edge,
    /// Neither: a layer or a plain group.
    Plain,
}

/// A point in the units of the file.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

/// A rectangle (`mxRectangle`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// The `mxGeometry` of a cell. All numbers are finite.
#[derive(Clone, Debug, PartialEq)]
pub struct Geometry {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    /// `relative="1"`: `x` and `y` are along the edge or in parts of the parent, not in page units.
    pub relative: bool,
    /// `<mxPoint as="offset">`.
    pub offset: Option<Point>,
    /// `<mxPoint as="sourcePoint">`: the free start of an edge.
    pub source_point: Option<Point>,
    /// `<mxPoint as="targetPoint">`: the free end of an edge.
    pub target_point: Option<Point>,
    /// `<Array as="points">`: the waypoints, at most [`Limits::points_per_edge`].
    pub points: Vec<Point>,
    /// `<mxRectangle as="alternateBounds">`: the bounds of a collapsed or expanded container.
    pub alternate_bounds: Option<Rect>,
}

/// What an `object` or `UserObject` adds to a cell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wrapper {
    /// `placeholders="1"`: `%name%` in the label stands for an attribute (DIO-055).
    pub placeholders: bool,
    pub tooltip: Option<String>,
    pub link: Option<String>,
    pub tags: Option<String>,
    /// Every other attribute of the wrapper (the user's data), in file order.
    pub data: Vec<(String, String)>,
}

/// One cell.
#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    /// The `id` as the file has it (may be empty or used twice).
    pub id: String,
    /// The id to hand on: safe and unique on the page.
    pub item_id: String,
    pub kind: CellKind,
    /// The position in [`Page::cells`] of the parent; `None` for a layer (the parent is the root cell).
    pub parent: Option<usize>,
    /// The position of the layer this cell is in (its own position for a layer).
    pub layer: usize,
    /// The label: the `label` of a wrapper, else the `value` of the cell. HTML or text, by the style (`html=1`).
    pub value: String,
    /// The style string as written (empty when it was dropped); read it with [`crate::style::Style`].
    pub style: String,
    /// The `source` as written, and the position of the cell it names.
    pub source: Option<String>,
    pub source_cell: Option<usize>,
    /// The `target` as written, and the position of the cell it names.
    pub target: Option<String>,
    pub target_cell: Option<usize>,
    pub geometry: Option<Geometry>,
    pub visible: bool,
    pub collapsed: bool,
    pub wrapper: Option<Wrapper>,
}

impl Cell {
    /// Whether the cell is a layer (its parent is the root cell).
    pub fn is_layer(&self) -> bool {
        self.parent.is_none()
    }

    /// The value of an attribute of the wrapper, for placeholders: `id`, `label`, `tooltip`, `link`, `tags` and the user data. `None` for a
    /// cell with no wrapper, and for a name it does not have.
    pub fn attribute(&self, name: &str) -> Option<&str> {
        let wrapper = self.wrapper.as_ref()?;
        match name {
            "id" => Some(self.id.as_str()),
            "label" => Some(self.value.as_str()),
            "tooltip" => wrapper.tooltip.as_deref(),
            "link" => wrapper.link.as_deref(),
            "tags" => wrapper.tags.as_deref(),
            other => wrapper.data.iter().find(|(k, _)| k == other).map(|(_, v)| v.as_str()),
        }
    }
}

/// The attributes of `<mxGraphModel>` that matter for showing a page.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// `dx`, `dy`: the scroll position of the editor.
    pub dx: f64,
    pub dy: f64,
    /// `grid` (on unless it is `0`) and `gridSize` (10).
    pub grid: bool,
    pub grid_size: f64,
    /// `page` (on unless it is `0`), `pageWidth` and `pageHeight` (827 by 1169, A4, when missing; assumed from draw.io's default format).
    pub page: bool,
    pub page_width: f64,
    pub page_height: f64,
    /// `background` as written (`#ffffff`, `none`).
    pub background: Option<String>,
    /// `math="1"` and `shadow="1"`.
    pub math: bool,
    pub shadow: bool,
}

/// What the reader repaired on a page (DIO-038); each field counts cells or values.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Repairs {
    pub missing_ids: usize,
    pub duplicate_ids: usize,
    pub missing_parents: usize,
    pub unknown_parents: usize,
    pub cut_parents: usize,
    pub dangling_ends: usize,
    pub bad_numbers: usize,
    pub cut_texts: usize,
    pub dropped_styles: usize,
    pub cut_points: usize,
    pub skipped_elements: usize,
    pub no_root: bool,
}

impl Repairs {
    /// One plain sentence for each kind of repair that happened.
    pub fn sentences(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut say = |count: usize, text: &str| {
            if count > 0 {
                out.push(format!("{count} {text}"));
            }
        };
        say(self.missing_ids, "cells have no id.");
        say(self.duplicate_ids, "cells share an id with an earlier cell.");
        say(self.missing_parents + self.unknown_parents, "cells name no parent that exists and were moved to the first layer.");
        say(self.cut_parents, "cells were moved to the first layer because their parents loop or nest too deeply.");
        say(self.dangling_ends, "edge ends name no cell that exists and are left free.");
        say(self.bad_numbers, "numbers are not usable and were read as 0.");
        say(self.cut_texts, "texts were too long and were cut.");
        say(self.dropped_styles, "styles were too long and were dropped.");
        say(self.cut_points, "waypoints were dropped.");
        say(self.skipped_elements, "elements of the page are not cells and were skipped.");
        if self.no_root {
            out.push("The page has no root cell.".to_string());
        }
        out
    }
}

/// One page of the file.
#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    /// A safe, unique id for the protocol.
    pub item_id: String,
    /// The `id` of the `<diagram>` as written.
    pub id: Option<String>,
    /// The name of the page; `Page-<n>` when the file has none.
    pub name: String,
    /// Whether the page was compressed in the file.
    pub compressed: bool,
    pub settings: Settings,
    /// The id of the root cell.
    pub root_id: String,
    /// All cells but the root cell, in document order.
    pub cells: Vec<Cell>,
    /// The positions in `cells` of the layers, in document order.
    pub layers: Vec<usize>,
    pub repairs: Repairs,
}

/// A whole file.
#[derive(Clone, Debug, PartialEq)]
pub struct Diagram {
    pub kind: Kind,
    /// The attributes of `<mxfile>` as written.
    pub attributes: Vec<(String, String)>,
    pub pages: Vec<Page>,
}

impl Diagram {
    /// Reads the bytes of a file (DIO-002 to DIO-038) under the limits.
    pub fn read(bytes: &[u8], limits: &Limits) -> Result<Diagram, Error> {
        Diagram::from_container(container::open(bytes, limits)?, limits)
    }

    /// Builds the model from what [`container::open`] found.
    pub fn from_container(found: Container, limits: &Limits) -> Result<Diagram, Error> {
        let ids: Vec<&str> = found.pages.iter().map(|p| p.id.as_deref().unwrap_or("")).collect();
        let item_ids = assign_item_ids(&ids, "page");
        let mut pages = Vec::with_capacity(found.pages.len());
        let mut tally = found.tally;
        let mut file_cells = 0usize;
        for (index, (raw, item_id)) in found.pages.iter().zip(item_ids).enumerate() {
            let page = build_page(raw, item_id, index, limits, &mut tally, &mut file_cells).map_err(|cause| Error::InPage { page: index + 1, cause: Box::new(cause) })?;
            pages.push(page);
        }
        Ok(Diagram { kind: found.kind, attributes: found.attributes, pages })
    }

    /// What the reader repaired in the whole file, as sentences that name the page (empty for a clean file).
    pub fn notes(&self) -> Vec<String> {
        let mut out = Vec::new();
        for page in &self.pages {
            for sentence in page.repairs.sentences() {
                out.push(format!("Page \"{}\": {sentence}", page.name));
            }
        }
        out
    }
}

/// Whether `id` can go to the protocol as it is.
pub fn is_safe_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= MAX_ID_BYTES && !id.chars().any(char::is_control)
}

/// A safe, unique id for each of `originals`: the original when it is safe and the first of its kind, else `<prefix>-<position>`, with
/// `-1`, `-2`, … added while that is taken (DIO-033). Deterministic: the same file gives the same ids.
pub fn assign_item_ids(originals: &[&str], prefix: &str) -> Vec<String> {
    let mut used: HashSet<String> = HashSet::new();
    let mut out: Vec<Option<String>> = originals.iter().map(|id| if is_safe_id(id) && used.insert((*id).to_string()) { Some((*id).to_string()) } else { None }).collect();
    for (position, slot) in out.iter_mut().enumerate() {
        if slot.is_none() {
            let mut name = format!("{prefix}-{position}");
            let mut again = 1;
            while !used.insert(name.clone()) {
                name = format!("{prefix}-{position}-{again}");
                again += 1;
            }
            *slot = Some(name);
        }
    }
    out.into_iter().flatten().collect()
}

/// The text without control characters (a page name goes to the protocol as plain text).
fn plain(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).collect()
}

/// `value` cut to `max` characters, counted in `repairs`.
fn cut_text(value: &str, max: usize, repairs: &mut Repairs) -> String {
    match value.char_indices().nth(max) {
        Some((at, _)) => {
            repairs.cut_texts += 1;
            value[..at].to_string()
        }
        None => value.to_string(),
    }
}

fn truthy(value: Option<&str>) -> bool {
    matches!(value, Some("1" | "true"))
}

/// A number of the file: not there, usable, or bad.
enum Coord {
    Missing,
    Value(f64),
    Bad,
}

fn coord(text: Option<&str>) -> Coord {
    match text {
        None => Coord::Missing,
        Some(t) => match t.trim().parse::<f64>() {
            Ok(v) if v.is_finite() && v.abs() <= MAX_COORD => Coord::Value(v),
            _ => Coord::Bad,
        },
    }
}

/// The number, `default` when it is missing, and `default` counted as a repair when it is bad.
fn number(text: Option<&str>, default: f64, repairs: &mut Repairs) -> f64 {
    match coord(text) {
        Coord::Value(v) => v,
        Coord::Missing => default,
        Coord::Bad => {
            repairs.bad_numbers += 1;
            default
        }
    }
}

/// An `mxPoint`; `None` (counted) when one of its numbers is bad.
fn point_of(node: &Node<'_, '_>, repairs: &mut Repairs) -> Option<Point> {
    let (x, y) = (coord(node.attribute("x")), coord(node.attribute("y")));
    let part = |c: Coord| match c {
        Coord::Value(v) => Some(v),
        Coord::Missing => Some(0.0),
        Coord::Bad => None,
    };
    match (part(x), part(y)) {
        (Some(x), Some(y)) => Some(Point { x, y }),
        _ => {
            repairs.bad_numbers += 1;
            None
        }
    }
}

fn read_settings(model: &Node<'_, '_>, limits: &Limits, repairs: &mut Repairs) -> Settings {
    let background = model.attribute("background").filter(|b| !b.is_empty()).map(|b| cut_text(b, limits.text_chars, repairs));
    Settings {
        dx: number(model.attribute("dx"), 0.0, repairs),
        dy: number(model.attribute("dy"), 0.0, repairs),
        grid: model.attribute("grid") != Some("0"),
        grid_size: number(model.attribute("gridSize"), 10.0, repairs),
        page: model.attribute("page") != Some("0"),
        page_width: number(model.attribute("pageWidth"), 827.0, repairs),
        page_height: number(model.attribute("pageHeight"), 1169.0, repairs),
        background,
        math: truthy(model.attribute("math")),
        shadow: truthy(model.attribute("shadow")),
    }
}

fn read_geometry(cell_node: &Node<'_, '_>, limits: &Limits, repairs: &mut Repairs) -> Option<Geometry> {
    let g = cell_node.children().find(|c| is_element(c, "mxGeometry"))?;
    let mut geometry = Geometry {
        x: number(g.attribute("x"), 0.0, repairs),
        y: number(g.attribute("y"), 0.0, repairs),
        width: number(g.attribute("width"), 0.0, repairs),
        height: number(g.attribute("height"), 0.0, repairs),
        relative: truthy(g.attribute("relative")),
        offset: None,
        source_point: None,
        target_point: None,
        points: Vec::new(),
        alternate_bounds: None,
    };
    for child in g.children().filter(|c| c.is_element()) {
        match (child.tag_name().name(), child.attribute("as")) {
            ("mxPoint", Some("sourcePoint")) => geometry.source_point = point_of(&child, repairs),
            ("mxPoint", Some("targetPoint")) => geometry.target_point = point_of(&child, repairs),
            ("mxPoint", Some("offset")) => geometry.offset = point_of(&child, repairs),
            ("Array", Some("points")) => {
                for p in child.children().filter(|p| is_element(p, "mxPoint")) {
                    if geometry.points.len() >= limits.points_per_edge {
                        repairs.cut_points += 1;
                    } else if let Some(point) = point_of(&p, repairs) {
                        geometry.points.push(point);
                    }
                }
            }
            ("mxRectangle", Some("alternateBounds")) => {
                geometry.alternate_bounds =
                    Some(Rect { x: number(child.attribute("x"), 0.0, repairs), y: number(child.attribute("y"), 0.0, repairs), width: number(child.attribute("width"), 0.0, repairs), height: number(child.attribute("height"), 0.0, repairs) });
            }
            _ => {}
        }
    }
    Some(geometry)
}

fn read_wrapper(node: &Node<'_, '_>, limits: &Limits, repairs: &mut Repairs) -> Wrapper {
    let mut wrapper = Wrapper { placeholders: truthy(node.attribute("placeholders")), tooltip: None, link: None, tags: None, data: Vec::new() };
    for a in node.attributes() {
        if matches!(a.name(), "id" | "label" | "placeholders") {
            continue;
        }
        let value = cut_text(a.value(), limits.text_chars, repairs);
        match a.name() {
            "tooltip" => wrapper.tooltip = Some(value).filter(|v| !v.is_empty()),
            "link" => wrapper.link = Some(value).filter(|v| !v.is_empty()),
            "tags" => wrapper.tags = Some(value).filter(|v| !v.is_empty()),
            name => wrapper.data.push((name.to_string(), value)),
        }
    }
    wrapper
}

/// A cell as read, before its links are resolved.
struct Parsed {
    cell: Cell,
    /// The `parent` as written.
    parent_ref: Option<String>,
}

fn read_cell(node: &Node<'_, '_>, limits: &Limits, repairs: &mut Repairs) -> Parsed {
    let wrapped = !is_element(node, "mxCell");
    let cell_node = if wrapped { node.children().find(|c| is_element(c, "mxCell")).unwrap_or(*node) } else { *node };
    let id = node.attribute("id").or_else(|| cell_node.attribute("id")).unwrap_or("");
    let label = if wrapped { node.attribute("label") } else { None };
    let value = label.or_else(|| cell_node.attribute("value")).unwrap_or("");
    let style = cell_node.attribute("style").unwrap_or("");
    let style = if style.len() > limits.style_chars && style.chars().count() > limits.style_chars {
        repairs.dropped_styles += 1;
        String::new()
    } else {
        style.to_string()
    };
    let kind = if truthy(cell_node.attribute("edge")) {
        CellKind::Edge
    } else if truthy(cell_node.attribute("vertex")) {
        CellKind::Vertex
    } else {
        CellKind::Plain
    };
    let reference = |name: &str| cell_node.attribute(name).filter(|v| !v.is_empty()).map(str::to_string);
    let cell = Cell {
        id: cut_text(id, limits.text_chars, repairs),
        item_id: String::new(),
        kind,
        parent: None,
        layer: 0,
        value: cut_text(value, limits.label_source_chars, repairs),
        style,
        source: reference("source"),
        source_cell: None,
        target: reference("target"),
        target_cell: None,
        geometry: read_geometry(&cell_node, limits, repairs),
        visible: !matches!(cell_node.attribute("visible"), Some("0" | "false")),
        collapsed: truthy(cell_node.attribute("collapsed")),
        wrapper: if wrapped { Some(read_wrapper(node, limits, repairs)) } else { None },
    };
    Parsed { cell, parent_ref: reference("parent") }
}

/// The cells below `<root>`, in order; at most [`Limits::cells_per_page`] (the root cell counts).
fn read_cells(root: &Node<'_, '_>, limits: &Limits, repairs: &mut Repairs, file_cells: &mut usize) -> Result<Vec<Parsed>, Error> {
    let mut out = Vec::new();
    for child in root.children().filter(|c| c.is_element()) {
        if !matches!(child.tag_name().name(), "mxCell" | "object" | "UserObject" | "XmlObject") {
            repairs.skipped_elements += 1;
            continue;
        }
        if out.len() >= limits.cells_per_page {
            return Err(Error::TooManyCells { limit: limits.cells_per_page });
        }
        *file_cells += 1;
        if *file_cells > limits.cells_per_file {
            return Err(Error::TooManyCellsInFile { limit: limits.cells_per_file });
        }
        out.push(read_cell(&child, limits, repairs));
    }
    Ok(out)
}

/// Whether following the parents from `start` takes more than `max` steps: a loop never ends, so it counts too.
fn chain_too_long(parents: &[Option<usize>], start: usize, max: usize) -> bool {
    let mut at = start;
    let mut steps = 0;
    while let Some(parent) = parents[at] {
        steps += 1;
        if steps > max {
            return true;
        }
        at = parent;
    }
    false
}

/// Where a parent reference leads.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Parent {
    Root,
    Cell(usize),
    Unknown,
}

/// The cells with parents, layers, sources and targets resolved (DIO-033 to DIO-035).
fn link_cells(mut parsed: Vec<Parsed>, limits: &Limits, repairs: &mut Repairs) -> (String, Vec<Cell>) {
    let root_id = match parsed.iter().position(|p| p.parent_ref.is_none()) {
        Some(at) => {
            let id = parsed.remove(at).cell.id;
            if id.is_empty() {
                "0".to_string()
            } else {
                id
            }
        }
        None => {
            repairs.no_root = true;
            "0".to_string()
        }
    };
    let mut by_id: HashMap<String, usize> = HashMap::new();
    for (i, p) in parsed.iter().enumerate() {
        if p.cell.id.is_empty() {
            repairs.missing_ids += 1;
        } else if by_id.contains_key(&p.cell.id) {
            repairs.duplicate_ids += 1;
        } else {
            by_id.insert(p.cell.id.clone(), i);
        }
    }
    let resolved: Vec<Parent> = parsed
        .iter()
        .map(|p| match p.parent_ref.as_deref() {
            Some(r) if r == root_id => Parent::Root,
            Some(r) => by_id.get(r).map_or(Parent::Unknown, |&j| Parent::Cell(j)),
            None => Parent::Unknown,
        })
        .collect();
    let first_layer = resolved.iter().position(|p| *p == Parent::Root);
    let mut parents: Vec<Option<usize>> = Vec::with_capacity(parsed.len());
    for (p, found) in parsed.iter().zip(&resolved) {
        parents.push(match found {
            Parent::Root => None,
            Parent::Cell(j) => Some(*j),
            Parent::Unknown => {
                if p.parent_ref.is_none() {
                    repairs.missing_parents += 1;
                } else {
                    repairs.unknown_parents += 1;
                }
                first_layer
            }
        });
    }
    for i in 0..parents.len() {
        if chain_too_long(&parents, i, limits.parent_depth) {
            parents[i] = first_layer;
            repairs.cut_parents += 1;
        }
    }
    let mut cells = Vec::with_capacity(parsed.len());
    for (i, p) in parsed.into_iter().enumerate() {
        let mut cell = p.cell;
        cell.parent = parents[i];
        let mut top = i;
        while let Some(up) = parents[top] {
            top = up;
        }
        cell.layer = top;
        cell.source_cell = cell.source.as_ref().and_then(|s| by_id.get(s).copied());
        cell.target_cell = cell.target.as_ref().and_then(|s| by_id.get(s).copied());
        repairs.dangling_ends += usize::from(cell.source.is_some() && cell.source_cell.is_none()) + usize::from(cell.target.is_some() && cell.target_cell.is_none());
        cells.push(cell);
    }
    (root_id, cells)
}

/// The page of `raw`: its `<mxGraphModel>` read, linked and given ids.
pub(crate) fn build_page(raw: &RawPage, item_id: String, index: usize, limits: &Limits, tally: &mut Tally, file_cells: &mut usize) -> Result<Page, Error> {
    let name = Some(plain(raw.name.as_deref().unwrap_or(""))).filter(|n| !n.is_empty()).unwrap_or_else(|| format!("Page-{}", index + 1));
    let mut repairs = Repairs::default();
    let (settings, root_id, mut cells) = if raw.xml.trim().is_empty() {
        let empty = Settings { dx: 0.0, dy: 0.0, grid: true, grid_size: 10.0, page: true, page_width: 827.0, page_height: 1169.0, background: None, math: false, shadow: false };
        (empty, "0".to_string(), Vec::new())
    } else {
        xml::parse_counted(&raw.xml, limits, tally, |doc, _| {
            let model = doc.root_element();
            if !is_element(&model, "mxGraphModel") {
                return Err(Error::NotDrawio);
            }
            let settings = read_settings(&model, limits, &mut repairs);
            let parsed = match model.children().find(|c| is_element(c, "root")) {
                Some(root) => read_cells(&root, limits, &mut repairs, file_cells)?,
                None => Vec::new(),
            };
            let (root_id, cells) = link_cells(parsed, limits, &mut repairs);
            Ok((settings, root_id, cells))
        })?
    };
    let ids: Vec<&str> = cells.iter().map(|c| c.id.as_str()).collect();
    let item_ids = assign_item_ids(&ids, "cell");
    for (cell, item_id) in cells.iter_mut().zip(item_ids) {
        cell.item_id = item_id;
    }
    let layers = cells.iter().enumerate().filter(|(_, c)| c.parent.is_none()).map(|(i, _)| i).collect();
    Ok(Page { item_id, id: raw.id.clone(), name, compressed: raw.compressed, settings, root_id, cells, layers, repairs })
}
