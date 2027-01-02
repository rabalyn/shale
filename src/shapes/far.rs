//! A device seen from far away (DRAW-057), from plain data of one device: whether the text at its ports can still be read, and if
//! not, where its picture and its name go, large, in the room between the ports. No file format, editor or window is known here; the
//! caller says how wide a text is and paints what it is told.

use super::look::MARK_REACH;
use super::room::free_areas;

/// The size in points on screen under which the text at a port is not read any more. The text of a port is 14 units high, so this is a
/// zoom of one half; at 7 points letters are a few pixels and only their row is seen.
pub const READABLE: f32 = 7.0;
/// The size from which it is read again: a tenth more, so that small steps of the zoom at the border do not change the view back and
/// forth.
pub const READABLE_AGAIN: f32 = 7.7;
/// How much larger the mark of the signal way is from far away, so that its form is still seen.
pub const FAR_MARK: f32 = 1.6;
/// The largest name, so that a big matrix does not shout.
const LARGEST_NAME: f32 = 72.0;
/// A smaller name is no help: the device then stays as it is.
const LEAST_NAME: f32 = 8.0;
/// The widest and the narrowest picture.
const WIDEST: f32 = 420.0;
const NARROWEST: f32 = 32.0;
/// How many lines a name takes at most.
const ROWS: usize = 3;
/// The height of a line of the name, for its size.
const LINE: f32 = 1.25;
/// What the picture and the name keep to the outline, a port and the mark.
const CLEAR: f32 = 6.0;
/// What the picture and the name keep to the left and right outline, as a part of the width, so that a long name does not touch it.
const SIDE: f32 = 0.05;
/// Between the picture and the name.
const BETWEEN: f32 = 6.0;
/// The size the name is measured at; its width grows with the size.
const MEASURED: f32 = 20.0;

/// What is known of a device. Boxes are `[left, top, right, bottom]` in the units of the board.
pub struct FarDevice<'a> {
    pub body: [f32; 4],
    /// the dots of the ports, and whatever else must stay free
    pub taken: &'a [[f32; 4]],
    pub name: &'a str,
    /// the width and height of the picture's strokes as they are; none for a device without a picture
    pub picture: Option<[f32; 2]>,
    /// whether a mark sits on the top left corner
    pub mark: bool,
}

/// Where the parts go. Boxes are `[left, top, width, height]`.
#[derive(Clone, Debug, PartialEq)]
pub struct FarLayout {
    pub lines: Vec<String>,
    /// the size of the letters
    pub size: f32,
    pub name: [f32; 4],
    /// none without a picture, or where it would be too small to say anything
    pub picture: Option<[f32; 4]>,
}

/// Whether the device is seen from far away: the text at its ports, `text` units high, is under [`READABLE`] points when a unit is
/// `point` points on screen; `before`: it was seen so in the last picture.
pub fn holds(text: f32, point: f32, before: bool) -> bool {
    text * point < if before { READABLE_AGAIN } else { READABLE }
}

/// The words in `rows` lines of as many words each as fit that count.
fn broken(words: &[&str], rows: usize) -> Vec<String> {
    words.chunks(words.len().div_ceil(rows)).map(|line| line.join(" ")).collect()
}

/// The largest name, and with it the largest picture, in the free room of the device; none where not even the smallest name fits.
/// `measure` gives the width of one line of the name at a size.
pub fn lay_out(device: &FarDevice, measure: &dyn Fn(&str, f32) -> f32) -> Option<FarLayout> {
    let words: Vec<&str> = device.name.split_whitespace().collect();
    if words.is_empty() {
        return None;
    }
    let [left, top, right, bottom] = device.body;
    let reach = MARK_REACH * FAR_MARK;
    let mark = device.mark.then_some([left - reach, top - reach, left + reach, top + reach]);
    let taken: Vec<[f32; 4]> = device.taken.iter().copied().chain(mark).map(|t| [t[0] - CLEAR, t[1] - CLEAR, t[2] + CLEAR, t[3] + CLEAR]).collect();
    let side = ((right - left) * SIDE).max(CLEAR);
    let areas = free_areas([left + side, top + CLEAR, right - side, bottom - CLEAR], &taken, [NARROWEST, LEAST_NAME * LINE]);
    // the lines and the width of the widest, at the size measured
    let breaks: Vec<(Vec<String>, f32)> = (1..=ROWS.min(words.len()))
        .map(|rows| {
            let lines = broken(&words, rows);
            let widest = lines.iter().map(|line| measure(line, MEASURED)).fold(1.0, f32::max);
            (lines, widest)
        })
        .collect();
    // the height of the picture for its width
    let form = device.picture.filter(|[w, h]| *w > 0.0 && *h > 0.0).map(|[w, h]| h / w);
    // what a layout is judged by: the size of the name, then the width of the picture, then how near the middle it is
    let mut best: Option<([f32; 3], FarLayout)> = None;
    for [al, at, ar, ab] in areas {
        let (width, height) = (ar - al, ab - at);
        for (lines, widest) in &breaks {
            let share = if form.is_some() { 0.5 } else { 0.8 };
            let size = LARGEST_NAME.min(width * MEASURED / widest).min(height * share / (LINE * lines.len() as f32));
            if size < LEAST_NAME {
                continue;
            }
            let text = [widest * size / MEASURED, size * LINE * lines.len() as f32];
            let picture = form.map(|form| (width.min(WIDEST).min((height - text[1] - BETWEEN) / form), form)).filter(|(w, _)| *w >= NARROWEST);
            let [pw, ph] = picture.map_or([0.0, 0.0], |(w, form)| [w, w * form]);
            let gap = if picture.is_some() { BETWEEN } else { 0.0 };
            let y = at + (height - ph - gap - text[1]) / 2.0;
            let middle = |w: f32| ((left + right - w) / 2.0).clamp(al, (ar - w).max(al));
            let (x, px) = (middle(text[0]), middle(pw));
            let off = ((x + text[0] / 2.0) - (left + right) / 2.0).abs() + (y + (ph + gap + text[1]) / 2.0 - (top + bottom) / 2.0).abs();
            let judged = [size, pw, -off];
            if best.as_ref().is_none_or(|(b, _)| judged.partial_cmp(b) == Some(std::cmp::Ordering::Greater)) {
                let picture = picture.map(|_| [px, y, pw, ph]);
                best = Some((judged, FarLayout { lines: lines.clone(), size, name: [x, y + ph + gap, text[0], text[1]], picture }));
            }
        }
    }
    best.map(|(_, layout)| layout)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Letters half as wide as high.
    fn measure(text: &str, size: f32) -> f32 {
        text.chars().count() as f32 * size * 0.5
    }

    fn meet(a: [f32; 4], b: [f32; 4]) -> bool {
        a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
    }

    // spec: DRAW-057
    #[test]
    fn draw_057_the_view_is_far_where_port_text_is_not_read_and_holds_at_the_border() {
        assert!(!holds(14.0, 1.0, false));
        assert!(!holds(14.0, 0.5, false), "seven points are still read");
        assert!(holds(14.0, 0.49, false));
        assert!(holds(14.0, 0.52, true), "a little larger again: still far");
        assert!(!holds(14.0, 0.52, false), "and near when it was near");
        assert!(!holds(14.0, 0.56, true));
    }

    // spec: DRAW-057
    #[test]
    fn draw_057_name_and_picture_keep_clear_of_the_ports_the_outline_and_the_mark() {
        let body = [0.0, 0.0, 300.0, 200.0];
        let dots: Vec<[f32; 4]> = [(0.0, 60.0), (0.0, 100.0), (300.0, 60.0), (150.0, 200.0), (60.0, 100.0)].iter().map(|&(x, y)| [x - 6.0, y - 6.0, x + 6.0, y + 6.0]).collect();
        for name in ["TX", "Demo matrix sixteen by sixteen with control", "Lautsprecherverstärkerkombination"] {
            for picture in [None, Some([100.0, 70.0]), Some([10.0, 70.0])] {
                let device = FarDevice { body, taken: &dots, name, picture, mark: true };
                let found = lay_out(&device, &measure).expect("room");
                assert!((1..=3).contains(&found.lines.len()), "{:?}", found.lines);
                assert_eq!(found.lines.join(" "), name);
                assert!(found.size >= LEAST_NAME && found.size <= LARGEST_NAME);
                let boxes = std::iter::once(found.name).chain(found.picture).map(|[x, y, w, h]| [x, y, x + w, y + h]);
                let boxes: Vec<[f32; 4]> = boxes.collect();
                for b in &boxes {
                    assert!(b[0] >= 0.0 && b[1] >= 0.0 && b[2] <= 300.0 && b[3] <= 200.0, "{name}: {b:?}");
                    assert!(!meet(*b, [0.0, 0.0, 12.0, 12.0]), "{name}: on the mark, {b:?}");
                    assert!(dots.iter().all(|d| !meet(*b, *d)), "{name}: on a port, {b:?}");
                }
                assert!(boxes.len() == 1 || !meet(boxes[0], boxes[1]), "{name}: the name is on the picture");
                assert!(picture.is_some() || found.picture.is_none(), "no picture is made up");
            }
        }
    }

    // spec: DRAW-057
    #[test]
    fn draw_057_a_name_as_wide_as_the_device_keeps_a_margin_to_its_sides() {
        for width in [120.0, 300.0, 900.0] {
            let device = FarDevice { body: [0.0, 0.0, width, 400.0], taken: &[], name: "Lautsprecherkombination", picture: None, mark: false };
            let [x, _, w, _] = lay_out(&device, &measure).expect("room").name;
            let margin = width * SIDE;
            assert!(x >= margin - 0.01 && x + w <= width - margin + 0.01, "{width}: {x} {w}");
            assert!(w >= width - 2.0 * margin - 0.01 || width > 800.0, "still as large as the room: {w} of {width}");
        }
    }

    // spec: DRAW-057
    #[test]
    fn draw_057_without_a_name_or_room_the_device_stays_as_it_is() {
        let device = |body, name| FarDevice { body, taken: &[], name, picture: None, mark: false };
        assert_eq!(lay_out(&device([0.0, 0.0, 300.0, 200.0], "  "), &measure), None);
        assert_eq!(lay_out(&device([0.0, 0.0, 30.0, 20.0], "Display"), &measure), None);
        let large = lay_out(&device([0.0, 0.0, 900.0, 600.0], "TV"), &measure).expect("room");
        assert_eq!(large.size, LARGEST_NAME);
    }
}
