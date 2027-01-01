//! Which pages the PDF of a drawing has (DRAW-064, SHAPE-113). One function lays them out, for the export and for what the
//! dialog says beforehand, so that the two cannot differ. Where a split drawing is cut is the paper module's (DRAW-075).

pub(super) mod facts;

use super::{drawn_of, view_into, ExportOptions, Paper, Tiles, MM};
use crate::diagram_canvas::REACH;
use crate::drawing::{Scene, View, LEAST_REACH_PT};
use crate::i18n::{tr, tr_args, tr_count};
use crate::paper::{cut_pages, Area, OnPaper, PaperError, Scale, Sheet, Split, MARGIN_MM, MAX_PAGES, PT_PER_UNIT};
use crate::pdf::credits::Lines;
use crate::pdf::write::{text_width, FontKind, Page, Rgba, TextStyle};
use crate::shapes::makers::{Drawn, Lookup, Mark};
use eframe::egui::{Pos2, Rect, Vec2};
use std::cell::RefCell;
use std::sync::Arc;

/// What the layout needs of a drawing.
#[derive(Clone, Debug)]
pub struct DrawingFacts {
    /// [`Scene::shown_box`]
    shown: Option<Rect>,
    marks: Vec<Mark>,
    painted: facts::Painted,
    /// the last words of [`said`], with what they were counted for: the dialog asks on every frame
    said: RefCell<Option<Said>>,
    /// how often the pages were counted
    #[cfg(test)]
    counted: std::cell::Cell<usize>,
}

#[derive(Clone, Debug)]
struct Said {
    asked: Asked,
    /// what the line of the makers was made with; held, so that no other one can come to lie at its address
    makers: Arc<Lookup>,
    words: Result<String, String>,
}

/// What of the options the number of pages depends on, beside the libraries of the makers.
#[derive(Clone, PartialEq, Debug)]
struct Asked {
    paper: Paper,
    switches: [bool; 3],
    margins_mm: [f32; 4],
    tiles: Option<Tiles>,
    language: u64,
    /// whether the libraries of the makers are read: a job can do that later, and the line gets longer
    makers_read: bool,
}

impl Asked {
    fn of(opts: &ExportOptions) -> Asked {
        Asked { paper: opts.paper, switches: [opts.landscape, opts.fill_page, opts.notices], margins_mm: opts.margins_mm, tiles: opts.tiles, language: crate::i18n::language_generation(), makers_read: opts.shape_makers.known().is_some() }
    }
}

impl DrawingFacts {
    pub fn of(scene: &Scene) -> Self {
        DrawingFacts {
            shown: scene.shown_box(),
            marks: drawn_of(scene).0,
            painted: facts::Painted::of(scene),
            said: RefCell::default(),
            #[cfg(test)]
            counted: Default::default(),
        }
    }
}

/// The drawing on one page.
pub(super) struct Picture {
    pub view: View,
    /// `[x, y, width, height]` in points that the drawing stays inside
    pub clip: Option<[f32; 4]>,
    /// the box of the drawing that this page shows: what lies outside is not drawn
    pub only: Option<Rect>,
    /// the place of the page among the others, when there is more than one
    pub name: Option<String>,
}

/// The pages: those with the drawing, then those with rows of the makers' line only.
pub(super) struct Layout {
    pub size: [f32; 2],
    pub pictures: Vec<Picture>,
    /// the rows below the drawing on its last page, with their upper left corner
    pub below: Lines,
    pub below_at: [f32; 2],
    pub after: Vec<Lines>,
    pub after_at: [f32; 2],
}

impl Layout {
    pub(super) fn pages(&self) -> usize {
        self.pictures.len() + self.after.len()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Place {
    Here,
    After,
}

/// Where the line of the makers goes when the drawing is split into pages: whole into the free room below the drawing on the
/// last page, else onto a page after it. All rows or none stand under the drawing.
fn notice_place(height: f32, room: f32) -> Place {
    if height <= room {
        Place::Here
    } else {
        Place::After
    }
}

pub(super) fn lay_out(facts: &DrawingFacts, opts: &ExportOptions) -> Result<Layout, String> {
    let shown = facts.shown.ok_or("The drawing is empty")?;
    match opts.tiled() {
        Some((sheet, tiles)) => at_scale(shown, facts, opts, sheet, tiles),
        None => Ok(one_page(shown, facts, opts)),
    }
}

/// The drawing on one page: the page fits it, or it is made to fit the paper.
fn one_page(shown: Rect, facts: &DrawingFacts, opts: &ExportOptions) -> Layout {
    let [top, right, bottom, left] = opts.margins();
    let natural = Vec2::new(shown.width(), shown.height()) * 0.75; // 100% = screen pixels at 96 dpi
    let fit = opts.paper == Paper::FitDrawing;
    // a small drawing is widened for its line, so that the line is no narrow column
    let line_width = if fit { natural.x.max(240.0) } else { opts.page_size()[0] - left - right };
    let lines = opts.credits(Drawn(facts.marks.clone()), line_width);
    let line_height = lines.height();
    let [pw, ph] = if fit {
        let width = if lines.is_empty() { natural.x } else { line_width };
        [width + left + right, natural.y + line_height + top + bottom]
    } else {
        opts.page_size()
    };
    // on a paper size the picture keeps two thirds of the height; what does not fit follows on pages of its own
    let mut rest = lines;
    let below = rest.take(if fit { line_height } else { (ph - top - bottom) / 3.0 });
    let (aw, ah) = (pw - left - right, ph - top - bottom - below.height());
    let k = if fit {
        1.0
    } else if opts.fill_page {
        (aw / natural.x).min(ah / natural.y)
    } else {
        (aw / natural.x).min(ah / natural.y).min(1.0)
    };
    let (dw, dh) = (natural.x * k, natural.y * k);
    let view = view_into(shown, [left + (aw - dw) / 2.0, top + (ah - dh) / 2.0, dw, dh]);
    let mut after = Vec::new();
    while !rest.is_empty() {
        after.push(rest.take(ph - top - bottom));
    }
    Layout { size: [pw, ph], pictures: vec![Picture { view, clip: None, only: None, name: None }], below, below_at: [left, top + ah], after, after_at: [left, top] }
}

/// The row as a letter (A to Z, then AA) and the column as a number, both from 1.
fn place_name(row: usize, column: usize) -> String {
    let mut letters = Vec::new();
    let mut rest = row + 1;
    while rest > 0 {
        rest -= 1;
        letters.push(char::from(b'A' + (rest % 26) as u8));
        rest /= 26;
    }
    format!("{}{}", letters.iter().rev().collect::<String>(), column + 1)
}

/// The pages of a split with their views: each starts at the upper left margin and ends at its cuts.
fn pictures(split: &Split, scale: Scale, sheet: Sheet) -> Vec<Picture> {
    let margin = MARGIN_MM as f32 * MM;
    let [cw, ch] = sheet.size_mm().map(|mm| mm as f32 * MM - 2.0 * margin);
    let zoom = (PT_PER_UNIT * scale.value() / 100.0) as f32;
    let last = place_name(split.rows - 1, split.columns - 1);
    split
        .pages
        .iter()
        .map(|page| {
            let [left, top, right, bottom] = page.content.map(|v| v as f32);
            let view = View { origin: Pos2::new(margin, margin), offset: Vec2::new(-left, -top), zoom };
            let clip = [margin, margin, ((right - left) * zoom).min(cw), ((bottom - top) * zoom).min(ch)];
            let name = (split.pages.len() > 1).then(|| tr_args("export-page-name", &[("page", &place_name(page.row, page.column)), ("last", &last)]));
            Picture { view, clip: Some(clip), only: Some(Rect::from_min_max(Pos2::new(left, top), Pos2::new(right, bottom))), name }
        })
        .collect()
}

/// The place of a page in its lower right margin, above what a printer leaves out.
pub(super) fn draw_name(page: &mut Page, [width, height]: [f32; 2], name: &str) {
    const SIZE: f32 = 7.0;
    // readable on the white and on the dark page
    let grey = Rgba(120, 120, 120, 255);
    let x = width - MARGIN_MM as f32 * MM - text_width(FontKind::Sans, SIZE, name);
    page.text(TextStyle::plain(FontKind::Sans, SIZE, grey), x, height - 6.0 * MM, name);
}

/// The drawing split into pages of `sheet` at the print scale: the exact size of the sheet, its margins of 10 mm.
fn at_scale(shown: Rect, facts: &DrawingFacts, opts: &ExportOptions, sheet: Sheet, tiles: Tiles) -> Result<Layout, String> {
    let scale = Scale::percent(tiles.percent).map_err(refused)?;
    let zoom = (PT_PER_UNIT * scale.value() / 100.0) as f32;
    // the floors of the strokes are the same on paper at every scale
    let around = LEAST_REACH_PT / zoom;
    let world = Rect::from_center_size(Pos2::ZERO, Vec2::splat(2.0 * REACH));
    let all = facts.painted.reach.map_or(shown, |reach| shown.union(reach.expand(around).intersect(world)));
    let area = Area::of(Some([all.min.x, all.min.y, all.max.x, all.max.y].map(f64::from))).map_err(refused)?;
    let on = OnPaper { keep: &facts.painted.keep, prefer: &facts.painted.prefer, boxes: &facts.painted.boxes, lines: &facts.painted.lines, around: f64::from(around) };
    let split = cut_pages(area, sheet, scale, tiles.anchor, tiles.overlap, on).map_err(refused)?;
    let size = sheet.size_mm().map(|mm| mm as f32 * MM);
    let margin = MARGIN_MM as f32 * MM;
    let [cw, ch] = size.map(|side| side - 2.0 * margin);
    // what is free below the drawing on the last page that is printed
    let drawn_to = split.pages.last().map_or(0.0, |page| (area.edges()[3].min(page.content[3]) - page.content[1]) as f32 * zoom);
    let mut lines = opts.credits(Drawn(facts.marks.clone()), cw);
    let below = match notice_place(lines.height(), (ch - drawn_to).max(0.0)) {
        Place::Here => std::mem::take(&mut lines),
        Place::After => Lines::default(),
    };
    let mut after = Vec::new();
    while !lines.is_empty() {
        after.push(lines.take(ch));
    }
    let below_at = [margin, margin + ch - below.height()];
    Ok(Layout { size, pictures: pictures(&split, scale, sheet), below, below_at, after, after_at: [margin, margin] })
}

fn refused(e: PaperError) -> String {
    match e {
        PaperError::TooManyPages(count) => tr_args("export-pages-too-many", &[("count", &count.to_string()), ("most", &MAX_PAGES.to_string())]),
        PaperError::Empty => "The drawing is empty".to_string(),
        _ => tr("export-pages-range"),
    }
}

/// What the dialog says before the export: how many pages come out, and how many of them are there for the makers' line.
pub(in crate::pdf) fn said(facts: &DrawingFacts, opts: &ExportOptions) -> Result<String, String> {
    let asked = Asked::of(opts);
    if let Some(kept) = facts.said.borrow().as_ref().filter(|kept| kept.asked == asked && Arc::ptr_eq(&kept.makers, &opts.shape_makers)) {
        return kept.words.clone();
    }
    let words = count(facts, opts);
    facts.said.replace(Some(Said { asked, makers: opts.shape_makers.clone(), words: words.clone() }));
    words
}

#[cfg(test)]
impl DrawingFacts {
    /// How often [`said`] counted the pages.
    pub(in crate::pdf) fn times_counted(&self) -> usize {
        self.counted.get()
    }
}

fn count(facts: &DrawingFacts, opts: &ExportOptions) -> Result<String, String> {
    #[cfg(test)]
    facts.counted.set(facts.counted.get() + 1);
    // (this counts on the UI thread: with what was read, no file is opened)
    let opts = ExportOptions { shape_makers: std::sync::Arc::new(opts.shape_makers.as_read()), ..opts.clone() };
    let layout = lay_out(facts, &opts)?;
    let pages = tr_count("export-pages-count", layout.pages());
    Ok(match layout.after.len() {
        0 => pages,
        notices => tr_args("export-pages-notices", &[("pages", &pages), ("notices", &notices.to_string())]),
    })
}

#[cfg(test)]
mod tests;
