//! A vertex as an item (DIO-070 to DIO-078): the paths of its shape in the paint of its style, its label, its picture, its link. A shape this
//! add-on does not draw (`mxgraph.*`, `stencil(...)`, a name it does not know) is an item of the kind `placeholder` with its label, counted in a note.

use super::paint::{self, Look};
use super::shapes::{self, Args, Fill, Line, Part, Resolved, Shape, Xf};
use super::{picture, place, text, Scene};
use crate::geom::{arr, fin};
use crate::links;
use crate::model::Rect;
use crate::style::Style;
use shale_source_protocol::{DisplayItem, ItemKind, Paint, PathCmd, PathShape, Picture, Stroke};

/// The dash of the life line of a lifeline, in points.
const LIFE_LINE_DASH: [f64; 2] = [8.0, 6.0];

/// The path of a part of a shape in the paint of the look; none when it would paint nothing.
fn path_of(xf: &Xf, look: &Look, part: &Part) -> Option<PathShape> {
    let fill: Option<Paint> = match part.fill {
        Fill::None => None,
        Fill::Main => look.fill.clone(),
        Fill::Body => look.body.clone(),
        Fill::Shade => Some(paint::shade()),
        Fill::Light => Some(paint::light()),
    };
    let stroke: Option<Stroke> = match part.line {
        Line::None => None,
        Line::Main => look.stroke.clone(),
        Line::Separator => look.separator.clone().or_else(|| look.stroke.clone()),
        Line::Dashed => look.stroke.clone().map(|s| Stroke { dash: LIFE_LINE_DASH.to_vec(), ..s }),
    };
    if fill.is_none() && stroke.is_none() {
        return None;
    }
    Some(PathShape { cmds: xf.cmds(&part.cmds), fill, stroke })
}

/// The region of the shape the label sits in.
fn label_region(shape: &Shape, rect: &Rect, args: &Args) -> Rect {
    match shape.label {
        Some(f) => Xf { rect: *rect, turns: 0, flip_h: false, flip_v: false }.unit_rect(f(args)),
        None => *rect,
    }
}

/// The icon of a `shape=label`: its box in the shape and the width the text gives up for it.
fn icon_rect(style: &Style, rect: &Rect) -> (Rect, f64) {
    let w = style.number("imageWidth", 0.0, 10_000.0).unwrap_or(24.0).min(rect.width);
    let h = style.number("imageHeight", 0.0, 10_000.0).unwrap_or(24.0).min(rect.height);
    let y = rect.y + (rect.height - h) / 2.0;
    match style.get("imageAlign").map(str::trim) {
        Some("right") => (Rect { x: rect.x + rect.width - w - 2.0, y, width: w, height: h }, 0.0),
        Some("center") => (Rect { x: rect.x + (rect.width - w) / 2.0, y, width: w, height: h }, 0.0),
        _ => (Rect { x: rect.x + 2.0, y, width: w, height: h }, w + 4.0),
    }
}

/// The picture of a `shape=label`, when its `image` is a data URI that can be used.
fn label_icon(pictures: &mut picture::Pictures, style: &Style, rect: &Rect) -> Option<(Picture, f64)> {
    let picture::Found::Picture { name, bytes, media, pixels } = pictures.resolve(style) else { return None };
    let (icon, shift) = icon_rect(style, rect);
    let fitted = picture::fit(&icon, pixels, style.boolean("imageAspect") != Some(false));
    Some((Picture { file: name, bytes, media, rect: Some(arr(&fitted)) }, shift))
}

/// The lines of a table between its rows (the bottom of each visible `tableRow` child but the last) and between its columns (the right of each visible
/// cell of the first row but the last), unless `rowLines=0` or `columnLines=0`. One pass over the rows and the cells of the first row. The path is in
/// the item of the table, so it is under its children: a cell with a fill may cover half of a line.
fn table_grid(sc: &Scene, i: usize, table: &Rect, look: &Look) -> Option<PathShape> {
    let stroke = look.stroke.clone()?;
    let style = &sc.styles[i];
    let visible = |c: usize| !sc.layout.hidden[c] && sc.layout.rects[c].is_some();
    let rows: Vec<usize> = sc.layout.children[i].iter().copied().filter(|&c| visible(c) && sc.styles[c].get("shape").map(str::trim) == Some("tableRow")).collect();
    let (Some(&first), Some(&last)) = (rows.first(), rows.last()) else { return None };
    let (top, bottom) = (sc.layout.rects[first]?.y, sc.layout.rects[last].map(|r| r.y + r.height)?);
    let mut cmds = Vec::new();
    if style.boolean("rowLines") != Some(false) {
        for r in rows[..rows.len() - 1].iter().filter_map(|&c| sc.layout.rects[c]) {
            cmds.extend([PathCmd::Move(table.x, r.y + r.height), PathCmd::Line(table.x + table.width, r.y + r.height)]);
        }
    }
    if style.boolean("columnLines") != Some(false) {
        let cells: Vec<Rect> = sc.layout.children[first].iter().copied().filter(|&c| visible(c)).filter_map(|c| sc.layout.rects[c]).collect();
        for c in cells.iter().take(cells.len().saturating_sub(1)) {
            cmds.extend([PathCmd::Move(c.x + c.width, top), PathCmd::Line(c.x + c.width, bottom)]);
        }
    }
    (!cmds.is_empty()).then_some(PathShape { cmds, fill: None, stroke: Some(stroke) })
}

/// The item of the vertex `i` with the bounds `rect`; the caller sets its parent.
pub fn build(sc: &mut Scene, i: usize, rect: Rect, has_children: bool) -> DisplayItem {
    let page = sc.page;
    let cell = &page.cells[i];
    let style = &sc.styles[i];
    let bounds = arr(&rect);
    let layer = &page.cells[cell.layer].item_id;
    let label = sc.names.label(i, style, sc.limits);
    let look = paint::look_of(style);
    let mut item = DisplayItem::new(&cell.item_id, layer, ItemKind::Placeholder, bounds);
    item.rotation = fin(place::rotation_of(style));
    item.opacity = look.opacity.clamp(0.0, 1.0);
    let mut extra_left = 0.0;
    let mut region = rect;
    match shapes::resolve(style) {
        Resolved::Unsupported(kind) => sc.notes.unsupported(kind),
        Resolved::Shape(shape) if shape.name == "image" => match sc.pictures.resolve(style) {
            picture::Found::Picture { name, bytes, media, pixels } => {
                let fitted = picture::fit(&rect, pixels, style.boolean("imageAspect") != Some(false));
                item.kind = ItemKind::Picture;
                item.picture = Some(Picture { file: name, bytes, media, rect: Some(arr(&fitted)) });
            }
            _ => sc.notes.unsupported("image".to_string()),
        },
        Resolved::Shape(shape) => {
            let xf = Xf::of(rect, style);
            let (w, h) = xf.args_size();
            let args = Args::new(style, w, h);
            item.kind = if has_children || style.boolean("container") == Some(true) || shape.name == "swimlane" { ItemKind::Container } else { ItemKind::Shape };
            item.paths = (shape.build)(&args).iter().filter(|p| !p.cmds.is_empty()).filter_map(|p| path_of(&xf, &look, p)).collect();
            if shape.name == "table" {
                item.paths.extend(table_grid(sc, i, &rect, &look));
            }
            region = label_region(shape, &rect, &args);
            if style.get("shape").map(str::trim) == Some("label") {
                if let Some((picture, shift)) = label_icon(&mut sc.pictures, style, &rect) {
                    item.picture = Some(picture);
                    extra_left = shift;
                }
            }
        }
    }
    item.texts = text::vertex_box(&label, style, &rect, &region, extra_left).into_iter().collect();
    links::attach(&mut item, cell);
    item
}
