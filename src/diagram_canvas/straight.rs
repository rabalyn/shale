//! Where a shape goes while its cables are kept at multiples of 45 degrees (DRAW-059): geometry over plain points, for a drag and
//! for a command.
//!
//! A cable is straight at the moves that lie on four lines, at 0, 45, 90 and 135 degrees, through the move that would bring its end
//! onto its other end. The nearest of these lines locks first and the shape slides along it; a second cable locks where one of its
//! lines crosses the first.

use eframe::egui::{Pos2, Rect, Vec2};

/// How near the free move must come for a lock to be chosen, in points of the screen. A line at 45 degrees is chosen only when it
/// is this much nearer than one at 0 or 90, and another line takes the place of a held one only when it is this much nearer. A
/// cable that would be shorter than this is no place to lock at.
pub const CATCH_PX: f32 = 8.0;
/// How far the free move must be pulled from a lock before it lets go, in points of the screen.
pub const LET_GO_PX: f32 = 28.0;
/// How far the command slides a shape on, along the line of the nearest cable, to where a second is straight too, in points of
/// the screen.
pub const SLIDE_PX: f32 = 80.0;

/// The boxes of the shapes that the command moves and of all other shapes, where they are now.
#[derive(Default)]
pub struct Room<'a> {
    pub moved: &'a [Rect],
    pub others: &'a [Rect],
}

impl Room<'_> {
    /// Whether the move `by` puts a shape on one that it covers neither now nor after the move `first`.
    fn runs_into(&self, first: Vec2, by: Vec2) -> bool {
        let on = |m: &Rect, o: &Rect, at: Vec2| {
            #[cfg(test)]
            COMPARED.with(|c| c.set(c.get() + 1));
            m.translate(at).intersect(*o).is_positive()
        };
        self.moved.iter().any(|m| self.others.iter().any(|o| on(m, o, by) && !on(m, o, first) && !on(m, o, Vec2::ZERO)))
    }
}

/// A cable that leaves what is moved: the point it is attached at, as it was before the move, and the other end or the next bend.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Cable {
    pub end: Pos2,
    pub other: Pos2,
}

/// One line of moves on which a cable is straight: the cable, and the angle in steps of 45 degrees.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Lock {
    cable: usize,
    step: u8,
}

/// The locks held from one place of the pointer to the next.
#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub struct Locks {
    first: Option<Lock>,
    second: Option<Lock>,
}

/// The move on which the cable is of no length: the point all its lines go through. Without cables the move itself is locked, so
/// that point is no move.
fn through(cables: &[Cable], lock: Lock) -> Vec2 {
    cables.get(lock.cable).map_or(Vec2::ZERO, |c| c.other - c.end)
}

fn direction(step: u8) -> Vec2 {
    match step {
        0 => Vec2::new(1.0, 0.0),
        1 => Vec2::new(1.0, 1.0),
        2 => Vec2::new(0.0, 1.0),
        _ => Vec2::new(1.0, -1.0),
    }
}

/// The point of the line nearest to `p`.
fn project(cables: &[Cable], lock: Lock, p: Vec2) -> Vec2 {
    let (c, d) = (through(cables, lock), direction(lock.step));
    let v = p - c;
    match lock.step {
        0 => Vec2::new(p.x, c.y),
        2 => Vec2::new(c.x, p.y),
        _ => c + d * ((v.x * d.x + v.y * d.y) / 2.0),
    }
}

/// What a line at 45 degrees counts as farther when a lock is chosen: 0 and 90 degrees win when both are about as near.
fn slant(lock: Lock) -> f32 {
    if lock.step % 2 == 1 {
        CATCH_PX
    } else {
        0.0
    }
}

fn locks_of(cables: &[Cable]) -> impl Iterator<Item = Lock> {
    (0..cables.len().max(1)).flat_map(|cable| (0..4).map(move |step| Lock { cable, step }))
}

#[cfg(test)]
thread_local! {
    /// How often a crossing was worked out and a place was checked against all cables: the work that must not grow as the cube.
    static WORK: std::cell::Cell<(usize, usize)> = const { std::cell::Cell::new((0, 0)) };
    /// How often the box of a shape was compared with another: it must not grow with what is far away or farther along.
    static COMPARED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Whether no cable is of (nearly) no length after the move `by`, which would put the shape on its partner. It looks at every
/// cable, so it is asked last.
fn clear(cables: &[Cable], by: Vec2, zoom: f32) -> bool {
    #[cfg(test)]
    WORK.with(|w| w.set((w.get().0, w.get().1 + 1)));
    cables.iter().all(|c| (c.other - c.end - by).length() * zoom > CATCH_PX)
}

/// Where the lines `a` and `b` cross; `None` for parallel ones.
fn crossing(cables: &[Cable], a: Lock, b: Lock) -> Option<Vec2> {
    #[cfg(test)]
    WORK.with(|w| w.set((w.get().0 + 1, w.get().1)));
    let (ca, cb) = (through(cables, a), through(cables, b));
    let (da, db) = (direction(a.step), direction(b.step));
    let turn = da.x * db.y - da.y * db.x;
    if turn == 0.0 {
        return None;
    }
    let v = cb - ca;
    Some(ca + da * ((v.x * db.y - v.y * db.x) / turn))
}

/// The first lock. The held one stays while the free move is near its line, and beyond that until another line is nearer by
/// [`CATCH_PX`], so that a pointer resting between two lines does not make the shape jump to and fro.
fn first_lock(cables: &[Cable], free: Vec2, zoom: f32, held: Option<Lock>) -> Lock {
    let far = |l: Lock| (free - project(cables, l, free)).length() * zoom;
    let held = held.filter(|l| l.cable < cables.len().max(1));
    if let Some(h) = held.filter(|h| far(*h) <= LET_GO_PX) {
        return h;
    }
    let chosen = locks_of(cables).min_by(|a, b| (far(*a) + slant(*a)).total_cmp(&(far(*b) + slant(*b)))).unwrap_or(Lock { cable: 0, step: 0 });
    held.filter(|h| far(chosen) + CATCH_PX > far(*h)).unwrap_or(chosen)
}

/// The second lock: the one held while the free move is near enough along the first line, else the best one in reach.
fn second_lock(cables: &[Cable], first: Lock, along: Vec2, zoom: f32, held: Option<Lock>) -> Option<(Lock, Vec2)> {
    let away = |p: Vec2| (along - p).length() * zoom;
    let within = |l: Lock, reach: f32| {
        let p = crossing(cables, first, l).filter(|p| l.cable != first.cable && away(*p) <= reach)?;
        clear(cables, p, zoom).then_some((l, p))
    };
    if let Some(kept) = held.and_then(|l| within(l, LET_GO_PX)) {
        return Some(kept);
    }
    let found = locks_of(cables).filter_map(|l| within(l, CATCH_PX));
    found.min_by(|a, b| (away(a.1) + slant(a.0)).total_cmp(&(away(b.1) + slant(b.0))))
}

/// The move for the free move `free` (from where the drag began, not from the last step), and the locks to hold for the next one.
/// Without cables the direction of the move itself is locked.
pub fn straighten(cables: &[Cable], free: Vec2, zoom: f32, held: Locks) -> (Vec2, Locks) {
    let first = first_lock(cables, free, zoom, held.first);
    let along = project(cables, first, free);
    let second = second_lock(cables, first, along, zoom, held.second.filter(|_| held.first == Some(first)));
    (second.map_or(along, |s| s.1), Locks { first: Some(first), second: second.map(|s| s.0) })
}

/// The cheapest of the places that puts the shape on no partner; the cost is how far it is, as a catch counts it.
fn cheapest(cables: &[Cable], zoom: f32, mut places: Vec<(f32, Vec2)>) -> Option<(f32, Vec2)> {
    places.sort_by(|a, b| a.0.total_cmp(&b.0));
    places.into_iter().find(|(_, p)| clear(cables, *p, zoom))
}

/// The nearest place along the line `first` from `at` where a second cable is straight too, not farther than [`SLIDE_PX`] and
/// with nothing new in the way; else `at`. With two cables straight already nothing slides, so a second run moves nothing.
fn slide(cables: &[Cable], zoom: f32, first: Lock, at: Vec2, room: &Room) -> Vec2 {
    let far = |p: Vec2| (p - at).length() * zoom;
    if straight_after(cables, Vec2::ZERO).len() > 1 {
        return Vec2::ZERO;
    }
    if straight_after(cables, at).len() > 1 {
        return at;
    }
    // a crossing is as far as each of its lines at least, so only lines that near can give one
    let near = locks_of(cables).filter(|l| l.cable != first.cable && far(project(cables, *l, at)) <= SLIDE_PX);
    let places = near.filter_map(|l| crossing(cables, first, l)).map(|p| (far(p), p));
    let mut places: Vec<(f32, Vec2)> = places.filter(|(far, _)| *far <= SLIDE_PX).collect();
    places.sort_by(|a, b| a.0.total_cmp(&b.0));
    // only the shapes that a slide can reach
    let reach = room.moved.iter().fold(Rect::NOTHING, |all, m| all.union(m.translate(at))).expand(SLIDE_PX / zoom);
    let others: Vec<Rect> = room.others.iter().filter(|o| reach.intersects(**o)).copied().collect();
    let near = Room { moved: room.moved, others: &others };
    places.into_iter().map(|p| p.1).find(|p| clear(cables, *p, zoom) && !near.runs_into(at, *p)).unwrap_or(at)
}

/// The move, as small as can be, that makes a cable straight, and then as much farther along as makes a second one straight
/// ([`slide`]). With `must` that cable is one of the two, the second nearby, and `room` does not count.
pub fn straightest(cables: &[Cable], zoom: f32, must: Option<usize>, room: &Room) -> Option<Vec2> {
    if cables.is_empty() {
        return None;
    }
    let wanted = |l: Lock| must.is_none_or(|m| m == l.cable);
    let lines: Vec<(Lock, f32)> = locks_of(cables).map(|l| (l, project(cables, l, Vec2::ZERO).length() * zoom)).collect();
    let one = lines.iter().filter(|(l, _)| wanted(*l)).map(|(l, far)| (far + slant(*l), project(cables, *l, Vec2::ZERO))).collect();
    let one = cheapest(cables, zoom, one)?;
    let Some(must) = must else {
        let first = lines.iter().find(|(l, _)| project(cables, *l, Vec2::ZERO) == one.1);
        return Some(first.map_or(one.1, |first| slide(cables, zoom, first.0, one.1, room)));
    };
    // a crossing is as far as each of its lines at least, so only lines that near can give one
    let reach = one.0 + LET_GO_PX;
    let near: Vec<Lock> = lines.iter().filter(|(_, far)| *far <= reach).map(|(l, _)| *l).collect();
    let mut both = Vec::new();
    for (i, &a) in near.iter().enumerate() {
        for &b in near[i + 1..].iter().filter(|b| b.cable != a.cable && (a.cable == must || b.cable == must)) {
            let Some(p) = crossing(cables, a, b) else { continue };
            let cost = p.length() * zoom + slant(a).max(slant(b));
            if cost <= reach {
                both.push((cost, p));
            }
        }
    }
    Some(cheapest(cables, zoom, both).unwrap_or(one).1)
}

/// Which cables are straight after the move `by`, each with its angle in degrees (0, 45 or 90). A cable of no length is none.
pub fn straight_after(cables: &[Cable], by: Vec2) -> Vec<(usize, u16)> {
    let straight = |(i, c): (usize, &Cable)| {
        let v = c.other - (c.end + by);
        let (x, y) = (v.x.abs(), v.y.abs());
        let slack = 0.05;
        let degrees = match () {
            () if y <= slack => 0,
            () if x <= slack => 90,
            () if (x - y).abs() <= slack => 45,
            () => return None,
        };
        (x.max(y) > slack).then_some((i, degrees))
    };
    cables.iter().enumerate().filter_map(straight).collect()
}

#[cfg(test)]
#[path = "straight_tests.rs"]
mod tests;
