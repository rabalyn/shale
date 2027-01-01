//! The right-click menu on a formula (EDIT-151, ADR-0042 §6): Copy as text, Copy as image and Edit
//! formula…, on a `$…$`, a `$$…$$` and the embed of a formula SVG in the editor's Markdown preview, the
//! reading view and table cells.
//!
//! - the views find the formula under a right click (the reader's `MathAt`, the editor's math marks) and
//!   [`open`] the menu on it with a [`Hit`];
//! - [`show`] draws the menu once a frame, at the end of the window's frame, and returns the [`Pick`] when an
//!   item was chosen; the app does it (`app::formula_pick`);
//! - [`image`] is the PNG's pixels, a pure function; [`Clipboard`] is the seam the app puts them through.

use crate::math::{raster, svg, typeset};
use eframe::egui::{self, Pos2};
use std::ops::Range;
use std::path::{Path, PathBuf};

/// The pixels per point of the picture of Copy as image, on the 16 px size of a formula SVG (EDIT-145).
pub const IMAGE_SCALE: f32 = 4.0;

/// A formula under a right click: what it is and where in the note it was written.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    /// the formula as it is in the note: `$x$`, `$$x$$`, a `math` fence or the embed `![[x.svg]]`
    pub source: String,
    /// the TeX without delimiters
    pub tex: String,
    pub display: bool,
    /// the embed of a formula SVG
    pub svg: bool,
    /// the text Copy as text puts on the clipboard: the TeX with its delimiters
    pub text: String,
    /// why there is no picture of it: it does not typeset (EDIT-049)
    pub error: Option<String>,
    /// the bytes of the note it was found in (a line, a block, a table) and which of the places with the same
    /// `source` in them it is, in the order of the note: where Edit finds it
    pub region: Range<usize>,
    pub nth: usize,
    /// the table cell (table, row, column) being edited in the grid whose text `region` and `nth` are bytes of (EDIT-030): Edit then writes into the cell
    pub cell: Option<(usize, usize, usize)>,
}

impl Hit {
    /// The formula `source` (a written formula, or for `svg` an embed holding `tex`) of `region` of the note.
    pub fn new(source: &str, tex: &str, display: bool, svg: bool, region: Range<usize>, nth: usize) -> Hit {
        let text = if svg { delimited(tex, display) } else { source.to_string() };
        let error = typeset(tex, svg::SIZE, display).err();
        Hit { source: source.to_string(), tex: tex.to_string(), display, svg, text, error, region, nth, cell: None }
    }

    /// This formula as found in the text of the cell `(table, row, col)` being edited in the grid.
    pub fn in_cell(mut self, cell: (usize, usize, usize)) -> Hit {
        self.cell = Some(cell);
        self
    }
}

/// The formula at byte `at` of `text` (the markdown of a table cell being edited): a `$…$` or `$$…$$` there, or an embed of a
/// formula SVG that `embedded` knows (EDIT-145, as in the reading view), with the whole text as its region and its place
/// among equal ones counted from the start of the text.
pub fn hit_at_byte(text: &str, at: usize, embedded: impl Fn(&str) -> Option<std::sync::Arc<svg::FormulaSvg>>) -> Option<Hit> {
    let (range, tex, display, is_svg) = match crate::markdown::find_math(text).into_iter().find(|m| m.range.contains(&at)) {
        Some(m) => (m.range, text[m.tex].to_string(), m.display, false),
        None => {
            let (l, f) = crate::markdown::find_links(text).into_iter().filter(|l| l.embed && l.range.contains(&at)).find_map(|l| embedded(&l.target).map(|f| (l, f)))?;
            (l.range, f.tex.clone(), f.display, true)
        }
    };
    let source = &text[range.clone()];
    let nth = text.match_indices(source).take_while(|(i, _)| *i < range.start).count();
    Some(Hit::new(source, &tex, display, is_svg, 0..text.len(), nth))
}

/// `tex` between `$` or `$$`.
pub fn delimited(tex: &str, display: bool) -> String {
    let d = if display { "$$" } else { "$" };
    format!("{d}{}{d}", tex.trim())
}

/// What an item of the menu does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    CopyText,
    CopyImage,
    Edit,
}

/// An item that was chosen, with the formula and the note it is in.
#[derive(Clone, Debug)]
pub struct Pick {
    pub choice: Choice,
    pub hit: Hit,
    pub rel: PathBuf,
}

/// The bytes of the first of the `nth` (counted from 0) places of `source` in `region` of `text`: where the formula
/// of a [`Hit`] is. `None` when the note has changed and it is not there.
pub fn locate(text: &str, region: &Range<usize>, source: &str, nth: usize) -> Option<Range<usize>> {
    let (a, b) = (region.start.min(text.len()), region.end.min(text.len()));
    let part = text.get(a..b)?;
    part.match_indices(source).nth(nth).map(|(i, s)| a + i..a + i + s.len())
}

/// The picture of Copy as image, RGBA with straight alpha.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

/// The picture of the formula `tex`: its layout at the 16 px size of a formula SVG, drawn [`IMAGE_SCALE`] times
/// as large with black ink. On a dark theme the background is white (black ink on a transparent picture would
/// vanish where it is pasted on dark), on a light theme it is transparent. The reason when it does not typeset.
pub fn image(tex: &str, display: bool, dark: bool) -> Result<Image, String> {
    let f = typeset(tex, svg::SIZE, display)?;
    let mask = raster::rasterise(&f.layout, IMAGE_SCALE);
    let mut rgba = Vec::with_capacity(mask.alpha.len() * 4);
    for &a in &mask.alpha {
        if dark {
            // black ink of coverage `a` over white
            let v = 255 - a;
            rgba.extend_from_slice(&[v, v, v, 255]);
        } else {
            rgba.extend_from_slice(&[0, 0, 0, a]);
        }
    }
    Ok(Image { width: mask.width, height: mask.height, rgba })
}

/// Where a picture goes to: the system clipboard in the program, a recorder in tests.
pub trait Clipboard {
    fn set_image(&mut self, image: &Image) -> Result<(), String>;
}

/// The system clipboard, through `arboard`. It keeps its `arboard::Clipboard` for the life of the program: on X11
/// (and Wayland with data-control) the owner of the content serves it to whoever pastes, from a thread of that
/// object, so dropping it right after the set would lose the picture unless a clipboard manager took it over
/// (EDIT-151, #732).
#[derive(Default)]
pub struct System(Option<arboard::Clipboard>);

impl Clipboard for System {
    fn set_image(&mut self, image: &Image) -> Result<(), String> {
        let data = arboard::ImageData { width: image.width, height: image.height, bytes: std::borrow::Cow::Borrowed(&image.rgba) };
        if self.0.is_none() {
            self.0 = Some(arboard::Clipboard::new().map_err(|e| e.to_string())?);
        }
        self.0.as_mut().expect("just made").set_image(data).map_err(|e| e.to_string())
    }
}

/// The menu that is open: where, on what and in which note.
#[derive(Clone)]
struct Open {
    pos: Pos2,
    hit: Hit,
    rel: PathBuf,
    /// the pass it was opened in: the click that opened it does not close it
    pass: u64,
    /// when the menu key opened it
    keys: Option<crate::clickable::menu_key::Keys>,
    /// where it was drawn last frame
    rect: Option<egui::Rect>,
}

fn id() -> egui::Id {
    egui::Id::unique("formula-menu")
}

/// Open the menu at `pos` on `hit`, a formula of the note `rel`.
pub fn open(ctx: &egui::Context, pos: Pos2, rel: &Path, hit: Hit) {
    let pass = ctx.cumulative_pass_nr();
    // a click that stands for a key: the menu has the keyboard (TXT-013)
    let keys = crate::clickable::menu_key::by_key(ctx).then(|| crate::clickable::menu_key::Keys::new(ctx));
    ctx.data_mut(|d| d.insert_temp(id(), Some(Open { pos, hit, rel: rel.to_path_buf(), pass, rect: None, keys })));
    ctx.request_repaint();
}

/// [`open`] for the menu key: the first entry gets the keyboard (UX-003).
pub fn open_by_key(ctx: &egui::Context, pos: Pos2, rel: &Path, hit: Hit) {
    let keys = crate::clickable::menu_key::Keys::new(ctx);
    open(ctx, pos, rel, hit);
    ctx.data_mut(|d| {
        if let Some(open) = d.get_temp_mut_or_default::<Option<Open>>(id()) {
            open.keys = Some(keys);
        }
    });
}

/// Whether the pointer is on the menu that is open (as it was drawn last frame): a press there takes the keyboard from a
/// table cell's text box without ending its editing (EDIT-151, EDIT-030).
pub fn pointer_on(ctx: &egui::Context) -> bool {
    let Some(open) = ctx.data(|d| d.get_temp::<Option<Open>>(id()).flatten()) else { return false };
    // the frame it opens in the menu is not drawn yet: it will be at the pointer
    let rect = open.rect.unwrap_or_else(|| egui::Rect::from_min_size(open.pos, egui::Vec2::splat(1.0)));
    ctx.input(|i| i.pointer.interact_pos()).is_some_and(|p| rect.expand(1.0).contains(p))
}

/// Whether the menu is open.
#[cfg(test)]
pub fn is_open(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<Option<Open>>(id()).flatten().is_some())
}

fn close(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(id(), None::<Open>));
}

pub const COPY_TEXT: &str = "Copy as text";
pub const COPY_IMAGE: &str = "Copy as image";
pub const EDIT: &str = "Edit formula…";

/// The entries of a formula, for this menu and the menu of a table cell that has one: the first one and what was chosen.
pub fn entries(ui: &mut egui::Ui, hit: &Hit) -> (egui::Response, Option<Choice>) {
    let mut choice = None;
    let text = ui.button(COPY_TEXT).on_hover_text(&hit.text);
    if text.clicked() {
        choice = Some(Choice::CopyText);
    }
    let image = ui.add_enabled(hit.error.is_none(), egui::Button::new(COPY_IMAGE));
    let image = match &hit.error {
        Some(why) => image.on_disabled_hover_text(format!("This formula cannot be typeset: {why}")),
        None => image.on_hover_text("A picture of the formula, 4 times the size of a formula SVG"),
    };
    if image.clicked() {
        choice = Some(Choice::CopyImage);
    }
    if ui.button(EDIT).clicked() {
        choice = Some(Choice::Edit);
    }
    (text, choice)
}

fn chosen_id() -> egui::Id {
    egui::Id::unique("formula-menu-chosen")
}

/// A choice made in another menu that holds [`entries`]: the next [`show`] returns it.
pub fn choose(ctx: &egui::Context, pick: Pick) {
    ctx.data_mut(|d| d.insert_temp(chosen_id(), Some(pick)));
    ctx.request_repaint();
}

/// Draw the menu if it is open; the item that was chosen closes it and is returned. A click elsewhere or Escape closes it.
pub fn show(ctx: &egui::Context) -> Option<Pick> {
    if let Some(pick) = ctx.data_mut(|d| d.remove_temp::<Option<Pick>>(chosen_id())).flatten() {
        return Some(pick);
    }
    let open = ctx.data(|d| d.get_temp::<Option<Open>>(id()).flatten())?;
    let (mut choice, mut chose_text) = (None, false);
    let mut keys = open.keys;
    let area = egui::Area::new(id().with("area")).order(egui::Order::Foreground).fixed_pos(open.pos).constrain(true).show(ctx, |ui| {
        egui::Frame::popup(ui.style()).show(ui, |ui| {
            ui.set_min_width(150.0);
            ui.with_layout(egui::Layout::top_down_justified(egui::Align::LEFT), |ui| {
                let (text, picked) = entries(ui, &open.hit);
                if let Some(k) = &mut keys {
                    k.give(ui, &text);
                }
                choice = picked;
                chose_text = crate::text_select::more_entries(ui) | crate::editor::menu::popup::more_entries(ui);
            });
        });
    });
    ctx.data_mut(|d| d.insert_temp(id(), Some(Open { rect: Some(area.response.rect), keys, ..open.clone() })));
    let pressed_outside = ctx.input(|i| i.pointer.any_pressed().then(|| i.pointer.interact_pos()).flatten()).is_some_and(|p| !area.response.rect.contains(p) && !crate::editor::menu::popup::on_popup(ctx, p));
    let escape = ctx.input(|i| i.key_pressed(egui::Key::Escape));
    if choice.is_some() || chose_text || escape || (pressed_outside && ctx.cumulative_pass_nr() != open.pass) {
        close(ctx);
        if let Some(k) = keys {
            k.give_back(ctx);
        }
    }
    choice.map(|choice| Pick { choice, hit: open.hit, rel: open.rel })
}
