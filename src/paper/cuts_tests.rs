use super::cuts::*;
use super::geometry::*;

const SHEET: Sheet = Sheet { format: Format::A4, landscape: false };
/// The content of an upright A4 sheet at 100 %, in units.
const WIDE: f64 = 190.0 * 96.0 / 25.4;
const HIGH: f64 = 277.0 * 96.0 / 25.4;
/// 10 mm in units at 100 %.
const GLUE: f64 = 10.0 * 96.0 / 25.4;

fn at_100() -> Scale {
    Scale::percent(100.0).unwrap()
}

/// The pages of `area` with `keep` not to be cut and `marks` all there is.
fn of(area: [f64; 4], keep: &[[f64; 4]], boxes: &[[f64; 4]], lines: &[[f64; 4]]) -> Result<Split, PaperError> {
    let lines: Vec<([f64; 4], f64)> = lines.iter().map(|&ends| (ends, 0.0)).collect();
    cut_pages(Area::of(Some(area))?, SHEET, at_100(), None, false, OnPaper { keep, prefer: &[], boxes, lines: &lines, around: 0.0 })
}

/// The pages with `boxes` both kept whole and all there is.
fn pages(area: [f64; 4], boxes: &[[f64; 4]]) -> Split {
    of(area, boxes, boxes, &[]).unwrap()
}

/// Whether one page holds all of `b`.
fn whole(split: &Split, b: [f64; 4]) -> bool {
    split.pages.iter().any(|p| p.content[0] <= b[0] && p.content[1] <= b[1] && p.content[2] >= b[2] && p.content[3] >= b[3])
}

fn places(split: &Split) -> Vec<(usize, usize)> {
    split.pages.iter().map(|p| (p.row, p.column)).collect()
}

/// A box that lies across the edge that fixed cells from the left would have.
const ON_EDGE: [f64; 4] = [WIDE - 20.0, 100.0, WIDE + 40.0, 140.0];

// spec: DRAW-075
#[test]
fn draw_075_a_box_on_todays_edge_is_not_cut() {
    let split = pages([0.0, 0.0, 1300.0, 500.0], &[ON_EDGE, [10.0, 10.0, 50.0, 50.0], [1200.0, 10.0, 1250.0, 50.0]]);
    assert_eq!(split.pages.len(), 2);
    assert!(whole(&split, ON_EDGE), "{split:?}");
    assert_eq!(split.pages[0].content[0], 0.0, "the drawing starts at the upper left margin");
    assert_eq!(split.pages[0].content[2], split.pages[1].content[0], "no gap and nothing twice");
    // the cut is in the middle of the free room, not at the edge of a box
    let cut = split.pages[1].content[0];
    assert!(cut - 50.0 > 100.0 && ON_EDGE[0] - cut > 100.0, "{cut}");
}

// spec: DRAW-075
#[test]
fn draw_075_a_group_is_kept_whole_and_a_group_larger_than_a_page_falls_back_to_its_members() {
    let members = [[600.0, 10.0, 660.0, 50.0], [760.0, 10.0, 820.0, 50.0]];
    let group = [600.0, 10.0, 820.0, 50.0];
    let split = pages([0.0, 0.0, 1300.0, 500.0], &[members[0], members[1], group]);
    assert!(whole(&split, group), "{split:?}");
    // a group wider than a page is cut between its members
    let members = [[10.0, 10.0, 60.0, 50.0], [WIDE - 20.0, 10.0, WIDE + 40.0, 50.0], [1250.0, 10.0, 1290.0, 50.0]];
    let split = pages([0.0, 0.0, 1300.0, 500.0], &[members[0], members[1], members[2], [10.0, 10.0, 1290.0, 50.0]]);
    assert!(members.iter().all(|m| whole(&split, *m)), "{split:?}");
}

// spec: DRAW-075
#[test]
fn draw_075_a_box_wider_than_a_page_is_cut_and_its_neighbours_are_not() {
    let wide = [0.0, 0.0, 2000.0, 40.0];
    let near = [WIDE - 20.0, 100.0, WIDE + 40.0, 140.0];
    let split = pages([0.0, 0.0, 2000.0, 500.0], &[wide, near]);
    assert!(!whole(&split, wide) && whole(&split, near), "{split:?}");
    assert_eq!(split.pages.len(), 3, "and no more pages than the length needs");
}

// spec: DRAW-075
#[test]
fn draw_075_without_a_free_place_the_fewest_boxes_are_cut() {
    // boxes that overlap all along: only at 690 does a cut go through no more than one
    let boxes: Vec<(f64, f64)> = vec![(0.0, 500.0), (400.0, 720.0), (690.0, 1200.0), (100.0, 690.0), (710.0, 1400.0)];
    let lengths = Lengths { content: 720.0, step: 720.0 };
    let (starts, hits, _) = cut((0.0, 1400.0), lengths, &boxes, &[]);
    let inside = |c: f64| boxes.iter().filter(|(a, b)| *a < c - 1e-6 && c + 1e-6 < *b).count();
    assert_eq!(starts.len(), 2, "{starts:?}");
    assert_eq!((hits, inside(starts[1])), (1, 1), "{starts:?}");
}

// spec: DRAW-075
#[test]
fn draw_075_the_rows_share_the_columns_that_cut_nothing_and_else_have_their_own() {
    let lower = HIGH + 200.0;
    let area = [0.0, 0.0, 1300.0, lower + 200.0];
    // one place is free in both rows
    let free = [[600.0, 10.0, 660.0, 50.0], [640.0, lower, 690.0, lower + 40.0], [1200.0, 10.0, 1250.0, 50.0], [1210.0, lower, 1260.0, lower + 40.0]];
    let split = pages(area, &free);
    let second: Vec<f64> = split.pages.iter().filter(|p| p.column == 1).map(|p| p.content[0]).collect();
    assert_eq!(second.len(), 2);
    assert_eq!(second[0], second[1]);
    // the rows together leave no free place: each row is cut for itself
    let upper: Vec<[f64; 4]> = vec![[0.0, 10.0, 560.0, 50.0], [600.0, 10.0, 1100.0, 50.0]];
    let lower: Vec<[f64; 4]> = vec![[0.0, lower, 300.0, lower + 40.0], [330.0, lower, 700.0, lower + 40.0], [750.0, lower, 1300.0, lower + 40.0]];
    let boxes: Vec<[f64; 4]> = upper.iter().chain(&lower).copied().collect();
    let split = pages(area, &boxes);
    assert!(boxes.iter().all(|b| whole(&split, *b)), "{split:?}");
    let second: Vec<f64> = split.pages.iter().filter(|p| p.column == 1).map(|p| p.content[0]).collect();
    assert_ne!(second[0], second[1], "{split:?}");
}

// spec: DRAW-075
#[test]
fn draw_075_every_point_lies_on_one_page_and_no_page_is_larger_than_the_sheet() {
    let area = [-30.0, -40.0, 2300.0, 2500.0];
    let boxes: Vec<[f64; 4]> = (0..60).map(|n| [f64::from(n % 8) * 280.0, f64::from(n / 8) * 300.0, f64::from(n % 8) * 280.0 + 90.0, f64::from(n / 8) * 300.0 + 60.0]).collect();
    // everything is marked, so no page is left out
    for overlap in [false, true] {
        let on = OnPaper { keep: &boxes, prefer: &[], boxes: &[area], lines: &[], around: 0.0 };
        let split = cut_pages(Area::of(Some(area)).unwrap(), SHEET, at_100(), None, overlap, on).unwrap();
        let over = if overlap { GLUE } else { 0.0 };
        for p in &split.pages {
            let [l, t, r, b] = p.content;
            assert!(r - l <= WIDE + 1e-6 && b - t <= HIGH + 1e-6, "{p:?}");
        }
        // what is a page's own goes to where its neighbours begin
        let next = |row: usize, column: usize| split.pages.iter().find(|q| (q.row, q.column) == (row, column)).map(|q| q.content);
        let own: Vec<[f64; 4]> = split.pages.iter().map(|p| [p.content[0], p.content[1], next(p.row, p.column + 1).map_or(p.content[2], |n| n[0]), next(p.row + 1, p.column).map_or(p.content[3], |n| n[1])]).collect();
        let mut x = area[0] + 0.5;
        while x < area[2] {
            let mut y = area[1] + 0.5;
            while y < area[3] {
                assert_eq!(own.iter().filter(|[l, t, r, b]| *l <= x && x < *r && *t <= y && y < *b).count(), 1, "{x} {y}: {own:?}");
                y += 37.0;
            }
            x += 37.0;
        }
        // with the strip for gluing, neighbours share exactly it
        let (a, b) = (split.pages[0].content, split.pages[1].content);
        assert!((a[2] - b[0] - over).abs() < 1e-6, "{overlap}: {a:?} {b:?}");
    }
}

// spec: DRAW-075
#[test]
fn draw_075_an_empty_page_is_left_out_and_the_numbering_jumps() {
    let split = pages([0.0, 0.0, 2100.0, 500.0], &[[10.0, 10.0, 60.0, 60.0], [2000.0, 10.0, 2060.0, 60.0]]);
    assert_eq!(places(&split), [(0, 0), (0, 2)]);
    assert_eq!((split.rows, split.columns), (1, 3));
    // also with fixed cells
    let boxes = [[10.0, 10.0, 60.0, 60.0], [2000.0, 10.0, 2060.0, 60.0]];
    let on = OnPaper { keep: &[], prefer: &[], boxes: &boxes, lines: &[], around: 0.0 };
    let split = cut_pages(Area::of(Some([0.0, 0.0, 2100.0, 500.0])).unwrap(), SHEET, at_100(), Some([0.0, 0.0]), false, on).unwrap();
    assert_eq!(places(&split), [(0, 0), (0, 2)]);
}

// spec: DRAW-075
#[test]
fn draw_075_a_line_alone_keeps_its_page_and_a_slanting_one_only_the_pages_it_crosses() {
    let area = [0.0, 0.0, 2100.0, 3100.0];
    let line = |lines: &[[f64; 4]]| places(&of(area, &[], &[], lines).unwrap());
    assert_eq!(line(&[[900.0, 100.0, 900.0, 100.0]]), [(0, 1)], "a single point");
    assert_eq!(line(&[[900.0, 100.0, 1000.0, 100.0]]), [(0, 1)]);
    assert_eq!(line(&[[0.0, 0.0, 2100.0, 3100.0]]), [(0, 0), (1, 0), (1, 1), (1, 2), (2, 2)], "not the nine cells of its box");
}

// spec: DRAW-075
#[test]
fn draw_075_what_fits_one_page_is_one_page_as_before() {
    for overlap in [false, true] {
        let area = Area::of(Some([3.0, 5.0, 303.0, 205.0])).unwrap();
        let on = OnPaper { keep: &[], prefer: &[], boxes: &[[10.0, 10.0, 20.0, 20.0]], lines: &[], around: 0.0 };
        let now = cut_pages(area, SHEET, at_100(), None, overlap, on).unwrap();
        let before = split(area, SHEET, at_100(), centred_anchor(area, SHEET, at_100(), overlap), overlap).unwrap();
        assert_eq!(now.pages.len(), 1);
        for (a, b) in now.pages[0].content.iter().zip(before.pages[0].content) {
            assert!((a - b).abs() < 1e-6, "{now:?} {before:?}");
        }
    }
}

// spec: DRAW-075
#[test]
fn draw_075_the_order_of_the_boxes_changes_nothing() {
    let mut boxes: Vec<[f64; 4]> = (0..40).map(|n| [f64::from(n) * 71.0, f64::from(n % 5) * 400.0, f64::from(n) * 71.0 + 130.0, f64::from(n % 5) * 400.0 + 80.0]).collect();
    let area = [0.0, 0.0, 3000.0, 1900.0];
    let first = pages(area, &boxes);
    boxes.reverse();
    assert_eq!(pages(area, &boxes), first);
    boxes.rotate_left(13);
    assert_eq!(pages(area, &boxes), first);
}

// spec: DRAW-075, DRAW-047
#[test]
fn draw_075_hostile_numbers_are_left_out() {
    let good = [[10.0, 10.0, 60.0, 60.0], [2000.0, 10.0, 2060.0, 60.0]];
    let bad = [[f64::NAN, 0.0, 10.0, 10.0], [0.0, 0.0, f64::INFINITY, 10.0], [700.0, 0.0, 600.0, 10.0], [-2e7, 0.0, 2e7, 10.0]];
    let area = [0.0, 0.0, 2100.0, 500.0];
    let with: Vec<[f64; 4]> = good.iter().chain(&bad).copied().collect();
    assert_eq!(of(area, &with, &with, &[bad[0], bad[1], bad[3]]), of(area, &good, &good, &[]));
    assert_eq!(of([0.0, 0.0, f64::NAN, 1.0], &[], &[], &[]), Err(PaperError::Number));
    assert_eq!(of(area, &bad, &bad, &[]), Err(PaperError::Empty));
    assert_eq!(cut_pages(Area::of(Some(area)).unwrap(), SHEET, at_100(), Some([f64::NAN, 0.0]), false, OnPaper { keep: &[], prefer: &[], boxes: &good, lines: &[], around: 0.0 }), Err(PaperError::Number));
}

// spec: DRAW-075
#[test]
fn draw_075_too_many_pages_are_refused_before_anything_is_made_and_by_what_is_printed() {
    let far = [-MAX_COORD, -MAX_COORD, MAX_COORD, MAX_COORD];
    assert!(matches!(of(far, &[], &[], &[]), Err(PaperError::TooManyPages(n)) if n > 100_000_000), "by length");
    // 120 cells with something on each
    let area = [0.0, 0.0, 12.0 * WIDE - 1.0, 10.0 * HIGH - 1.0];
    assert_eq!(of(area, &[], &[area], &[]), Err(PaperError::TooManyPages(120)));
    // the same size with little on it is printed
    assert_eq!(of(area, &[], &[[0.0, 0.0, 10.0, 10.0]], &[]).map(|s| s.pages.len()), Ok(1));
}

/// The fewest boxes cut and then the fewest pages, by trying every whole number.
fn slow(hi: usize, lengths: Lengths, keep: &[(f64, f64)], prefer: &[(f64, f64)]) -> (usize, usize, usize) {
    let inside = |boxes: &[(f64, f64)], c: usize| boxes.iter().filter(|(a, b)| b - a <= lengths.step && *a < c as f64 && (c as f64) < *b).count();
    let mut best = vec![(usize::MAX, usize::MAX, usize::MAX); hi];
    best[0] = (0, 1, 0);
    for c in 1..hi {
        for from in c.saturating_sub(lengths.step as usize)..c {
            if best[from].0 != usize::MAX {
                best[c] = best[c].min((best[from].0 + inside(keep, c), best[from].1 + 1, best[from].2 + inside(prefer, c)));
            }
        }
    }
    (0..hi).filter(|c| (hi - c) as f64 <= lengths.content && best[*c].0 != usize::MAX).map(|c| best[c]).min().unwrap()
}

// spec: DRAW-075
#[test]
fn draw_075_the_cuts_are_as_good_as_a_slow_search_finds_them() {
    let mut seed = 0x9e37_79b9_u64;
    let mut random = move |below: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % below
    };
    for round in 0..2000 {
        // whole numbers, and a step of 8: the grid of the cuts has every whole number
        let lengths = Lengths { content: 8.0 + (round % 3) as f64, step: 8.0 };
        let hi = 12 + random(40) as usize;
        let mut boxes = |most: u64| -> Vec<(f64, f64)> {
            (0..random(most))
                .map(|_| {
                    let from = random(hi as u64);
                    (from as f64, (from + 1 + random(11)) as f64)
                })
                .collect()
        };
        let (keep, prefer) = (boxes(12), boxes(8));
        let (starts, hits, preferred) = cut((0.0, hi as f64), lengths, &keep, &prefer);
        assert_eq!((hits, starts.len(), preferred), slow(hi, lengths, &keep, &prefer), "{round}: {hi} {keep:?} {prefer:?} {starts:?}");
        // the cuts moved into the free room cut no more than that, and keep the lengths
        let inside = |boxes: &[(f64, f64)], c: f64| boxes.iter().filter(|(a, b)| b - a <= lengths.step && *a + 1e-6 < c && c < *b - 1e-6).count();
        let moved = starts[1..].iter().fold((0, 0), |(k, p), c| (k + inside(&keep, *c), p + inside(&prefer, *c)));
        assert!(moved <= (hits, preferred), "{round}: {starts:?}");
        assert!(starts.windows(2).all(|w| w[1] > w[0] && w[1] - w[0] <= lengths.step + 1e-6), "{round}: {starts:?}");
        assert!(hi as f64 - starts[starts.len() - 1] <= lengths.content + 1e-6, "{round}: {starts:?}");
    }
}

// spec: DRAW-075, DEV-130
#[test]
fn draw_075_the_work_grows_as_the_number_of_boxes_does() {
    let work = |n: u32| {
        // ten pages across and nine down, a heap of boxes on each, every edge in a place of its own
        let boxes: Vec<[f64; 4]> = (0..n)
            .map(|i| {
                let [x, y] = [f64::from(i % 10) * 700.0, f64::from(i % 9) * 1000.0].map(|at| at + f64::from(i) * 0.005);
                [x, y, x + 30.0, y + 20.0]
            })
            .collect();
        STEPS.with(|steps| steps.set(0));
        pages([0.0, 0.0, 7100.0, 9100.0], &boxes);
        STEPS.with(|steps| steps.get())
    };
    let (once, twice) = (work(8_000), work(16_000));
    assert!(once > 8_000 && twice < once * 5 / 2, "{once} {twice}");
}

// spec: DRAW-075
#[test]
fn draw_075_a_line_keeps_the_pages_its_width_reaches_and_no_page_far_from_it() {
    let printed = |ends: [f64; 4], wide: f64, around: f64| {
        let area = Area::of(Some([0.0, 0.0, 2100.0, 3100.0])).unwrap();
        places(&cut_pages(area, SHEET, at_100(), Some([0.0, 0.0]), false, OnPaper { keep: &[], prefer: &[], boxes: &[], lines: &[(ends, wide)], around }).unwrap())
    };
    // 18 units left of the second column and 7 above the second row
    let near = [700.0, 1040.0, 700.0, 1040.0];
    assert_eq!(printed(near, 0.0, 0.0), [(0, 0)]);
    assert_eq!(printed(near, 10.0, 0.0), [(0, 0), (1, 0)]);
    assert_eq!(printed(near, 30.0, 0.0), [(0, 0), (0, 1), (1, 0), (1, 1)]);
    assert_eq!(printed(near, 0.0, 30.0), printed(near, 30.0, 0.0), "what all marks reach counts as well");
    // the diagonal passes a corner: a little width adds the page there and none further off
    let slanting = [0.0, 0.0, 2100.0, 3100.0];
    let thin = [(0, 0), (1, 0), (1, 1), (2, 1), (2, 2)];
    assert_eq!(printed(slanting, 0.0, 0.0), thin);
    assert_eq!(printed(slanting, 10.0, 0.0), [(0, 0), (0, 1), (1, 0), (1, 1), (2, 1), (2, 2)]);
    // a width that is no number counts for nothing
    assert_eq!(printed(slanting, f64::NAN, -5.0), thin);
}

// spec: DRAW-075
#[test]
fn draw_075_the_work_grows_as_the_number_of_wide_lines_does() {
    let area = Area::of(Some([0.0, 0.0, 2100.0, 3100.0])).unwrap();
    let steps = |lines: usize| {
        let lines: Vec<([f64; 4], f64)> = (0..lines).map(|i| ([(i % 2000) as f64, 100.0, (i % 2000) as f64, 2000.0], 20.0)).collect();
        STEPS.with(|steps| steps.set(0));
        cut_pages(area, SHEET, at_100(), Some([0.0, 0.0]), false, OnPaper { keep: &[], prefer: &[], boxes: &[], lines: &lines, around: 1.0 }).unwrap();
        STEPS.with(std::cell::Cell::get)
    };
    let (once, twice) = (steps(5_000), steps(10_000));
    assert!(twice < once * 5 / 2, "{once} then {twice}");
}

/// The pages with `keep` not to be cut, `prefer` avoided where that costs nothing, and `marks` painted besides both.
fn avoiding(area: [f64; 4], keep: &[[f64; 4]], prefer: &[[f64; 4]], marks: &[[f64; 4]]) -> Split {
    let boxes = [keep, prefer, marks].concat();
    cut_pages(Area::of(Some(area)).unwrap(), SHEET, at_100(), None, false, OnPaper { keep, prefer, boxes: &boxes, lines: &[], around: 0.0 }).unwrap()
}

// spec: DRAW-075
#[test]
fn draw_075_a_kept_box_stays_whole_before_two_preferred_ones() {
    // the cut can be from 582 to 718: left of 660 it goes through the kept box, right of it through both preferred ones
    let kept = [570.0, 10.0, 660.0, 50.0];
    let prefer = [[655.0, 100.0, 740.0, 140.0], [657.0, 200.0, 730.0, 240.0]];
    let split = avoiding([0.0, 0.0, 1300.0, 500.0], &[kept], &prefer, &[[10.0, 10.0, 50.0, 50.0], [1250.0, 10.0, 1300.0, 50.0]]);
    assert!(whole(&split, kept), "{split:?}");
    assert!(prefer.iter().all(|b| !whole(&split, *b)), "{split:?}");
    assert_eq!(split.pages.len(), 2);
}

// spec: DRAW-075
#[test]
fn draw_075_a_preferred_box_that_only_one_more_page_could_save_is_cut() {
    // two pages hold 1400 only with the cut from 682 to 718
    let head = [670.0, 10.0, 730.0, 50.0];
    let split = avoiding([0.0, 0.0, 1400.0, 500.0], &[], &[head], &[[10.0, 10.0, 50.0, 50.0], [1350.0, 10.0, 1400.0, 50.0]]);
    assert_eq!(split.pages.len(), 2, "{split:?}");
    assert!(!whole(&split, head), "{split:?}");
    let lengths = Lengths { content: 718.0, step: 718.0 };
    let (starts, kept, preferred) = cut((0.0, 1400.0), lengths, &[], &[(670.0, 730.0)]);
    assert_eq!((starts.len(), kept, preferred), (2, 0, 1), "{starts:?}");
}

// spec: DRAW-075
#[test]
fn draw_075_a_cut_in_a_wide_free_room_is_not_centred_into_a_preferred_box() {
    // the middle of the room that a cut can be in is 650
    let head = [630.0, 10.0, 670.0, 50.0];
    let split = avoiding([0.0, 0.0, 1300.0, 500.0], &[], &[head], &[[10.0, 10.0, 50.0, 50.0], [1250.0, 10.0, 1300.0, 50.0]]);
    assert_eq!(split.pages.len(), 2);
    assert!(whole(&split, head), "{split:?}");
}

// spec: DRAW-075
#[test]
fn draw_075_a_preferred_box_never_adds_a_page_by_filling_an_empty_one() {
    let lower = HIGH + 200.0;
    // shared columns that keep the head whole would cut through what is painted in the lower row, left of 650, and
    // print it on a second page
    let head = [620.0, 10.0, 730.0, 50.0];
    let marks = [[10.0, 10.0, 50.0, 50.0], [560.0, lower, 645.0, lower + 40.0]];
    let split = avoiding([0.0, 0.0, 1300.0, lower + 200.0], &[], &[head], &marks);
    assert_eq!(places(&split), [(0, 0), (0, 1), (1, 0)], "{split:?}");
    assert!(!whole(&split, head), "{split:?}");
}

// spec: DRAW-075
#[test]
fn draw_075_rows_have_their_own_columns_for_a_preferred_box_only_where_that_adds_no_page() {
    let lower = HIGH + 200.0;
    let area = [0.0, 0.0, 1300.0, lower + 200.0];
    // no column for both rows leaves all heads whole: the upper row's cover the left and the right, the lower row's one
    // the far left
    let heads = [[595.0, 10.0, 730.0, 50.0], [680.0, 100.0, 690.0, 140.0], [560.0, lower, 600.0, lower + 40.0]];
    let left = [10.0, 10.0, 50.0, 50.0];
    let split = avoiding(area, &[], &heads, &[left]);
    assert!(heads.iter().all(|h| whole(&split, *h)), "{split:?}");
    assert_eq!(places(&split), [(0, 0), (0, 1), (1, 0)]);
    // a third row with something painted left of 650: columns of its own would be cut there and print it on two pages
    let third = lower + HIGH + 100.0;
    let marks = [left, [640.0, third, 660.0, third + 40.0]];
    let split = avoiding([0.0, 0.0, 1300.0, third + 200.0], &[], &heads, &marks);
    assert_eq!(places(&split), [(0, 0), (0, 1), (1, 0), (2, 0)], "{split:?}");
    assert!(!whole(&split, heads[0]), "{split:?}");
}

// spec: DRAW-075
#[test]
fn draw_075_preferred_boxes_never_cut_a_kept_box_more_and_never_add_a_page() {
    let mut seed = 0x9e37_79b9_u64;
    let mut random = move |below: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % below
    };
    for round in 0..600 {
        let (wide, high) = (800 + random(2500), 500 + random(2500));
        let mut boxes = |count: u64, most: u64| -> Vec<[f64; 4]> {
            (0..count)
                .map(|_| {
                    let (x, y) = (random(wide) as f64, random(high) as f64);
                    [x, y, x + 1.0 + random(most) as f64, y + 1.0 + random(most) as f64]
                })
                .collect()
        };
        let (keep, prefer) = (boxes(1 + round % 9, 600), boxes(1 + round % 5, 150));
        let area = [0.0, 0.0, (wide + 600) as f64, (high + 600) as f64];
        // the same drawing, once with the second boxes only painted
        let (without, with) = (avoiding(area, &keep, &[], &prefer), avoiding(area, &keep, &prefer, &[]));
        let parted = |split: &Split| keep.iter().filter(|b| !whole(split, **b)).count();
        assert!(parted(&with) <= parted(&without), "{round}: {area:?} {keep:?} {prefer:?}");
        assert!(with.pages.len() <= without.pages.len(), "{round}: {area:?} {keep:?} {prefer:?}");
    }
}

// spec: DRAW-075, DEV-130
#[test]
fn draw_075_the_work_grows_as_the_number_of_preferred_boxes_does() {
    let work = |n: u32| {
        let prefer: Vec<[f64; 4]> = (0..n)
            .map(|i| {
                let [x, y] = [f64::from(i % 10) * 700.0, f64::from(i % 9) * 1000.0].map(|at| at + f64::from(i) * 0.005);
                [x, y, x + 30.0, y + 20.0]
            })
            .collect();
        STEPS.with(|steps| steps.set(0));
        avoiding([0.0, 0.0, 7100.0, 9100.0], &[[10.0, 10.0, 50.0, 50.0]], &prefer, &[]);
        STEPS.with(std::cell::Cell::get)
    };
    let (once, twice) = (work(8_000), work(16_000));
    assert!(once > 8_000 && twice < once * 5 / 2, "{once} then {twice}");
}
