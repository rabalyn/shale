//! The texts of a display list as SVG (EXT-392): the runs of a text box are laid out into lines with the **metrics of the two fonts of the painter** (Ubuntu Light and Hack, which egui paints
//! with, read with `skrifa`), so a box wraps where the painter wraps it, up to what a layout without egui's fonts can know: a word is whatever lies between spaces, a word wider than the box is
//! cut by characters, a `\n` is a new line, a tab is four spaces, a bold run has the little letter spacing the painter gives it, and the lines sit in the box by `align` and `valign`, a text that is
//! larger than its box overflowing evenly about the point the alignment names. A line is one `<text>` anchored at the left edge, the middle or the right edge of the box (`text-anchor`), so
//! it stays aligned whatever font the viewer draws it with. Everything that came from the add-on is escaped; a page that holds more than [`MAX_TEXT_CHARS`] characters of text is not drawn.

use super::colors::{faded, resolve, Look};
use super::svg::{color_attrs, esc, num, Out, TooBig};
use eframe::egui::Color32;
use shale_source_protocol as proto;
use skrifa::charmap::Charmap;
use skrifa::instance::{LocationRef, Size};
use skrifa::metrics::GlyphMetrics;
use skrifa::{FontRef, MetadataProvider};
use std::sync::OnceLock;

/// The most characters of text one page is laid out for; more is a page that is too big to draw.
pub const MAX_TEXT_CHARS: usize = 2_000_000;

/// The letter spacing of a bold run, as a share of its size (the painter has no bold face).
const BOLD_SPACING: f32 = 0.03;

/// A font of the painter, parsed once.
struct Face {
    charmap: Charmap<'static>,
    advances: GlyphMetrics<'static>,
    upem: f32,
    ascent: f32,
    descent: f32,
    gap: f32,
}

impl Face {
    fn parse(data: &'static [u8]) -> Face {
        let font = FontRef::from_index(data, 0).expect("a font of the painter");
        let metrics = font.metrics(Size::unscaled(), LocationRef::default());
        Face { charmap: font.charmap(), advances: font.glyph_metrics(Size::unscaled(), LocationRef::default()), upem: metrics.units_per_em as f32, ascent: metrics.ascent, descent: metrics.descent, gap: metrics.leading }
    }

    /// The advance of `c` at `size`.
    fn advance(&self, c: char, size: f32) -> f32 {
        let units = self.charmap.map(c).and_then(|g| self.advances.advance_width(g)).unwrap_or(self.upem * 0.5);
        units * size / self.upem
    }

    /// The height of a row of text at `size`, and the distance from its top to its baseline.
    fn row(&self, size: f32) -> (f32, f32) {
        ((self.ascent - self.descent + self.gap) * size / self.upem, self.ascent * size / self.upem)
    }
}

fn face(mono: bool) -> &'static Face {
    static SANS: OnceLock<Face> = OnceLock::new();
    static MONO: OnceLock<Face> = OnceLock::new();
    if mono {
        MONO.get_or_init(|| Face::parse(epaint_default_fonts::HACK_REGULAR))
    } else {
        SANS.get_or_init(|| Face::parse(epaint_default_fonts::UBUNTU_LIGHT))
    }
}

/// A piece of a line: the run whose style it has, and the text.
type Piece = (usize, String);

/// A word or a run of spaces, in its run, with its width.
struct Token {
    run: usize,
    text: String,
    width: f32,
    space: bool,
}

/// A laid-out line.
struct Line {
    pieces: Vec<Piece>,
    width: f32,
    height: f32,
    baseline: f32,
}

fn width_of(run: &proto::Run, text: &str) -> f32 {
    let size = run.size as f32;
    let f = face(run.mono);
    let extra = if run.bold { size * BOLD_SPACING } else { 0.0 };
    text.chars().map(|c| f.advance(c, size) + extra).sum()
}

/// The words of a logical line: maximal runs of spaces or of anything else, each in its run.
fn tokens(runs: &[proto::Run], parts: &[Piece]) -> Vec<Token> {
    let mut out = Vec::new();
    for (i, text) in parts {
        let mut word = String::new();
        let mut space = false;
        for c in text.chars() {
            if !word.is_empty() && (c == ' ') != space {
                let width = width_of(&runs[*i], &word);
                out.push(Token { run: *i, text: std::mem::take(&mut word), width, space });
            }
            space = c == ' ';
            word.push(c);
        }
        if !word.is_empty() {
            let width = width_of(&runs[*i], &word);
            out.push(Token { run: *i, text: word, width, space });
        }
    }
    out
}

fn push_piece(line: &mut Vec<Piece>, run: usize, text: &str) {
    match line.last_mut() {
        Some((last, held)) if *last == run => held.push_str(text),
        _ => line.push((run, text.to_string())),
    }
}

/// One logical line cut at `max` (none: not wrapped): words are not broken unless a word is wider than the box, and the spaces where a line breaks hang and take no room.
fn wrap(runs: &[proto::Run], parts: &[Piece], max: Option<f32>, left: &mut usize) -> Result<Vec<Vec<Piece>>, TooBig> {
    let mut lines: Vec<Vec<Piece>> = Vec::new();
    let mut cur: Vec<Piece> = Vec::new();
    let mut at = 0.0f32;
    for t in tokens(runs, parts) {
        *left = left.checked_sub(t.text.chars().count()).ok_or(TooBig)?;
        let Some(m) = max else {
            push_piece(&mut cur, t.run, &t.text);
            continue;
        };
        if at + t.width > m && !cur.is_empty() {
            lines.push(std::mem::take(&mut cur));
            at = 0.0;
            if t.space {
                continue;
            }
        }
        if t.width > m && !t.space {
            // a word wider than the box is cut by characters
            for c in t.text.chars() {
                let one = c.to_string();
                let cw = width_of(&runs[t.run], &one);
                if at + cw > m && !cur.is_empty() {
                    lines.push(std::mem::take(&mut cur));
                    at = 0.0;
                }
                push_piece(&mut cur, t.run, &one);
                at += cw;
            }
        } else {
            push_piece(&mut cur, t.run, &t.text);
            at += t.width;
        }
    }
    lines.push(cur);
    Ok(lines)
}

/// The lines of a text box.
fn layout(tb: &proto::TextBox, left: &mut usize) -> Result<Vec<Line>, TooBig> {
    let mut logical: Vec<Vec<Piece>> = vec![Vec::new()];
    for (i, run) in tb.runs.iter().enumerate() {
        let text = run.text.replace('\t', "    ");
        for (k, part) in text.split('\n').enumerate() {
            if k > 0 {
                logical.push(Vec::new());
            }
            if !part.is_empty() {
                if let Some(cur) = logical.last_mut() {
                    cur.push((i, part.to_string()));
                }
            }
        }
    }
    let max = tb.wrap.then_some((tb.rect[2] as f32).max(1.0));
    let blank = tb.runs.iter().map(|r| r.size).fold(0.0, f64::max) as f32;
    let mut out = Vec::new();
    for parts in &logical {
        for pieces in wrap(&tb.runs, parts, max, left)? {
            let (mut width, mut height, mut baseline) = (0.0f32, 0.0f32, 0.0f32);
            for (i, text) in &pieces {
                let run = &tb.runs[*i];
                width += width_of(run, text);
                let (h, b) = face(run.mono).row(run.size as f32);
                height = height.max(h);
                baseline = baseline.max(b);
            }
            if pieces.is_empty() {
                (height, baseline) = face(false).row(blank);
            }
            out.push(Line { pieces, width, height, baseline });
        }
    }
    Ok(out)
}

/// The text box `tb` of an item with the opacity `opacity`, in the frame of the item (the rotation of the item is the transform of the group the caller opened).
pub(super) fn text_box(out: &mut Out, tb: &proto::TextBox, (look, opacity): (&Look, f64), left: &mut usize) -> Result<(), TooBig> {
    if tb.runs.iter().all(|r| r.text.is_empty()) || tb.runs.iter().map(|r| r.size).fold(0.0, f64::max) <= 0.0 {
        return Ok(());
    }
    let lines = layout(tb, left)?;
    let [x, y, w, h] = tb.rect.map(|v| v as f32);
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    let total: f32 = lines.iter().map(|l| l.height).sum();
    let top = match &tb.valign {
        proto::VerticalAlign::Top => y,
        proto::VerticalAlign::Bottom => y + h - total,
        _ => cy - total / 2.0,
    };
    let (anchor, edge) = match &tb.align {
        proto::TextAlign::Start => ("start", x),
        proto::TextAlign::End => ("end", x + w),
        _ => ("middle", cx),
    };
    if tb.rotation != 0.0 {
        out.put(format_args!("<g transform=\"rotate({} {} {})\">", num(tb.rotation % 360.0), num(f64::from(cx)), num(f64::from(cy))))?;
    }
    if let Some(bg) = &tb.background {
        let colour = resolve(bg, look, opacity, false).flat();
        if colour.a() > 0 {
            let widest = lines.iter().map(|l| l.width).fold(0.0, f32::max);
            let left_edge = match &tb.align {
                proto::TextAlign::Start => edge,
                proto::TextAlign::End => edge - widest,
                _ => edge - widest / 2.0,
            };
            out.put(format_args!(
                "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"{}/>",
                num(f64::from(left_edge - 2.0)),
                num(f64::from(top - 2.0)),
                num(f64::from(widest + 4.0)),
                num(f64::from(total + 4.0)),
                color_attrs("fill", colour)
            ))?;
        }
    }
    let mut line_top = top;
    for line in &lines {
        if !line.pieces.is_empty() {
            out.put(format_args!("<text x=\"{}\" y=\"{}\" text-anchor=\"{anchor}\" xml:space=\"preserve\">", num(f64::from(edge)), num(f64::from(line_top + line.baseline))))?;
            for (i, text) in &line.pieces {
                tspan(out, &tb.runs[*i], text, (look, opacity))?;
            }
            out.put(format_args!("</text>"))?;
        }
        line_top += line.height;
    }
    if tb.rotation != 0.0 {
        out.put(format_args!("</g>"))?;
    }
    Ok(())
}

fn tspan(out: &mut Out, run: &proto::Run, text: &str, (look, opacity): (&Look, f64)) -> Result<(), TooBig> {
    let colour: Color32 = match &run.paint {
        Some(p) => resolve(p, look, opacity, false).flat(),
        None => faded(look.text, opacity),
    };
    let family = if run.mono { "monospace" } else { "sans-serif" };
    let mut style = String::new();
    if run.bold {
        style.push_str(&format!(" font-weight=\"bold\" letter-spacing=\"{}\"", num(f64::from(run.size as f32 * BOLD_SPACING))));
    }
    if run.italic {
        style.push_str(" font-style=\"italic\"");
    }
    match (run.underline, run.strike) {
        (true, true) => style.push_str(" text-decoration=\"underline line-through\""),
        (true, false) => style.push_str(" text-decoration=\"underline\""),
        (false, true) => style.push_str(" text-decoration=\"line-through\""),
        (false, false) => {}
    }
    out.put(format_args!("<tspan font-family=\"{family}\" font-size=\"{}\"{style}{}>{}</tspan>", num(run.size), color_attrs("fill", colour), esc(text)))
}
