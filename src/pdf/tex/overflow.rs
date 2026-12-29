//! Text that runs past the edge of the page (TEX-107, #783). A scientific poster that holds more
//! than its boxes can, compiles to one page with no error and no overfull-box warning in the log: the
//! text of the last boxes is drawn below the page (`y` of -6300 pt on a 3370 pt page). So the check
//! looks at the compiled PDF, not at the log: does a page draw a glyph outside its box?

use hayro::hayro_interpret::font::GlyphRun;
use hayro::hayro_interpret::kurbo::{Affine, BezPath, Rect};
use hayro::hayro_interpret::{interpret_page, BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps, InterpreterCache, InterpreterSettings, SoftMask};

/// How far (in points) the starting point of a glyph may lie outside the page before it counts:
/// rounding, and the glyphs that start at an edge.
const TOLERANCE: f64 = 2.0;

/// The glyphs of a page that start outside the page box (`w` × `h`, `y` counted from the top).
struct Outside {
    w: f64,
    h: f64,
    count: usize,
}

impl<'a> Device<'a> for Outside {
    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(&mut self, _: f32, _: Option<SoftMask<'a>>, _: BlendMode, _: bool, _: bool) {}
    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, p: DrawProps<'a>, _: &DrawMode) {
        // a lone glyph is not text of the note: the page number of the scientific poster is drawn at
        // y = -125 pt of every poster, also of one that fits
        if run.glyphs().len() < 2 {
            return;
        }
        for g in run.glyphs() {
            let at = (p.transform * g.transform()).translation();
            if outside(at.x, at.y, self.w, self.h) {
                self.count += 1;
            }
        }
    }
    fn draw_image(&mut self, _: Image<'a, '_>, _: ImageDrawProps<'a>) {}
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}

/// Whether a point is outside a page of `w` × `h` points by more than the tolerance.
pub(super) fn outside(x: f64, y: f64, w: f64, h: f64) -> bool {
    x < -TOLERANCE || y < -TOLERANCE || x > w + TOLERANCE || y > h + TOLERANCE
}

/// How many glyphs, in runs of two or more, of all pages of a PDF start outside their page; none when the PDF cannot be read.
pub(super) fn glyphs_outside_the_page(pdf: &[u8]) -> Option<usize> {
    let doc = hayro::hayro_syntax::Pdf::new(pdf.to_vec()).ok()?;
    let cache = InterpreterCache::new();
    let mut total = 0;
    for page in doc.pages().iter() {
        let (w, h) = page.render_dimensions();
        let mut ctx = Context::new(Affine::IDENTITY, Rect::new(0.0, 0.0, w as f64, h as f64), &cache, page.xref(), InterpreterSettings::default());
        let mut device = Outside { w: w as f64, h: h as f64, count: 0 };
        interpret_page(page, &mut ctx, &mut device);
        total += device.count;
    }
    Some(total)
}

/// What the export says when a kind of one or a few pages (`max_pages` > 0) draws text outside its
/// pages (TEX-107). The same words as the page count's warning (TEX-094): the note is too long.
pub(super) fn text_outside_the_page(outside: Option<usize>, max_pages: usize) -> Option<String> {
    let n = outside.filter(|&n| max_pages > 0 && n > 0)?;
    Some(format!("The PDF draws {n} characters outside the page: the note is too long for this kind, the end of it is cut off. Shorten the note, or choose a kind of several pages."))
}
