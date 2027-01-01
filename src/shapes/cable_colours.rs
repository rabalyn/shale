//! Which cable gets which colour (SHAPE-105), worked out from plain data: the place of its ends among the ports of their devices and its
//! path as points. No file format, window or editor is known here. Nothing is left to chance: the cables are taken in the order of their
//! ids, so the same drawing has the same colours everywhere.
//!
//! Two cables are kept apart when they end at neighbouring ports on one side of a device, or come near each other (cross or run close),
//! found by a grid of cells so that only near cables are compared. The work is capped for huge drawings: a cable is followed for at most
//! [`MAX_PER_CABLE`] points and all of them together for [`MAX_SAMPLES`], a cell holds [`MAX_IN_CELL`] cables and a cable has
//! [`MAX_NEAR`] near ones. What is left over is told apart by its ports only and takes the colour used least.

use super::cable_hues::PLACES;
use super::Side;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

/// Where an end of a cable is: the port `index` (counted along the side) on one side of a device.
#[derive(Clone, Copy, Debug)]
pub struct PortPlace {
    pub device: usize,
    pub side: Side,
    pub index: usize,
}

#[derive(Clone, Debug)]
pub struct CableLine {
    pub id: String,
    /// `None` for an end that is on no port
    pub ends: [Option<PortPlace>; 2],
    /// the points of the line, in the coordinates of the drawing
    pub path: Vec<[f32; 2]>,
    /// the places of the palette this cable may take: the colours of its own, or the shades of its hue
    pub places: Range<usize>,
}

/// The colours of a cable's own on a light canvas, the first places of the palette; the same place in [`DARK`]. Each has at least 3:1 contrast to the
/// canvas and stays apart from the others also with the usual kinds of colour blindness.
pub const LIGHT: [[u8; 3]; 8] = [[0, 0, 255], [255, 0, 34], [0, 170, 68], [170, 102, 255], [0, 102, 102], [102, 0, 0], [255, 68, 170], [0, 34, 102]];
/// The same on a dark canvas.
pub const DARK: [[u8; 3]; 8] = [[136, 238, 255], [204, 0, 34], [0, 170, 102], [136, 0, 255], [136, 136, 238], [238, 170, 68], [204, 0, 136], [238, 255, 0]];

/// How many of the ports after its own a cable is kept apart from.
const NEXT_PORTS: usize = 2;
/// Neighbouring ports count for more than coming near.
const PORT_WEIGHT: u32 = 4;
const CELL: f32 = 32.0;
const STEP: f32 = 16.0;
pub const MAX_PER_CABLE: usize = 2_000;
pub const MAX_SAMPLES: usize = 200_000;
pub const MAX_IN_CELL: usize = 32;
pub const MAX_NEAR: usize = 64;

pub struct Colours {
    /// cable id to place in the palette (`cable_palette`)
    pub of: HashMap<String, usize>,
    /// points looked at and cables compared, for the tests of the work
    #[cfg(test)]
    pub steps: usize,
}

/// For each cable the cables it should differ from, with a weight.
type Links = Vec<Vec<(usize, u32)>>;

fn link(links: &mut Links, a: usize, b: usize, weight: u32) {
    links[a].push((b, weight));
    links[b].push((a, weight));
}

fn port_links(order: &[&CableLine], links: &mut Links) {
    let mut sides: HashMap<(usize, u8), Vec<(usize, usize)>> = HashMap::new();
    for (i, cable) in order.iter().enumerate() {
        for p in cable.ends.iter().flatten() {
            sides.entry((p.device, p.side as u8)).or_default().push((p.index, i));
        }
    }
    for ports in sides.values_mut() {
        ports.sort_unstable();
        for (at, &(_, a)) in ports.iter().enumerate() {
            for &(_, b) in ports.iter().skip(at + 1).take(NEXT_PORTS) {
                if a != b {
                    link(links, a, b, PORT_WEIGHT);
                }
            }
        }
    }
}

/// The cells around the points of `path`, each once, in the order along the path. Two points less than a cell apart share one.
fn cells_of(path: &[[f32; 2]], budget: &mut usize, steps: &mut usize) -> Vec<(i32, i32)> {
    let mut left = (*budget).min(MAX_PER_CABLE);
    let (mut cells, mut seen) = (Vec::new(), HashSet::new());
    for pair in path.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let length = (b[0] - a[0]).hypot(b[1] - a[1]);
        if !length.is_finite() {
            continue;
        }
        let parts = ((length / STEP).ceil() as usize).max(1);
        for k in 0..=parts.min(left) {
            if left == 0 {
                break;
            }
            left -= 1;
            *budget -= 1;
            *steps += 1;
            let t = k as f32 / parts as f32;
            let low = |axis: usize| ((a[axis] + (b[axis] - a[axis]) * t - CELL / 2.0) / CELL).floor() as i32;
            let (x, y) = (low(0), low(1));
            for cell in [(x, y), (x.saturating_add(1), y), (x, y.saturating_add(1)), (x.saturating_add(1), y.saturating_add(1))] {
                if seen.insert(cell) {
                    cells.push(cell);
                }
            }
        }
    }
    cells
}

fn near_links(order: &[&CableLine], links: &mut Links, steps: &mut usize) {
    let mut grid: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
    let mut budget = MAX_SAMPLES;
    for (i, cable) in order.iter().enumerate() {
        let (mut near, mut seen) = (Vec::new(), HashSet::new());
        for cell in cells_of(&cable.path, &mut budget, steps) {
            let members = grid.entry(cell).or_default();
            for &j in members.iter() {
                *steps += 1;
                if near.len() < MAX_NEAR && seen.insert(j) {
                    near.push(j);
                }
            }
            if members.len() < MAX_IN_CELL {
                members.push(i);
            }
        }
        for j in near {
            link(links, i, j, 1);
        }
    }
}

/// A colour for every cable, out of its places. A cable in `shown` keeps its colour while it is one of them; the others get, in the
/// order of their ids, the colour that is used least among the cables they should differ from, then least used at all. With nothing in
/// `shown` all are assigned anew.
pub fn assign(cables: &[CableLine], shown: &HashMap<String, usize>) -> Colours {
    let mut order: Vec<&CableLine> = cables.iter().collect();
    order.sort_by(|a, b| a.id.cmp(&b.id));
    order.dedup_by(|a, b| a.id == b.id);
    let mut links: Links = vec![Vec::new(); order.len()];
    let mut steps = 0;
    port_links(&order, &mut links);
    near_links(&order, &mut links, &mut steps);
    let mut of: Vec<Option<usize>> = order.iter().map(|c| shown.get(&c.id).copied().filter(|n| c.places.contains(n) && *n < PLACES)).collect();
    let mut used = [0_usize; PLACES];
    for n in of.iter().flatten() {
        used[*n] += 1;
    }
    for (i, others) in links.iter().enumerate() {
        if of[i].is_some() {
            continue;
        }
        let mut against = [0_u32; PLACES];
        for &(j, weight) in others {
            if let Some(n) = of[j] {
                against[n] = against[n].saturating_add(weight);
            }
        }
        let places = order[i].places.start.min(PLACES)..order[i].places.end.min(PLACES);
        let Some(best) = places.min_by_key(|n| (against[*n], used[*n])) else { continue };
        of[i] = Some(best);
        used[best] += 1;
    }
    Colours {
        of: order.iter().zip(of).filter_map(|(c, n)| Some((c.id.clone(), n?))).collect(),
        #[cfg(test)]
        steps,
    }
}

#[cfg(test)]
#[path = "cable_colours_tests.rs"]
mod tests;
