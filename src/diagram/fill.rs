//! The inside of a path as shapes (EXT-371): any set of closed parts (concave, with holes, self-crossing) by the **nonzero winding rule**, as an egui
//! [`Mesh`]. egui can only fill a convex polygon, and there is no triangulation crate in Shale, so the fill is a scan over the distinct y values of
//! the points: between two of them no edge starts or ends, so the edges that cross the band are in a fixed order from left to right, the winding
//! number is counted along that order, and each span where it is not zero is one trapezoid (merged across the edges inside the span).
//!
//! * **Fast path.** One convex part with a solid colour is [`Shape::convex_polygon`], which egui also feathers at its edge.
//! * **Crossings.** Two edges that cross inside a band would swap places there. For a band with at most [`PAIR_LIMIT`] edges the pairs are checked and the
//!   band is cut at each crossing (a star with five points is exact); a band with more edges is not cut (its trapezoids are a little off at a crossing).
//! * **Gradients.** The colour of a vertex is the colour of the paint at its place in the box of the item, in the frame of the item (before its rotation),
//!   so a gradient turns with the item. A linear gradient is affine, so the colours at the four corners of a trapezoid are exact inside it. A radial
//!   gradient is approximated: its bands also break at every eighth of the box and each trapezoid is cut into [`RADIAL_GRID`] columns, so the colour is
//!   linear between points of an 8 by 8 grid over the box.
//! * **The cap.** The work of a fill is its edges times its bands, and the cutting of bands at crossings (pairs checked, edges of each sub-band) is paid from the same budget; when it is used up the bands are emitted uncut. One path may use [`FILL_WORK_PER_PATH`] of it and one page [`FILL_WORK_PER_PAGE`] (the
//!   caller keeps the budget of the page); past it the bands are fewer (every n-th distinct y, never fewer than [`MIN_BANDS`]), so the shape is
//!   coarser and a thin detail may be cut, but nothing is dropped and the work stays bounded.
//! * **The seam.** egui does not smooth the edge of a mesh, so a fill of an opaque colour with no stroke gets a line of one pixel in the colour of the
//!   fill along each part (the middle colour of a gradient).
//!
//! A part of fewer than 3 points, an edge with no height and a fill with no width give no shape, and no number of a shape is NaN.

use super::colors::Resolved;
use super::path::{Part, Spin};
use crate::diagram_canvas::View;
use eframe::egui::epaint::Vertex;
use eframe::egui::{Color32, Mesh, Pos2, Rect, Shape, Stroke, Vec2};

/// The work (edges times bands) one path may take.
pub const FILL_WORK_PER_PATH: usize = 4_000_000;

/// The work all fills of one page may take together in a frame.
pub const FILL_WORK_PER_PAGE: usize = 16_000_000;

/// The fewest bands of a fill whose budget is used up.
pub const MIN_BANDS: usize = 4;

/// A band with more edges than this is not cut at the crossings of its edges.
const PAIR_LIMIT: usize = 16;

/// The columns (and, in the box, the rows) of the grid of a radial gradient.
pub const RADIAL_GRID: usize = 8;

/// What to fill and how.
pub struct FillSpec<'a> {
    /// The parts in the frame of the item (page coordinates before its rotation); a part that is not closed is closed by the fill.
    pub parts: &'a [Part],
    pub paint: &'a Resolved,
    /// The box a gradient runs across, in the same frame.
    pub gbox: Rect,
    /// The rotation of the item.
    pub spin: Spin,
    pub view: View,
    /// Whether the path has no stroke, so that the edge of the fill gets the seam line.
    pub seam: bool,
}

/// An edge from its upper to its lower end; `dir` is 1 when the outline runs down along it.
#[derive(Clone, Copy)]
struct Edge {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    dir: i32,
}

/// Whether the polygon is simple and convex (every turn the same way, and one turn of 360 degrees in all, so a pentagram is not).
pub fn is_convex(pts: &[Pos2]) -> bool {
    let n = pts.len();
    if n < 3 {
        return false;
    }
    let (mut sign, mut total) = (0.0f32, 0.0f32);
    for i in 0..n {
        let (a, b, c) = (pts[i], pts[(i + 1) % n], pts[(i + 2) % n]);
        let (v1, v2) = (b - a, c - b);
        let cross = v1.x * v2.y - v1.y * v2.x;
        if cross.abs() > 1e-5 * v1.length() * v2.length() {
            if sign == 0.0 {
                sign = cross.signum();
            } else if cross.signum() != sign {
                return false;
            }
        }
        total += cross.atan2(v1.dot(v2));
    }
    sign != 0.0 && (total.abs() - std::f32::consts::TAU).abs() < 0.05
}

fn edges_of(parts: &[Part]) -> Vec<Edge> {
    let mut out = Vec::new();
    for part in parts.iter().filter(|p| p.pts.len() >= 3) {
        let n = part.pts.len();
        for i in 0..n {
            let (a, b) = (part.pts[i], part.pts[(i + 1) % n]);
            if a.y == b.y || !(a.x.is_finite() && a.y.is_finite() && b.x.is_finite() && b.y.is_finite()) {
                continue;
            }
            out.push(if a.y < b.y { Edge { x0: a.x, y0: a.y, x1: b.x, y1: b.y, dir: 1 } } else { Edge { x0: b.x, y0: b.y, x1: a.x, y1: a.y, dir: -1 } });
        }
    }
    out
}

/// The x of the edge at `y`; the exact end point at an end, so that bands next to each other share their vertices, and the end point beyond it (a
/// thinned band can be taller than an edge, which must not be extended past its ends).
fn x_at(e: &Edge, y: f32) -> f32 {
    if y <= e.y0 {
        e.x0
    } else if y >= e.y1 {
        e.x1
    } else {
        e.x0 + (e.x1 - e.x0) * ((y - e.y0) / (e.y1 - e.y0))
    }
}

/// The y values the bands break at, fewer than the work allows (see the cap).
fn band_ys(edges: &[Edge], spec: &FillSpec, allowed: usize) -> Vec<f32> {
    let mut ys: Vec<f32> = edges.iter().flat_map(|e| [e.y0, e.y1]).collect();
    let (lo, hi) = ys.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), y| (lo.min(*y), hi.max(*y)));
    let h = spec.gbox.height();
    if spec.paint.is_radial() && h > 1e-6 {
        ys.extend((1..RADIAL_GRID).map(|i| spec.gbox.min.y + h * i as f32 / RADIAL_GRID as f32).filter(|y| *y > lo && *y < hi));
    }
    ys.sort_by(f32::total_cmp);
    ys.dedup();
    let max_bands = (allowed / edges.len().max(1)).max(MIN_BANDS);
    if ys.len() > max_bands + 1 {
        let step = (ys.len() - 1).div_ceil(max_bands);
        let last = ys[ys.len() - 1];
        let mut kept: Vec<f32> = ys.iter().copied().step_by(step).collect();
        if kept.last() != Some(&last) {
            kept.push(last);
        }
        return kept;
    }
    ys
}

/// The y values inside the band `y0..y1` where two of the `active` edges cross.
fn crossings(edges: &[Edge], active: &[usize], y0: f32, y1: f32) -> Vec<f32> {
    let mut out = Vec::new();
    if active.len() > PAIR_LIMIT {
        return out;
    }
    let ends: Vec<(f32, f32)> = active.iter().map(|&i| (x_at(&edges[i], y0), x_at(&edges[i], y1))).collect();
    for (i, a) in ends.iter().enumerate() {
        for b in &ends[i + 1..] {
            let (dt, db) = (a.0 - b.0, a.1 - b.1);
            if dt * db < 0.0 {
                let y = y0 + dt / (dt - db) * (y1 - y0);
                if y > y0 && y < y1 {
                    out.push(y);
                }
            }
        }
    }
    out.sort_by(f32::total_cmp);
    out.dedup();
    out
}

fn vertex(mesh: &mut Mesh, spec: &FillSpec, p: Pos2) {
    let color = spec.paint.color_at(p, spec.gbox);
    mesh.vertices.push(Vertex::untextured(spec.view.to_screen(spec.spin.apply(p)), color));
}

/// One trapezoid between `ya` and `yb`: `left` and `right` are the x at the top and at the bottom.
fn trapezoid(mesh: &mut Mesh, spec: &FillSpec, (ya, yb): (f32, f32), left: (f32, f32), right: (f32, f32)) {
    if (right.0 - left.0).abs() <= 1e-6 && (right.1 - left.1).abs() <= 1e-6 {
        return;
    }
    let cols = if spec.paint.is_radial() { RADIAL_GRID } else { 1 };
    let base = mesh.vertices.len() as u32;
    for (y, xl, xr) in [(ya, left.0, right.0), (yb, left.1, right.1)] {
        for c in 0..=cols {
            let x = if c == cols { xr } else { xl + (xr - xl) * (c as f32 / cols as f32) };
            vertex(mesh, spec, Pos2::new(x, y));
        }
    }
    let w = (cols + 1) as u32;
    for c in 0..cols as u32 {
        let (a, b, d, e) = (base + c, base + c + 1, base + w + c, base + w + c + 1);
        mesh.add_triangle(a, b, e);
        mesh.add_triangle(a, e, d);
    }
}

/// The spans of nonzero winding of the `active` edges between `ya` and `yb` (no two of them cross inside).
fn emit(edges: &[Edge], active: &[usize], ys: (f32, f32), spec: &FillSpec, mesh: &mut Mesh) {
    let mid = ys.0 + (ys.1 - ys.0) / 2.0;
    let mut row: Vec<(f32, f32, f32, i32)> = active
        .iter()
        .map(|&i| {
            let e = &edges[i];
            (x_at(e, mid), x_at(e, ys.0), x_at(e, ys.1), e.dir)
        })
        .collect();
    row.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (mut wind, mut start) = (0i32, None::<usize>);
    for (k, r) in row.iter().enumerate() {
        let before = wind;
        wind += r.3;
        if before == 0 && wind != 0 {
            start = Some(k);
        } else if before != 0 && wind == 0 {
            if let Some(s) = start.take() {
                trapezoid(mesh, spec, ys, (row[s].1, row[s].2), (r.1, r.2));
            }
        }
    }
}

/// One band; `cut_left` is the work left for cutting bands at crossings (the pairs checked, and the edges of each sub-band), which is taken from.
fn band(edges: &[Edge], spec: &FillSpec, (y0, y1): (f32, f32), active: &mut Vec<usize>, cut_left: &mut usize, mesh: &mut Mesh) {
    let mid = y0 + (y1 - y0) / 2.0;
    active.clear();
    active.extend(edges.iter().enumerate().filter(|(_, e)| (e.y0..e.y1).contains(&mid)).map(|(i, _)| i));
    if active.len() < 2 {
        return;
    }
    let pairs = active.len() * active.len();
    let checked = active.len() <= PAIR_LIMIT && pairs <= *cut_left;
    if checked {
        *cut_left -= pairs;
    }
    let splits = if checked { crossings(edges, active, y0, y1) } else { Vec::new() };
    if !splits.is_empty() && active.len() * (splits.len() + 1) > *cut_left {
        // the work of cutting is used up: the band is emitted uncut, nothing is dropped
        emit(edges, active, (y0, y1), spec, mesh);
        return;
    }
    *cut_left = cut_left.saturating_sub(active.len() * splits.len());
    let mut from = y0;
    for to in splits.into_iter().chain(std::iter::once(y1)) {
        emit(edges, active, (from, to), spec, mesh);
        from = to;
    }
}

fn screen(spec: &FillSpec, part: &Part) -> Vec<Pos2> {
    part.pts.iter().map(|p| spec.view.to_screen(spec.spin.apply(*p))).collect()
}

/// The shapes that fill `spec.parts`, added to `out`; `budget` is what is left of the work of the page and is taken from.
pub fn fill_shapes(spec: &FillSpec, budget: &mut usize, out: &mut Vec<Shape>) {
    let polys: Vec<&Part> = spec.parts.iter().filter(|p| p.pts.len() >= 3).collect();
    if polys.is_empty() || spec.paint.is_clear() {
        return;
    }
    if let (Resolved::Solid(c), [only]) = (spec.paint, polys.as_slice()) {
        if is_convex(&only.pts) {
            out.push(Shape::convex_polygon(screen(spec, only), *c, Stroke::NONE));
            return;
        }
    }
    let edges = edges_of(spec.parts);
    if edges.is_empty() {
        return;
    }
    let allowed = (*budget).min(FILL_WORK_PER_PATH);
    let ys = band_ys(&edges, spec, allowed);
    if ys.len() < 2 {
        return;
    }
    let scan = edges.len().saturating_mul(ys.len() - 1);
    let mut cut_left = allowed.saturating_sub(scan);
    let cut_start = cut_left;
    let mut mesh = Mesh::default();
    let mut active = Vec::new();
    for w in ys.windows(2) {
        band(&edges, spec, (w[0], w[1]), &mut active, &mut cut_left, &mut mesh);
    }
    *budget = budget.saturating_sub(scan).saturating_sub(cut_start - cut_left);
    if mesh.indices.is_empty() || !mesh.vertices.iter().all(|v| v.pos.x.is_finite() && v.pos.y.is_finite()) {
        return;
    }
    out.push(Shape::mesh(mesh));
    let flat = spec.paint.flat();
    if spec.seam && flat.a() == 255 {
        out.extend(polys.iter().map(|p| Shape::closed_line(screen(spec, p), Stroke::new(1.0, flat))));
    }
}

/// A solid fill of one closed outline given in screen points, concave or not (DRAW-026).
pub fn solid_polygon(pts: Vec<Pos2>, colour: Color32, out: &mut Vec<Shape>) {
    let gbox = Rect::from_points(&pts);
    let parts = [Part { pts, closed: true }];
    let paint = Resolved::Solid(colour);
    let spec = FillSpec { parts: &parts, paint: &paint, gbox, spin: Spin::none(), view: View { origin: Pos2::ZERO, offset: Vec2::ZERO, zoom: 1.0 }, seam: true };
    let mut budget = FILL_WORK_PER_PATH;
    fill_shapes(&spec, &mut budget, out);
}
