//! The display list of a page (#1436, DIO-070 to DIO-089, ADR-0083): a page of the model turned into the plain data the host paints
//! (`shale_source_protocol::DisplayPage`). [`display_page`] is pure: no file, no clock, no randomness, so the same input gives the same output, and
//! the result always passes `DisplayPage::validate`.
//!
//! The order of the items is the paint order of draw.io: depth first, in document order, children over their parent. Layers become
//! `DisplayLayer`s. The modules: [`place`] (where a cell is), [`shapes`] (the table of shapes), [`paint`] (style to paint), [`text`] (labels and
//! placeholders), [`picture`] (data URIs only), [`edge`] (ends, routes, heads, labels), and `vertex` (a vertex as an item).
//!
//! **Limits** (EXT-360, checked while the page is built, with a plain sentence): 20,000 items, 500,000 path commands, 256 layers, coordinates within
//! 10,000,000 units. What is not drawn is counted in the notes of [`Rendered`].

pub mod edge;
pub mod paint;
pub mod picture;
pub mod place;
pub mod shapes;
pub mod text;
mod vertex;

use crate::error::Error;
use crate::geom::{fin, in_range};
use crate::limits::Limits;
use crate::links;
use crate::model::{CellKind, Diagram, Page, Point, Rect};
use crate::style::{Colour, Style};
use picture::Pictures;
use place::Layout;
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{Color, DisplayItem, DisplayLayer, DisplayPage, Paint, PathCmd, DISPLAY_VERSION, MAX_DISPLAY_COMMANDS, MAX_DISPLAY_DEPTH, MAX_DISPLAY_ITEMS, MAX_DISPLAY_LAYERS, MAX_DISPLAY_LIST_BYTES, MAX_PAGE_TEXT_CHARS};
use std::collections::{BTreeMap, HashSet};
use text::Names;

pub use picture::PictureBlob;

/// A page ready for the host: the display list, the picture files it names, and the notes for the person.
#[derive(Clone, Debug, PartialEq)]
pub struct Rendered {
    pub page: DisplayPage,
    /// The pictures of the page: files for the output folder of the session, named by the items.
    pub pictures: Vec<PictureBlob>,
    /// What was not drawn, in plain sentences (placeholders, edges left out, pictures not loaded); empty when everything was.
    pub notes: Vec<String>,
}

/// What a caller may change; the defaults are the limits of EXT-360.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    /// The bytes all pictures of the page may have together (64 MiB).
    pub picture_budget: usize,
    /// The most items of the page (20,000).
    pub max_items: usize,
    /// The most path commands of the page (500,000).
    pub max_commands: usize,
    /// The most characters of all texts of the page (1,000,000); texts beyond are cut and noted.
    pub max_text_chars: usize,
    /// The most bytes the list of the page may come to (64 MiB), counted while it is built.
    pub max_bytes: usize,
}

impl Default for Options {
    fn default() -> Self {
        Options { picture_budget: picture::PICTURE_BUDGET, max_items: MAX_DISPLAY_ITEMS, max_commands: MAX_DISPLAY_COMMANDS, max_text_chars: MAX_PAGE_TEXT_CHARS, max_bytes: MAX_DISPLAY_LIST_BYTES as usize }
    }
}

/// What was left out or drawn as a box.
#[derive(Default)]
pub struct Notes {
    unsupported: BTreeMap<String, usize>,
    pub dangling: usize,
    /// Items whose text was cut because the page had its share of characters.
    pub texts_cut: usize,
}

impl Notes {
    /// Counts a shape of this kind that is shown as a box.
    pub fn unsupported(&mut self, kind: String) {
        *self.unsupported.entry(kind).or_insert(0) += 1;
    }

    fn sentences(&self, pictures: &Pictures) -> Vec<String> {
        let mut out = Vec::new();
        if !self.unsupported.is_empty() {
            let total: usize = self.unsupported.values().sum();
            let kinds = self.unsupported.len();
            let mut named: Vec<(&String, &usize)> = self.unsupported.iter().collect();
            named.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
            let mut list: Vec<&str> = named.iter().take(8).map(|(name, _)| name.as_str()).collect();
            let rest = kinds.saturating_sub(8);
            let more = format!("and {rest} more");
            if rest > 0 {
                list.push(&more);
            }
            let (shapes, kind_word) = (if total == 1 { "shape" } else { "shapes" }, if kinds == 1 { "kind" } else { "kinds" });
            let verb = if total == 1 { "is shown as a box" } else { "are shown as boxes" };
            out.push(format!("{total} {shapes} of {kinds} {kind_word} {verb}: {}.", list.join(", ")));
        }
        if self.dangling > 0 {
            let (n, c) = (self.dangling, if self.dangling == 1 { "connector with an end" } else { "connectors with an end" });
            out.push(format!("{n} {c} that is attached to nothing and has no point {} left out.", if n == 1 { "is" } else { "are" }));
        }
        if self.texts_cut > 0 {
            let (n, t) = (self.texts_cut, if self.texts_cut == 1 { "text is" } else { "texts are" });
            out.push(format!("{n} {t} cut or left out: the page has more text than can be shown."));
        }
        if pictures.remote > 0 {
            let (n, p) = (pictures.remote, if pictures.remote == 1 { "picture at a web address or file" } else { "pictures at web addresses or files" });
            out.push(format!("{n} {p} {} not loaded: Shale never fetches a picture by its address.", if pictures.remote == 1 { "is" } else { "are" }));
        }
        if pictures.refused > 0 {
            let (n, p) = (pictures.refused, if pictures.refused == 1 { "picture" } else { "pictures" });
            out.push(format!("{n} {p} could not be read (damaged, of an unknown kind or too large) and {} not shown.", if n == 1 { "is" } else { "are" }));
        }
        out
    }
}

/// Everything the build of one page holds.
pub struct Scene<'a> {
    pub page: &'a Page,
    pub limits: &'a Limits,
    pub styles: Vec<Style>,
    pub layout: Layout,
    pub names: Names<'a>,
    pub pictures: Pictures,
    /// The route of each edge that was built, for the labels that are its children.
    pub routes: Vec<Option<Vec<Point>>>,
    pub items: Vec<DisplayItem>,
    pub notes: Notes,
    options: Options,
    commands: usize,
    /// For each cell that became an item: the cell of its parent item and how many items are above it.
    item_parent: Vec<Option<usize>>,
    item_depth: Vec<usize>,
    /// Which cells are locked, by themselves or by one they are in (EXT-511).
    locked: Vec<bool>,
    text_chars_left: usize,
    bytes: usize,
}

/// A sentence for a limit.
fn too_much(what: &str) -> Error {
    Error::Display(format!("This page is too large to show: it has {what}."))
}

/// Cuts the texts of `item` to what is `left` of the characters of the page. Whether anything was cut.
fn cut_texts(item: &mut DisplayItem, left: &mut usize) -> bool {
    let mut cut = false;
    for run in item.texts.iter_mut().flat_map(|t| t.runs.iter_mut()) {
        match run.text.char_indices().nth(*left) {
            Some((at, _)) => {
                run.text.truncate(at);
                *left = 0;
                cut = true;
            }
            None => *left -= run.text.chars().count(),
        }
    }
    cut
}

/// About the bytes `item` takes in the list: its strings and a fixed share for every command, text, run and port.
fn bytes_of(item: &DisplayItem) -> usize {
    let strings = item.link.as_ref().map_or(0, String::len) + item.tooltip.as_ref().map_or(0, String::len);
    let runs: usize = item.texts.iter().flat_map(|t| t.runs.iter()).map(|r| r.text.len() + 40).sum();
    let commands: usize = item.paths.iter().map(|p| p.cmds.len() * 24 + 60).sum();
    200 + strings + runs + commands + item.texts.len() * 100 + item.ports.len() * 40
}

/// The commands of an item, `NaN` and the far away held at the limit: the list is always valid.
fn sanitize(item: &mut DisplayItem) {
    for path in &mut item.paths {
        for c in &mut path.cmds {
            *c = match *c {
                PathCmd::Move(x, y) => PathCmd::Move(fin(x), fin(y)),
                PathCmd::Line(x, y) => PathCmd::Line(fin(x), fin(y)),
                PathCmd::Quad(a, b, x, y) => PathCmd::Quad(fin(a), fin(b), fin(x), fin(y)),
                PathCmd::Cubic(a, b, c2, d, x, y) => PathCmd::Cubic(fin(a), fin(b), fin(c2), fin(d), fin(x), fin(y)),
                PathCmd::Close => PathCmd::Close,
            };
        }
        if let Some(s) = &mut path.stroke {
            s.width = fin(s.width).max(0.0);
            s.dash.truncate(shale_source_protocol::MAX_DASH);
            s.dash.iter_mut().for_each(|d| *d = fin(*d).max(0.0));
        }
    }
    for t in &mut item.texts {
        t.rect = [fin(t.rect[0]), fin(t.rect[1]), fin(t.rect[2]).max(0.0), fin(t.rect[3]).max(0.0)];
        t.rotation = fin(t.rotation);
    }
    if let Some(p) = &mut item.picture {
        p.rect = p.rect.map(|r| [fin(r[0]), fin(r[1]), fin(r[2]).max(0.0), fin(r[3]).max(0.0)]);
    }
    item.rotation = fin(item.rotation);
    if let Some(e) = &mut item.edge {
        e.waypoints.iter_mut().for_each(|w| *w = [fin(w[0]), fin(w[1])]);
    }
}

impl<'a> Scene<'a> {
    /// The top left of the parent of a cell (where the points of an edge start).
    pub fn origin_of(&self, i: usize) -> Point {
        let zero = Point { x: 0.0, y: 0.0 };
        match self.page.cells[i].parent {
            Some(p) if !self.page.cells[p].is_layer() => self.layout.rects[p].map_or(zero, |r| Point { x: r.x, y: r.y }),
            _ => zero,
        }
    }

    /// Drops the ends of edges that name an item that was not made (a shape below an edge that was left out).
    fn drop_missing_ends(&mut self) {
        let ids: HashSet<String> = self.items.iter().map(|i| i.id.clone()).collect();
        for item in &mut self.items {
            if let Some(e) = &mut item.edge {
                e.from = e.from.take().filter(|f| ids.contains(&f.item));
                e.to = e.to.take().filter(|t| ids.contains(&t.item));
            }
        }
    }

    /// Adds an item, after the checks of the limits.
    fn push(&mut self, mut item: DisplayItem) -> Result<(), Error> {
        if self.items.len() >= self.options.max_items {
            return Err(too_much(&format!("more than {} shapes and connectors", self.options.max_items)));
        }
        if !item.bounds.iter().all(|v| in_range(*v)) {
            return Err(Error::Display("A shape or connector of this page is farther than 10,000,000 units from its origin, which is more than Shale can show.".to_string()));
        }
        sanitize(&mut item);
        self.commands += item.paths.iter().map(|p| p.cmds.len()).sum::<usize>();
        if self.commands > self.options.max_commands {
            return Err(too_much(&format!("more than {} drawing commands", self.options.max_commands)));
        }
        if cut_texts(&mut item, &mut self.text_chars_left) {
            item.fixed.text = true;
            self.notes.texts_cut += 1;
        }
        self.bytes = self.bytes.saturating_add(bytes_of(&item));
        if self.bytes > self.options.max_bytes {
            return Err(too_much("more drawing than can be sent"));
        }
        self.items.push(item);
        Ok(())
    }

    /// The bounds of the cell `i` when it was not placed before the edges were routed (a child of an edge, or below one).
    fn late_rect(&self, i: usize) -> Rect {
        let cell = &self.page.cells[i];
        let zero = Rect { x: 0.0, y: 0.0, width: 0.0, height: 0.0 };
        let Some(p) = cell.parent else { return zero };
        let parent = &self.page.cells[p];
        if parent.kind == CellKind::Edge {
            let route = self.routes[p].as_deref().unwrap_or(&[]);
            return place::on_edge(route, cell.geometry.as_ref());
        }
        match self.layout.rects[p] {
            Some(pr) => place::child_rect(&pr, place::rotation_of(&self.styles[p]), parent.kind == CellKind::Vertex, cell.geometry.as_ref()),
            None => zero,
        }
    }

    /// The parent item a new item hangs under: the given one, or its nearest ancestor that is not too deep (EXT-348 allows 64 ancestors).
    fn parent_for(&self, parent: Option<usize>) -> Option<usize> {
        let mut at = parent;
        while let Some(q) = at {
            if self.item_depth[q] + 1 > MAX_DISPLAY_DEPTH {
                at = self.item_parent[q];
            } else {
                break;
            }
        }
        at
    }

    /// Makes the item of the cell `i` (when it is a shape or a connector). Whether an item was made.
    fn emit(&mut self, i: usize, parent: Option<usize>) -> Result<bool, Error> {
        let kind = self.page.cells[i].kind;
        if kind == CellKind::Plain {
            return Ok(false);
        }
        let parent = self.parent_for(parent);
        let item = if kind == CellKind::Edge {
            match edge::build(self, i) {
                Some(item) => item,
                None => {
                    self.notes.dangling += 1;
                    return Ok(false);
                }
            }
        } else {
            let rect = match self.layout.rects[i] {
                Some(r) => r,
                None => {
                    let r = self.late_rect(i);
                    self.layout.rects[i] = Some(r);
                    r
                }
            };
            let has_children = self.layout.children[i].iter().any(|&c| !self.layout.hidden[c]);
            vertex::build(self, i, rect, has_children)
        };
        let mut item = item;
        item.fixed = crate::edit::fixed(&self.page.cells[i], &self.styles[i], self.locked[i], self.limits.text_chars);
        item.parent = parent.map(|p| self.page.cells[p].item_id.clone());
        self.item_parent[i] = parent;
        self.item_depth[i] = parent.map_or(0, |p| self.item_depth[p] + 1);
        self.push(item)?;
        Ok(true)
    }

    /// Walks the cells depth first in document order and makes the items.
    fn walk(&mut self) -> Result<(), Error> {
        let page = self.page;
        let mut stack: Vec<(usize, Option<usize>)> = Vec::new();
        for &layer in &page.layers {
            stack.extend(self.layout.children[layer].iter().rev().map(|&c| (c, None)));
            while let Some((i, parent)) = stack.pop() {
                if self.layout.hidden[i] {
                    continue;
                }
                let emitted = self.emit(i, parent)?;
                if (page.cells[i].kind == CellKind::Edge && !emitted) || page.cells[i].collapsed {
                    continue;
                }
                let next = if emitted { Some(i) } else { parent };
                stack.extend(self.layout.children[i].iter().rev().map(|&c| (c, next)));
            }
        }
        Ok(())
    }
}

/// The colours that are `inherit` (a table uses them): the value of the parent, which is resolved first (one pass in the order of the depth); the
/// default colour when there is no parent shape.
/// The longest colour that a child inherits, in bytes.
const MAX_INHERITED_BYTES: usize = 100;

fn resolve_inherit(page: &Page, styles: &mut [Style]) {
    const KEYS: [&str; 3] = ["strokeColor", "fillColor", "fontColor"];
    for i in place::depth_order(page) {
        for key in KEYS {
            if styles[i].get(key).map(str::trim) != Some("inherit") {
                continue;
            }
            // only a short colour is copied: a parent with a style of 1 MiB must not be copied to each of its children
            let value = match page.cells[i].parent {
                Some(p) if !page.cells[p].is_layer() => styles[p].get(key).filter(|v| v.len() <= MAX_INHERITED_BYTES && crate::style::parse_colour(v).is_some()).map(str::to_string),
                _ => None,
            };
            styles[i].set(key, value.as_deref().unwrap_or("default"));
        }
    }
}

/// The layers of the page, in order.
fn layers_of(page: &Page) -> Result<Vec<DisplayLayer>, Error> {
    if page.layers.len() > MAX_DISPLAY_LAYERS {
        return Err(too_much(&format!("more than {MAX_DISPLAY_LAYERS} layers")));
    }
    Ok(page
        .layers
        .iter()
        .enumerate()
        .map(|(n, &i)| {
            let cell = &page.cells[i];
            let name = links::clean_name(&cell.value);
            let name = if name.trim().is_empty() { format!("Layer {}", n + 1) } else { name };
            let style = Style::parse(&cell.style);
            DisplayLayer { id: cell.item_id.clone(), name, visible: cell.visible, locked: style.boolean("locked") == Some(true) }
        })
        .collect())
}

/// The background of the page: its colour, the theme's when it has none; `none` is clear.
fn background_of(page: &Page) -> Option<Paint> {
    match crate::style::parse_colour(page.settings.background.as_deref()?)? {
        Colour::Rgb(r, g, b) => Some(Paint::Solid(Color::rgb(r, g, b))),
        Colour::None => Some(Paint::Solid(Color::Rgba(0, 0, 0, 0))),
        Colour::Default => None,
    }
}

/// The page `index` (from 0) of the diagram as a display list (EXT-345), with its pictures and notes. Pure and deterministic. An error is a
/// plain sentence about a limit; a defect of the file does not make an error (the reader repaired it, `Diagram::notes`).
pub fn display_page(diagram: &Diagram, index: usize, limits: &Limits) -> Result<Rendered, Error> {
    display_page_with(diagram, index, limits, &Options::default())
}

/// [`display_page`] with other options.
pub fn display_page_with(diagram: &Diagram, index: usize, limits: &Limits, options: &Options) -> Result<Rendered, Error> {
    let page = diagram.pages.get(index).ok_or_else(|| Error::Display("The file has no such page.".to_string()))?;
    let n = page.cells.len();
    let mut styles: Vec<Style> = page.cells.iter().map(|c| Style::parse(&c.style).with_defaults(c.kind)).collect();
    resolve_inherit(page, &mut styles);
    let layout = place::layout(page, &styles);
    let locked = crate::edit::locked_cells(page, |at| styles[at].boolean("locked") == Some(true));
    let mut scene = Scene {
        page,
        limits,
        names: Names::new(page, index + 1, diagram.pages.len()),
        styles,
        layout,
        pictures: Pictures::new(options.picture_budget),
        routes: vec![None; n],
        items: Vec::new(),
        notes: Notes::default(),
        options: *options,
        commands: 0,
        text_chars_left: options.max_text_chars,
        bytes: 0,
        item_parent: vec![None; n],
        item_depth: vec![0; n],
        locked,
    };
    let layers = layers_of(page)?;
    scene.walk()?;
    scene.drop_missing_ends();
    let notes = scene.notes.sentences(&scene.pictures);
    let display = DisplayPage {
        version: DISPLAY_VERSION,
        id: page.item_id.clone(),
        name: links::clean_name(&page.name),
        size: [fin(page.settings.page_width).max(0.0), fin(page.settings.page_height).max(0.0)],
        background: background_of(page),
        layers,
        items: scene.items,
    };
    if display.validate().is_err() {
        return Err(Error::Display("This page cannot be shown: its drawing does not pass the checks of the display list.".to_string()));
    }
    Ok(Rendered { page: display, pictures: scene.pictures.into_blobs(), notes })
}

#[cfg(test)]
mod edge_tests;
#[cfg(test)]
mod page_tests;
#[cfg(test)]
mod place_tests;
#[cfg(test)]
mod shape_tests;
