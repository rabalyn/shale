//! Where the things of a drawing are painted, as plain boxes and line pieces for the cutting of its pages (DRAW-075).

use super::super::text_block;
use crate::diagram_canvas::REACH;
use crate::drawing::{container_of, groups_of, head_boxes, is_closed_line, is_connector, painted_margin, painted_path, parse_color, Element, Scene};
use eframe::egui::{Pos2, Rect, Vec2};
use std::collections::{BTreeMap, HashMap};

#[derive(Clone, Debug, Default)]
pub(super) struct Painted {
    /// what should not be cut: each shape, a shape with its label, each group and device
    pub keep: Vec<[f64; 4]>,
    /// what a cut avoids where that costs neither: each head of an arrow
    pub prefer: Vec<[f64; 4]>,
    /// with `lines` all there is, for leaving out empty pages
    pub boxes: Vec<[f64; 4]>,
    /// line pieces, each with how far it is painted to each side
    pub lines: Vec<([f64; 4], f64)>,
    /// the box of all of it: a turned element, a thick line, a head or a text may reach past the box of the drawing
    pub reach: Option<Rect>,
}

fn numbers(r: Rect) -> [f64; 4] {
    [r.min.x, r.min.y, r.max.x, r.max.y].map(f64::from)
}

fn piece(a: Pos2, b: Pos2) -> [f64; 4] {
    [a.x, a.y, b.x, b.y].map(f64::from)
}

fn widen(to: &mut Option<Rect>, by: Rect) {
    *to = Some(to.map_or(by, |r| r.union(by)));
}

/// What an element paints besides its path: the heads of an arrow, the lines of a text.
fn besides(e: &Element) -> Vec<Rect> {
    match e.kind.as_str() {
        "text" => text_extent(e).into_iter().collect(),
        _ => head_boxes(e),
    }
}

/// Where the words and the ground of a text are painted, unturned; the glyphs may lean out of their widths by a quarter of the
/// size, and the last line hangs below by half of it.
fn text_extent(e: &Element) -> Option<Rect> {
    let block = text_block(e, 1.0)?;
    let room = block.size * 0.25;
    let height = block.line_height * block.lines.len() as f32;
    let mut at = Rect::NOTHING;
    for (x, width, _) in block.lines.iter().filter(|(_, width, _)| *width > 0.0) {
        at = at.union(Rect::from_min_max(Pos2::new(x - room, -room), Pos2::new(x + width + room, height + 2.0 * room)));
    }
    if parse_color(&e.background_color).is_some() {
        at = at.union(Rect::from_min_max(Pos2::ZERO, Pos2::new(block.box_width, height)).expand(4.0));
    }
    // a text of any length stays within what the drawing can show
    let world = Rect::from_center_size(Pos2::ZERO, Vec2::splat(2.0 * REACH));
    at.is_positive().then(|| at.translate(Vec2::new(e.x as f32, e.y as f32)).intersect(world))
}

/// The box of everything that is painted of an element, but for [`crate::drawing::LEAST_REACH_PT`].
pub(in crate::pdf::export) fn painted_box(e: &Element) -> Rect {
    let path = Rect::from_points(&painted_path(e)).expand(painted_margin(e));
    besides(e).into_iter().fold(path, Rect::union)
}

impl Painted {
    /// Only the elements that the box of the drawing is made of (DRAW-047).
    pub(super) fn of(scene: &Scene) -> Painted {
        let mut painted = Painted::default();
        let mut own: HashMap<&str, (&Element, Rect)> = HashMap::new();
        let mut groups: BTreeMap<String, Rect> = BTreeMap::new();
        for e in scene.shown() {
            let path = painted_path(e);
            if path.is_empty() {
                continue;
            }
            let b = Rect::from_points(&path);
            let margin = painted_margin(e);
            widen(&mut painted.reach, b.expand(margin));
            painted.element(e, &path, b, margin);
            for more in besides(e) {
                widen(&mut painted.reach, more);
                painted.boxes.push(numbers(more));
                // a head counts for itself, not with its line or with what it points at
                if e.is_linear() {
                    painted.prefer.push(numbers(more));
                }
            }
            own.insert(&e.id, (e, b));
        }
        for e in scene.shown() {
            let Some(&(_, b)) = own.get(e.id.as_str()) else { continue };
            let container = container_of(e).and_then(|id| own.get(id.as_str()).copied());
            // the label of an arrow is kept where it is painted; a shape is kept together with its label
            if let Some((shape, around)) = container.filter(|(shape, _)| !is_connector(shape)) {
                painted.keep.push(numbers(around.union(b)));
                for group in groups_of(shape) {
                    groups.entry(group).and_modify(|r| *r = r.union(b)).or_insert(b);
                }
            }
            for group in groups_of(e) {
                groups.entry(group).and_modify(|r| *r = r.union(b)).or_insert(b);
            }
        }
        painted.keep.extend(groups.into_values().map(numbers));
        painted
    }

    /// `b` is the box of the path, which is kept from cuts; what is painted reaches `margin` past it.
    fn element(&mut self, e: &Element, path: &[Pos2], b: Rect, margin: f32) {
        let painted = numbers(b.expand(margin));
        let wide = f64::from(margin);
        let filled = parse_color(&e.background_color).is_some();
        match e.kind.as_str() {
            "line" | "arrow" | "freedraw" => {
                if path.len() == 1 {
                    self.lines.push((piece(path[0], path[0]), wide));
                }
                self.lines.extend(path.windows(2).map(|w| (piece(w[0], w[1]), wide)));
                if is_closed_line(e) && filled {
                    self.boxes.push(painted);
                }
                // a stroke of the hand is a shape
                if e.kind == "freedraw" {
                    self.keep.push(numbers(b));
                }
            }
            kind => {
                self.keep.push(numbers(b));
                // what is only an edge does not fill the pages inside it
                if (kind == "rectangle" && !filled) || kind == "frame" || kind == "magicframe" {
                    let corners = if kind == "rectangle" { path.to_vec() } else { vec![b.left_top(), b.right_top(), b.right_bottom(), b.left_bottom()] };
                    self.lines.extend((0..corners.len()).map(|i| (piece(corners[i], corners[(i + 1) % corners.len()]), wide)));
                } else {
                    self.boxes.push(painted);
                }
            }
        }
    }
}
