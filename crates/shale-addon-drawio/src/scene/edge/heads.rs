//! Arrow heads (DIO-083), drawn by this add-on as paths in the size draw.io uses: `endSize` and `startSize` (6 when missing) plus the stroke
//! width. They are paths of the edge and not the host's heads, which are larger (`start_head` and `end_head` stay empty). `endFill=0` and
//! `startFill=0` make a head hollow. The line is pulled back at its end for a filled head too (a thick line would stick out of the tip), by the same
//! amount for both.

use crate::geom::lerp;
use crate::model::Point;
use crate::scene::shapes::Pb;
use shale_source_protocol::PathCmd;

/// draw.io's own factor for the tip of a diamond head, as it writes it (not the square root of a half).
pub(crate) const DIAMOND_TIP: f64 = 7071.0 / 10_000.0;

/// One path of a head.
#[derive(Clone, Debug, PartialEq)]
pub struct HeadPath {
    pub cmds: Vec<PathCmd>,
    /// Filled with the paint of the line (a solid head).
    pub solid: bool,
    /// Filled with the surface (the circle of an ER end, which covers the line).
    pub surface: bool,
}

/// A head and how far the line is shortened at its end.
#[derive(Clone, Debug, PartialEq)]
pub struct Head {
    pub paths: Vec<HeadPath>,
    pub shorten: f64,
}

/// The names of the heads this add-on draws (`none` is no head).
pub const NAMES: &[&str] = &[
    "classic",
    "classicThin",
    "block",
    "blockThin",
    "open",
    "openThin",
    "oval",
    "diamond",
    "diamondThin",
    "dash",
    "cross",
    "box",
    "circle",
    "circlePlus",
    "async",
    "ERone",
    "ERmandOne",
    "ERmany",
    "ERoneToMany",
    "ERzeroToOne",
    "ERzeroToMany",
];

/// The frame of a head: its tip, the way the line travels to the tip and the way across.
struct Frame {
    tip: Point,
    d: Point,
}

impl Frame {
    /// The point `back` behind the tip and `side` across.
    fn at(&self, back: f64, side: f64) -> Point {
        Point { x: self.tip.x - self.d.x * back - self.d.y * side, y: self.tip.y - self.d.y * back + self.d.x * side }
    }

    fn poly(&self, pts: &[(f64, f64)]) -> Vec<PathCmd> {
        let mut cmds = Vec::new();
        for (i, (back, side)) in pts.iter().enumerate() {
            let q = self.at(*back, *side);
            cmds.push(if i == 0 { PathCmd::Move(q.x, q.y) } else { PathCmd::Line(q.x, q.y) });
        }
        cmds.push(PathCmd::Close);
        cmds
    }

    fn open(&self, pts: &[(f64, f64)]) -> Vec<PathCmd> {
        let mut cmds = self.poly(pts);
        cmds.pop();
        cmds
    }

    fn circle(&self, back: f64, r: f64) -> Vec<PathCmd> {
        let c = self.at(back, 0.0);
        Pb::ellipse(c.x, c.y, r, r).done()
    }
}

fn solid(cmds: Vec<PathCmd>, filled: bool) -> HeadPath {
    HeadPath { cmds, solid: filled, surface: false }
}

fn line(cmds: Vec<PathCmd>) -> HeadPath {
    HeadPath { cmds, solid: false, surface: false }
}

/// The crow's foot: three prongs from the line at `u` behind the tip.
fn foot(f: &Frame, u: f64) -> Vec<HeadPath> {
    let hw = u * 0.6;
    [(0.0, hw), (0.0, 0.0), (0.0, -hw)].iter().map(|(back, side)| line(f.open(&[(u, 0.0), (*back, *side)]))).collect()
}

fn bar(f: &Frame, back: f64, hw: f64) -> HeadPath {
    line(f.open(&[(back, hw), (back, -hw)]))
}

/// The head `name` at the end point `tip`, for a line that travels in the direction `d` (a unit vector) to it. `size` is `endSize` or `startSize`, `width`
/// the stroke width, `L = size + width`. None for `none`. The numbers of the first group are draw.io's (read in its public source): the half width of
/// a head, how far its tip is behind the end point, and how far the line is pulled back, which is the same for a filled and for a hollow head
/// (`filled` only changes the fill). The other heads (`dash`, `cross`, `box`, `circle`, `circlePlus`, `async`, the ER ends) are from how they look.
pub fn make(name: &str, filled: bool, tip: Point, d: Point, size: f64, width: f64) -> Option<Head> {
    if name == "none" {
        return None;
    }
    let size = size.max(0.0);
    let width = width.max(0.0);
    let l = size + width;
    let u = l * 1.5;
    let f = Frame { tip, d };
    let t = 1.118 * width;
    let arrow = |tb: f64, hw: f64, notch: f64| solid(f.poly(&[(tb, 0.0), (tb + l, hw), (tb + notch, 0.0), (tb + l, -hw)]), filled);
    let triangle = |hw: f64| solid(f.poly(&[(t, 0.0), (t + l, hw), (t + l, -hw)]), filled);
    let wings = |hw: f64| line(f.open(&[(t + l, hw), (t, 0.0), (t + l, -hw)]));
    let diamond = |tb: f64, hw: f64| solid(f.poly(&[(tb, 0.0), (tb + l / 2.0, hw), (tb + l, 0.0), (tb + l / 2.0, -hw)]), filled);
    let (paths, shorten) = match name {
        "block" => (vec![triangle(l / 2.0)], l + t),
        "blockThin" => (vec![triangle(l / 3.0)], l + t),
        "open" => (vec![wings(l / 2.0)], 2.0 * t),
        "openThin" => (vec![wings(l / 3.0)], 2.0 * t),
        "oval" => (vec![solid(f.circle(0.0, size / 2.0), filled)], size / 2.0),
        "circle" => (vec![solid(f.circle(l / 2.0, l / 2.0), filled)], l),
        "circlePlus" => (vec![solid(f.circle(l / 2.0, l / 2.0), filled), line(f.open(&[(0.0, 0.0), (l, 0.0)])), line(f.open(&[(l / 2.0, l / 2.0), (l / 2.0, -l / 2.0)]))], l),
        "diamond" => (vec![diamond(DIAMOND_TIP * width, l / 2.0)], l + DIAMOND_TIP * width),
        "diamondThin" => (vec![diamond(0.9862 * width, l / 3.4)], l + 0.9862 * width),
        "dash" => (vec![bar(&f, l / 2.0, l / 2.0)], 0.0),
        "cross" => (vec![line(f.open(&[(l * 0.25, l * 0.25), (l * 0.75, -l * 0.25)])), line(f.open(&[(l * 0.25, -l * 0.25), (l * 0.75, l * 0.25)]))], 0.0),
        "box" => (vec![solid(f.poly(&[(0.0, l / 2.0), (l, l / 2.0), (l, -l / 2.0), (0.0, -l / 2.0)]), filled)], l),
        "async" => (vec![solid(f.poly(&[(0.0, 0.0), (l, l * 0.5), (l, 0.0)]), filled)], l),
        "ERone" => (vec![bar(&f, u * 0.5, u * 0.5)], 0.0),
        "ERmandOne" => (vec![bar(&f, u * 0.4, u * 0.5), bar(&f, u * 0.8, u * 0.5)], 0.0),
        "ERmany" => (foot(&f, u), 0.0),
        "ERoneToMany" => (foot(&f, u).into_iter().chain([bar(&f, u * 1.4, u * 0.5)]).collect::<Vec<_>>(), 0.0),
        "ERzeroToOne" => (vec![bar(&f, u * 0.5, u * 0.5), HeadPath { cmds: f.circle(u * 1.2, u * 0.4), solid: false, surface: true }], 0.0),
        "ERzeroToMany" => (foot(&f, u).into_iter().chain([HeadPath { cmds: f.circle(u * 1.5, u * 0.4), solid: false, surface: true }]).collect::<Vec<_>>(), 0.0),
        "classicThin" => (vec![arrow(t, l / 3.0, 0.75 * l)], 0.75 * l + t),
        _ => (vec![arrow(t, l / 2.0, 0.75 * l)], 0.75 * l + t),
    };
    Some(Head { paths, shorten })
}

/// The line of `points` with its last point pulled back by `by` along the last segment, never by more than nine tenths of it.
pub fn shortened(points: &mut [Point], by: f64) {
    let n = points.len();
    if n < 2 || by <= 0.0 {
        return;
    }
    let (a, b) = (points[n - 2], points[n - 1]);
    let len = crate::geom::dist(a, b);
    if len > 0.0 {
        points[n - 1] = lerp(b, a, by.min(len * 0.9) / len);
    }
}
