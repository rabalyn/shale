//! The rules of arranging a diagram in which a node may be a device with ports (DRAW-004, DRAW-038), and of tidying its connections
//! (DRAW-037): a device is one node, its cables edges of it, an end on a port stays there, a cable through its own device counts,
//! which of two layouts is better and how far to spread. Plain nodes, edges and line ends: a format says which of its items make a
//! node, answers where its lines would run with the nodes at given places, moves the items and writes what the ends are bound to.

use super::dist_to_segment;
use super::layout::{self as lay, anchor_point, anchor_ratios, SpreadOutcome};
use eframe::egui::{Pos2, Rect};

/// How far from the rim of a port a line still counts as passing over it (DRAW-038).
const PORT_CLEARANCE: f32 = 2.0;

/// What is arranged. The lists of the nodes go by the number of the node, those of the edges by the number of the edge.
#[derive(Clone, Copy)]
pub struct Graph<'a> {
    /// (kind, box) of every node
    pub nodes: &'a [(String, Rect)],
    /// the box of the body, for a node that is a device
    pub bodies: &'a [Option<Rect>],
    /// the numbers of the ports of every node
    pub ports: &'a [Vec<usize>],
    /// pairs of nodes with a line between them
    pub edges: &'a [(usize, usize)],
    /// the numbers of the ports the two ends of every edge are on
    pub on: &'a [[Option<usize>; 2]],
}

/// Where the lines of a format run with its nodes at some places.
pub struct Drawn {
    /// the two ends of every edge
    pub lines: Vec<(Pos2, Pos2)>,
    /// the box of every port, by its number; none for one that is not shown
    pub ports: Vec<Option<Rect>>,
}

/// The one question to a format: where would the lines run with the nodes at these places, or, for none, as they are now. It leaves
/// the format as it was.
pub type Ends<'a> = dyn FnMut(Option<&[Rect]>) -> Drawn + 'a;

impl Graph<'_> {
    fn has_device(&self) -> bool {
        self.bodies.iter().any(Option::is_some)
    }

    fn places(&self) -> Vec<Rect> {
        self.nodes.iter().map(|n| n.1).collect()
    }
}

/// Crossings and overlaps as the lines are drawn, with the nodes at `rects`, and the lines' length.
pub fn score(graph: &Graph, rects: &[Rect], drawn: &Drawn) -> (usize, f32) {
    let segs = &drawn.lines;
    let mut count = lay::count_segment_crossings(rects, graph.edges, segs);
    // a line from a port that runs back through its own device, or over another port of it
    for ((&(a, b), &(p, q)), own) in graph.edges.iter().zip(segs).zip(graph.on) {
        for i in [a, b] {
            let body = graph.bodies[i].map(|body| body.translate(rects[i].min - graph.nodes[i].1.min));
            let through = body.is_some_and(|body| lay::segment_hits_rect(p, q, body));
            let others = graph.ports[i].iter().filter(|n| !own.contains(&Some(**n))).filter_map(|&n| drawn.ports.get(n).copied().flatten());
            let over = others.into_iter().any(|port| dist_to_segment(port.center(), p, q) <= port.size().max_elem() / 2.0 + PORT_CLEARANCE);
            count += usize::from(through || over);
        }
    }
    (count, segs.iter().map(|(p, q)| (*q - *p).length()).sum())
}

/// What auto arrange comes to.
pub enum Arranged {
    /// fewer than two nodes
    Nothing,
    /// every layout would be worse than the places of now, which have this many crossings
    Kept(usize),
    Moved {
        rects: Vec<Rect>,
        before: usize,
        after: usize,
        sweeps: usize,
    },
}

/// Auto arrange. With devices both layouts are tried and judged by where the cables then really run: the one to the right is taken
/// for fewer crossings, or for as many and lines shorter by more than 3 %.
pub fn arrange(graph: &Graph, ends: &mut Ends) -> Arranged {
    if !graph.has_device() {
        return match lay::auto_layout(graph.nodes, graph.edges) {
            None => Arranged::Nothing,
            Some(res) if res.crossings_after > res.crossings_before => Arranged::Kept(res.crossings_before),
            Some(res) => Arranged::Moved { rects: res.rects, before: res.crossings_before, after: res.crossings_after, sweeps: res.sweeps },
        };
    }
    let Some(layouts) = lay::layouts(graph.nodes, graph.edges) else { return Arranged::Nothing };
    let before = score(graph, &graph.places(), &ends(None)).0;
    let [down, right] = layouts.map(|(rects, sweeps)| {
        let judged = score(graph, &rects, &ends(Some(&rects)));
        (judged, rects, sweeps)
    });
    let right_is_better = right.0 .0 < down.0 .0 || (right.0 .0 == down.0 .0 && right.0 .1 < down.0 .1 * 0.97);
    let ((after, _), rects, sweeps) = if right_is_better { right } else { down };
    if after > before {
        Arranged::Kept(before)
    } else {
        Arranged::Moved { rects, before, after, sweeps }
    }
}

/// [`lay::spread`]; with devices a step that makes the cables cross more, where they really run, is not taken either.
pub fn spread(graph: &Graph, factor: f32, ends: &mut Ends) -> SpreadOutcome {
    let (rects, used) = match lay::spread(graph.nodes, graph.edges, factor) {
        SpreadOutcome::Moved(rects, used) => (rects, used),
        blocked => return blocked,
    };
    if graph.has_device() {
        let there = score(graph, &rects, &ends(Some(&rects))).0;
        if there > score(graph, &graph.places(), &ends(None)).0 {
            return SpreadOutcome::Blocked(if factor < 1.0 { "Pulling together would make connections cross" } else { "Spreading further would make connections cross" });
        }
    }
    SpreadOutcome::Moved(rects, used)
}

/// One end of a connection, for the choice of where it attaches.
pub enum LineEnd<'a> {
    Shape {
        kind: &'a str,
        rect: Rect,
    },
    /// an end on a port of a device: where its line ends, and the box of the device's body
    Port {
        at: Pos2,
        body: Rect,
    },
}

/// The side middle of a shape for a line from a port at `from` (DRAW-038): the nearest one whose line runs through neither that shape
/// nor the port's `body`.
fn side_middle(kind: &str, r: Rect, from: Pos2, body: Rect) -> [f32; 2] {
    let ratios = anchor_ratios(kind);
    let rank = |i: usize| {
        let at = anchor_point(r, ratios[i]);
        (lay::segment_hits_rect(from, at, r) || lay::segment_hits_rect(from, at, body), (at - from).length())
    };
    // the even anchors are the middles of the sides
    ratios[[0, 2, 4, 6].into_iter().min_by(|&a, &b| rank(a).0.cmp(&rank(b).0).then(rank(a).1.total_cmp(&rank(b).1))).unwrap_or(0)]
}

/// The anchors an arranged connection takes, its start first; none for an end that keeps its place, as one on a port does.
pub fn anchors(a: LineEnd, b: LineEnd) -> [Option<[f32; 2]>; 2] {
    match (a, b) {
        (LineEnd::Shape { kind: ka, rect: ra }, LineEnd::Shape { kind: kb, rect: rb }) => {
            let (i, j) = lay::best_anchor_pair(ka, ra, kb, rb);
            [Some(anchor_ratios(ka)[i]), Some(anchor_ratios(kb)[j])]
        }
        (LineEnd::Shape { kind, rect }, LineEnd::Port { at, body }) => [Some(side_middle(kind, rect, at, body)), None],
        (LineEnd::Port { at, body }, LineEnd::Shape { kind, rect }) => [None, Some(side_middle(kind, rect, at, body))],
        (LineEnd::Port { .. }, LineEnd::Port { .. }) => [None, None],
    }
}

/// An end as tidying sees it: where it is, what the line must not run through, and the shape to re-anchor on (none for a port).
pub struct TidyEnd<'a> {
    at: Pos2,
    body: Rect,
    shape: Option<(&'a str, Rect)>,
}

/// The end at `at` of a line bound to the shape of this kind and box; `port_body` when the shape is a port of a device with that body.
/// None for an end that is left alone altogether: not on a port and without a `fixed` anchor, or standing off it (another program put
/// it there).
pub fn tidy_end(kind: &str, rect: Rect, port_body: Option<Rect>, fixed: Option<[f32; 2]>, at: Pos2) -> Option<TidyEnd<'_>> {
    if let Some(body) = port_body {
        return Some(TidyEnd { at, body, shape: None });
    }
    let anchor = anchor_point(rect, fixed?);
    ((at - anchor).length() <= 0.5).then_some(TidyEnd { at: anchor, body: rect, shape: Some((kind, rect)) })
}

/// A straight connection that runs through one of its own shapes takes the anchors that face each other: the new anchors, its start
/// first; none for an end that stays. An end on a port stays where it is (DRAW-037).
pub fn tidy(one: &TidyEnd, two: &TidyEnd) -> [Option<[f32; 2]>; 2] {
    let through = (1..10).map(|i| one.at + (two.at - one.at) * (i as f32 / 10.0)).any(|m| one.body.shrink(3.0).contains(m) || two.body.shrink(3.0).contains(m));
    if !through {
        return [None, None];
    }
    match (one.shape, two.shape) {
        (Some((ka, ra)), Some((kb, rb))) => {
            let (i, j) = lay::best_anchor_pair(ka, ra, kb, rb);
            [Some(anchor_ratios(ka)[i]), Some(anchor_ratios(kb)[j])]
        }
        (Some((ka, ra)), None) => [Some(anchor_ratios(ka)[lay::nearest_anchor(ka, ra, two.at).0]), None],
        (None, Some((kb, rb))) => [None, Some(anchor_ratios(kb)[lay::nearest_anchor(kb, rb, one.at).0])],
        (None, None) => [None, None],
    }
}

#[cfg(test)]
#[path = "arrange_tests.rs"]
mod tests;
