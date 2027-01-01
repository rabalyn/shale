//! What the editor highlights for the selection of an open drawing (DRAW-049, DRAW-050): which elements, and their edges as plain
//! geometry. (A child module of `drawing`; a `.canvas` file is open as the same scene.)

use super::*;
use crate::draw_editor::{Highlight, Outline};
use std::collections::{HashMap, HashSet};

/// The edge of an element: along its own shape, a line or scribble along its points, anything else around its frame.
fn outline_of(e: &Element) -> Outline {
    let (points, closed, width) = match e.kind.as_str() {
        "rectangle" | "diamond" | "ellipse" => (outline(e), true, e.line_width()),
        "line" | "arrow" => (linear_points(e), false, e.line_width()),
        // a scribble is painted this much wider than its line width
        "freedraw" => (linear_points(e), false, e.line_width() * 1.8),
        _ => {
            let b = e.bounds();
            let corners = [b.left_top(), b.right_top(), b.right_bottom(), b.left_bottom()];
            (corners.map(|p| rotate_about(p, b.center(), e.angle as f32)).to_vec(), true, 0.0)
        }
    };
    Outline { points, closed, width }
}

fn is_cable_kind(e: &Element) -> bool {
    matches!(e.kind.as_str(), "line" | "arrow")
}

fn ends_of(e: &Element) -> impl Iterator<Item = String> + '_ {
    ["startBinding", "endBinding"].into_iter().filter_map(|key| binding_of(e, key).map(|b| b.0))
}

impl DrawingDoc {
    /// Walks the drawing and reads its devices: asked when the selection or the drawing changes, not while something is dragged.
    pub(super) fn highlight_of_selection(&self) -> Highlight {
        let selected: HashSet<&str> = self.ed.selection.iter().map(String::as_str).collect();
        let ports = &self.devices().ports;
        let lines: Vec<&Element> = self.scene.shown().filter(|e| is_cable_kind(e) && selected.contains(e.id.as_str())).collect();
        let mut ends: Vec<String> = lines.iter().flat_map(|e| ends_of(e)).filter(|id| ports.contains_key(id)).collect();
        ends.sort();
        ends.dedup();
        let on_their_ports = |e: &&Element| is_cable_kind(e) && !selected.contains(e.id.as_str()) && ends_of(e).any(|id| selected.contains(id.as_str()) && ports.contains_key(&id));
        let related = self.scene.shown().filter(on_their_ports).map(|e| e.id.clone()).collect();
        let line_ids: HashSet<&str> = lines.iter().map(|e| e.id.as_str()).collect();
        let above = |e: &&Element| line_ids.contains(e.id.as_str()) || container_of(e).is_some_and(|c| line_ids.contains(c.as_str()));
        Highlight { units: self.selection_units(), ends, related, on_top: self.scene.shown().filter(above).map(|e| e.id.clone()).collect() }
    }

    /// The edges of the elements `ids` as they are now.
    pub(super) fn outlines_of(&self, ids: &[String]) -> HashMap<String, Outline> {
        let wanted: HashSet<&str> = ids.iter().map(String::as_str).collect();
        self.scene.shown().filter(|e| wanted.contains(e.id.as_str())).map(|e| (e.id.clone(), outline_of(e))).collect()
    }

    /// Paints the elements `ids` once more, so that they lie above everything while they are selected; the file keeps its order.
    pub(super) fn paint_above(&self, ids: &[String], painter: &egui::Painter, view: &View, dark: bool) {
        if ids.is_empty() {
            return;
        }
        let ids: HashSet<&str> = ids.iter().map(String::as_str).collect();
        let clip = painter.clip_rect();
        let on_screen = |e: &&Element| {
            let b = e.bounds();
            clip.intersects(Rect::from_min_max(view.to_screen(b.min), view.to_screen(b.max)).expand(20.0))
        };
        let mut shapes = Vec::new();
        for e in self.scene.shown().filter(|e| ids.contains(e.id.as_str())).filter(on_screen) {
            // lines and their labels only: no pictures to look up
            let cable = self.scene.cable_colours.get(&e.id).copied();
            for e in far::instead(self.far.seen(), e) {
                paint_element(painter, e, view, dark, &Default::default(), cable, &mut shapes);
            }
        }
        painter.extend(shapes);
    }
}

#[cfg(test)]
#[path = "highlight_tests.rs"]
mod tests;
