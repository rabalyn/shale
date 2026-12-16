//! Arrow heads (DIO-083), drawn by this add-on as paths in the size draw.io uses: `endSize` and `startSize` (6 when missing) plus the stroke
//! width. They are paths of the edge and not the host's heads, which are larger (`start_head` and `end_head` stay empty). `endFill=0` and
//! `startFill=0` make a head hollow: the line is then shortened to the back of the head so that it does not show through.

use crate::geom::lerp;
use crate::model::Point;
use crate::scene::shapes::Pb;
use shale_source_protocol::PathCmd;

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

/// The head `name` at `tip`, for a line that travels in the direction `d` (a unit vector) to it. `size` is `endSize` or `startSize`, `width` the stroke
/// width. None for `none`.
pub fn make(name: &str, filled: bool, tip: Point, d: Point, size: f64, width: f64) -> Option<Head> {
    if name == "none" {
        return None;
    }
    let f = Frame { tip, d };
    let l = size.max(0.0) + width.max(0.0);
    let u = l * 1.5;
    let hollow = |back: f64| if filled { 0.0 } else { back };
    let (paths, shorten) = match name {
        "block" => (vec![solid(f.poly(&[(0.0, 0.0), (l, l * 0.5), (l, -l * 0.5)]), filled)], hollow(l)),
        "blockThin" => (vec![solid(f.poly(&[(0.0, 0.0), (l, l * 0.3), (l, -l * 0.3)]), filled)], hollow(l)),
        "open" => (vec![line(f.open(&[(l, l * 0.5), (0.0, 0.0), (l, -l * 0.5)]))], 0.0),
        "openThin" => (vec![line(f.open(&[(l, l * 0.3), (0.0, 0.0), (l, -l * 0.3)]))], 0.0),
        "oval" | "circle" => (vec![solid(f.circle(l / 2.0, l / 2.0), filled)], hollow(l)),
        "circlePlus" => (vec![solid(f.circle(l / 2.0, l / 2.0), filled), line(f.open(&[(0.0, 0.0), (l, 0.0)])), line(f.open(&[(l / 2.0, l / 2.0), (l / 2.0, -l / 2.0)]))], l),
        "diamond" => (vec![solid(f.poly(&[(0.0, 0.0), (u / 2.0, l * 0.5), (u, 0.0), (u / 2.0, -l * 0.5)]), filled)], hollow(u)),
        "diamondThin" => (vec![solid(f.poly(&[(0.0, 0.0), (u / 2.0, l * 0.3), (u, 0.0), (u / 2.0, -l * 0.3)]), filled)], hollow(u)),
        "dash" => (vec![bar(&f, l / 2.0, l / 2.0)], 0.0),
        "cross" => (vec![line(f.open(&[(l * 0.25, l * 0.25), (l * 0.75, -l * 0.25)])), line(f.open(&[(l * 0.25, -l * 0.25), (l * 0.75, l * 0.25)]))], 0.0),
        "box" => (vec![solid(f.poly(&[(0.0, l / 2.0), (l, l / 2.0), (l, -l / 2.0), (0.0, -l / 2.0)]), filled)], hollow(l)),
        "async" => (vec![solid(f.poly(&[(0.0, 0.0), (l, l * 0.5), (l, 0.0)]), filled)], hollow(l)),
        "ERone" => (vec![bar(&f, u * 0.5, u * 0.5)], 0.0),
        "ERmandOne" => (vec![bar(&f, u * 0.4, u * 0.5), bar(&f, u * 0.8, u * 0.5)], 0.0),
        "ERmany" => (foot(&f, u), 0.0),
        "ERoneToMany" => (foot(&f, u).into_iter().chain([bar(&f, u * 1.4, u * 0.5)]).collect::<Vec<_>>(), 0.0),
        "ERzeroToOne" => (vec![bar(&f, u * 0.5, u * 0.5), HeadPath { cmds: f.circle(u * 1.2, u * 0.4), solid: false, surface: true }], 0.0),
        "ERzeroToMany" => (foot(&f, u).into_iter().chain([HeadPath { cmds: f.circle(u * 1.5, u * 0.4), solid: false, surface: true }]).collect::<Vec<_>>(), 0.0),
        "classicThin" => (vec![solid(f.poly(&[(0.0, 0.0), (l, l * 0.22), (l * 0.75, 0.0), (l, -l * 0.22)]), filled)], hollow(l * 0.75)),
        _ => (vec![solid(f.poly(&[(0.0, 0.0), (l, l * 0.35), (l * 0.75, 0.0), (l, -l * 0.35)]), filled)], hollow(l * 0.75)),
    };
    Some(Head { paths, shorten })
}

/// The end point of a line of `points` whose last segment is shortened by `by`, never by more than a tenth short of the whole segment.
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
