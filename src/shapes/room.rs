//! The free room of a box (SHAPE-110): where the picture of a device goes. Boxes are `[left, top, right, bottom]`. It works from
//! the corners of what is there, exactly, not by trying places; the work grows with the number of boxes, not with their size.

/// The form of a picture: 70 high for 100 wide.
pub const PICTURE_FORM: f32 = 0.7;
/// The narrowest picture that is drawn.
pub const LEAST_PICTURE: f32 = 84.0;
/// The widest picture: the owner judged the pictures with this limit, and in a big matrix an unlimited one would take over the box.
pub const WIDEST_PICTURE: f32 = 260.0;
/// What a picture keeps to the outline, a port, a text and the mark.
const MARGIN: f32 = 8.0;

type Edges = [f32; 4];

fn meets(a: Edges, b: Edges) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

fn holds(a: Edges, b: Edges) -> bool {
    a[0] <= b[0] && a[1] <= b[1] && a[2] >= b[2] && a[3] >= b[3]
}

/// Whether a box of `least` (width, height) fits into `a`.
fn fits(a: Edges, least: [f32; 2]) -> bool {
    a[2] - a[0] >= least[0] && a[3] - a[1] >= least[1]
}

/// What is left of `a` left of, right of, above and below the box `t` that meets it.
fn beside(a: Edges, t: Edges) -> impl Iterator<Item = Edges> {
    let parts = [(t[0] > a[0], [a[0], a[1], t[0], a[3]]), (t[2] < a[2], [t[2], a[1], a[2], a[3]]), (t[1] > a[1], [a[0], a[1], a[2], t[1]]), (t[3] < a[3], [a[0], t[3], a[2], a[3]])];
    parts.into_iter().filter(|(some, _)| *some).map(|(_, part)| part)
}

/// The largest areas of `inside` that no box of `taken` meets, of those a box of `least` fits into: each box cuts what it meets into
/// the parts left of, right of, above and below it, and a part inside another one is dropped.
pub(super) fn free_areas(inside: Edges, taken: &[Edges], least: [f32; 2]) -> Vec<Edges> {
    let mut free: Vec<Edges> = Some(inside).filter(|&a| fits(a, least)).into_iter().collect();
    for &t in taken {
        let (hit, mut kept): (Vec<Edges>, Vec<Edges>) = free.into_iter().partition(|&a| meets(a, t));
        let cuts = hit.into_iter().flat_map(|a| beside(a, t));
        for part in cuts.filter(|&p| fits(p, least)) {
            if !kept.iter().any(|&k| holds(k, part)) {
                kept.retain(|&k| !holds(part, k));
                kept.push(part);
            }
        }
        free = kept;
    }
    free
}

/// The largest picture, up to [`WIDEST_PICTURE`], that fits into a body of `width` by `height` and keeps its distance to everything in `taken`, the one nearest
/// the middle: its left, top and width. None when not even the narrowest fits.
pub fn picture_room(width: f32, height: f32, taken: &[Edges]) -> Option<[f32; 3]> {
    let taken: Vec<Edges> = taken.iter().map(|t| [t[0] - MARGIN, t[1] - MARGIN, t[2] + MARGIN, t[3] + MARGIN]).collect();
    let places = free_areas([MARGIN, MARGIN, width - MARGIN, height - MARGIN], &taken, [LEAST_PICTURE, LEAST_PICTURE * PICTURE_FORM]).into_iter().map(|a| {
        let w = (a[2] - a[0]).min((a[3] - a[1]) / PICTURE_FORM).floor().clamp(LEAST_PICTURE, WIDEST_PICTURE);
        let x = ((width - w) / 2.0).min(a[2] - w).max(a[0]);
        let y = ((height - w * PICTURE_FORM) / 2.0).min(a[3] - w * PICTURE_FORM).max(a[1]);
        let off = (x + w / 2.0 - width / 2.0).abs() + (y + w * PICTURE_FORM / 2.0 - height / 2.0).abs();
        ([x, y, w], off)
    });
    places.min_by(|(a, off_a), (b, off_b)| b[2].total_cmp(&a[2]).then(off_a.total_cmp(off_b))).map(|(place, _)| place)
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: SHAPE-110
    #[test]
    fn shape_110_the_room_is_the_largest_that_keeps_eight_points_to_everything() {
        assert_eq!(picture_room(216.0, 156.0, &[]), Some([8.0, 8.0, 200.0]));
        // a box across the middle: the picture takes the larger half
        let [x, y, w] = picture_room(400.0, 300.0, &[[0.0, 100.0, 400.0, 120.0]]).expect("room");
        assert!(y >= 128.0 && y + w * PICTURE_FORM <= 292.0 && x >= 8.0 && x + w <= 392.0, "{x} {y} {w}");
        assert_eq!(w, ((292.0f32 - 128.0) / PICTURE_FORM).floor());
        let [x, y, w] = picture_room(1000.0, 700.0, &[]).expect("room");
        assert_eq!(w, WIDEST_PICTURE);
        assert!((x - 370.0).abs() < 0.01 && (y - 259.0).abs() < 0.01, "in the middle: {x} {y}");
        assert_eq!(picture_room(99.0, 300.0, &[]), None);
        assert_eq!(picture_room(300.0, 74.0, &[]), None);
    }
}
