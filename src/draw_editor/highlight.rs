//! What is selected stands out along its own outline (DRAW-049, DRAW-050). The open file says what belongs to the selection and hands
//! over plain geometry, and this paints it: each selected item along its edge, a group or device as one box around the whole, the ends
//! of a selected line marked and what is related to the selection (the cables of a device) weaker. What belongs to the selection is
//! searched when the selection or the file changes, not while something is dragged; then only the geometry is asked anew.

use crate::diagram_canvas::{View, ACCENT};
use eframe::egui::{Pos2, Rect, Shape, Stroke};
use std::collections::HashMap;

/// The edge of one item, in the coordinates of the drawing and already turned.
#[derive(Clone, Debug, PartialEq)]
pub struct Outline {
    pub points: Vec<Pos2>,
    /// whether the last point is joined to the first
    pub closed: bool,
    /// how wide the item's own line is drawn, in the coordinates of the drawing
    pub width: f32,
}

/// What stands out for the selection, as ids of items. A file without some of this leaves it empty.
#[derive(Default)]
pub struct Highlight {
    /// one entry for each thing a person sees as one: an item, or the members of a group or device
    pub units: Vec<Vec<String>>,
    /// what a selected line ends at
    pub ends: Vec<String>,
    /// what is shown weaker because it belongs to something selected
    pub related: Vec<String>,
    /// the items that are painted once more, above everything (selected lines and their labels)
    pub on_top: Vec<String>,
}

impl Highlight {
    /// Every item an outline is needed of.
    fn outlined(&self) -> Vec<String> {
        self.units.iter().flatten().chain(&self.ends).chain(&self.related).cloned().collect()
    }
}

/// How much wider than the item's own line the highlight is, in points of the screen.
const WIDER: f32 = 6.0;
const WEAK_WIDER: f32 = 3.0;
/// How far around its members the box of a group stands, in points of the screen.
const GROUP_PAD: f32 = 3.0;

#[derive(Clone, Copy)]
enum Role {
    Selected,
    Group,
    End,
    Related,
}

struct Mark {
    outline: Outline,
    bounds: Rect,
    role: Role,
}

fn bounds_of(points: &[Pos2]) -> Rect {
    let mut r = Rect::NOTHING;
    for p in points {
        r.extend_with(*p);
    }
    r
}

fn mark(outline: Outline, role: Role) -> Option<Mark> {
    (!outline.points.is_empty()).then(|| Mark { bounds: bounds_of(&outline.points), outline, role })
}

/// One box around all the members of a group.
fn around(members: &[&Outline]) -> Option<Mark> {
    let all = members.iter().flat_map(|m| m.points.iter().copied()).collect::<Vec<_>>();
    let r = bounds_of(&all);
    let points = if all.is_empty() { all } else { vec![r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()] };
    mark(Outline { points, closed: true, width: 0.0 }, Role::Group)
}

/// What is painted for `found`: the related items below, then the selected ones, then the ends.
fn marks(found: &Highlight, outlines: &HashMap<String, Outline>) -> Vec<Mark> {
    let one = |id: &String, role| outlines.get(id).and_then(|o| mark(o.clone(), role));
    let related = found.related.iter().filter_map(|id| one(id, Role::Related));
    let units = found.units.iter().filter_map(|unit| match unit.as_slice() {
        [id] => one(id, Role::Selected),
        _ => around(&unit.iter().filter_map(|id| outlines.get(id)).collect::<Vec<_>>()),
    });
    let ends = found.ends.iter().filter_map(|id| one(id, Role::End));
    related.chain(units).chain(ends).collect()
}

/// The highlight as it was last worked out, and for what.
#[derive(Default)]
pub struct Cache {
    /// the file and the selection `found` was searched for
    key: Option<(u64, Vec<String>)>,
    found: Highlight,
    /// the file `marks` were made of
    drawn: Option<u64>,
    marks: Vec<Mark>,
}

impl Cache {
    /// `search` is asked when the selection is another one than last time, or the file (`stamp`) is and nothing is `dragged`;
    /// `outlines` whenever either of the two is new.
    pub fn refresh(&mut self, stamp: u64, selection: &[String], dragged: bool, search: impl FnOnce() -> Highlight, outlines: impl FnOnce(&[String]) -> HashMap<String, Outline>) {
        let searched = self.key.as_ref().is_some_and(|(s, ids)| ids == selection && (dragged || *s == stamp));
        if !searched {
            self.found = search();
            self.key = Some((stamp, selection.to_vec()));
        }
        if !searched || self.drawn != Some(stamp) {
            self.marks = marks(&self.found, &outlines(&self.found.outlined()));
            self.drawn = Some(stamp);
        }
    }

    /// How many things are selected, a group or device counting as one.
    pub fn units(&self) -> usize {
        self.found.units.len()
    }

    /// The items to paint once more, above the highlight.
    pub fn on_top(&self) -> &[String] {
        &self.found.on_top
    }

    /// The highlight on the screen; what lies outside `clip` is left out.
    pub fn shapes(&self, view: &View, clip: Rect) -> Vec<Shape> {
        self.marks.iter().filter_map(|m| painted(m, view, clip)).collect()
    }
}

fn painted(m: &Mark, view: &View, clip: Rect) -> Option<Shape> {
    let (extra, colour) = match m.role {
        Role::Selected | Role::Group => (WIDER, ACCENT.gamma_multiply(0.6)),
        Role::End => (WIDER, ACCENT),
        Role::Related => (WEAK_WIDER, ACCENT.gamma_multiply(0.3)),
    };
    let width = (m.outline.width * view.zoom).max(0.6) + extra;
    let pad = if matches!(m.role, Role::Group) { GROUP_PAD } else { 0.0 };
    let on_screen = Rect::from_min_max(view.to_screen(m.bounds.min), view.to_screen(m.bounds.max)).expand(pad);
    if !clip.intersects(on_screen.expand(width)) {
        return None;
    }
    let points: Vec<Pos2> = match m.role {
        Role::Group => vec![on_screen.left_top(), on_screen.right_top(), on_screen.right_bottom(), on_screen.left_bottom()],
        _ => m.outline.points.iter().map(|p| view.to_screen(*p)).collect(),
    };
    let stroke = Stroke::new(width, colour);
    Some(match (points.len(), m.outline.closed) {
        (1, _) => Shape::circle_filled(points[0], width / 2.0, colour),
        (_, true) => Shape::closed_line(points, stroke),
        (_, false) => Shape::line(points, stroke),
    })
}

#[cfg(test)]
#[path = "highlight_tests.rs"]
mod tests;
