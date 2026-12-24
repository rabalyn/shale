//! What is written on a key cap below its legend (KEY-088): the chips, the mark, `+n` and the name of
//! what keeps a key, laid out by egui (never cut without `…`). Positions and galleys only, no painting.

use super::layout::Cap;
use super::layouts::Reach;
use super::model::{Entry, System};
use eframe::egui::{self, Color32, FontId, Galley, Pos2, Rect, Vec2};
use egui::text::{LayoutJob, TextWrapping};
use std::sync::Arc;

/// The gap between two caps, as a share of the width of a key.
pub const GAP: f32 = 0.07;

/// The size of a cap on a keyboard whose key is `u` wide.
pub fn cap_size(cap: &Cap, u: f32) -> Vec2 {
    Vec2::new((cap.width() * u + (cap.width() - 1.0) * GAP * u).max(0.0), 1.02 * u)
}

/// A chip on a key: the action, its place and its text.
pub struct Chip<'a> {
    pub entry: &'a Entry,
    pub rect: Rect,
    pub text: Arc<Galley>,
}

impl Chip<'_> {
    /// Where the text starts: after the colour bar, in the middle of the chip.
    pub fn text_at(&self) -> Pos2 {
        Pos2::new(self.rect.left() + 6.0, self.rect.center().y - self.text.size().y / 2.0)
    }
}

/// A text of a key and the place it takes.
pub type Placed = (Rect, Arc<Galley>);

/// Everything written on a key below its legend.
pub struct Face<'a> {
    pub chips: Vec<Chip<'a>>,
    /// The mark in the top corner of a key the layout does not type plainly (KEY-065).
    pub mark: Option<Placed>,
    /// `+n` for the actions without a chip.
    pub more: Option<Placed>,
    /// The name of what keeps the key, on a key with no action.
    pub reserved: Option<Placed>,
}

/// The entries a key shows: two keys of one action that sit on the same position (`Ctrl+Shift+[` and
/// `Ctrl+Shift+{`) are one chip.
pub fn distinct<'a>(shown: &[&'a Entry]) -> Vec<&'a Entry> {
    let mut out: Vec<&Entry> = vec![];
    for e in shown {
        if !out.iter().any(|o| (o.action, o.label, o.scope) == (e.action, e.label, e.scope)) {
            out.push(e);
        }
    }
    out
}

/// `text` in at most `rows` rows of `width`, broken at words when there are two, ending in `…` when it does not fit.
pub fn lay_out(p: &egui::Painter, text: &str, size: f32, width: f32, rows: usize) -> Arc<Galley> {
    let mut job = LayoutJob::simple_singleline(text.to_string(), FontId::proportional(size), Color32::PLACEHOLDER);
    job.wrap = TextWrapping { max_width: width, max_rows: rows, break_anywhere: rows == 1, overflow_character: Some('…') };
    p.layout_job(job)
}

/// Does a row end inside a word without saying so: its last letter and the first of the next row belong together.
pub fn breaks_a_word(g: &Galley) -> bool {
    g.rows.windows(2).any(|w| w[0].row.glyphs.last().is_some_and(|c| c.chr.is_alphanumeric()) && w[1].row.glyphs.first().is_some_and(|c| c.chr.is_alphanumeric()))
}

/// The smaller size of a name that does not fit.
fn small(u: f32) -> f32 {
    (0.17 * u).max(7.0)
}

/// Two rows where `height` has room for them and no word is broken, in the smaller size if that is what it takes;
/// else one row.
fn up_to_two_rows(p: &egui::Painter, text: &str, size: f32, u: f32, width: f32, height: f32) -> Arc<Galley> {
    for size in [size, small(u)] {
        let two = lay_out(p, text, size, width, 2);
        if two.size().y <= height && !breaks_a_word(&two) {
            return two;
        }
    }
    lay_out(p, text, small(u), width, 1)
}

/// One row: a little smaller when it does not fit, and then `…`.
fn one_row(p: &egui::Painter, text: &str, u: f32, width: f32) -> Arc<Galley> {
    let normal = lay_out(p, text, (0.2 * u).max(7.0), width, 1);
    if normal.elided {
        lay_out(p, text, small(u), width, 1)
    } else {
        normal
    }
}

/// The text of the chip of an entry.
fn chip_text(e: &Entry) -> String {
    if e.sequence {
        format!("» {}", e.short)
    } else {
        e.short.clone()
    }
}

/// The mark in the corner of a key whose actions the layout types with Shift, with AltGr or with a dead key
/// (KEY-065): `⇧`, `AltGr` (`Option` on a Mac), `dead`, and `✕ AltGr` where Windows cannot press it.
fn mark_of(shown: &[&Entry], system: System) -> Option<String> {
    let e = shown.iter().find(|e| e.reach != Reach::Plain || e.dead)?;
    Some(match e.reach {
        Reach::Shift => "⇧".to_string(),
        Reach::AltGr if e.unusable(system) => "✕ AltGr".to_string(),
        Reach::AltGr if system.is_mac() => "Option".to_string(),
        Reach::AltGr => "AltGr".to_string(),
        Reach::AltGrShift if system.is_mac() => "⇧ Option".to_string(),
        Reach::AltGrShift => "⇧ AltGr".to_string(),
        Reach::Plain => "dead".to_string(),
    })
}

/// The chips of the first two entries: one has the height of both rows, two have a row each and the
/// second ends before `+n`.
fn chips<'a>(p: &egui::Painter, rect: Rect, u: f32, all: &[&'a Entry], more: Option<&Placed>) -> Vec<Chip<'a>> {
    let (chip_h, between) = (0.27 * u, 0.03 * u);
    let mut out = vec![];
    for (i, &entry) in all.iter().take(2).enumerate() {
        let min = Pos2::new(rect.left() + 0.06 * u, rect.top() + 0.34 * u + i as f32 * (chip_h + between));
        let mut right = rect.right() - 0.06 * u;
        if let (1, Some((plus, _))) = (i, more) {
            right = right.min(plus.left() - 1.0);
        }
        let (width, words) = (right - min.x - 7.0, chip_text(entry));
        let text = if all.len() == 1 { up_to_two_rows(p, &words, (0.2 * u).max(7.0), u, width, 2.0 * chip_h + between) } else { one_row(p, &words, u, width) };
        let height = if text.rows.len() > 1 { 2.0 * chip_h + between } else { chip_h };
        out.push(Chip { entry, rect: Rect::from_min_max(min, Pos2::new(right, min.y + height)), text });
    }
    out
}

/// What is written on the key drawn in `rect`: the actions the filter `shown` lets through and `reserved`.
pub fn face<'a>(p: &egui::Painter, rect: Rect, u: f32, shown: &[&'a Entry], reserved: Option<&str>, system: System) -> Face<'a> {
    let all = distinct(shown);
    let mark = mark_of(shown, system).map(|m| {
        let g = p.layout_no_wrap(m, FontId::proportional((0.19 * u).max(7.0)), Color32::PLACEHOLDER);
        (Rect::from_min_size(Pos2::new(rect.right() - 0.06 * u - g.size().x, rect.top() + 0.05 * u), g.size()), g)
    });
    let more = (all.len() > 2).then(|| {
        let g = p.layout_no_wrap(format!("+{}", all.len() - 2), FontId::monospace((0.17 * u).max(7.0)), Color32::PLACEHOLDER);
        (Rect::from_min_size(Pos2::new(rect.right() - 0.06 * u, rect.bottom() - 0.04 * u) - g.size(), g.size()), g)
    });
    let reserved = reserved.filter(|_| shown.is_empty()).map(|label| {
        let width = rect.width() - 0.08 * u - 2.0;
        let g = up_to_two_rows(p, label, (0.19 * u).max(7.0), u, width, rect.height() - 0.42 * u);
        (Rect::from_min_size(Pos2::new(rect.left() + 0.08 * u, rect.bottom() - 0.05 * u - g.size().y), g.size()), g)
    });
    Face { chips: chips(p, rect, u, &all, more.as_ref()), mark, more, reserved }
}
