//! Where the pages of a split are cut (DRAW-075): between the boxes that are given, and only pages with something on them.
//! Numbers only, as the rest of the module. A box is `[left, top, right, bottom]`, a line piece `[x1, y1, x2, y2]` with how far it
//! reaches to each side; a number that is not finite or lies beyond [`MAX_COORD`], and a box turned inside out, are left out.

use super::geometry::{cells, centred_anchor, check_anchor, Area, Page, PaperError, Scale, Sheet, Split, MAX_COORD, MAX_PAGES, OVERLAP_MM, SLACK};
use std::collections::VecDeque;

/// What lies on the paper.
#[derive(Clone, Copy, Debug)]
pub struct OnPaper<'a> {
    /// boxes that should not be cut; they may lie in one another
    pub keep: &'a [[f64; 4]],
    /// boxes that are kept whole only where that cuts no box of `keep` more and adds no page
    pub prefer: &'a [[f64; 4]],
    /// with `lines` all that there is at all: a page without any of it is left out
    pub boxes: &'a [[f64; 4]],
    /// line pieces, each with how far it is painted to each side
    pub lines: &'a [([f64; 4], f64)],
    /// how much further than that every box and line is painted
    pub around: f64,
}

/// From and to of one page in one direction.
type Span = (f64, f64);

/// The rows of the pages and, row by row, their columns.
struct Grid {
    rows: Vec<Span>,
    columns: Vec<Vec<Span>>,
}

/// The pages of one direction: what a page holds, and how far one begins after the one before at most.
#[derive(Clone, Copy)]
pub(super) struct Lengths {
    pub content: f64,
    pub step: f64,
}

#[cfg(test)]
thread_local! {
    /// The turns of the loops of this thread, for the test that counts work.
    pub(super) static STEPS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

fn turn() {
    #[cfg(test)]
    STEPS.with(|steps| steps.set(steps.get() + 1));
}

/// The pages of `area` on `sheet` at `scale`. Without an `anchor` one page holds the area in the middle; several start at its
/// upper left corner and are cut where the fewest boxes of `on.keep` are cut, then into the fewest pages, then where the fewest
/// boxes of `on.prefer` are cut. With one, the pages are the fixed cells through it.
/// Pages with nothing on them are left out; rows and columns are those of the whole grid.
pub fn cut_pages(area: Area, sheet: Sheet, scale: Scale, anchor: Option<[f64; 2]>, overlap: bool, on: OnPaper) -> Result<Split, PaperError> {
    let over = if overlap { scale.units(OVERLAP_MM) } else { 0.0 };
    let [width, height] = sheet.content_mm().map(|mm| Lengths { content: scale.units(mm), step: scale.units(mm) - over });
    let [left, top, right, bottom] = area.edges();
    match anchor {
        Some(anchor) => {
            check_anchor(anchor)?;
            printed(&lattice([(left, right), (top, bottom)], [width, height], anchor)?, on)
        }
        None if right - left <= width.content + SLACK && bottom - top <= height.content + SLACK => {
            let [x, y] = centred_anchor(area, sheet, scale, overlap);
            Ok(one(x, y, width.content, height.content))
        }
        None => {
            // refused by length alone, before anything is made
            let (rows, columns) = (by_length(bottom - top, height), by_length(right - left, width));
            too_long(rows, columns)?;
            between([(left, right), (top, bottom)], [width, height], on)
        }
    }
}

fn one(x: f64, y: f64, width: f64, height: f64) -> Split {
    let page = Page {
        #[cfg(test)]
        number: 1,
        row: 0,
        column: 0,
        content: [x, y, x + width, y + height],
    };
    Split { rows: 1, columns: 1, pages: vec![page] }
}

/// How many pages a direction of this size needs at least.
fn by_length(size: f64, lengths: Lengths) -> f64 {
    if size <= lengths.content + SLACK {
        1.0
    } else {
        ((size - lengths.content - SLACK) / lengths.step).ceil() + 1.0
    }
}

fn too_long(rows: f64, columns: f64) -> Result<(), PaperError> {
    if rows > MAX_PAGES as f64 || columns > MAX_PAGES as f64 {
        return Err(PaperError::TooManyPages((rows * columns) as u64));
    }
    Ok(())
}

/// The fixed cells through `anchor`.
fn lattice([x, y]: [Span; 2], [width, height]: [Lengths; 2], anchor: [f64; 2]) -> Result<Grid, PaperError> {
    let (column0, columns) = cells(x.0, x.1, anchor[0], width.content, width.step);
    let (row0, rows) = cells(y.0, y.1, anchor[1], height.content, height.step);
    too_long(rows, columns)?;
    let fixed = |from: f64, first: f64, count: f64, lengths: Lengths| -> Vec<Span> { (0..count as usize).map(|i| from + (first + i as f64) * lengths.step).map(|at| (at, at + lengths.content)).collect() };
    let rows = fixed(anchor[1], row0, rows, height);
    let columns = vec![fixed(anchor[0], column0, columns, width); rows.len()];
    Ok(Grid { rows, columns })
}

/// The spans of the pages that begin at `starts`: each ends where the next begins (with what they share), the last one holds a
/// whole page.
fn spans(starts: &[f64], lengths: Lengths) -> Vec<Span> {
    let shared = lengths.content - lengths.step;
    let ends = starts.iter().skip(1).map(|next| next + shared).chain(starts.last().map(|last| last + lengths.content));
    starts.iter().copied().zip(ends).collect()
}

/// A grid on paper: its printed pages, and how many boxes of `keep` and of `prefer` are whole on none of them.
struct Printed {
    split: Result<Split, PaperError>,
    kept: usize,
    preferred: usize,
}

impl Printed {
    fn of(grid: &Grid, [keep, prefer]: [&[[f64; 4]]; 2], on: OnPaper) -> Printed {
        let split = printed(grid, on);
        let (kept, preferred) = split.as_ref().map_or((0, 0), |split| (parted(split, keep), parted(split, prefer)));
        Printed { split, kept, preferred }
    }

    fn pages(&self) -> usize {
        self.split.as_ref().map_or(0, |split| split.pages.len())
    }

    /// Smaller is better.
    fn rank(&self) -> (usize, usize, usize) {
        (self.kept, self.pages(), self.preferred)
    }

    /// Whether the boxes of `prefer` cost nothing here: it can be printed, and `plain`, made without them, cannot, or has no
    /// fewer boxes of `keep` in parts and no fewer pages.
    fn costs_no_more_than(&self, plain: &Printed) -> bool {
        self.split.is_ok() && (plain.split.is_err() || (self.kept <= plain.kept && self.pages() <= plain.pages()))
    }
}

/// How many of `boxes` are whole on no page.
fn parted(split: &Split, boxes: &[[f64; 4]]) -> usize {
    let holds = |&[left, top, right, bottom]: &[f64; 4], b: &[f64; 4]| {
        turn();
        left <= b[0] + SLACK && top <= b[1] + SLACK && right >= b[2] - SLACK && bottom >= b[3] - SLACK
    };
    boxes.iter().filter(|b| !split.pages.iter().any(|page| holds(&page.content, b))).count()
}

/// The pages between the boxes. A grid made with the boxes of `prefer` is taken only where it cuts no more boxes of `keep` and
/// has no more pages than the one made without them; of those the best one, and else that one.
fn between(area: [Span; 2], lengths: [Lengths; 2], on: OnPaper) -> Result<Split, PaperError> {
    let [keep, prefer] = [on.keep, on.prefer].map(|boxes| boxes.iter().copied().filter(usable).collect::<Vec<_>>());
    let on_paper = |grid: Grid| Printed::of(&grid, [&keep, &prefer], on);
    let mut with = grids(area, lengths, &keep, &prefer).into_iter().map(on_paper);
    let best = if prefer.is_empty() {
        with.next()
    } else {
        grids(area, lengths, &keep, &[]).pop().map(|grid| {
            let plain = on_paper(grid);
            // of equal ones the first: shared columns before columns of each row
            match with.filter(|one| one.costs_no_more_than(&plain)).min_by_key(Printed::rank) {
                Some(better) if plain.split.is_err() || better.rank() <= plain.rank() => better,
                _ => plain,
            }
        })
    };
    best.map_or(Err(PaperError::Empty), |best| best.split)
}

/// Rows over all boxes, then the ways to cut columns: one set of columns for all rows when that cuts no box of `keep`, and
/// columns of each row's own when the shared ones cut any box. Without `prefer` that is exactly one of the two.
fn grids([x, y]: [Span; 2], [width, height]: [Lengths; 2], keep: &[[f64; 4]], prefer: &[[f64; 4]]) -> Vec<Grid> {
    let down = |boxes: &[[f64; 4]]| -> Vec<Span> { boxes.iter().map(|b| (b[1], b[3])).collect() };
    let across = |boxes: &[[f64; 4]]| -> Vec<Span> { boxes.iter().map(|b| (b[0], b[2])).collect() };
    let rows = spans(&cut(y, height, &down(keep), &down(prefer)).0, height);
    let (shared, kept, preferred) = cut(x, width, &across(keep), &across(prefer));
    let mut all = Vec::new();
    if kept == 0 {
        all.push(Grid { rows: rows.clone(), columns: vec![spans(&shared, width); rows.len()] });
    }
    if kept > 0 || preferred > 0 {
        let in_each = in_rows(&rows, keep).into_iter().zip(in_rows(&rows, prefer));
        let columns = in_each.map(|(keep, prefer)| spans(&cut(x, width, &keep, &prefer).0, width)).collect();
        all.push(Grid { rows, columns });
    }
    all
}

/// For each row, what the boxes that lie in it take across.
fn in_rows(rows: &[Span], boxes: &[[f64; 4]]) -> Vec<Vec<Span>> {
    let mut in_row: Vec<Vec<Span>> = vec![Vec::new(); rows.len()];
    for b in boxes {
        let (first, after) = touched(rows, (b[1], b[3]));
        for row in &mut in_row[first..after] {
            turn();
            row.push((b[0], b[2]));
        }
    }
    in_row
}

fn usable(b: &[f64; 4]) -> bool {
    in_range(b) && b[0] <= b[2] && b[1] <= b[3]
}

fn in_range(values: &[f64; 4]) -> bool {
    values.iter().all(|v| (-MAX_COORD..=MAX_COORD).contains(v))
}

/// A width as it counts: nothing for what is no number or below zero.
fn width_of(wide: f64) -> f64 {
    if wide > 0.0 {
        wide.min(MAX_COORD)
    } else {
        0.0
    }
}

/// The boxes that count in one direction, as their sorted starts and ends: a place lies inside as many of them as have started
/// and not ended.
struct Cover {
    starts: Vec<f64>,
    ends: Vec<f64>,
}

impl Cover {
    /// Boxes longer than `step` are cut anyway and count for nothing.
    fn new(boxes: &[Span], step: f64) -> Cover {
        let counted: Vec<Span> = boxes.iter().copied().filter(|(a, b)| b - a <= step + SLACK && b - a > 2.0 * SLACK).collect();
        let mut starts: Vec<f64> = counted.iter().map(|(a, _)| a + SLACK).collect();
        let mut ends: Vec<f64> = counted.iter().map(|(_, b)| b - SLACK).collect();
        starts.sort_by(f64::total_cmp);
        ends.sort_by(f64::total_cmp);
        Cover { starts, ends }
    }

    fn at(&self, place: f64) -> usize {
        turn();
        self.starts.partition_point(|a| *a < place) - self.ends.partition_point(|b| *b <= place)
    }

    /// Where the boxes begin and end.
    fn edges(&self) -> impl Iterator<Item = f64> + '_ {
        self.starts.iter().map(|a| a - SLACK).chain(self.ends.iter().map(|b| b + SLACK))
    }
}

/// `lo`, the places strictly inside, `hi`: sorted and without doubles.
fn sorted_between((lo, hi): Span, places: impl Iterator<Item = f64>) -> Vec<f64> {
    let mut all: Vec<f64> = places.filter(|p| *p > lo + SLACK && *p < hi - SLACK).collect();
    all.push(lo);
    all.sort_by(f64::total_cmp);
    all.dedup_by(|a, b| (*a - *b).abs() <= SLACK);
    all.push(hi);
    all
}

/// Where the pages of one direction begin, and how many boxes of `keep` and of `prefer` these places cut.
pub(super) fn cut(of: Span, lengths: Lengths, keep: &[Span], prefer: &[Span]) -> (Vec<f64>, usize, usize) {
    let (lo, hi) = of;
    if hi - lo <= lengths.content + SLACK {
        return (vec![lo], 0, 0);
    }
    let covers = [Cover::new(keep, lengths.step), Cover::new(prefer, lengths.step)];
    let grid = (1_u32..).map(|k| lo + f64::from(k) * lengths.step / 8.0).take_while(|p| *p < hi - SLACK);
    let places = sorted_between(of, covers.iter().flat_map(Cover::edges).chain(grid));
    let (mut starts, kept, preferred) = choose(&places, &covers, lengths);
    centre(&mut starts, of, &covers, lengths);
    (starts, kept, preferred)
}

/// How many boxes of `keep` and of `prefer` a cut at `place` goes through.
fn counted([keep, prefer]: &[Cover; 2], place: f64) -> (usize, usize) {
    (keep.at(place), prefer.at(place))
}

/// The places to cut at, out of `places` (the first and the last are the ends): the fewest boxes of `keep` cut, then the fewest
/// pages, then the fewest boxes of `prefer` cut, then as far on as can be. The window of the places that a page can begin at
/// keeps its best in a queue.
fn choose(places: &[f64], covers: &[Cover; 2], lengths: Lengths) -> (Vec<f64>, usize, usize) {
    let end = places.len() - 1;
    // (boxes of `keep` cut, pages before, boxes of `prefer` cut, the place before)
    let mut best: Vec<(usize, usize, usize, usize)> = vec![(0, 0, 0, 0); end];
    let mut window: VecDeque<usize> = VecDeque::new();
    let key = |best: &[(usize, usize, usize, usize)], i: usize| (best[i].0, best[i].1, best[i].2);
    for j in 1..end {
        while window.back().is_some_and(|&i| key(&best, i) >= key(&best, j - 1)) {
            turn();
            window.pop_back();
        }
        window.push_back(j - 1);
        while window.front().is_some_and(|&i| places[j] - places[i] > lengths.step + SLACK) {
            turn();
            window.pop_front();
        }
        let from = window.front().copied().unwrap_or(j - 1);
        turn();
        let (kept, preferred) = counted(covers, places[j]);
        best[j] = (best[from].0 + kept, best[from].1 + 1, best[from].2 + preferred, from);
    }
    // the last page holds a whole page
    let mut from = end - 1;
    for i in (0..end).rev().take_while(|&i| places[end] - places[i] <= lengths.content + SLACK) {
        turn();
        if key(&best, i) < key(&best, from) {
            from = i;
        }
    }
    let (kept, preferred) = (best[from].0, best[from].2);
    let mut starts = Vec::new();
    while from > 0 {
        turn();
        starts.push(places[from]);
        from = best[from].3;
    }
    starts.push(places[0]);
    starts.reverse();
    (starts, kept, preferred)
}

/// Moves each cut into the middle of the free room around it, as far as the page lengths allow and never to where more is cut.
fn centre(starts: &mut [f64], of: Span, covers: &[Cover; 2], lengths: Lengths) {
    let edges = sorted_between(of, covers.iter().flat_map(Cover::edges));
    for k in 1..starts.len() {
        turn();
        let (at, before) = (starts[k], starts[k - 1]);
        let (next, after) = starts.get(k + 1).map_or((of.1, lengths.content), |next| (*next, lengths.step));
        let (least, most) = (before.max(next - after), next.min(before + lengths.step));
        let here = counted(covers, at);
        let i = edges.partition_point(|e| *e < at - SLACK);
        // the stretch that ends here, and the one that begins here when the cut is on an edge
        let on_edge = edges.get(i).is_some_and(|e| (e - at).abs() <= SLACK);
        let sides = [(i.checked_sub(1), true), (Some(i), on_edge)];
        let room = sides
            .into_iter()
            .filter_map(|(from, there)| from.filter(|_| there))
            .filter_map(|from| Some((*edges.get(from)?, *edges.get(from + 1)?)))
            .map(|(a, b)| (counted(covers, (a + b) / 2.0), a, b))
            .filter(|(covered, ..)| *covered <= here)
            .min_by(|x, y| x.0.cmp(&y.0).then((y.2 - y.1).total_cmp(&(x.2 - x.1))));
        if let Some((_, a, b)) = room {
            let (low, high) = (a.max(least), b.min(most));
            if low <= high {
                starts[k] = ((a + b) / 2.0).clamp(low, high);
            }
        }
    }
}

/// The first and the one after the last span that `of` lies on; touching only an edge is not lying on it. Spans go on in order.
fn touched(spans: &[Span], (from, to): Span) -> (usize, usize) {
    // a box without a size in one direction still lies somewhere
    let (from, to) = if to - from <= 2.0 * SLACK { (from - 2.0 * SLACK, to + 2.0 * SLACK) } else { (from, to) };
    let first = spans.partition_point(|s| s.1 <= from + SLACK);
    (first, spans.partition_point(|s| s.0 < to - SLACK).max(first))
}

/// For each row, how many things begin and end at each column: a running sum says which cells have something.
struct Marks<'a> {
    grid: &'a Grid,
    changes: Vec<Vec<i32>>,
}

impl Marks<'_> {
    fn add(&mut self, row: usize, across: Span) {
        turn();
        let (first, after) = touched(&self.grid.columns[row], across);
        if first < after {
            self.changes[row][first] += 1;
            self.changes[row][after] -= 1;
        }
    }

    fn box_at(&mut self, b: &[f64; 4]) {
        let (first, after) = touched(&self.grid.rows, (b[1], b[3]));
        for row in first..after {
            self.add(row, (b[0], b[2]));
        }
    }

    /// Only the cells the line crosses, `wide` to each side of it: in each row it reaches, what of it lies within that of the
    /// row's edges.
    fn line(&mut self, &[x1, y1, x2, y2]: &[f64; 4], wide: f64) {
        let (first, after) = touched(&self.grid.rows, (y1.min(y2) - wide, y1.max(y2) + wide));
        for row in first..after {
            let (top, bottom) = self.grid.rows[row];
            let at = |y: f64| if (y2 - y1).abs() <= SLACK { None } else { Some(x1 + ((y - y1) / (y2 - y1)).clamp(0.0, 1.0) * (x2 - x1)) };
            let (a, b) = (at(top - wide).unwrap_or(x1), at(bottom + wide).unwrap_or(x2));
            self.add(row, (a.min(b) - wide, a.max(b) + wide));
        }
    }
}

/// The cells of the grid that have something on them, in reading order.
fn printed(grid: &Grid, on: OnPaper) -> Result<Split, PaperError> {
    let mut marks = Marks { grid, changes: grid.columns.iter().map(|c| vec![0; c.len() + 1]).collect() };
    let around = width_of(on.around);
    on.boxes.iter().filter(|b| usable(b)).for_each(|&[l, t, r, b]| marks.box_at(&[l - around, t - around, r + around, b + around]));
    on.lines.iter().filter(|(ends, _)| in_range(ends)).for_each(|(ends, wide)| marks.line(ends, width_of(*wide) + around));
    let mut pages = Vec::new();
    let mut count = 0_u64;
    for (row, (&(top, bottom), columns)) in grid.rows.iter().zip(&grid.columns).enumerate() {
        let mut here = 0;
        for (column, (&(left, right), change)) in columns.iter().zip(&marks.changes[row]).enumerate() {
            turn();
            here += change;
            if here <= 0 {
                continue;
            }
            count += 1;
            if count <= MAX_PAGES {
                pages.push(Page {
                    #[cfg(test)]
                    number: pages.len() + 1,
                    row,
                    column,
                    content: [left, top, right, bottom],
                });
            }
        }
    }
    match count {
        0 => Err(PaperError::Empty),
        _ if count > MAX_PAGES => Err(PaperError::TooManyPages(count)),
        _ => Ok(Split { rows: grid.rows.len(), columns: grid.columns.iter().map(Vec::len).max().unwrap_or(0), pages }),
    }
}
