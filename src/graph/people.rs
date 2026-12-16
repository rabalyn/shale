//! The person colours of the graph (PPL-018, ADR-0070): a person's node is filled with the person's colour (one, or a split of two) in every colour mode
//! (Off, Type, Age) and wins over the colour of the type or the age (LINK-051). A tag node and a missing note never have one (LINK-069).
//!
//! The surfaces are looked up **once for each build of the graph**, and again when the theme or the person colours change ([`People::refresh`]), never
//! for a frame (PERF-013): a frame reads one slot of a list. The list is by the place of a node, so it is dropped wherever the nodes change
//! ([`People::forget`]) and always read with `.get(i)`.
//!
//! The open note and the node pointed at keep their marking: a person keeps its fill and gets the accent as a ring, any other node is filled with the
//! accent ([`node_look`]). Both halves of a split and the ring fade when the node is out of the focus.

use super::{tags, GraphView};
use crate::people::colour::{self, Surface};
use crate::theme;
use crate::vault::{FileKind, GraphNode};
use eframe::egui::{Color32, Painter, Pos2, Rect, Stroke, Vec2};

/// How much of its colour a node out of the focus keeps.
const DIM: f32 = 0.35;
/// How far outside the dot the marking ring of a person lies, and how wide it is.
const RING_GAP: f32 = 1.5;
const RING_WIDTH: f32 = 1.6;

/// The colour surfaces of the nodes that are people with a colour, by the place of the node, and what they were made under.
#[derive(Default)]
pub(super) struct People {
    surfaces: Vec<Option<Surface>>,
    /// the theme generation and the person colour generation `surfaces` was made under; none while they are to be made
    key: Option<(u64, u64)>,
    /// how often the surfaces were made (the tests count it)
    #[cfg(test)]
    pub made: u32,
}

/// The surface of a node: only a note that exists and is no tag node can be a person (a missing note and a tag node have no file).
fn surface_of(n: &GraphNode, p: &theme::Palette) -> Option<Surface> {
    if tags::is_tag(n) {
        return None;
    }
    n.rel.as_deref().and_then(|rel| colour::of_path(rel).surface(p))
}

impl People {
    /// The surface of the node `i`: none for a node that is no person with a colour, and for a place the list does not have.
    pub fn get(&self, i: usize) -> Option<Surface> {
        self.surfaces.get(i).copied().flatten()
    }

    /// Drop what was made, because the nodes are other nodes (or none): the next [`People::refresh`] makes it again.
    pub fn forget(&mut self) {
        self.surfaces.clear();
        self.key = None;
    }

    /// Make the surfaces of `nodes` again when the theme or the person colours changed, or the list was dropped; otherwise nothing, and no
    /// node is looked up.
    pub fn refresh(&mut self, nodes: &[GraphNode]) {
        let key = (theme::generation(), colour::generation());
        if self.key == Some(key) && self.surfaces.len() == nodes.len() {
            return;
        }
        let palette = theme::palette();
        self.surfaces = nodes.iter().map(|n| surface_of(n, &palette)).collect();
        self.key = Some(key);
        #[cfg(test)]
        {
            self.made += 1;
        }
    }
}

/// How a node is drawn: its fill (one colour, or the two halves of a split) and the ring that marks it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Look {
    pub fill: Surface,
    pub ring: Option<Color32>,
}

/// The look of a node (PPL-018). A person with a colour (`person`) keeps its fill, and a marked one (the open note, the one pointed at) gets the
/// `accent` as a ring; any other node has the fill `base` and is filled with the `accent` when it is marked. A node out of the focus (`dim`) fades,
/// both halves of a split and the ring too.
pub(super) fn node_look(person: Option<Surface>, base: Color32, accent: Color32, marked: bool, dim: bool) -> Look {
    let (fill, ring) = match person {
        Some(s) => (s, marked.then_some(accent)),
        None => (Surface::One(if marked { accent } else { base }), None),
    };
    let fade = |c: Color32| if dim { c.gamma_multiply(DIM) } else { c };
    let fill = match fill {
        Surface::One(c) => Surface::One(fade(c)),
        Surface::Split { left, right } => Surface::Split { left: fade(left), right: fade(right) },
    };
    Look { fill, ring: ring.map(fade) }
}

impl Look {
    /// Paint the node at `centre` with the radius `r`: a circle, or a rounded square for a tag node (`square`, LINK-069), and its ring.
    pub fn paint(&self, painter: &Painter, centre: Pos2, r: f32, square: bool) {
        match self.fill {
            Surface::One(c) if square => {
                painter.rect_filled(Rect::from_center_size(centre, Vec2::splat(r * 1.8)), 3.0, c);
            }
            fill => colour::paint::dot(painter, centre, r, fill),
        }
        if let Some(ring) = self.ring {
            painter.circle_stroke(centre, r + RING_GAP, Stroke::new(RING_WIDTH, ring));
        }
    }
}

impl GraphView {
    /// The look of the node `i` (PPL-018): the fill of the person, else the one of the tag, of the colour mode or of the kind of file, and the accent
    /// for the open or pointed-at note (`marked`).
    pub(super) fn look_of(&self, i: usize, marked: bool, dim: bool) -> Look {
        let p = theme::palette();
        let kind = |n: &GraphNode| match (n.rel.is_some(), n.kind) {
            (false, _) => p.link_missing.gamma_multiply(0.7),
            (true, FileKind::Drawing) => p.graph_node_drawing,
            _ => p.graph_node,
        };
        let base = self.tag_fill(i).or_else(|| self.node_fill(i)).unwrap_or_else(|| kind(&self.nodes[i]));
        node_look(self.people.get(i), base, p.accent, marked, dim)
    }
}
