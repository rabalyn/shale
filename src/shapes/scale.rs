//! The scale of a device in a file, read from what a resize leaves of it (SHAPE-114): a resize scales the dots of the ports and the
//! texts with one factor, the smaller one when the box is stretched (DRAW-054).

use super::board::Area;
use super::PORT_SIZE;

/// Dots of one size differ by no more than this share.
const SAME: f32 = 0.01;
/// The smallest and the largest scale a device can have: beyond them it was not made by resizing (DRAW-054, DRAW-047).
const SCALES: std::ops::RangeInclusive<f32> = 0.01..=1000.0;
/// The gaps between dots on the left and right are whole half rows of this height.
const HALF_ROW: f32 = 12.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Scale {
    One(f32),
    /// the box was stretched: there is no single scale, this is the smaller factor, with which dots and texts were sized
    Free(f32),
}

impl Scale {
    pub fn factor(self) -> f32 {
        match self {
            Scale::One(s) | Scale::Free(s) => s,
        }
    }
}

/// The value more than half of `values` agree on.
fn agreed(mut values: Vec<f32>) -> Option<f32> {
    values.retain(|v| v.is_finite() && *v > 0.0);
    values.sort_by(f32::total_cmp);
    let middle = *values.get(values.len() / 2)?;
    let near = values.iter().filter(|v| (**v - middle).abs() <= middle * SAME).count();
    (near * 2 > values.len()).then_some(middle)
}

/// Whether the dots on the left or right of `body` are apart by other than whole half rows at the scale `s`.
fn stretched(body: Area, dots: &[Area], s: f32) -> bool {
    [body.x, body.x + body.w].into_iter().any(|edge| {
        let mut ys: Vec<f32> = dots.iter().filter(|d| (d.x + d.w / 2.0 - edge).abs() < s).map(|d| d.y + d.h / 2.0).collect();
        ys.sort_by(f32::total_cmp);
        ys.windows(2).any(|w| {
            let rows = (w[1] - w[0]) / (HALF_ROW * s);
            (rows - rows.round()).abs() > 0.05
        })
    })
}

/// The scale of a device with the body `body`: from the dots of its ports, without them from its texts, each as (the size it has, the
/// size it is placed with). None when neither says it.
pub fn scale_of(body: Area, dots: &[Area], texts: &[(f32, f32)]) -> Option<Scale> {
    let round: Vec<f32> = dots.iter().filter(|d| (d.w - d.h).abs() <= d.w * SAME).map(|d| d.w / PORT_SIZE).collect();
    let s = if dots.is_empty() { agreed(texts.iter().map(|(now, placed)| now / placed).collect()) } else { agreed(round) }?;
    if !SCALES.contains(&s) {
        return None;
    }
    Some(if stretched(body, dots, s) { Scale::Free(s) } else { Scale::One(s) })
}
