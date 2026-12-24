//! Path commands to polylines, in page coordinates (EXT-370), and the rotation of an item. A part starts at a `M` and ends at a `Z` or the next
//! `M`; a `L`, `Q` or `C` straight after a `Z` starts a new part at the start of the closed one, as in SVG. A curve is cut into straight pieces,
//! as many as its size on the screen asks for (one piece for about 3 pixels), at least 2, and never more than the `detail` of the page.
//!
//! **The cap.** [`MAX_PAGE_POINTS`] bounds the points all curves of one page produce together: [`page_detail`] divides what is left after the straight
//! commands by the number of curves and gives that as the most pieces of one curve (at most [`MAX_CURVE_SEGMENTS`], at least 1). So a page of 500,000
//! cubic curves is drawn with a coarser step, not with fewer curves, and the points of a page never pass the larger of the cap and its commands.

use eframe::egui::emath::Rot2;
use eframe::egui::{Pos2, Rect, Vec2};
use shale_source_protocol::{DisplayPage, PathCmd};

/// The most straight pieces of one curve.
pub const MAX_CURVE_SEGMENTS: usize = 64;

/// The most points that the curves of one page produce together (before the pieces of a curve are cut down to fit).
pub const MAX_PAGE_POINTS: usize = 2_000_000;

/// How long (in pixels on the screen) a straight piece of a curve is at most.
const SEGMENT_PX: f32 = 3.0;

/// One part of a path: its points, and whether it was closed with a `Z`.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub pts: Vec<Pos2>,
    pub closed: bool,
}

/// The most pieces a curve of this page is cut into (EXT-370): [`MAX_CURVE_SEGMENTS`], or fewer when the curves of the page would make more points than
/// [`MAX_PAGE_POINTS`] with the straight commands.
pub fn page_detail(page: &DisplayPage) -> usize {
    let (mut curves, mut plain) = (0usize, 0usize);
    for cmd in page.items.iter().flat_map(|i| i.paths.iter()).flat_map(|p| p.cmds.iter()) {
        match cmd {
            PathCmd::Quad(..) | PathCmd::Cubic(..) => curves += 1,
            _ => plain += 1,
        }
    }
    if curves == 0 {
        return MAX_CURVE_SEGMENTS;
    }
    (MAX_PAGE_POINTS.saturating_sub(plain) / curves).clamp(1, MAX_CURVE_SEGMENTS)
}

fn pt(x: f64, y: f64) -> Pos2 {
    Pos2::new(x as f32, y as f32)
}

/// The pieces for a curve whose control polygon is `ctrl_len` long (page units) at `zoom`.
fn pieces(ctrl_len: f32, zoom: f32, detail: usize) -> usize {
    let px = ctrl_len * zoom.max(1e-3);
    let wanted = ((px / SEGMENT_PX).ceil() as usize).max(2);
    wanted.min(detail.max(1))
}

struct Walker {
    parts: Vec<Part>,
    cur: Option<Part>,
    start: Pos2,
    last: Pos2,
    zoom: f32,
    detail: usize,
}

impl Walker {
    fn flush(&mut self) {
        if let Some(p) = self.cur.take() {
            self.parts.push(p);
        }
    }

    /// The part a line or a curve goes on with; after a `Z` (or with no `M`) a new one at the start.
    fn open(&mut self) {
        if self.cur.is_none() {
            self.cur = Some(Part { pts: vec![self.start], closed: false });
            self.last = self.start;
        }
    }

    fn push(&mut self, p: Pos2) {
        if let Some(c) = self.cur.as_mut() {
            if c.pts.last() != Some(&p) {
                c.pts.push(p);
            }
        }
        self.last = p;
    }

    fn close(&mut self) {
        if let Some(mut c) = self.cur.take() {
            if c.pts.len() > 1 && c.pts.first() == c.pts.last() {
                c.pts.pop();
            }
            c.closed = true;
            self.parts.push(c);
        }
        self.last = self.start;
    }

    fn quad(&mut self, c: Pos2, e: Pos2) {
        self.open();
        let p0 = self.last;
        let n = pieces((c - p0).length() + (e - c).length(), self.zoom, self.detail);
        for i in 1..n {
            let t = i as f32 / n as f32;
            let u = 1.0 - t;
            self.push((p0.to_vec2() * (u * u) + c.to_vec2() * (2.0 * u * t) + e.to_vec2() * (t * t)).to_pos2());
        }
        self.push(e);
    }

    fn cubic(&mut self, c1: Pos2, c2: Pos2, e: Pos2) {
        self.open();
        let p0 = self.last;
        let n = pieces((c1 - p0).length() + (c2 - c1).length() + (e - c2).length(), self.zoom, self.detail);
        for i in 1..n {
            let t = i as f32 / n as f32;
            let u = 1.0 - t;
            let v: Vec2 = p0.to_vec2() * (u * u * u) + c1.to_vec2() * (3.0 * u * u * t) + c2.to_vec2() * (3.0 * u * t * t) + e.to_vec2() * (t * t * t);
            self.push(v.to_pos2());
        }
        self.push(e);
    }

    fn cmd(&mut self, cmd: &PathCmd) {
        match *cmd {
            PathCmd::Move(x, y) => {
                self.flush();
                self.start = pt(x, y);
                self.last = self.start;
                self.cur = Some(Part { pts: vec![self.start], closed: false });
            }
            PathCmd::Line(x, y) => {
                self.open();
                self.push(pt(x, y));
            }
            PathCmd::Quad(cx, cy, x, y) => self.quad(pt(cx, cy), pt(x, y)),
            PathCmd::Cubic(ax, ay, bx, by, x, y) => self.cubic(pt(ax, ay), pt(bx, by), pt(x, y)),
            PathCmd::Close => self.close(),
        }
    }
}

/// The parts of a path in page coordinates (before the rotation of the item). The end point of every curve is exactly the number in the command.
pub fn flatten(cmds: &[PathCmd], zoom: f32, detail: usize) -> Vec<Part> {
    let mut w = Walker { parts: Vec::new(), cur: None, start: Pos2::ZERO, last: Pos2::ZERO, zoom, detail };
    for cmd in cmds {
        w.cmd(cmd);
    }
    w.flush();
    w.parts
}

/// The box that holds every number of the commands (a curve stays within the hull of its control points), or none for no command with a point.
pub fn cmds_extent(cmds: &[PathCmd]) -> Option<Rect> {
    let mut r = Rect::NOTHING;
    // a point that is no finite number has no place: it would make the whole page endless
    let mut add = |x: f64, y: f64| {
        let p = pt(x, y);
        if p.x.is_finite() && p.y.is_finite() {
            r.extend_with(p);
        }
    };
    for cmd in cmds {
        match *cmd {
            PathCmd::Move(x, y) | PathCmd::Line(x, y) => add(x, y),
            PathCmd::Quad(a, b, c, d) => {
                add(a, b);
                add(c, d);
            }
            PathCmd::Cubic(a, b, c, d, e, f) => {
                add(a, b);
                add(c, d);
                add(e, f);
            }
            PathCmd::Close => {}
        }
    }
    (r.min.x <= r.max.x).then_some(r)
}

/// The turn of an item about the centre of its bounds, in degrees clockwise (the y axis points down, so this is the usual rotation matrix).
#[derive(Clone, Copy, Debug)]
pub struct Spin {
    rot: Rot2,
    centre: Pos2,
    degrees: f32,
}

impl Spin {
    pub fn new(centre: Pos2, degrees: f64) -> Spin {
        let d = (degrees % 360.0) as f32;
        Spin { rot: Rot2::from_angle(d.to_radians()), centre, degrees: d }
    }

    /// No turn.
    pub fn none() -> Spin {
        Spin::new(Pos2::ZERO, 0.0)
    }

    /// Whether the turn is no turn.
    pub fn is_none(&self) -> bool {
        self.degrees == 0.0
    }

    /// The angle in degrees, between -360 and 360.
    pub fn degrees(&self) -> f32 {
        self.degrees
    }

    /// The point `p` turned.
    pub fn apply(&self, p: Pos2) -> Pos2 {
        if self.is_none() {
            p
        } else {
            self.centre + self.rot * (p - self.centre)
        }
    }

    /// The point that turns into `p`.
    pub fn undo(&self, p: Pos2) -> Pos2 {
        if self.is_none() {
            p
        } else {
            self.centre + self.rot.inverse() * (p - self.centre)
        }
    }
}

/// The corners of `r` turned, clockwise from the top left.
pub fn corners(r: Rect, spin: &Spin) -> [Pos2; 4] {
    [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()].map(|p| spin.apply(p))
}

/// The box that holds the turned `r`.
pub fn rotated_bbox(r: Rect, spin: &Spin) -> Rect {
    let mut out = Rect::NOTHING;
    for c in corners(r, spin) {
        out.extend_with(c);
    }
    out
}
