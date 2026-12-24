//! Text boxes (DIO-077): the runs of `label::cell_label_with` in the box the style asks for. The box is the bounds less `spacing` (2) and
//! `spacingTop`, `spacingRight`, `spacingBottom`, `spacingLeft`; `labelPosition` and `verticalLabelPosition` put it outside of the shape;
//! `horizontal=0` turns it by -90 degrees; `whiteSpace=wrap` lets the host break lines; `labelBackgroundColor` is the background of the text.
//! A `%name%` is looked up on the cell, then on its parents up to the root, then `page`, `pagenumber` and `pagecount`; a name nobody knows stays.

use super::paint;
use crate::geom::{centre, fin};
use crate::label::{self, Label};
use crate::limits::Limits;
use crate::model::{Page, Rect};
use crate::style::Style;
use shale_source_protocol::{Run, TextAlign, TextBox, VerticalAlign, MAX_ITEM_PARTS, MAX_TEXT_CHARS};
use std::borrow::Cow;
use std::cell::Cell as Counter;

/// The most `%name%` lookups of one page, on the cell itself or its parents: a hostile file cannot make this more than linear.
const MAX_LOOKUPS: usize = 100_000;

/// Where a label finds the values of its placeholders.
pub struct Names<'a> {
    pub page: &'a Page,
    pub page_number: usize,
    pub page_count: usize,
    lookups: Counter<usize>,
}

impl<'a> Names<'a> {
    pub fn new(page: &'a Page, page_number: usize, page_count: usize) -> Names<'a> {
        Names { page, page_number, page_count, lookups: Counter::new(0) }
    }

    /// The value of `name` for the cell at `index`, from its parents and the page; none for a name nobody knows.
    fn find(&self, index: usize, name: &str, limits: &Limits) -> Option<Cow<'a, str>> {
        if self.lookups.get() >= MAX_LOOKUPS {
            return None;
        }
        self.lookups.set(self.lookups.get() + 1);
        if let Some(own) = self.page.cells.get(index).and_then(|c| c.attribute(name)) {
            return Some(Cow::Borrowed(own));
        }
        if name != "id" {
            let mut at = self.page.cells.get(index).and_then(|c| c.parent);
            for _ in 0..=limits.parent_depth {
                let Some(j) = at else { break };
                let parent = &self.page.cells[j];
                if let Some(v) = parent.attribute(name) {
                    return Some(Cow::Borrowed(v));
                }
                at = parent.parent;
            }
        }
        match name {
            "page" => Some(Cow::Borrowed(self.page.name.as_str())),
            "pagenumber" => Some(Cow::Owned(self.page_number.to_string())),
            "pagecount" => Some(Cow::Owned(self.page_count.to_string())),
            _ => None,
        }
    }

    /// The label of the cell at `index`.
    pub fn label(&self, index: usize, style: &Style, limits: &Limits) -> Label {
        let cell = &self.page.cells[index];
        label::label_of(cell, style, limits, |name| self.find(index, name, limits))
    }
}

/// The runs of a label for the protocol: at most 1,000 runs and 10,000 characters; a run with no size has `default_size`.
pub fn runs(label: &Label, style: &Style, default_size: f64) -> Vec<Run> {
    let percent = style.number("textOpacity", 0.0, 100.0).unwrap_or(100.0);
    let mut out: Vec<Run> = Vec::new();
    let mut chars = 0usize;
    for r in &label.runs {
        if out.len() >= MAX_ITEM_PARTS || chars >= MAX_TEXT_CHARS {
            break;
        }
        let text: String = r.text.chars().filter(|c| *c == '\n' || *c == '\t' || !c.is_control()).take(MAX_TEXT_CHARS - chars).collect();
        if text.is_empty() {
            continue;
        }
        chars += text.chars().count();
        let size = fin(r.size.unwrap_or(default_size)).clamp(1.0, 500.0);
        out.push(Run { text, bold: r.bold, italic: r.italic, underline: r.underline, strike: r.strike, size, paint: paint::text_paint(r.colour, percent), mono: r.mono });
    }
    out
}

fn align_of(style: &Style) -> TextAlign {
    match style.get("align").map(str::trim) {
        Some("left") => TextAlign::Start,
        Some("right") => TextAlign::End,
        _ => TextAlign::Center,
    }
}

fn valign_of(style: &Style) -> VerticalAlign {
    match style.get("verticalAlign").map(str::trim) {
        Some("top") => VerticalAlign::Top,
        Some("bottom") => VerticalAlign::Bottom,
        _ => VerticalAlign::Middle,
    }
}

/// The spacing of the style as `(top, right, bottom, left)`: `spacing` (2) plus the one of each side.
fn spacing(style: &Style) -> (f64, f64, f64, f64) {
    let s = style.number("spacing", -10_000.0, 10_000.0).unwrap_or(2.0);
    let side = |key: &str| s + style.number(key, -10_000.0, 10_000.0).unwrap_or(0.0);
    (side("spacingTop"), side("spacingRight"), side("spacingBottom"), side("spacingLeft"))
}

/// The start and the length of a box of `len` that starts at `start`, less `before` and `after`; a box with nothing left is a point in the middle.
fn inset(start: f64, len: f64, before: f64, after: f64) -> (f64, f64) {
    let left = len - before - after;
    if left > 0.0 {
        (start + before, left)
    } else {
        (start + len / 2.0, 0.0)
    }
}

/// The text box of a vertex. `region` is the part of the shape the label sits in (the shape itself, or the title bar of a swimlane), `shape` the
/// whole shape (an outside label is placed from it), `extra_left` the width of an icon at the left.
pub fn vertex_box(label: &Label, style: &Style, shape: &Rect, region: &Rect, extra_left: f64) -> Option<TextBox> {
    let runs = runs(label, style, 12.0);
    if runs.is_empty() {
        return None;
    }
    let (t, r, b, l) = spacing(style);
    let (mut x, w) = inset(region.x, region.width, l + extra_left, r);
    let (mut y, h) = inset(region.y, region.height, t, b);
    match style.get("labelPosition").map(str::trim) {
        Some("left") => x = shape.x - w - r,
        Some("right") => x = shape.x + shape.width + l,
        _ => {}
    }
    match style.get("verticalLabelPosition").map(str::trim) {
        Some("top") => y = shape.y - h - b,
        Some("bottom") => y = shape.y + shape.height + t,
        _ => {}
    }
    let rect = Rect { x, y, width: w, height: h };
    let (rect, rotation) = if style.boolean("horizontal") == Some(false) {
        let c = centre(&rect);
        (Rect { x: c.x - h / 2.0, y: c.y - w / 2.0, width: h, height: w }, -90.0)
    } else {
        (rect, 0.0)
    };
    Some(TextBox {
        rect: [fin(rect.x), fin(rect.y), fin(rect.width).max(0.0), fin(rect.height).max(0.0)],
        rotation,
        align: align_of(style),
        valign: valign_of(style),
        wrap: style.get("whiteSpace").map(str::trim) == Some("wrap") && rect.width > 0.0,
        background: paint::label_background(style),
        runs,
    })
}

/// The text box of an edge label: a box with no size at the point `at`, so that the host centres the text on it.
pub fn edge_box(label: &Label, style: &Style, at: (f64, f64)) -> Option<TextBox> {
    let runs = runs(label, style, 11.0);
    if runs.is_empty() {
        return None;
    }
    Some(TextBox { rect: [fin(at.0), fin(at.1), 0.0, 0.0], rotation: 0.0, align: TextAlign::Center, valign: VerticalAlign::Middle, wrap: false, background: paint::label_background(style), runs })
}
