//! The lines of a path (EXT-372): width times the zoom with a floor of [`MIN_WIDTH_PX`], a dash pattern, and a dashed box for what is not drawn.
//!
//! **Dashes.** The pattern of a stroke is scaled by the zoom and cut into dashes along the part, with the corners kept (one shape per dash). A number
//! of the pattern is at least 1 pixel (a dash of 0 would draw nothing, and a gap of 0 would not be a gap), an odd count of numbers is repeated once
//! (the rule of SVG), and a period under [`MIN_PERIOD_PX`] is a solid line. **The cap:** a part of more than [`MAX_DASHES_PER_PART`] dashes, or one that
//! the budget of the page ([`MAX_DASHES_PER_PAGE`] for the dashes of one frame) cannot pay for, is a solid line, so a tiny dash on a huge path never
//! makes millions of shapes. egui's own dashing is not used: it does not end with a dash or gap of no length.

use eframe::egui::{Color32, Pos2, Shape, Stroke};

/// The thinnest line, in pixels.
pub const MIN_WIDTH_PX: f32 = 0.6;

/// A pattern whose period is shorter than this many pixels is a solid line.
pub const MIN_PERIOD_PX: f32 = 1.5;

/// The most dashes of one part of a path.
pub const MAX_DASHES_PER_PART: usize = 2_000;

/// The most dashes of one page in one frame.
pub const MAX_DASHES_PER_PAGE: usize = 100_000;

/// How a part is stroked on the screen.
#[derive(Clone, Debug, PartialEq)]
pub struct StrokeSpec {
    pub color: Color32,
    pub width_px: f32,
    /// Dash and gap lengths in pixels, an even number of them; none is solid.
    pub dash_px: Vec<f32>,
}

impl StrokeSpec {
    pub fn stroke(&self) -> Stroke {
        Stroke::new(self.width_px, self.color)
    }
}

/// The pattern of `dash` (page units) at `zoom`: pairs of pixels, or none for a solid line.
pub fn dash_pattern(dash: &[f64], zoom: f32) -> Vec<f32> {
    if dash.is_empty() || dash.iter().all(|d| *d <= 0.0) {
        return Vec::new();
    }
    let mut pattern: Vec<f32> = dash.iter().map(|d| (*d as f32 * zoom).max(1.0)).collect();
    if !pattern.len().is_multiple_of(2) {
        pattern.extend_from_within(..);
    }
    if pattern.iter().sum::<f32>() < MIN_PERIOD_PX {
        return Vec::new();
    }
    pattern
}

/// The length of the line through `pts`, with the closing segment of a closed part.
fn length(pts: &[Pos2], closed: bool) -> f32 {
    let open: f32 = pts.windows(2).map(|w| (w[1] - w[0]).length()).sum();
    match (closed, pts.first(), pts.last()) {
        (true, Some(a), Some(b)) => open + (*a - *b).length(),
        _ => open,
    }
}

/// The dashes along `pts` (screen), or none when there would be too many.
fn dashes(pts: &[Pos2], closed: bool, pattern: &[f32], budget: &mut usize) -> Option<Vec<Vec<Pos2>>> {
    let period: f32 = pattern.iter().sum();
    let estimate = length(pts, closed) / period * (pattern.len() / 2) as f32;
    if estimate.is_nan() || estimate > MAX_DASHES_PER_PART as f32 || estimate > *budget as f32 {
        return None;
    }
    let mut line: Vec<Pos2> = pts.to_vec();
    if closed {
        line.extend(pts.first().copied());
    }
    let (mut idx, mut left) = (0usize, pattern[0]);
    let (mut out, mut cur): (Vec<Vec<Pos2>>, Vec<Pos2>) = (Vec::new(), Vec::new());
    for w in line.windows(2) {
        let (a, b) = (w[0], w[1]);
        let len = (b - a).length();
        if len <= 0.0 {
            continue;
        }
        let dir = (b - a) / len;
        let mut at = 0.0f32;
        while at < len {
            let take = left.min(len - at);
            if idx.is_multiple_of(2) {
                if cur.is_empty() {
                    cur.push(a + dir * at);
                }
                cur.push(a + dir * (at + take));
            }
            at += take;
            left -= take;
            if left <= 1e-4 {
                if idx.is_multiple_of(2) {
                    out.push(std::mem::take(&mut cur));
                }
                idx = (idx + 1) % pattern.len();
                left = pattern[idx];
            }
        }
    }
    if cur.len() > 1 {
        out.push(cur);
    }
    *budget = budget.saturating_sub(out.len());
    Some(out)
}

/// The shapes of one part of a path (screen points) with `spec`, added to `out`; `budget` is the dashes left for the page.
pub fn stroke_part(pts: &[Pos2], closed: bool, spec: &StrokeSpec, budget: &mut usize, out: &mut Vec<Shape>) {
    if pts.len() < 2 || spec.color.a() == 0 {
        return;
    }
    let stroke = spec.stroke();
    if !spec.dash_px.is_empty() {
        if let Some(list) = dashes(pts, closed, &spec.dash_px, budget) {
            out.extend(list.into_iter().filter(|d| d.len() > 1).map(|d| Shape::line(d, stroke)));
            return;
        }
    }
    out.push(if closed && pts.len() > 2 { Shape::closed_line(pts.to_vec(), stroke) } else { Shape::line(pts.to_vec(), stroke) });
}

/// The dashed box of a placeholder: the four screen corners, in `color` at a fixed 1 pixel line with a pattern of 6 and 4 pixels. `cross` adds the two
/// diagonals (a picture that failed).
pub fn dashed_box(corners: [Pos2; 4], color: Color32, cross: bool, budget: &mut usize, out: &mut Vec<Shape>) {
    let spec = StrokeSpec { color, width_px: 1.0, dash_px: vec![6.0, 4.0] };
    stroke_part(&corners, true, &spec, budget, out);
    if cross {
        stroke_part(&[corners[0], corners[2]], false, &spec, budget, out);
        stroke_part(&[corners[1], corners[3]], false, &spec, budget, out);
    }
}
