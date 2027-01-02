//! Path data on a grid of 24 by 24, the one reader and painter of it (EXT-576): the commands `M`,
//! `L`, `H`, `V`, `C` and `Z` (absolute, as in SVG), cut into straight lines and drawn in one
//! colour. It knows nothing of what a picture shows.
//!
//! Two readers: [`segments`] is lenient and for data of Shale's own, [`PathData::parse`] is strict
//! and for data from outside (EXT-574).

use eframe::egui::{self, Color32, Pos2, Rect, Shape, Stroke};

/// The side of the grid the shapes are drawn on.
pub const GRID: f32 = 24.0;
/// How many straight lines a curve becomes.
const CURVE_STEPS: usize = 8;
/// A line this short on the grid is a dot: it is drawn as a filled circle.
const DOT: f32 = 0.5;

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

/// The commands of path data of Shale's own, read leniently: `H` and `V` become lines; data that
/// is not well formed ends the list where it goes wrong.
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

/// What one path from outside may weigh.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub bytes: usize,
    pub commands: usize,
}

/// Why a path from outside is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    TooLong,
    TooManyCommands,
    /// empty, or the first command is not `M`
    NoStart,
    /// a character where a command belongs
    Command(char),
    /// a number is missing or not a plain number
    Number,
    /// a number outside 0 to 24
    Range,
}

impl std::fmt::Display for Fault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Fault::TooLong => f.write_str("too many bytes"),
            Fault::TooManyCommands => f.write_str("too many commands"),
            Fault::NoStart => f.write_str("a path does not start with M"),
            Fault::Command(c) => write!(f, "{c:?} is not one of M L H V C Z"),
            Fault::Number => f.write_str("a number is missing or not a plain number"),
            Fault::Range => f.write_str("a number is outside 0 to 24"),
        }
    }
}

/// A checked path, its curves already cut: drawing it reads nothing again.
#[derive(Clone, Debug)]
pub struct PathData {
    lines: Vec<Poly>,
    #[cfg(test)]
    commands: Vec<Seg>,
}

impl PathData {
    /// Reads path data from outside: only `M L H V C Z`, absolute, each followed by its own
    /// numbers, all from 0 to 24, and `M` first. The limits are checked before the work they bound.
    pub fn parse(d: &str, limits: Limits) -> Result<PathData, Fault> {
        let commands = read_strict(d, limits)?;
        Ok(PathData {
            lines: cut(&commands),
            #[cfg(test)]
            commands,
        })
    }

    /// The commands as read, for tests.
    #[cfg(test)]
    pub fn commands(&self) -> &[Seg] {
        &self.commands
    }
}

fn separator(c: char) -> bool {
    c.is_ascii_whitespace() || c == ','
}

/// Takes one number from the front of `rest`: digits and a point, no sign, exponent or name.
fn number(rest: &mut &str) -> Result<f32, Fault> {
    let whole = *rest;
    let text = whole.trim_start_matches(separator);
    let end = text.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(text.len());
    let (token, after) = text.split_at(end);
    let value: f32 = token.parse().map_err(|_| Fault::Number)?;
    if !(0.0..=GRID).contains(&value) {
        return Err(Fault::Range);
    }
    *rest = after;
    Ok(value)
}

fn read_strict(d: &str, limits: Limits) -> Result<Vec<Seg>, Fault> {
    if d.len() > limits.bytes {
        return Err(Fault::TooLong);
    }
    let mut out = Vec::new();
    let (mut at, mut start) = ((0.0f32, 0.0f32), (0.0f32, 0.0f32));
    let mut rest = d.trim_start_matches(separator);
    while let Some(letter) = rest.chars().next() {
        if out.is_empty() && letter != 'M' {
            return Err(Fault::NoStart);
        }
        let count = match letter {
            'M' | 'L' => 2,
            'H' | 'V' => 1,
            'C' => 6,
            'Z' => 0,
            other => return Err(Fault::Command(other)),
        };
        if out.len() >= limits.commands {
            return Err(Fault::TooManyCommands);
        }
        rest = &rest[letter.len_utf8()..];
        let mut n = [0.0f32; 6];
        for slot in n.iter_mut().take(count) {
            *slot = number(&mut rest)?;
        }
        let seg = match letter {
            'M' => Seg::Move(n[0], n[1]),
            'L' => Seg::Line(n[0], n[1]),
            'H' => Seg::Line(n[0], at.1),
            'V' => Seg::Line(at.0, n[0]),
            'C' => Seg::Cubic(n),
            _ => Seg::Close,
        };
        match seg {
            Seg::Move(x, y) => (at, start) = ((x, y), (x, y)),
            Seg::Line(x, y) => at = (x, y),
            Seg::Cubic(c) => at = (c[4], c[5]),
            Seg::Close => at = start,
        }
        out.push(seg);
        rest = rest.trim_start_matches(separator);
    }
    if out.is_empty() {
        return Err(Fault::NoStart);
    }
    Ok(out)
}

/// One line of a shape on the grid: its points, and whether it is closed.
#[derive(Clone, Debug, PartialEq)]
pub struct Poly {
    pub points: Vec<(f32, f32)>,
    pub closed: bool,
}

/// The commands as straight lines on the grid (each curve cut into [`CURVE_STEPS`] lines).
pub fn cut(segments: &[Seg]) -> Vec<Poly> {
    let mut out: Vec<Poly> = Vec::new();
    for seg in segments {
        match *seg {
            Seg::Move(x, y) => out.push(Poly { points: vec![(x, y)], closed: false }),
            Seg::Line(x, y) => {
                if let Some(p) = current(&mut out) {
                    p.points.push((x, y));
                }
            }
            Seg::Cubic(c) => {
                if let Some(p) = current(&mut out) {
                    cut_curve(&mut p.points, c);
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

/// The line that the next point continues: after `Z` a new one from the start of the closed shape.
fn current(out: &mut Vec<Poly>) -> Option<&mut Poly> {
    let closed_at = out.last().filter(|p| p.closed).and_then(|p| p.points.first().copied());
    if let Some(start) = closed_at {
        out.push(Poly { points: vec![start], closed: false });
    }
    out.last_mut()
}

/// The points of one curve that starts at the last of `points`.
fn cut_curve(points: &mut Vec<(f32, f32)>, [x1, y1, x2, y2, x, y]: [f32; 6]) {
    let (x0, y0) = points.last().copied().unwrap_or((x, y));
    for k in 1..=CURVE_STEPS {
        let t = k as f32 / CURVE_STEPS as f32;
        let u = 1.0 - t;
        let at = |a: f32, b: f32, c: f32, d: f32| u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * d;
        points.push((at(x0, x1, x2, x), at(y0, y1, y2, y)));
    }
}

/// Draws `lines` in `rect` (the grid is scaled to its smaller side and centred) with a round-ish
/// stroke of `width_on_grid`, at least one point wide, in `colour`.
pub fn paint_lines(lines: &[Poly], painter: &egui::Painter, rect: Rect, width_on_grid: f32, colour: Color32) {
    let scale = rect.width().min(rect.height()) / GRID;
    let origin = rect.center() - egui::Vec2::splat(GRID * scale / 2.0);
    let at = |(x, y): (f32, f32)| Pos2::new(origin.x + x * scale, origin.y + y * scale);
    let stroke = Stroke::new((width_on_grid * scale).max(1.0), colour);
    for poly in lines {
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

/// Draws `data` in `rect` as [`paint_lines`] does.
pub fn paint(data: &PathData, painter: &egui::Painter, rect: Rect, width_on_grid: f32, colour: Color32) {
    paint_lines(&data.lines, painter, rect, width_on_grid, colour);
}

#[cfg(test)]
mod tests;
