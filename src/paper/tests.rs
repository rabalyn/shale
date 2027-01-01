use super::geometry::*;

const UPRIGHT: Sheet = Sheet { format: Format::A4, landscape: false };
/// The content of an upright A4 sheet at 100 %: 190 x 277 mm in units.
const A4_UNITS: [f64; 2] = [190.0 * 96.0 / 25.4, 277.0 * 96.0 / 25.4];

fn sheets() -> impl Iterator<Item = Sheet> {
    Format::ALL.into_iter().flat_map(|format| [false, true].map(|landscape| Sheet { format, landscape }))
}

fn at(percent: f64) -> Scale {
    Scale::percent(percent).unwrap()
}

fn area(edges: [f64; 4]) -> Area {
    Area::of(Some(edges)).unwrap()
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

/// Numbers that look random and are the same in every run.
struct Numbers(u64);

impl Numbers {
    fn between(&mut self, lo: f64, hi: f64) -> f64 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        lo + (hi - lo) * ((self.0 >> 11) as f64 / (1u64 << 53) as f64)
    }
}

// spec: DRAW-060
#[test]
fn draw_060_the_formats_have_their_din_sizes_both_ways_with_the_margin_inside() {
    let sizes: Vec<(&str, [f64; 2])> = Format::ALL.iter().map(|f| (f.name(), f.portrait_mm())).collect();
    let din = [("A5", [148.0, 210.0]), ("A4", [210.0, 297.0]), ("A3", [297.0, 420.0]), ("A2", [420.0, 594.0]), ("A1", [594.0, 841.0]), ("A0", [841.0, 1189.0])];
    assert_eq!(sizes, din);
    for sheet in sheets() {
        let [w, h] = sheet.size_mm();
        assert_eq!(w > h, sheet.landscape, "{sheet:?}");
        assert_eq!(sheet.content_mm(), [w - 20.0, h - 20.0]);
    }
}

// spec: DRAW-060
#[test]
fn draw_060_a_frame_covers_the_paper_at_the_scale_with_the_margin_in_it() {
    let f = frame(UPRIGHT, at(100.0), [10.0, 20.0]).unwrap();
    let m = 10.0 * 96.0 / 25.4;
    assert!(near(f.content[2] - f.content[0], A4_UNITS[0]) && near(f.content[3] - f.content[1], A4_UNITS[1]), "{f:?}");
    assert_eq!([f.content[0], f.content[1]], [10.0, 20.0]);
    for i in 0..4 {
        let out = if i < 2 { -m } else { m };
        assert!(near(f.paper[i], f.content[i] + out), "{f:?}");
    }
    // half the scale covers twice as much of the drawing
    let half = frame(UPRIGHT, at(50.0), [10.0, 20.0]).unwrap();
    assert!(near(half.content[2] - 10.0, 2.0 * A4_UNITS[0]), "{half:?}");
}

// spec: DRAW-061
#[test]
fn draw_061_fill_one_page_fits_and_one_percent_more_does_not() {
    let mut n = Numbers(61);
    for sheet in sheets() {
        for _ in 0..300 {
            let drawing = area([0.0, 0.0, n.between(1.0, 30_000.0), n.between(1.0, 30_000.0)]);
            let Ok(percent) = fill_percent(drawing, sheet) else {
                assert!(!fits(drawing, sheet, at(1.0)), "{drawing:?}");
                continue;
            };
            assert_eq!(percent, percent.floor(), "whole percent");
            assert!(fits(drawing, sheet, at(percent)), "{sheet:?} {drawing:?} {percent}");
            assert!(percent == MAX_PERCENT || !fits(drawing, sheet, at(percent + 1.0)), "{sheet:?} {drawing:?} {percent}");
        }
    }
    // a box that is exactly the content fills the page at 100 %, not at 99 %
    let exact = area([5.0, 5.0, 5.0 + A4_UNITS[0], 5.0 + A4_UNITS[1]]);
    assert_eq!(fill_percent(exact, UPRIGHT), Ok(100.0));
    let wider = area([0.0, 0.0, A4_UNITS[0] * 1.001, 10.0]);
    assert_eq!(fill_percent(wider, UPRIGHT), Ok(99.0));
}

// spec: DRAW-061
#[test]
fn draw_061_a_point_is_filled_at_the_largest_scale_and_a_huge_box_not_at_all() {
    assert_eq!(fill_percent(area([3.0, 3.0, 3.0, 3.0]), UPRIGHT), Ok(MAX_PERCENT));
    assert_eq!(fill_percent(area([0.0, 0.0, 1e7, 10.0]), UPRIGHT), Err(PaperError::TooLarge));
}

// spec: DRAW-061, DRAW-062
#[test]
fn draw_061_fill_one_page_with_the_paper_back_in_the_middle_is_always_one_page() {
    let mut n = Numbers(64);
    for sheet in sheets() {
        for i in 0..300 {
            let far = if i % 4 == 0 { 9_000_000.0 } else { 3_000.0 };
            let (x, y) = (n.between(-far, far), n.between(-far, far));
            let drawing = area([x, y, x + n.between(0.0, 30_000.0), y + n.between(0.0, 30_000.0)]);
            let scale = at(fill_percent(drawing, sheet).unwrap());
            for overlap in [false, true] {
                let anchor = centred_anchor(drawing, sheet, scale, overlap);
                let pages = split(drawing, sheet, scale, anchor, overlap).unwrap().pages;
                assert_eq!(pages.len(), 1, "{sheet:?} {drawing:?} {overlap}");
            }
        }
    }
}

/// Every point of the box is on a page, and without overlap on one page only (the edges aside).
fn check_split(drawing: Area, sheet: Sheet, percent: f64, anchor: [f64; 2], overlap: bool) -> Split {
    let split = split(drawing, sheet, at(percent), anchor, overlap).unwrap();
    let why = format!("{drawing:?} {sheet:?} {percent} {anchor:?} {overlap}");
    let [left, top, right, bottom] = drawing.edges();
    let pages = &split.pages;
    assert_eq!(pages.len(), split.rows * split.columns, "{why}");
    let [cw, ch] = sheet.content_mm().map(|mm| at(percent).units(mm));
    let shared = if overlap { at(percent).units(OVERLAP_MM) } else { 0.0 };
    for (i, page) in pages.iter().enumerate() {
        assert_eq!((page.number, page.row, page.column), (i + 1, i / split.columns, i % split.columns), "reading order: {why}");
        let [l, t, r, b] = page.content;
        assert!(near(r - l, cw) && near(b - t, ch), "a page is as large as its frame: {why}");
        if page.column + 1 < split.columns {
            let next = pages[i + 1].content[0];
            assert_eq!(r, next + shared, "no gap and no double strip: {why}");
        }
        if page.row + 1 < split.rows {
            let below = pages[i + split.columns].content[1];
            assert_eq!(b, below + shared, "no gap and no double strip: {why}");
        }
    }
    let (first, last) = (pages[0].content, pages[pages.len() - 1].content);
    assert!(first[0] <= left + 1e-5 && first[1] <= top + 1e-5, "covered: {why}");
    assert!(last[2] >= right - 1e-5 && last[3] >= bottom - 1e-5, "covered: {why}");
    // no row or column that the box does not need
    if split.columns > 1 {
        assert!(first[2] > left && pages[split.columns - 2].content[2] < right, "no column too many: {why}");
    }
    if split.rows > 1 {
        assert!(first[3] > top && pages[pages.len() - 1 - split.columns].content[3] < bottom, "no row too many: {why}");
    }
    split
}

// spec: DRAW-062
#[test]
fn draw_062_the_pages_cover_the_box_without_a_gap_and_without_one_too_many() {
    let mut n = Numbers(62);
    for sheet in sheets() {
        for i in 0..200 {
            let far = if i % 4 == 0 { 9_000_000.0 } else { 3_000.0 };
            let (x, y) = (n.between(-far, far), n.between(-far, far));
            let percent = n.between(50.0, 200.0).floor();
            // at most about five pages each way of the smallest sheet at the largest scale
            let drawing = area([x, y, x + n.between(0.0, 800.0), y + n.between(0.0, 800.0)]);
            let anchor = [x + n.between(-2_000.0, 2_000.0), y + n.between(-2_000.0, 2_000.0)];
            check_split(drawing, sheet, percent, anchor, i % 2 == 0);
        }
    }
}

// spec: DRAW-062
#[test]
fn draw_062_a_box_that_just_fits_takes_one_page_and_a_little_more_takes_two() {
    let [w, h] = A4_UNITS;
    for (x, y) in [(0.0, 0.0), (0.1, 0.7), (-12_345.678, 9_998_000.3)] {
        let one = check_split(area([x, y, x + w, y + h]), UPRIGHT, 100.0, [x, y], false);
        assert_eq!((one.rows, one.columns), (1, 1), "at {x} {y}");
        let two = check_split(area([x, y, x + w + 0.01, y + h]), UPRIGHT, 100.0, [x, y], false);
        assert_eq!((two.rows, two.columns), (1, 2), "at {x} {y}");
    }
    // a single point, also on an edge between pages, is one page
    for point in [[0.0, 0.0], [w, h], [17.0, -4.0]] {
        let one = check_split(area([point[0], point[1], point[0], point[1]]), UPRIGHT, 100.0, [0.0, 0.0], false);
        assert_eq!(one.pages.len(), 1, "{point:?}");
    }
}

// spec: DRAW-062
#[test]
fn draw_062_overlapping_pages_share_ten_millimetres() {
    let drawing = area([0.0, 0.0, 3.0 * A4_UNITS[0], 100.0]);
    let apart = check_split(drawing, UPRIGHT, 100.0, [0.0, 0.0], false);
    let glued = check_split(drawing, UPRIGHT, 100.0, [0.0, 0.0], true);
    assert_eq!((apart.columns, glued.columns), (3, 4), "the shared strips cost a page");
    let shared = glued.pages[0].content[2] - glued.pages[1].content[0];
    assert!(near(shared, 10.0 * 96.0 / 25.4), "{shared}");
}

// spec: DRAW-062
#[test]
fn draw_062_the_centred_anchor_needs_the_fewest_pages_and_leaves_the_same_room_on_both_sides() {
    let mut n = Numbers(63);
    for i in 0..300 {
        let overlap = i % 2 == 0;
        let drawing = area([-50.0, 10.0, -50.0 + n.between(0.0, 3_000.0), 10.0 + n.between(0.0, 3_000.0)]);
        let anchor = centred_anchor(drawing, UPRIGHT, at(100.0), overlap);
        let centred = check_split(drawing, UPRIGHT, 100.0, anchor, overlap);
        let [left, top, right, bottom] = drawing.edges();
        let from_corner = check_split(drawing, UPRIGHT, 100.0, [left, top], overlap);
        assert_eq!(centred.pages.len(), from_corner.pages.len(), "{drawing:?}");
        let (first, last) = (centred.pages[0].content, centred.pages[centred.pages.len() - 1].content);
        assert!(near(left - first[0], last[2] - right) && near(top - first[1], last[3] - bottom), "{drawing:?}");
    }
}

// spec: DRAW-062
#[test]
fn draw_062_more_pages_than_the_limit_are_an_error_that_says_how_many() {
    let [w, _] = A4_UNITS;
    let row = |columns: f64| split(area([0.0, 0.0, columns * w - 1.0, 10.0]), UPRIGHT, at(100.0), [0.0, 0.0], false);
    assert_eq!(row(100.0).map(|s| s.pages.len()), Ok(100));
    assert_eq!(row(101.0), Err(PaperError::TooManyPages(101)));
    // rows and columns count together, and the whole range of a drawing answers at once
    let square = split(area([0.0, 0.0, 11.0 * w - 1.0, 11.0 * A4_UNITS[1] - 1.0]), UPRIGHT, at(100.0), [0.0, 0.0], false);
    assert_eq!(square, Err(PaperError::TooManyPages(121)));
    let all = area([-1e7, -1e7, 1e7, 1e7]);
    for sheet in sheets() {
        assert!(matches!(split(all, sheet, at(1000.0), [2e7, -2e7], true), Err(PaperError::TooManyPages(n)) if n > 1_000_000), "{sheet:?}");
    }
}

// spec: DRAW-060
#[test]
fn draw_060_the_smallest_text_has_a_size_in_points_and_below_six_it_is_small() {
    // the 20 units of a normal text are 15 pt at 100 %
    assert_eq!(text_points(20.0, at(100.0)), Ok(15.0));
    assert_eq!(text_points(20.0, at(40.0)), Ok(6.0));
    assert!(!too_small(text_points(20.0, at(40.0)).unwrap()));
    assert!(too_small(text_points(20.0, at(39.0)).unwrap()));
}

// spec: DRAW-060, DRAW-047
#[test]
fn draw_060_hostile_numbers_get_an_error_and_never_a_box() {
    assert_eq!(Area::of(None), Err(PaperError::Empty));
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 1e7 + 1.0, -1e7 - 1.0, f64::MAX] {
        for i in 0..4 {
            let mut edges = [0.0, 0.0, 10.0, 10.0];
            edges[i] = bad;
            assert_eq!(Area::of(Some(edges)), Err(PaperError::Number), "{edges:?}");
        }
        assert_eq!(text_points(bad.abs(), at(100.0)), Err(PaperError::Number), "{bad}");
    }
    assert_eq!(Area::of(Some([10.0, 0.0, 0.0, 10.0])), Err(PaperError::Number), "turned inside out");
    assert_eq!(Area::of(Some([0.0, 10.0, 10.0, 0.0])), Err(PaperError::Number), "turned inside out");
    for units in [0.0, -1.0] {
        assert_eq!(text_points(units, at(100.0)), Err(PaperError::Number));
    }
    for percent in [0.0, -100.0, 0.999, 1000.5, 1e7, f64::NAN, f64::INFINITY] {
        assert_eq!(Scale::percent(percent), Err(PaperError::Scale), "{percent}");
    }
    let small = area([0.0, 0.0, 1.0, 1.0]);
    for anchor in [[f64::NAN, 0.0], [0.0, f64::INFINITY], [3e7, 0.0]] {
        assert_eq!(split(small, UPRIGHT, at(100.0), anchor, false), Err(PaperError::Number), "{anchor:?}");
        assert_eq!(frame(UPRIGHT, at(100.0), anchor), Err(PaperError::Number), "{anchor:?}");
    }
    // the far corners of the allowed range still answer, with the anchor the module itself makes
    for corner in [-1e7, 1e7] {
        let point = area([corner, corner, corner, corner]);
        for sheet in sheets() {
            let anchor = centred_anchor(point, sheet, at(1.0), true);
            assert_eq!(split(point, sheet, at(1.0), anchor, true).map(|s| s.pages.len()), Ok(1), "{sheet:?}");
        }
    }
}
