//! The heads of an edge (EXT-372): where they sit, how big they are, and how far a hollow one cuts the line back.
//!
//! The start head sits at the start of the first stroked path and the end head at the end of the last. The **direction** of a head comes from the line
//! a little way (2 units) back from its tip, so that the last tiny piece of a curve does not turn it, and its **size** from the length of the whole
//! part (the point handed to `paint_head` lies on that direction as far back as the part is long), so a curved edge gets the head a straight one of
//! its length gets. A hollow head (`triangle_outline`, `diamond_outline`, `circle_outline`) would show the line through it, so the line is cut back
//! by the length of the head (`head_cut`) before it is stroked, also when dashed; the fill and the hit test keep the whole path. When the cuts of two
//! heads on one part are longer than the part, both are shortened in proportion, so a short line is never turned round.

use super::path::{Part, Spin};
use super::stroke::StrokeSpec;
use crate::diagram_canvas::{head_cut, paint_head, View};
use eframe::egui::{Pos2, Shape};
use shale_source_protocol as proto;

/// A path flattened, with how it is stroked and its width in page units.
pub struct Flat {
    pub parts: Vec<Part>,
    pub spec: Option<StrokeSpec>,
    pub width: f32,
}

struct Placed<'a> {
    path: usize,
    part: usize,
    at_end: bool,
    name: &'a str,
    tip: Pos2,
    from: Pos2,
    len: f32,
    cut: f32,
}

/// The heads of an edge, placed.
pub struct Plan<'a> {
    heads: Vec<Placed<'a>>,
}

/// The name `paint_head` knows for a head: an unknown word is an `arrow`.
fn head_name(h: &proto::Head) -> &str {
    match h {
        proto::Head::Other(_) => "arrow",
        known => known.as_str(),
    }
}

/// The point on the line a little way back from `tip`.
fn lead_in(tip: Pos2, others: impl Iterator<Item = Pos2>) -> Pos2 {
    let mut from = tip;
    for p in others.take(64) {
        from = p;
        if (p - tip).length() >= 2.0 {
            break;
        }
    }
    from
}

fn length(pts: &[Pos2]) -> f32 {
    pts.windows(2).map(|w| (w[1] - w[0]).length()).sum()
}

fn stroked(f: &Flat) -> bool {
    f.spec.is_some()
}

fn place<'a>(h: &'a proto::Head, flats: &[Flat], path: usize, part: usize, at_end: bool) -> Placed<'a> {
    let f = &flats[path];
    let p = &f.parts[part];
    let n = p.pts.len();
    let tip = if at_end { p.pts[n - 1] } else { p.pts[0] };
    let lead = if at_end { lead_in(tip, p.pts[..n - 1].iter().rev().copied()) } else { lead_in(tip, p.pts[1..].iter().copied()) };
    let len = length(&p.pts);
    let d = lead - tip;
    let dl = d.length();
    let from = if dl > 0.0 { tip + d / dl * len } else { tip };
    let name = head_name(h);
    let cut = if p.closed { 0.0 } else { head_cut(name, (tip - from).length(), f.width) };
    Placed { path, part, at_end, name, tip, from, len, cut }
}

/// Where the heads of `edge` go on the flattened paths of its item.
pub fn plan<'a>(edge: &'a proto::EdgeEnds, flats: &[Flat]) -> Plan<'a> {
    let usable = |p: &Part| p.pts.len() >= 2;
    let mut heads = Vec::new();
    if let Some(h) = &edge.start_head {
        let at = flats.iter().enumerate().filter(|(_, f)| stroked(f)).find_map(|(i, f)| f.parts.iter().position(usable).map(|j| (i, j)));
        heads.extend(at.map(|(i, j)| place(h, flats, i, j, false)));
    }
    if let Some(h) = &edge.end_head {
        let at = flats.iter().enumerate().rev().filter(|(_, f)| stroked(f)).find_map(|(i, f)| f.parts.iter().rposition(usable).map(|j| (i, j)));
        heads.extend(at.map(|(i, j)| place(h, flats, i, j, true)));
    }
    if let [a, b] = heads.as_mut_slice() {
        let total = a.cut + b.cut;
        if a.path == b.path && a.part == b.part && total > a.len && total > 0.0 {
            let k = a.len / total;
            a.cut *= k;
            b.cut *= k;
        }
    }
    Plan { heads }
}

impl Plan<'_> {
    /// How much of the start and of the end of the part is cut off by hollow heads.
    pub fn cuts(&self, path: usize, part: usize) -> (f32, f32) {
        let on = |end: bool| self.heads.iter().filter(|h| h.path == path && h.part == part && h.at_end == end).map(|h| h.cut).sum::<f32>();
        (on(false), on(true))
    }

    /// The shapes of the heads, turned by `spin`.
    pub fn paint(&self, flats: &[Flat], spin: Spin, view: &View, out: &mut Vec<Shape>) {
        for h in &self.heads {
            if let Some(spec) = &flats[h.path].spec {
                paint_head(h.name, spin.apply(h.tip), spin.apply(h.from), flats[h.path].width, spec.stroke(), view, out);
            }
        }
    }
}

/// The points of the line with `start` cut off its beginning and `end` off its end; none when nothing is left (a line shorter than its heads).
pub fn trim(pts: &[Pos2], start: f32, end: f32) -> Vec<Pos2> {
    let from = start.max(0.0);
    let to = length(pts) - end.max(0.0);
    let mut out = Vec::new();
    if to - from <= 1e-4 {
        return out;
    }
    let mut d = 0.0f32;
    for w in pts.windows(2) {
        let l = (w[1] - w[0]).length();
        let (d0, d1) = (d, d + l);
        d = d1;
        if l <= 0.0 || d1 <= from || d0 >= to {
            continue;
        }
        let at = |x: f32| w[0] + (w[1] - w[0]) * ((x - d0) / l);
        if out.is_empty() {
            out.push(if d0 >= from { w[0] } else { at(from) });
        }
        out.push(if d1 <= to { w[1] } else { at(to) });
    }
    out
}
