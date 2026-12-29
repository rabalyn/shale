//! A line whose pieces run only across and down, when its ends move (DRAW-053): the piece beside a moved end stays at a right
//! angle. Plain points; which lines are of this kind is the business of a format.

/// How far off a piece may be and still count as across or down.
const OFF: f64 = 0.01;

fn across(a: [f64; 2], b: [f64; 2]) -> bool {
    (a[1] - b[1]).abs() <= OFF
}

fn down(a: [f64; 2], b: [f64; 2]) -> bool {
    (a[0] - b[0]).abs() <= OFF
}

fn square(pts: &[[f64; 2]]) -> bool {
    pts.windows(2).all(|w| across(w[0], w[1]) || down(w[0], w[1]))
}

/// The coordinate that the two ends of piece `k` share (1: it runs across, 0: down). A piece of no length takes it from the
/// nearest piece that has one, as the pieces alternate. `None`: the whole line has no length.
fn shared(pts: &[[f64; 2]], k: usize) -> Option<usize> {
    let pieces = pts.len() - 1;
    (0..pieces).find_map(|off| {
        [k.checked_sub(off), Some(k + off).filter(|j| *j < pieces)].into_iter().flatten().find_map(|j| {
            let (a, d) = (across(pts[j], pts[j + 1]), down(pts[j], pts[j + 1]));
            (a != d).then(|| usize::from(a) ^ (off % 2))
        })
    })
}

/// A single piece whose ends are no longer level (or one below the other) gets a step in the middle: on along its old direction
/// halfway, across, and on. `None`: the piece has no length, so it has no direction.
fn stepped(pts: &[[f64; 2]], start: [f64; 2], end: [f64; 2]) -> Option<Vec<[f64; 2]>> {
    let along = 1 - shared(pts, 0)?;
    if across(start, end) || down(start, end) {
        return Some(vec![start, end]);
    }
    let (mut one, mut two) = (start, end);
    one[along] = (start[along] + end[along]) / 2.0;
    two[along] = one[along];
    Some(vec![start, one, two, end])
}

/// The points of `pts` with the first one at `start` and the last one at `end`. Only the two points beside the ends move, and only
/// across their piece; a single piece may get a step. With `join`, three pieces whose middle one has no length left are one
/// again. `None` where the line cannot stay at right angles: it is not to begin with, or it has no length.
pub fn move_square_ends(pts: &[[f64; 2]], start: [f64; 2], end: [f64; 2], join: bool) -> Option<Vec<[f64; 2]>> {
    let last = pts.len().checked_sub(1).filter(|l| *l > 0)?;
    if start == pts[0] && end == pts[last] {
        return Some(pts.to_vec());
    }
    if !square(pts) {
        return None;
    }
    if last == 1 {
        return stepped(pts, start, end);
    }
    let mut out = pts.to_vec();
    (out[0], out[last]) = (start, end);
    for (at, beside, piece) in [(0, 1, 0), (last, last - 1, last - 1)] {
        if out[at] != pts[at] {
            let c = shared(pts, piece)?;
            out[beside][c] = out[at][c];
        }
    }
    if !square(&out) {
        return None;
    }
    let flat = join && last == 3 && across(out[1], out[2]) && down(out[1], out[2]) && (across(start, end) || down(start, end));
    Some(if flat { vec![start, end] } else { out })
}
