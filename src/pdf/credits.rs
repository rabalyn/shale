//! The line of the makers as page text below a drawing (SHAPE-113): wrapped and complete, addresses as links, each address in one
//! row with its brackets. What it says is [`crate::shapes::makers`]'s.

use crate::pdf::write::{text_width, FontKind, Page, Rgba, TextStyle};
use crate::shapes::makers::Piece;

const SIZE: f32 = 8.0;
const LEADING: f32 = SIZE * 1.35;
/// The room between the picture and the line.
const GAP: f32 = 4.0;

struct Part {
    text: String,
    url: Option<String>,
}

/// The rows of one line, laid out; no rows when it names nobody.
#[derive(Default)]
pub(super) struct Lines(Vec<Vec<Part>>);

fn width_of(parts: &[Part]) -> f32 {
    parts.iter().map(|p| text_width(FontKind::Sans, SIZE, &p.text)).sum()
}

/// What is never broken: a word of the text, or "(address)" with its punctuation.
fn units(pieces: &[Piece]) -> Vec<Vec<Part>> {
    let plain = |text: &str| Part { text: text.to_string(), url: None };
    let mut units = Vec::new();
    for piece in pieces {
        match piece {
            Piece::Text(text) => units.extend(text.split_inclusive(' ').map(|word| vec![plain(word)])),
            Piece::Address { shown, url, after } => units.push(vec![plain("("), Part { text: shown.clone(), url: url.clone() }, plain(after)]),
        }
    }
    units
}

/// `pieces` in rows of at most `width`; only what is wider than a row is broken inside.
pub(super) fn wrap(pieces: &[Piece], width: f32) -> Lines {
    let mut rows: Vec<Vec<Part>> = Vec::new();
    let mut used = width;
    for unit in units(pieces) {
        let wide = width_of(&unit);
        let split: Vec<Vec<Part>> = if wide <= width { vec![unit] } else { unit.iter().flat_map(|p| p.text.chars().map(|c| vec![Part { text: c.to_string(), url: p.url.clone() }])).collect() };
        for unit in split {
            let wide = width_of(&unit);
            if used + wide > width || rows.is_empty() {
                rows.push(Vec::new());
                used = 0.0;
            }
            used += wide;
            if let Some(row) = rows.last_mut() {
                row.extend(unit);
            }
        }
    }
    Lines(rows)
}

impl Lines {
    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Hands out the first rows that `height` holds, one at least; the others stay.
    pub(super) fn take(&mut self, height: f32) -> Lines {
        let fit = ((height - GAP) / LEADING).max(1.0) as usize;
        let rest = self.0.split_off(fit.min(self.0.len()));
        Lines(std::mem::replace(&mut self.0, rest))
    }

    /// What it takes below the picture.
    pub(super) fn height(&self) -> f32 {
        if self.0.is_empty() {
            0.0
        } else {
            GAP + self.0.len() as f32 * LEADING
        }
    }

    /// Draws it with its upper left corner at `x`, `y`; light text on a dark page.
    pub(super) fn draw(&self, page: &mut Page, x: f32, y: f32, dark: bool) {
        let colour = if dark { Rgba(200, 200, 200, 255) } else { Rgba(60, 60, 60, 255) };
        for (n, row) in self.0.iter().enumerate() {
            let base = y + GAP + n as f32 * LEADING + SIZE;
            let mut at = x;
            for part in row {
                let wide = page.text(TextStyle::plain(FontKind::Sans, SIZE, colour), at, base, &part.text);
                if let Some(url) = &part.url {
                    page.link(at, base - SIZE, wide, LEADING, url);
                }
                at += wide;
            }
        }
    }
}
