//! The icons of the callout types: Shale's own shapes, once, as path data on a grid of 24 by 24
//! (EDIT-161, ADR-0044). The painter draws them in the window; the exports read the same data
//! (PDF path operators, TikZ, inline SVG).

use super::Kind;
use eframe::egui::{self, Color32, Pos2, Rect, Shape, Stroke};

/// The side of the grid the shapes are drawn on.
pub const GRID: f32 = 24.0;
/// The width of the stroke on the grid.
pub const STROKE: f32 = 1.75;
/// How many straight lines a curve becomes.
const CURVE_STEPS: usize = 8;
/// A line this short on the grid is a dot: it is drawn as a filled circle.
const DOT: f32 = 0.5;

/// A circle of radius 9 round the middle of the grid, as four curves.
macro_rules! circle {
    () => {
        "M3 12 C3 7.03 7.03 3 12 3 C16.97 3 21 7.03 21 12 C21 16.97 16.97 21 12 21 C7.03 21 3 16.97 3 12 Z "
    };
}

/// The path data of the icon of `kind`: the commands `M`, `L`, `H`, `V`, `C` and `Z` (absolute,
/// as in SVG), each followed by its numbers.
pub fn path(kind: Kind) -> &'static str {
    match kind.shape() {
        // a pencil
        Kind::Note => "M4 20 L5 15 L16 4 L20 8 L9 19 Z M14 6 L18 10",
        // a sheet with lines on a clipboard
        Kind::Abstract => "M6 5 H18 V21 H6 Z M9 3 H15 V7 H9 Z M9 12 H15 M9 16 H15",
        Kind::Info => concat!(circle!(), "M12 11 V17 M12 7.5 V7.6"),
        Kind::Todo => concat!(circle!(), "M8 12.5 L11 15.5 L16 9"),
        // a light bulb
        Kind::Tip => "M9 18 H15 M10 21 H14 M12 3 C7 3 5 7 7.5 11 C9 13 9 14 9 15 H15 C15 14 15 13 16.5 11 C19 7 17 3 12 3 Z",
        Kind::Success => "M4 12.5 L9.5 18 L20 6",
        Kind::Question => concat!(circle!(), "M9.5 9.5 C9.5 6.5 14.5 6.5 14.5 9.5 C14.5 11.5 12 11.5 12 14 M12 17 V17.1"),
        // a triangle with a mark
        Kind::Warning => "M12 3 L22 20 H2 Z M12 10 V14 M12 17 V17.1",
        Kind::Failure => "M6 6 L18 18 M18 6 L6 18",
        // a flash
        Kind::Danger => "M13 2 L4 14 H11 L10 22 L20 9 H13 Z",
        // a beetle
        Kind::Bug => "M12 8 C9 8 8 10 8 13 C8 17 10 20 12 20 C14 20 16 17 16 13 C16 10 15 8 12 8 Z M12 8 V20 M8 13 H4 M16 13 H20 M9 5 L10.5 8 M15 5 L13.5 8 M8.5 16.5 L5 19 M15.5 16.5 L19 19",
        // a list
        Kind::Example => "M9 6 H20 M9 12 H20 M9 18 H20 M4 6 V6.1 M4 12 V12.1 M4 18 V18.1",
        // two quotation marks
        Kind::Quote => "M10 17 H5 V11 C5 8 7 6 10 6 M19 17 H14 V11 C14 8 16 6 19 6",
        // a picture
        Kind::Carousel => "M3 6 H21 V18 H3 Z M3 15 L9 10 L14 15 L17 12 L21 16",
        // two people
        Kind::Attendees | Kind::Group => "M5.5 8 C5.5 6.07 7.07 4.5 9 4.5 C10.93 4.5 12.5 6.07 12.5 8 C12.5 9.93 10.93 11.5 9 11.5 C7.07 11.5 5.5 9.93 5.5 8 Z M3 20 C3 16.5 5.5 14.5 9 14.5 C12.5 14.5 15 16.5 15 20 M15 4.8 C17 5 18.5 6.3 18.5 8 C18.5 9.7 17 11 15 11.2 M17 14.8 C19.5 15.5 21 17.3 21 20",
        // `shape` never gives a custom type
        Kind::Custom(_) => unreachable!("shape() resolves a custom type"),
    }
}

/// One command of a path.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Seg {
    Move(f32, f32),
    Line(f32, f32),
    /// two control points and the end
    Cubic([f32; 6]),
    Close,
}

/// The next `n` numbers of path data.
fn numbers(n: usize, tokens: &mut std::str::SplitWhitespace) -> Option<Vec<f32>> {
    (0..n).map(|_| tokens.next()?.parse().ok()).collect()
}

/// The commands of path data. `H` and `V` become lines; data that is not well formed ends the
/// list where it goes wrong.
pub fn segments(d: &str) -> Vec<Seg> {
    let spaced: String = d.chars().map(|c| if c.is_ascii_alphabetic() { format!(" {c} ") } else { c.to_string() }).collect();
    let mut tokens = spaced.split_whitespace();
    let mut out = Vec::new();
    let (mut x, mut y) = (0.0f32, 0.0f32);
    while let Some(t) = tokens.next() {
        let seg = match t {
            "M" => numbers(2, &mut tokens).map(|n| Seg::Move(n[0], n[1])),
            "L" => numbers(2, &mut tokens).map(|n| Seg::Line(n[0], n[1])),
            "H" => numbers(1, &mut tokens).map(|n| Seg::Line(n[0], y)),
            "V" => numbers(1, &mut tokens).map(|n| Seg::Line(x, n[0])),
            "C" => numbers(6, &mut tokens).map(|n| Seg::Cubic([n[0], n[1], n[2], n[3], n[4], n[5]])),
            "Z" => Some(Seg::Close),
            _ => None,
        };
        let Some(seg) = seg else { break };
        match seg {
            Seg::Move(a, b) | Seg::Line(a, b) => (x, y) = (a, b),
            Seg::Cubic(c) => (x, y) = (c[4], c[5]),
            Seg::Close => {}
        }
        out.push(seg);
    }
    out
}

/// One line of a shape on the grid: its points, and whether it is closed.
#[derive(Clone, Debug, PartialEq)]
pub struct Poly {
    pub points: Vec<(f32, f32)>,
    pub closed: bool,
}

/// The shape of `kind` as straight lines on the grid (the curves cut into [`CURVE_STEPS`] lines).
pub fn polylines(kind: Kind) -> Vec<Poly> {
    let mut out: Vec<Poly> = Vec::new();
    for seg in segments(path(kind)) {
        match seg {
            Seg::Move(x, y) => out.push(Poly { points: vec![(x, y)], closed: false }),
            Seg::Line(x, y) => {
                if let Some(p) = out.last_mut() {
                    p.points.push((x, y));
                }
            }
            Seg::Cubic([x1, y1, x2, y2, x, y]) => {
                if let Some(p) = out.last_mut() {
                    let (x0, y0) = p.points.last().copied().unwrap_or((x, y));
                    for k in 1..=CURVE_STEPS {
                        let t = k as f32 / CURVE_STEPS as f32;
                        let u = 1.0 - t;
                        let at = |a: f32, b: f32, c: f32, d: f32| u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * d;
                        p.points.push((at(x0, x1, x2, x), at(y0, y1, y2, y)));
                    }
                }
            }
            Seg::Close => {
                if let Some(p) = out.last_mut() {
                    p.closed = true;
                    // a shape closed by a curve that ends on its start does not repeat that point
                    if p.points.len() > 2 && p.points.first() == p.points.last() {
                        p.points.pop();
                    }
                }
            }
        }
    }
    out
}

/// Draws the icon of `kind` in `rect` (the grid is scaled to its smaller side and centred) with a
/// round-ish stroke of `colour`.
pub fn paint(painter: &egui::Painter, rect: Rect, kind: Kind, colour: Color32) {
    let scale = rect.width().min(rect.height()) / GRID;
    let origin = rect.center() - egui::Vec2::splat(GRID * scale / 2.0);
    let at = |(x, y): (f32, f32)| Pos2::new(origin.x + x * scale, origin.y + y * scale);
    let stroke = Stroke::new((STROKE * scale).max(1.0), colour);
    for poly in polylines(kind) {
        let length: f32 = poly.points.windows(2).map(|w| ((w[1].0 - w[0].0).powi(2) + (w[1].1 - w[0].1).powi(2)).sqrt()).sum();
        let points: Vec<Pos2> = poly.points.iter().copied().map(at).collect();
        if length < DOT && !poly.closed {
            painter.circle_filled(points[0], stroke.width / 2.0, colour);
        } else if poly.closed {
            painter.add(Shape::closed_line(points, stroke));
        } else {
            painter.add(Shape::line(points, stroke));
        }
    }
}
