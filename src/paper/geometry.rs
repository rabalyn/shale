//! The geometry of paper. All lengths are units of the drawing unless the name says millimetres or points; a box is
//! `[left, top, right, bottom]` with y going down. Every input can be hostile (DRAW-047): it gets an answer or a [`PaperError`], and
//! the number of pages is worked out before a page is made.

/// The margin on all four sides of a sheet; it is part of the frame.
pub const MARGIN_MM: f64 = 10.0;
/// How much neighbouring pages share when they are made to be glued together.
pub const OVERLAP_MM: f64 = 10.0;
/// At 100 % one unit of a drawing is 1/96 inch on paper, as in the PDF export.
pub const MM_PER_UNIT: f64 = 25.4 / 96.0;
/// The same in points.
pub const PT_PER_UNIT: f64 = 72.0 / 96.0;
/// The print scales, in percent.
pub const MIN_PERCENT: f64 = 1.0;
pub const MAX_PERCENT: f64 = 1000.0;
/// Text below this size on paper is hard to read.
#[cfg(test)]
pub const SMALL_PT: f64 = 6.0;
/// The most pages of one split.
pub const MAX_PAGES: u64 = 100;
/// The farthest coordinate of a drawing that is taken (as DRAW-047).
pub const MAX_COORD: f64 = 10_000_000.0;
/// What rounding may add to a length before it counts, in units.
pub(super) const SLACK: f64 = 1e-6;

/// Why there is no answer. The caller words it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaperError {
    /// the drawing has no box: it is empty
    Empty,
    /// a number that is not finite, or a coordinate or size out of range
    Number,
    /// the print scale is not between [`MIN_PERCENT`] and [`MAX_PERCENT`]
    Scale,
    /// it does not fit one sheet even at [`MIN_PERCENT`]
    #[cfg(test)]
    TooLarge,
    /// the split needs this many pages, more than [`MAX_PAGES`]
    TooManyPages(u64),
}

/// The DIN formats.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    A5,
    A4,
    A3,
    A2,
    A1,
    A0,
}

impl Format {
    #[cfg(test)]
    pub const ALL: [Format; 6] = [Format::A5, Format::A4, Format::A3, Format::A2, Format::A1, Format::A0];

    #[cfg(test)]
    pub fn name(self) -> &'static str {
        match self {
            Format::A5 => "A5",
            Format::A4 => "A4",
            Format::A3 => "A3",
            Format::A2 => "A2",
            Format::A1 => "A1",
            Format::A0 => "A0",
        }
    }

    /// Width and height upright, in millimetres.
    pub fn portrait_mm(self) -> [f64; 2] {
        match self {
            Format::A5 => [148.0, 210.0],
            Format::A4 => [210.0, 297.0],
            Format::A3 => [297.0, 420.0],
            Format::A2 => [420.0, 594.0],
            Format::A1 => [594.0, 841.0],
            Format::A0 => [841.0, 1189.0],
        }
    }
}

/// A format that is turned one way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sheet {
    pub format: Format,
    pub landscape: bool,
}

impl Sheet {
    pub fn size_mm(self) -> [f64; 2] {
        let [w, h] = self.format.portrait_mm();
        if self.landscape {
            [h, w]
        } else {
            [w, h]
        }
    }

    /// The sheet inside its margins.
    pub fn content_mm(self) -> [f64; 2] {
        self.size_mm().map(|side| side - 2.0 * MARGIN_MM)
    }
}

/// A print scale that was checked.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scale(f64);

impl Scale {
    pub fn percent(percent: f64) -> Result<Scale, PaperError> {
        if (MIN_PERCENT..=MAX_PERCENT).contains(&percent) {
            Ok(Scale(percent))
        } else {
            Err(PaperError::Scale)
        }
    }

    pub fn value(self) -> f64 {
        self.0
    }

    /// How many units of the drawing a length on paper covers.
    pub fn units(self, mm: f64) -> f64 {
        mm / (MM_PER_UNIT * self.0 / 100.0)
    }
}

/// The box of a drawing, checked.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
}

impl Area {
    /// The box of what a drawing shows, `[left, top, right, bottom]`; None for an empty drawing.
    pub fn of(bounds: Option<[f64; 4]>) -> Result<Area, PaperError> {
        let Some([left, top, right, bottom]) = bounds else { return Err(PaperError::Empty) };
        // `contains` is false for NaN and for the infinities
        let in_range = [left, top, right, bottom].iter().all(|v| (-MAX_COORD..=MAX_COORD).contains(v));
        if !in_range || right < left || bottom < top {
            return Err(PaperError::Number);
        }
        Ok(Area { left, top, right, bottom })
    }

    pub fn edges(self) -> [f64; 4] {
        [self.left, self.top, self.right, self.bottom]
    }

    #[cfg(test)]
    fn size(self) -> [f64; 2] {
        [self.right - self.left, self.bottom - self.top]
    }
}

/// The frame of one sheet on the canvas: the paper and what lies inside its margins.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub paper: [f64; 4],
    pub content: [f64; 4],
}

/// The frame of `sheet` whose content starts at `anchor`. Frames of several sheets with one anchor are nested from one corner.
#[cfg(test)]
pub fn frame(sheet: Sheet, scale: Scale, anchor: [f64; 2]) -> Result<Frame, PaperError> {
    check_anchor(anchor)?;
    let [x, y] = anchor;
    let [w, h] = sheet.content_mm().map(|mm| scale.units(mm));
    let m = scale.units(MARGIN_MM);
    Ok(Frame { paper: [x - m, y - m, x + w + m, y + h + m], content: [x, y, x + w, y + h] })
}

/// An anchor can lie a page outside the drawing's range.
pub(super) fn check_anchor(anchor: [f64; 2]) -> Result<(), PaperError> {
    if anchor.iter().all(|v| (-2.0 * MAX_COORD..=2.0 * MAX_COORD).contains(v)) {
        Ok(())
    } else {
        Err(PaperError::Number)
    }
}

/// Whether the box lies inside the margins of one sheet.
#[cfg(test)]
pub fn fits(area: Area, sheet: Sheet, scale: Scale) -> bool {
    let [w, h] = area.size();
    let [cw, ch] = sheet.content_mm().map(|mm| scale.units(mm));
    w <= cw + SLACK && h <= ch + SLACK
}

/// The largest whole percentage at which the box fits one sheet, [`MAX_PERCENT`] at most (*Fill one page*). Rounded down.
#[cfg(test)]
pub fn fill_percent(area: Area, sheet: Sheet) -> Result<f64, PaperError> {
    let full = Scale(100.0);
    let ratio = |side: f64, mm: f64| if side > 0.0 { full.units(mm) / side } else { f64::INFINITY };
    let ([w, h], [cw, ch]) = (area.size(), sheet.content_mm());
    let mut percent = (100.0 * ratio(w, cw).min(ratio(h, ch))).floor().min(MAX_PERCENT);
    // the division can be off by the last digit in either direction: `fits` decides
    if percent >= MIN_PERCENT && !fits(area, sheet, Scale(percent)) {
        percent -= 1.0;
    } else if percent < MAX_PERCENT && fits(area, sheet, Scale(percent + 1.0)) {
        percent += 1.0;
    }
    if percent < MIN_PERCENT {
        return Err(PaperError::TooLarge);
    }
    Ok(percent)
}

/// One page of a split.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Page {
    /// from 1, in reading order
    #[cfg(test)]
    pub number: usize,
    pub row: usize,
    pub column: usize,
    /// what of the drawing is on it, inside the margins
    pub content: [f64; 4],
}

#[derive(Clone, Debug, PartialEq)]
pub struct Split {
    pub rows: usize,
    pub columns: usize,
    pub pages: Vec<Page>,
}

/// One direction of a split: which cells of a lattice from `anchor`, `step` apart and `content` long, the span `lo..hi` needs.
/// Answers the first cell and how many there are.
pub(super) fn cells(lo: f64, hi: f64, anchor: f64, content: f64, step: f64) -> (f64, f64) {
    let first = ((lo + SLACK - anchor) / step).floor();
    let last = ((hi - SLACK - anchor - content) / step).ceil().max(first);
    (first, last - first + 1.0)
}

/// The pages that the box needs, on a lattice through `anchor` (the content corner of one page, which may lie anywhere). With
/// `overlap` each page reaches [`OVERLAP_MM`] into the next one; without, the edge of one page is the very edge of the next.
#[cfg(test)]
pub fn split(area: Area, sheet: Sheet, scale: Scale, anchor: [f64; 2], overlap: bool) -> Result<Split, PaperError> {
    check_anchor(anchor)?;
    let [cw, ch] = sheet.content_mm().map(|mm| scale.units(mm));
    let over = if overlap { scale.units(OVERLAP_MM) } else { 0.0 };
    let (sw, sh) = (cw - over, ch - over);
    let (column0, columns) = cells(area.left, area.right, anchor[0], cw, sw);
    let (row0, rows) = cells(area.top, area.bottom, anchor[1], ch, sh);
    // counted before anything is made
    let count = columns * rows;
    if count > MAX_PAGES as f64 {
        return Err(PaperError::TooManyPages(count as u64));
    }
    let (rows, columns) = (rows as usize, columns as usize);
    // both sides of an edge are worked out from its number, so neighbours cannot drift apart
    let left = |c: usize| anchor[0] + (column0 + c as f64) * sw;
    let top = |r: usize| anchor[1] + (row0 + r as f64) * sh;
    let pages = (0..rows * columns)
        .map(|i| {
            let (row, column) = (i / columns, i % columns);
            let content = [left(column), top(row), left(column + 1) + over, top(row + 1) + over];
            Page { number: i + 1, row, column, content }
        })
        .collect();
    Ok(Split { rows, columns, pages })
}

/// The anchor that puts the fewest pages evenly around the box: one page holds it in the middle, as the PDF export does.
pub fn centred_anchor(area: Area, sheet: Sheet, scale: Scale, overlap: bool) -> [f64; 2] {
    let over = if overlap { scale.units(OVERLAP_MM) } else { 0.0 };
    let along = |lo: f64, hi: f64, mm: f64| {
        let content = scale.units(mm);
        let step = content - over;
        let more = ((hi - lo - SLACK - content) / step).ceil().max(0.0);
        lo - (content + more * step - (hi - lo)) / 2.0
    };
    let [cw, ch] = sheet.content_mm();
    [along(area.left, area.right, cw), along(area.top, area.bottom, ch)]
}

/// The size on paper, in points, of a text that is `units` high in the drawing.
#[cfg(test)]
pub fn text_points(units: f64, scale: Scale) -> Result<f64, PaperError> {
    if units > 0.0 && units <= MAX_COORD {
        Ok(units * PT_PER_UNIT * scale.value() / 100.0)
    } else {
        Err(PaperError::Number)
    }
}

/// Whether a text of this size on paper gets a warning.
#[cfg(test)]
pub fn too_small(points: f64) -> bool {
    points < SMALL_PT - 1e-9
}
