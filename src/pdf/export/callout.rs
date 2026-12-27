//! A callout in the built-in PDF as a box (PDF-044, #730): a bar in the colour of its type, the tint,
//! the icon and the title in bold, then the body laid out as any text.

use super::{rgba, Rgba, Writer, PAPER_INK};
use crate::callout::icons;
use crate::callout::model::Callout;
use crate::callout::palette::{self, Tokens};
use crate::thesis::Lang;
use crate::vault::Vault;
use eframe::egui::Color32;
use std::path::Path;

/// The width of the bar at the left of a box.
const BAR: f32 = 3.0;

/// A box whose title is drawn and whose body is being laid out.
pub(super) struct OpenBox {
    /// the line of the note after the callout
    pub(super) end: usize,
    page: usize,
    mark: usize,
    y: f32,
    tokens: Tokens,
    /// how far the text column was moved in at the left and at the right
    shift: (f32, f32),
    pad: f32,
}

impl Writer<'_> {
    /// Draws the title row of `c` and moves the text column in: what is laid out next is its body.
    pub(super) fn open_callout(&mut self, vault: &Vault, rel: &Path, (source, c): (&str, &Callout), lang: Lang) -> OpenBox {
        let base = self.opts.font_pt;
        let pad = base * 0.5;
        let kind = c.drawn_kind();
        let tokens = palette::print(kind);
        // the box is not cut off from its title by a page break
        self.need(base * 3.5);
        if self.y > self.top + 0.5 {
            self.y += base * 0.5;
        }
        let (page, y, mark) = (self.page, self.y, self.p().mark());
        self.y += pad;
        let size = base * 1.1;
        let (ix, iy) = (self.left + BAR + pad, self.y);
        let grid = icons::GRID;
        let bar = rgba(tokens.bar);
        for poly in icons::polylines(kind) {
            let points: Vec<[f32; 2]> = poly.points.iter().map(|(px, py)| [ix + px / grid * size, iy + py / grid * size]).collect();
            if points.len() == 1 || (points.len() == 2 && points[0] == points[1]) {
                self.p().circle(points[0][0], points[0][1], size * 0.04, Some(bar), None);
            } else {
                self.p().path(&points, poly.closed, None, Some((bar, size * 0.075)));
            }
        }
        let mut ps = self.pieces(vault, rel, &crate::callout::attendees::export_title(source, c, lang), base, tokens.title, false);
        // the title in bold, in the colour of the type (a link in it keeps its own)
        for p in &mut ps {
            p.bold = true;
            if p.link.is_none() {
                p.color = rgba(tokens.title);
            }
        }
        let indent = BAR + pad + size + base * 0.4;
        let start = self.y;
        self.paragraph_aligned(&ps, self.left + indent, self.cw() - indent - pad, false);
        self.y = self.y.max(start + size);
        self.y += base * 0.2;
        self.left += BAR + pad;
        self.right += pad;
        OpenBox { end: c.lines.end, page, mark, y, tokens, shift: (BAR + pad, pad), pad }
    }

    /// The body is done: the column is moved back out and the tint and the bar are drawn behind it, on each page it took.
    pub(super) fn close_callout(&mut self, b: OpenBox) {
        self.y += b.pad;
        self.left -= b.shift.0;
        self.right -= b.shift.1;
        let (x, w) = (self.left, self.w - self.left - self.right);
        let (tint, bar) = (rgba(b.tokens.tint), rgba(b.tokens.bar));
        for page in b.page..=self.page {
            let top = if page == b.page { b.y } else { self.top };
            let bottom = if page == self.page { self.y } else { self.h - self.bottom };
            let mark = if page == b.page { b.mark } else { 0 };
            self.doc.page(page).behind(mark, |p| {
                p.rect(x, top, w, bottom - top, Some(tint), None);
                p.rect(x, top, BAR, bottom - top, Some(bar), None);
            });
        }
        self.y += self.opts.font_pt * 0.5;
    }

    /// A list line with a tick box: a task, struck through when done; in an attendee list (`attends`) the box says who is present
    /// (EDIT-469): a green tick, or the name in grey, never struck through.
    pub(super) fn box_row(&mut self, vault: &Vault, rel: &Path, rest: &str, indent: usize, (x0, cw): (f32, f32), (done, attends): (bool, bool)) {
        let ind = indent as f32 * 4.0;
        let size = self.opts.font_pt;
        self.need(size * 1.45);
        let y = self.y;
        let bx = x0 + ind;
        let box_s = size * 0.8;
        let by = y + size * 0.35;
        self.p().rect(bx, by, box_s, box_s, None, Some((Rgba(90, 90, 90, 255), 0.8)));
        if done {
            let tick = if attends {
                rgba(palette::print(crate::callout::Kind::Success).bar)
            } else if self.opts.paper_look {
                PAPER_INK
            } else {
                Rgba(105, 65, 198, 255)
            };
            self.p().path(&[[bx + box_s * 0.2, by + box_s * 0.55], [bx + box_s * 0.42, by + box_s * 0.78], [bx + box_s * 0.82, by + box_s * 0.22]], false, None, Some((tick, 1.2)));
        }
        let ink = Color32::from_rgb(30, 30, 30);
        let mut ps = self.pieces(vault, rel, rest, size, ink, done && !attends);
        if attends && !done {
            for p in &mut ps {
                p.color = Rgba(110, 110, 110, 255);
            }
        }
        self.paragraph_aligned(&ps, bx + box_s + size * 0.5, cw - ind - box_s - size * 0.5, true);
    }
}
