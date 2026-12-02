//! The note's galley, laid out block by block and stitched (EDIT-193, ADR-0035 step 1). egui lays a
//! job out as one galley and hashes the whole job for it; here each block of EDIT-109 (a run of
//! whole lines cut at a blank line) is laid out on its own, kept under its text, its sections and
//! the wrap width, and the rows of the blocks are put under each other with `Galley::concat`. A
//! typed key lays out the one block it is in; the others are found again. A block is always laid out
//! whole, however long it is.

use eframe::egui::text::{ByteIndex, LayoutJob, LayoutSection};
use eframe::egui::{Context, Galley};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// A fast hasher for the keys of the blocks: they are hashed on every frame in which the text changes.
#[derive(Default)]
struct Fast(u64);

impl Hasher for Fast {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        let (chunks, rest) = bytes.as_chunks::<8>();
        for c in chunks {
            self.write_u64(u64::from_le_bytes(*c));
        }
        for &b in rest {
            self.write_u64(u64::from(b));
        }
    }

    fn write_u64(&mut self, n: u64) {
        self.0 = (self.0.rotate_left(5) ^ n).wrapping_mul(0x517c_c1b7_2722_0a95);
    }

    fn write_u8(&mut self, n: u8) {
        self.write_u64(u64::from(n));
    }

    fn write_u16(&mut self, n: u16) {
        self.write_u64(u64::from(n));
    }

    fn write_u32(&mut self, n: u32) {
        self.write_u64(u64::from(n));
    }

    fn write_usize(&mut self, n: usize) {
        self.write_u64(n as u64);
    }
}

/// The galleys of the blocks of the last layout.
#[derive(Default)]
pub struct Stitcher {
    blocks: HashMap<u64, Arc<Galley>>,
    /// how many blocks were laid out (not found), for the tests
    #[cfg(test)]
    pub laid_out: usize,
}

/// The sections of `job` that reach into the bytes `a..end`, cut to them as egui cuts the sections of a paragraph.
fn sections_of(job: &LayoutJob, a: usize, end: usize, first: usize) -> (usize, usize) {
    let mut from = first;
    while from < job.sections.len() && job.sections[from].byte_range.end.0 <= a {
        from += 1;
    }
    let mut to = from;
    while to < job.sections.len() && job.sections[to].byte_range.start.0 <= end {
        to += 1;
    }
    (from, to)
}

/// One section as the block sees it: its room only where it starts in the block, its range relative to the block.
fn cut(s: &LayoutSection, a: usize, end: usize) -> LayoutSection {
    let (start, stop) = (s.byte_range.start.0, s.byte_range.end.0.min(end));
    LayoutSection { leading_space: if a <= start { s.leading_space } else { 0.0 }, byte_range: ByteIndex(start.saturating_sub(a))..ByteIndex(stop.saturating_sub(a)), format: s.format.clone() }
}

impl Stitcher {
    /// Keep none of the galleys (the fonts of egui are being set, EDIT-106).
    pub fn forget(&mut self) {
        self.blocks.clear();
    }

    /// The galley of `job`, laid out block by block. `blocks` are the bytes where the blocks start
    /// (the first is 0, each other one follows a newline) and the format each has
    /// ([`crate::editor::FormatCache::blocks`]); `salt` is what else the layout depends on (the pass
    /// that set the fonts of egui). The result is the galley egui makes of the whole job: the same
    /// rows at the same places.
    pub fn layout(&mut self, ctx: &Context, mut job: LayoutJob, (starts, ids): (&[usize], &[u64]), salt: u64) -> Arc<Galley> {
        if job.wrap.max_width.is_finite() {
            // as egui does before it lays out, so that the job in the galley is the one egui would keep
            job.wrap.max_width = job.wrap.max_width.round();
        }
        let sound = starts.len() > 1
            && starts.len() == ids.len()
            && starts[0] == 0
            && job.break_on_newline
            && job.wrap.max_rows == usize::MAX
            && starts.windows(2).all(|w| w[0] < w[1])
            && starts.last().is_some_and(|l| *l < job.text.len())
            && starts[1..].iter().all(|&s| job.text.is_char_boundary(s) && job.text.as_bytes()[s - 1] == b'\n');
        if !sound {
            return ctx.fonts_mut(|f| f.layout_job(job));
        }
        let ppp = ctx.pixels_per_point();
        let old = std::mem::take(&mut self.blocks);
        let mut kept = HashMap::with_capacity(starts.len());
        let mut galleys = Vec::with_capacity(starts.len());
        let mut first = 0;
        for (n, &a) in starts.iter().enumerate() {
            // a block but the last one gives its newline to the next paragraph, as egui's paragraphs do
            let end = starts.get(n + 1).map_or(job.text.len(), |b| b - 1);
            let (from, to) = sections_of(&job, a, end, first);
            first = from;
            // The format of the block says what its sections are (their formats); what the editor made of
            // them afterwards (the room for a number or an icon, a section cut in two) is in the rest of the key.
            let mut h = Fast::default();
            (ids[n], end - a, to - from, salt).hash(&mut h);
            for s in &job.sections[from..to] {
                if s.leading_space != 0.0 && a <= s.byte_range.start.0 {
                    (s.byte_range.start.0 - a, s.leading_space.to_bits()).hash(&mut h);
                }
            }
            job.wrap.max_width.to_bits().hash(&mut h);
            ppp.to_bits().hash(&mut h);
            (n + 1 == starts.len()).hash(&mut h);
            let key = h.finish();
            let galley = match old.get(&key).cloned() {
                Some(g) => g,
                None => {
                    #[cfg(test)]
                    {
                        self.laid_out += 1;
                    }
                    let block = LayoutJob {
                        text: job.text[a..end].to_string(),
                        sections: job.sections[from..to].iter().map(|s| cut(s, a, end)).collect(),
                        wrap: job.wrap.clone(),
                        first_row_min_height: if n == 0 { job.first_row_min_height } else { 0.0 },
                        break_on_newline: job.break_on_newline,
                        halign: job.halign,
                        justify: job.justify,
                        round_output_to_gui: job.round_output_to_gui,
                        keep_trailing_whitespace: job.keep_trailing_whitespace,
                    };
                    ctx.fonts_mut(|f| f.layout_job(block))
                }
            };
            kept.insert(key, galley.clone());
            galleys.push(galley);
        }
        self.blocks = kept;
        let ppp = galleys.first().map_or(ppp, |g| g.pixels_per_point);
        Arc::new(Galley::concat(Arc::new(job), &galleys, ppp))
    }
}
