//! The points of a line, as pure geometry (DRAW-066, DRAW-067): moving, adding and removing one, which marks fit on the screen,
//! and what of a line goes along when both its ends move. Points are kept relative to the first one, so a point that was not
//! touched keeps its numbers.

use super::{dist_to_segment, straighten, within_reach, Cable, Locks};
use eframe::egui::{Pos2, Vec2};

/// A line with more points than this is shown without marks and is not edited.
pub const MOST_EDITED: usize = 200;
/// Marks closer together than this on the screen are left out.
const MARK_GAP_PX: f32 = 14.0;
/// How near a press must be to a mark to take it, on the screen.
const GRAB_PX: f32 = 8.0;
/// A point let go this near to the straight line between its neighbours goes away, on the screen.
const STRAIGHT_PX: f32 = 5.0;
/// Both ends moved by the same amount when the two differ by no more than this, and by no more than this share of the move,
/// besides what the numbers of a place lose.
const SAME_MOVE: f32 = 0.01;
const SAME_SHARE: f32 = 0.1;

/// One change of the points of a line, in the coordinates of the drawing.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum PointEdit {
    Move(usize, Pos2),
    /// a new point after this one
    Insert(usize, Pos2),
    Remove(usize),
}

/// The points of one line that can be edited.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct LinePoints {
    pub points: Vec<Pos2>,
    /// the middle of each piece, on the path as it is drawn
    pub middles: Vec<Pos2>,
    /// the last point is the first one
    pub closed: bool,
}

impl LinePoints {
    /// Whether a point can be taken away: an open line keeps two, a closed one three corners.
    pub fn can_remove(&self) -> bool {
        self.points.len() > least(self.closed)
    }

    /// The points on both sides of point `i`; the ends of an open line have one.
    pub fn neighbours(&self, i: usize) -> (Option<Pos2>, Option<Pos2>) {
        let n = self.points.len();
        if self.closed && n > 2 && (i == 0 || i + 1 == n) {
            return (Some(self.points[n - 2]), Some(self.points[1]));
        }
        (i.checked_sub(1).and_then(|k| self.points.get(k)).copied(), self.points.get(i + 1).copied())
    }

    /// Whether point `i` lies on the straight line between its neighbours, as near as `zoom` shows it.
    pub fn is_straight_at(&self, i: usize, zoom: f32) -> bool {
        let (Some(at), (Some(a), Some(b))) = (self.points.get(i), self.neighbours(i)) else { return false };
        dist_to_segment(*at, a, b) * zoom <= STRAIGHT_PX
    }

    /// Where point `i` goes when it is dragged from `from` by `free` while the pieces at it are kept at multiples of 45 degrees.
    pub fn straightened(&self, i: usize, from: Pos2, free: Vec2, zoom: f32, held: Locks) -> (Pos2, Locks) {
        let (a, b) = self.neighbours(i);
        let cables: Vec<Cable> = [a, b].into_iter().flatten().map(|other| Cable { end: from, other }).collect();
        let (by, locks) = straighten(&cables, free, zoom, held);
        (from + by, locks)
    }
}

fn least(closed: bool) -> usize {
    if closed {
        4
    } else {
        2
    }
}

/// A mark of a line that can be taken: one of its points, or the middle of the piece after one.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mark {
    Point(usize),
    Middle(usize),
}

/// The marks of a line that are shown, its points and middles given in screen places. The two ends are always there; a point or
/// middle that would cover the mark before it or the last end is left out, `keep` (the picked point) never. Linear in the points.
pub fn marks(points: &[Pos2], middles: &[Pos2], keep: Option<usize>) -> Vec<(Mark, Pos2)> {
    let Some(last) = points.len().checked_sub(1) else { return Vec::new() };
    let apart = |a: Pos2, b: Pos2| (a - b).length() >= MARK_GAP_PX;
    let mut shown = vec![(Mark::Point(0), points[0])];
    let mut before = points[0];
    for i in 0..last {
        if let Some(&m) = middles.get(i).filter(|m| apart(**m, points[i]) && apart(**m, points[i + 1])) {
            shown.push((Mark::Middle(i), m));
        }
        let p = points[i + 1];
        if i + 1 == last || keep == Some(i + 1) || (apart(p, before) && apart(p, points[last])) {
            shown.push((Mark::Point(i + 1), p));
            before = p;
        }
    }
    shown
}

/// The mark a press at the screen place `at` takes: the nearest one within reach, a point before a middle.
pub fn mark_at(shown: &[(Mark, Pos2)], at: Pos2) -> Option<Mark> {
    let rank = |m: &(Mark, f32)| (matches!(m.0, Mark::Middle(_)), m.1);
    let near = shown.iter().map(|(m, p)| (*m, (*p - at).length())).filter(|(_, d)| *d <= GRAB_PX);
    near.min_by(|a, b| rank(a).partial_cmp(&rank(b)).unwrap_or(std::cmp::Ordering::Equal)).map(|m| m.0)
}

/// A line as a file keeps it: where its first point is, and every point relative to that one.
#[derive(Clone, PartialEq, Debug)]
pub struct Run {
    pub origin: [f64; 2],
    pub points: Vec<[f64; 2]>,
}

impl Run {
    /// The line turned by `angle` about `about`, as it is painted: its points then hold the turn.
    pub fn turned(&mut self, angle: f64, about: [f64; 2]) {
        if angle == 0.0 || self.points.is_empty() {
            return;
        }
        let (sin, cos) = angle.sin_cos();
        let origin = self.origin;
        let turn = |p: [f64; 2]| {
            let d = [origin[0] + p[0] - about[0], origin[1] + p[1] - about[1]];
            [about[0] + d[0] * cos - d[1] * sin, about[1] + d[0] * sin + d[1] * cos]
        };
        let first = turn(self.points[0]);
        self.points = self.points.iter().map(|p| turn(*p)).map(|p| [p[0] - first[0], p[1] - first[1]]).collect();
        self.origin = first;
    }

    /// The width and height of the points.
    pub fn extent(&self) -> [f64; 2] {
        let span = |k: usize| {
            let (min, max) = self.points.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), p| (a.min(p[k]), b.max(p[k])));
            (max - min).max(0.0)
        };
        [span(0), span(1)]
    }

    /// Make the change `edit`; `closed` says that the last point is the first one. False when it is refused: no such point, too
    /// few or too many points, or a number out of reach. The line is then as it was.
    pub fn edit(&mut self, edit: PointEdit, closed: bool) -> bool {
        let n = self.points.len();
        if !(2..=MOST_EDITED).contains(&n) {
            return false;
        }
        let origin = self.origin;
        let relative = |at: Pos2| {
            let at = [at.x as f64, at.y as f64];
            (within_reach(at[0]) && within_reach(at[1])).then(|| [at[0] - origin[0], at[1] - origin[1]])
        };
        match edit {
            PointEdit::Move(i, to) => {
                let Some(to) = relative(to).filter(|_| i < n) else { return false };
                self.points[i] = to;
                if closed && (i == 0 || i + 1 == n) {
                    (self.points[0], self.points[n - 1]) = (to, to);
                }
            }
            PointEdit::Insert(after, at) => {
                let Some(at) = relative(at).filter(|_| after + 1 < n && n < MOST_EDITED) else { return false };
                self.points.insert(after + 1, at);
            }
            PointEdit::Remove(i) => {
                if i >= n || n <= least(closed) {
                    return false;
                }
                if closed && (i == 0 || i + 1 == n) {
                    self.points.remove(0);
                    let first = self.points[0];
                    self.points[n - 2] = first;
                } else {
                    self.points.remove(i);
                }
            }
        }
        self.start_at_first();
        true
    }

    /// The first point is [0, 0] again.
    fn start_at_first(&mut self) {
        let first = self.points[0];
        if first != [0.0, 0.0] {
            self.origin = [self.origin[0] + first[0], self.origin[1] + first[1]];
            for p in &mut self.points {
                *p = [p[0] - first[0], p[1] - first[1]];
            }
        }
    }
}

/// When both ends of a line moved by the same amount from `old` to `new`, its inner points in `new` move by that amount too
/// (DRAW-067). `new` differs from `old` in its ends only. This is asked on every frame of a drag, so the move can be very small:
/// an end that stayed never counts as one that went along.
pub fn carry_bends(old: &[Pos2], new: &mut [Pos2]) {
    let n = old.len();
    if n < 3 || new.len() != n {
        return;
    }
    let (by, other) = (new[0] - old[0], new[n - 1] - old[n - 1]);
    let far = [old[0], old[n - 1], new[0], new[n - 1]].iter().fold(0.0_f32, |m, p| m.max(p.x.abs()).max(p.y.abs()));
    let lost = far * f32::EPSILON * 4.0;
    if by.length() <= lost || other.length() <= lost || (other - by).length() > lost + SAME_MOVE.min(by.length() * SAME_SHARE) {
        return;
    }
    for p in &mut new[1..n - 1] {
        *p += by;
    }
}
