//! What each op changes in the text of a page (EXT-478): the replacements of attribute values, the elements added before the end of `<root>` and the
//! elements removed. The page was read by the reader before and is editable, so every cell is found by its id.

use crate::container::is_element;
use crate::model::{Cell, CellKind, Geometry, Page};
use crate::style::Style;
use crate::xml::{self, Tally};
use crate::Limits;
use roxmltree::Node;
use shale_source_protocol::{EditOp, Fixed, NewShape, StyleKey, MAX_TEXT_CHARS};
use std::collections::{HashMap, HashSet};
use std::ops::Range;

pub(super) type Parts = Vec<(Range<usize>, String)>;

const NO_CELL: &str = "The diagram has no such item.";
const NOT_MOVABLE: &str = "This item cannot be moved or resized here.";
const RICH_TEXT: &str = "This label has formatting that the add-on cannot keep, so it is not changed.";
const LOCKED: &str = "This item is locked in the file, so it is not changed.";
const NO_LAYER: &str = "Every layer of this page is hidden or locked, so nothing can be added to it.";

/// The elements of the cells of a page by their ids.
type Elements<'a, 'i> = HashMap<&'a str, Node<'a, 'i>>;

/// `value` as the text of an attribute in either kind of quotes. Line breaks and tabs are written as references, or a reader would turn them into spaces.
pub(super) fn attribute_text(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            '\n' => out.push_str("&#10;"),
            '\r' => out.push_str("&#13;"),
            '\t' => out.push_str("&#9;"),
            '\u{0}'..='\u{1f}' => {}
            other => out.push(other),
        }
    }
    out
}

/// A number as a file holds it: four places at most, none for a whole one.
fn number(v: f64) -> String {
    let rounded = (v * 10_000.0).round() / 10_000.0;
    format!("{}", if rounded == 0.0 { 0.0 } else { rounded })
}

/// The `mxCell` of a cell's element (the element itself, or the one a wrapper holds).
fn inner<'a, 'i>(node: Node<'a, 'i>) -> Node<'a, 'i> {
    if is_element(&node, "mxCell") {
        node
    } else {
        node.children().find(|c| is_element(c, "mxCell")).unwrap_or(node)
    }
}

/// The replacements that give the element these values; `None` removes an attribute.
fn set_attributes(src: &str, node: Node<'_, '_>, values: &[(&str, Option<String>)]) -> Parts {
    let mut parts = Parts::new();
    let mut added = String::new();
    for (name, value) in values {
        match (node.attributes().find(|a| a.name() == *name), value) {
            (Some(a), Some(v)) if a.value() != v => parts.push((a.range_value(), attribute_text(v))),
            (Some(a), None) => {
                let start = src[..a.range().start].trim_end().len();
                parts.push((start..a.range().end, String::new()));
            }
            (None, Some(v)) => added.push_str(&format!(" {name}=\"{}\"", attribute_text(v))),
            _ => {}
        }
    }
    if !added.is_empty() {
        let tag = node.range().start + 1;
        let after_name = tag + src[tag..].find(|c: char| c.is_whitespace() || c == '/' || c == '>').unwrap_or(0);
        parts.push((after_name..after_name, added));
    }
    parts
}

/// The cell `id` of the page.
fn cell<'p>(page: &'p Page, id: &str) -> Result<(usize, &'p Cell), String> {
    page.cells.iter().enumerate().find(|(_, c)| c.item_id == id).ok_or_else(|| NO_CELL.to_string())
}

/// A shape or a connector: not a layer.
fn item<'p>(page: &'p Page, id: &str) -> Result<(usize, &'p Cell), String> {
    let found = cell(page, id)?;
    if found.1.is_layer() {
        return Err("A layer cannot be changed like a shape.".to_string());
    }
    Ok(found)
}

/// Whether each cell is locked in the file, by itself or by one it is in. `own` says it of one cell; each is asked once.
pub(crate) fn locked_cells(page: &Page, own: impl Fn(usize) -> bool) -> Vec<bool> {
    let mut known: Vec<Option<bool>> = vec![None; page.cells.len()];
    for start in 0..page.cells.len() {
        let (mut chain, mut next, mut locked) = (Vec::new(), Some(start), false);
        while let Some(at) = next {
            if let Some(found) = known[at] {
                locked = found;
                break;
            }
            // (the reader cuts loops of parents; a chain is never longer than the page)
            if chain.len() > page.cells.len() {
                break;
            }
            chain.push(at);
            next = page.cells[at].parent;
        }
        for at in chain.into_iter().rev() {
            locked = locked || own(at);
            known[at] = Some(locked);
        }
    }
    known.into_iter().map(|k| k.unwrap_or(false)).collect()
}

/// What the file lets no one change of `cell` (`locked`, `editable`, `movable`, `resizable`, `deletable`), and whether its text is more than plain text
/// of a size that is shown in full.
pub(crate) fn fixed(cell: &Cell, style: &Style, locked: bool, max_chars: usize) -> Fixed {
    let off = |key: &str| locked || style.boolean(key) == Some(false);
    let html = style.boolean("html") == Some(true);
    let rich = cell.wrapper.as_ref().is_some_and(|w| w.placeholders) || (html && !plain_html(&cell.value));
    let cut = cell.value.chars().nth(max_chars.min(MAX_TEXT_CHARS)).is_some();
    Fixed { text: off("editable") || rich || cut, place: off("movable"), size: off("resizable"), style: locked, removal: off("deletable") }
}

/// What is fixed of every cell of the page.
fn all_fixed(page: &Page, limits: &Limits) -> Vec<Fixed> {
    let styles: Vec<Style> = page.cells.iter().map(|c| Style::parse(&c.style)).collect();
    let locked = locked_cells(page, |at| styles[at].boolean("locked") == Some(true));
    page.cells.iter().zip(&styles).zip(locked).map(|((cell, style), locked)| fixed(cell, style, locked, limits.text_chars)).collect()
}

/// Refuses the op when it changes something that is fixed.
fn check_fixed(page: &Page, op: &EditOp, limits: &Limits) -> Result<(), String> {
    type Asked = fn(&Fixed) -> bool;
    let (ids, asked): (Vec<&String>, Asked) = match op {
        EditOp::Move { ids, .. } => (ids.iter().collect(), |f| f.place),
        EditOp::Resize { id, .. } => (vec![id], |f| f.size),
        EditOp::SetText { id, .. } => (vec![id], |f| f.text),
        EditOp::SetStyle { ids, .. } => (ids.iter().collect(), |f| f.style),
        EditOp::Connect { source, target, .. } => (vec![source, target], |f| f.style),
        // (what goes with a deleted item is looked at in `delete`)
        _ => return Ok(()),
    };
    let fixed = all_fixed(page, limits);
    for id in ids {
        let (at, cell) = item(page, id)?;
        if asked(&fixed[at]) {
            let rich = matches!(op, EditOp::SetText { .. }) && !fixed[at].style && Style::parse(&cell.style).boolean("editable") != Some(false);
            return Err(if rich { RICH_TEXT } else { LOCKED }.to_string());
        }
    }
    Ok(())
}

/// The layer a new cell goes to: the one asked for when it is not locked, else the first one that is visible and not locked.
fn new_layer<'p>(page: &'p Page, asked: Option<&str>) -> Result<&'p str, String> {
    let open = |at: usize| Style::parse(&page.cells[at].style).boolean("locked") != Some(true);
    let found = match asked {
        Some(id) => page.layers.iter().find(|&&at| page.cells[at].item_id == id && open(at)),
        None => page.layers.iter().find(|&&at| page.cells[at].visible && open(at)),
    };
    found.map(|&at| page.cells[at].id.as_str()).ok_or_else(|| NO_LAYER.to_string())
}

fn element<'a, 'i>(elements: &Elements<'a, 'i>, id: &str) -> Result<Node<'a, 'i>, String> {
    elements.get(id).copied().ok_or_else(|| NO_CELL.to_string())
}

fn geometry_node<'a, 'i>(node: Node<'a, 'i>) -> Result<Node<'a, 'i>, String> {
    inner(node).children().find(|c| is_element(c, "mxGeometry")).ok_or_else(|| NOT_MOVABLE.to_string())
}

/// Whether a parent of the cell at `at` is among `chosen`.
fn below(page: &Page, at: usize, chosen: &HashSet<usize>) -> bool {
    let mut next = page.cells[at].parent;
    while let Some(up) = next {
        if chosen.contains(&up) {
            return true;
        }
        next = page.cells[up].parent;
    }
    false
}

/// The points of a connector that do not follow a shape: its waypoints and its free ends.
fn moved_points(src: &str, geometry: Node<'_, '_>, cell: &Cell, dx: f64, dy: f64) -> Parts {
    let free = |node: &Node<'_, '_>| match node.attribute("as") {
        Some("sourcePoint") => cell.source_cell.is_none(),
        Some("targetPoint") => cell.target_cell.is_none(),
        _ => false,
    };
    let points = geometry.children().flat_map(|c| if is_element(&c, "Array") && c.attribute("as") == Some("points") { c.children().collect::<Vec<_>>() } else { vec![c] });
    points
        .filter(|p| is_element(p, "mxPoint") && (p.parent_element().is_some_and(|a| is_element(&a, "Array")) || free(p)))
        .flat_map(|p| {
            let at = |name: &str, by: f64| (by != 0.0).then(|| p.attribute(name).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0) + by);
            let values: Vec<(&str, Option<String>)> = [("x", at("x", dx)), ("y", at("y", dy))].into_iter().filter_map(|(n, v)| v.map(|v| (n, Some(number(v))))).collect();
            set_attributes(src, p, &values)
        })
        .collect()
}

fn move_cells(src: &str, page: &Page, elements: &Elements<'_, '_>, ids: &[String], dx: f64, dy: f64) -> Result<Parts, String> {
    let chosen: HashSet<usize> = ids.iter().map(|id| item(page, id).map(|(at, _)| at)).collect::<Result<_, _>>()?;
    let mut ordered: Vec<usize> = chosen.iter().copied().filter(|&at| !below(page, at, &chosen)).collect();
    ordered.sort_unstable();
    let mut parts = Parts::new();
    for at in ordered {
        let cell = &page.cells[at];
        let geometry = geometry_node(element(elements, &cell.id)?)?;
        let shape = cell.geometry.as_ref().ok_or(NOT_MOVABLE)?;
        match cell.kind {
            CellKind::Edge => parts.extend(moved_points(src, geometry, cell, dx, dy)),
            _ if shape.relative => return Err(NOT_MOVABLE.to_string()),
            _ => parts.extend(set_attributes(src, geometry, &[("x", Some(number(shape.x + dx))), ("y", Some(number(shape.y + dy)))])),
        }
    }
    Ok(parts)
}

fn resize(src: &str, page: &Page, elements: &Elements<'_, '_>, id: &str, by: [f64; 4]) -> Result<Parts, String> {
    let (_, cell) = item(page, id)?;
    let shape: &Geometry = cell.geometry.as_ref().ok_or(NOT_MOVABLE)?;
    let turned = Style::parse(&cell.style).number("rotation", -360.0, 360.0).is_some_and(|r| r != 0.0);
    let (width, height) = (shape.width + by[2], shape.height + by[3]);
    if cell.kind != CellKind::Vertex || shape.relative || turned || width < 1.0 || height < 1.0 {
        return Err(NOT_MOVABLE.to_string());
    }
    let values = [("x", Some(number(shape.x + by[0]))), ("y", Some(number(shape.y + by[1]))), ("width", Some(number(width))), ("height", Some(number(height)))];
    Ok(set_attributes(src, geometry_node(element(elements, id)?)?, &values))
}

/// Whether the label of an HTML cell is only text and line breaks, so writing plain text loses no formatting.
fn plain_html(value: &str) -> bool {
    let rest = value.replace("<br>", "").replace("<br/>", "").replace("<br />", "");
    let mut entities = rest.split('&').skip(1);
    !rest.contains('<') && entities.all(|e| ["amp;", "lt;", "gt;", "quot;", "nbsp;"].iter().any(|known| e.starts_with(known)))
}

/// The value of a label for plain `text`.
fn label_value(style: &str, text: &str) -> String {
    let text = text.replace("\r\n", "\n");
    if Style::parse(style).boolean("html") == Some(true) {
        text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('\n', "<br>")
    } else {
        text
    }
}

fn set_text(src: &str, page: &Page, elements: &Elements<'_, '_>, id: &str, text: &str) -> Result<Parts, String> {
    let (_, cell) = item(page, id)?;
    let node = element(elements, id)?;
    let name = if cell.wrapper.is_some() { "label" } else { "value" };
    Ok(set_attributes(src, node, &[(name, Some(label_value(&cell.style, text)))]))
}

fn style_key(key: StyleKey) -> &'static str {
    match key {
        StyleKey::Fill => "fillColor",
        StyleKey::Stroke => "strokeColor",
        StyleKey::StrokeWidth => "strokeWidth",
        StyleKey::Dashed => "dashed",
        StyleKey::FontColor => "fontColor",
        StyleKey::FontSize => "fontSize",
    }
}

/// The style with one key set or removed; every other part stays as written, in its place.
fn styled(style: &str, key: &str, value: Option<&str>) -> String {
    let is_key = |part: &str| part.split_once('=').is_some_and(|(k, _)| k.trim() == key);
    let new = value.map(|v| format!("{key}={v}"));
    let mut out: Vec<&str> = Vec::new();
    let mut set = false;
    for part in style.split(';') {
        if !is_key(part) {
            out.push(part);
        } else if let (false, Some(new)) = (set, &new) {
            out.push(new);
            set = true;
        }
    }
    if let (false, Some(new)) = (set, &new) {
        // (before the empty part after a closing `;`)
        match out.last() {
            Some(&"") => out.insert(out.len() - 1, new),
            _ => out.push(new),
        }
    }
    out.join(";")
}

fn set_style(src: &str, page: &Page, elements: &Elements<'_, '_>, ids: &[String], key: StyleKey, value: Option<&str>) -> Result<Parts, String> {
    let chosen: HashSet<usize> = ids.iter().map(|id| item(page, id).map(|(at, _)| at)).collect::<Result<_, _>>()?;
    let mut ordered: Vec<usize> = chosen.into_iter().collect();
    ordered.sort_unstable();
    let mut parts = Parts::new();
    for at in ordered {
        let cell = &page.cells[at];
        let node = inner(element(elements, &cell.id)?);
        let style = styled(node.attribute("style").unwrap_or(""), style_key(key), value);
        parts.extend(set_attributes(src, node, &[("style", Some(style))]));
    }
    Ok(parts)
}

/// The id of a new cell: plain letters, digits, `-` and `_`, and not in use.
fn free_id(page: &Page, id: &str) -> Result<(), String> {
    let plain = !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    let used = id == page.root_id || page.cells.iter().any(|c| c.id == id || c.item_id == id);
    (plain && !used).then_some(()).ok_or_else(|| "The id for the new item is already in use.".to_string())
}

/// `element` added after the last element of `<root>`.
fn after_last(root: Node<'_, '_>, element: String) -> Result<Parts, String> {
    let last = root.children().rfind(Node::is_element).ok_or("This page has no cells to add to.")?;
    Ok(vec![(last.range().end..last.range().end, element)])
}

fn shape_style(shape: NewShape) -> &'static str {
    match shape {
        NewShape::Rectangle => "rounded=0;whiteSpace=wrap;html=1;",
        NewShape::Rounded => "rounded=1;whiteSpace=wrap;html=1;",
        NewShape::Ellipse => "ellipse;whiteSpace=wrap;html=1;",
        NewShape::Rhombus => "rhombus;whiteSpace=wrap;html=1;",
        NewShape::Text => "text;html=1;align=center;verticalAlign=middle;whiteSpace=wrap;rounded=0;",
    }
}

fn new_vertex(page: &Page, layer: Option<&str>, id: &str, shape: NewShape, at: [f64; 4], text: &str) -> Result<String, String> {
    free_id(page, id)?;
    let layer = new_layer(page, layer)?;
    let style = shape_style(shape);
    let [x, y, width, height] = at.map(number);
    Ok(format!(
        "<mxCell id=\"{id}\" value=\"{}\" style=\"{style}\" vertex=\"1\" parent=\"{}\"><mxGeometry x=\"{x}\" y=\"{y}\" width=\"{width}\" height=\"{height}\" as=\"geometry\"/></mxCell>",
        attribute_text(&label_value(style, text)),
        attribute_text(layer)
    ))
}

fn new_edge(page: &Page, layer: Option<&str>, id: &str, source: &str, target: &str) -> Result<String, String> {
    free_id(page, id)?;
    let ends = [item(page, source)?.1, item(page, target)?.1];
    if source == target || ends.iter().any(|c| c.kind != CellKind::Vertex) {
        return Err("A connector needs two different shapes.".to_string());
    }
    let layer = new_layer(page, layer)?;
    Ok(format!(
        "<mxCell id=\"{id}\" style=\"edgeStyle=orthogonalEdgeStyle;rounded=0;html=1;\" edge=\"1\" parent=\"{}\" source=\"{}\" target=\"{}\"><mxGeometry relative=\"1\" as=\"geometry\"/></mxCell>",
        attribute_text(layer),
        attribute_text(&ends[0].id),
        attribute_text(&ends[1].id)
    ))
}

/// The cells that go with `ids`: what is inside them, the connectors at them, and what is inside those.
fn going(page: &Page, ids: &[String]) -> Result<Vec<usize>, String> {
    let mut gone: HashSet<usize> = ids.iter().map(|id| item(page, id).map(|(at, _)| at)).collect::<Result<_, _>>()?;
    let mut followers: HashMap<usize, Vec<usize>> = HashMap::new();
    for (i, c) in page.cells.iter().enumerate() {
        for of in [c.parent, c.source_cell, c.target_cell].into_iter().flatten() {
            followers.entry(of).or_default().push(i);
        }
    }
    let mut next: Vec<usize> = gone.iter().copied().collect();
    while let Some(at) = next.pop() {
        for &i in followers.get(&at).map_or(&[][..], Vec::as_slice) {
            if gone.insert(i) {
                next.push(i);
            }
        }
    }
    let mut out: Vec<usize> = gone.into_iter().collect();
    out.sort_unstable();
    Ok(out)
}

fn delete(page: &Page, elements: &Elements<'_, '_>, ids: &[String], limits: &Limits) -> Result<Parts, String> {
    let fixed = all_fixed(page, limits);
    let mut parts = Parts::new();
    for at in going(page, ids)? {
        if fixed[at].removal {
            return Err(LOCKED.to_string());
        }
        parts.push((element(elements, &page.cells[at].id)?.range(), String::new()));
    }
    Ok(parts)
}

/// The replacements in `xml` that make `op` on `page` (the reader's view of `xml`).
pub(super) fn parts(xml: &str, page: &Page, op: &EditOp, limits: &Limits) -> Result<Parts, String> {
    check_fixed(page, op, limits)?;
    let found = xml::parse_counted(xml, limits, &mut Tally::default(), |doc, src| {
        let model = doc.root_element();
        let Some(root) = model.children().find(|c| is_element(c, "root")).filter(|_| src == xml) else { return Err(crate::Error::NotDrawio) };
        let elements: Elements<'_, '_> = root.children().filter(Node::is_element).filter_map(|c| Some((c.attribute("id").or_else(|| inner(c).attribute("id"))?, c))).collect();
        Ok(match op {
            EditOp::Move { ids, dx, dy } => move_cells(src, page, &elements, ids, *dx, *dy),
            EditOp::Resize { id, dx, dy, dw, dh } => resize(src, page, &elements, id, [*dx, *dy, *dw, *dh]),
            EditOp::SetText { id, text } => set_text(src, page, &elements, id, text),
            EditOp::SetStyle { ids, key, value } => set_style(src, page, &elements, ids, *key, value.as_deref()),
            EditOp::Insert { id, shape, x, y, width, height, text, layer } => new_vertex(page, layer.as_deref(), id, *shape, [*x, *y, *width, *height], text).and_then(|e| after_last(root, e)),
            EditOp::Connect { id, source, target, layer } => new_edge(page, layer.as_deref(), id, source, target).and_then(|e| after_last(root, e)),
            EditOp::Delete { ids } => delete(page, &elements, ids, limits),
            EditOp::Restore { .. } => Err("A restore is not made here.".to_string()),
        })
    });
    found.map_err(|e| e.to_string())?
}
