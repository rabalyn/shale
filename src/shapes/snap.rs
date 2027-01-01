//! Where the end of a cable goes on a board (DRAW-037): a port before the body of anything, never the cell of a slot, not the body
//! under the port the other end is on, and at which side of its device the end on a port sits. Plain boxes and numbers. A format says
//! which box the body of a device has on screen and which further items it has, and keeps the binding.

use super::board::{Device, Handle, Page};
use super::board_file::Point;

/// A box on a page by its edges, y down. What a format measures is taken over as it is: no width is added to a place and taken off
/// again, so a comparison of two distances does not change in the last digit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edges {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Edges {
    fn center(self) -> Point {
        Point { x: (self.left + self.right) / 2.0, y: (self.top + self.bottom) / 2.0 }
    }

    /// Nothing inside the box; a box with an edge before the opposite one is infinitely far from everything.
    fn distance(self, p: Point) -> f32 {
        if self.right < self.left || self.bottom < self.top {
            return f32::INFINITY;
        }
        let past = |p: f32, from: f32, to: f32| {
            if from > p {
                from - p
            } else if p > to {
                p - to
            } else {
                0.0
            }
        };
        let (x, y) = (past(p.x, self.left, self.right), past(p.y, self.top, self.bottom));
        (x * x + y * y).sqrt()
    }

    /// The box of the line from one corner to another.
    fn side(a: (f32, f32), b: (f32, f32)) -> Edges {
        Edges { left: a.0.min(b.0), top: a.1.min(b.1), right: a.0.max(b.0), bottom: a.1.max(b.1) }
    }
}

/// What of the devices of a page matters to the end of a cable.
pub struct Targets<'a> {
    /// every port, with the box of the body of its device
    pub ports: Vec<(&'a Handle, Edges)>,
    /// items that are no target: the cells of slots
    pub barred: Vec<&'a Handle>,
}

/// `body` gives the box of the body of the device with this number; a device without one is not shown and is left out altogether.
pub fn targets<'a>(page: &'a Page, mut body: impl FnMut(usize, &Device) -> Option<Edges>) -> Targets<'a> {
    let mut out = Targets { ports: Vec::new(), barred: Vec::new() };
    for (number, device) in page.devices.iter().enumerate() {
        let Some(body) = body(number, device) else { continue };
        out.ports.extend(device.ports.iter().map(|p| (&p.handle, body)));
        out.barred.extend(device.slots.iter().map(|s| &s.handle));
    }
    out
}

/// What an end near the ports of a board takes.
#[derive(Debug, PartialEq)]
pub enum Aim<T> {
    Port(T),
    /// only the port the other end is on is near: the end takes nothing, not the body under it
    Nothing,
    /// no port is near: the other items of the format are asked
    Others,
}

/// Of the `ports` (what the format calls it, its box, whether the other end is on it) within `reach` of `at`, the one whose middle
/// is nearest; of two as near, the first.
pub fn aim<T>(at: Point, reach: f32, ports: impl Iterator<Item = (T, Edges, bool)>) -> Aim<T> {
    let mut near = false;
    let from = |port: Edges| {
        let middle = port.center();
        (middle.x - at.x) * (middle.x - at.x) + (middle.y - at.y) * (middle.y - at.y)
    };
    let free = ports.filter(|p| p.1.distance(at) <= reach).inspect(|_| near = true).filter(|p| !p.2);
    let best = free.min_by(|a, b| from(a.1).total_cmp(&from(b.1)));
    match best {
        Some(port) => Aim::Port(port.0),
        None if near => Aim::Nothing,
        None => Aim::Others,
    }
}

/// The side of its device's box an end on a port sits on, as fractions of the port's box: the side the port's middle is nearest to,
/// so the cable comes from outside. Of two equally near sides: top, right, bottom, left.
pub fn port_side(port: Point, body: Edges) -> [f32; 2] {
    let (left, top, right, bottom) = (body.left, body.top, body.right, body.bottom);
    let sides =
        [([0.5, 0.0], Edges::side((left, top), (right, top))), ([1.0, 0.5], Edges::side((right, top), (right, bottom))), ([0.5, 1.0], Edges::side((left, bottom), (right, bottom))), ([0.0, 0.5], Edges::side((left, top), (left, bottom)))];
    let nearest = sides.into_iter().min_by(|a, b| a.1.distance(port).total_cmp(&b.1.distance(port)));
    nearest.map_or([0.5, 0.0], |side| side.0)
}
