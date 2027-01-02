//! Reading view: renders a note without markdown syntax. Links are clickable (blue = exists,
//! red = missing), checkboxes toggle, and `![[drawing.excalidraw]]` embeds show the drawing.

use crate::colour_tags;
use crate::drawing::{self, Scene};
use crate::editor::{char_under, heading_scale, FOOTNOTE_TEXT, SCRIPT_SCALE};
use crate::fold::{FoldCmd, FoldKind};
use crate::fold_ui::{FoldUi, Frame, ReaderFolds, Widget};
use crate::markdown::{self, LinkSpan};
use crate::syntax;
use crate::theme;
use crate::vault::{FileKind, Vault};
use eframe::egui::{self, text::LayoutJob, Color32, CornerRadius, FontFamily, FontId, Galley, Pos2, Rect, Sense, Stroke, TextFormat, Ui, Vec2};
use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// The task row the pointer is over, as `(note, offset of the check)`; a note of `None` is the one the
/// reader shows. Set while a task row is drawn, taken by the key `normal.toggle_task` (KEY-045).
type HoveredTask = (Option<PathBuf>, usize);

fn hovered_task_id() -> egui::Id {
    egui::Id::unique("hovered-task")
}

/// Say that the pointer is over the task whose check is at `offset` (of `rel`, or of the shown note).
pub fn note_hovered_task(ctx: &egui::Context, rel: Option<PathBuf>, offset: usize) {
    ctx.data_mut(|d| d.insert_temp::<HoveredTask>(hovered_task_id(), (rel, offset)));
}

/// The task row the pointer was over when the views were drawn last, once.
pub fn take_hovered_task(ctx: &egui::Context) -> Option<HoveredTask> {
    ctx.data_mut(|d| d.remove_temp::<HoveredTask>(hovered_task_id()))
}

/// Draw a text that is not the note of the view (an embedded part, a preview): a task row in it is not the one the key of the view ticks (TASK-012).
pub(crate) fn keeping_hovered_task<R>(ctx: &egui::Context, draw: impl FnOnce() -> R) -> R {
    let before = take_hovered_task(ctx);
    let drawn = draw();
    ctx.data_mut(|d| match before {
        Some(task) => {
            d.insert_temp::<HoveredTask>(hovered_task_id(), task);
        }
        None => d.remove::<HoveredTask>(hovered_task_id()),
    });
    drawn
}

pub enum ReaderAction {
    OpenLink {
        target: String,
        /// the heading the link names (LINK-015)
        heading: Option<String>,
        new_tab: bool,
        /// a byte of the note's text inside the clicked link (LINK-043); none when the link is not one of the note's own text
        at: Option<usize>,
    },
    ToggleTask(usize),
    /// The card of the front matter, edited: set this property of the note to this value (EDIT-180).
    SetProperty {
        key: String,
        value: crate::properties::Value,
    },
    /// The edited card: take this property out of the note (EDIT-182).
    RemoveProperty(String),
    /// The edited card: add the property `key` with no value, of this type (EDIT-182).
    AddProperty {
        key: String,
        ty: crate::properties::PropType,
    },
    /// The edited card: this property name has this type from now on, in the vault's settings (EDIT-183).
    DeclareType {
        key: String,
        ty: crate::properties::PropType,
    },
    /// A click on the title of a foldable callout: write this fold mark over the other at the byte offset (EDIT-159).
    ToggleCallout {
        offset: usize,
        to: crate::callout::Fold,
    },
    /// "Add person" at an attendee list (EDIT-468): the byte of its head line.
    AddAttendee {
        offset: usize,
    },
    OpenFile(PathBuf),
    /// the file in the system's program (the Open button of an embedded text file, EDIT-205)
    OpenInProgram(PathBuf),
    /// A web link: open in the default browser.
    OpenUrl(String),
    /// A click on a chip (an address an add-on knows, `link_chip`, FRG-206): open the thing it names in the window of the add-on.
    OpenChip(String),
    /// A date of a property card: show this day (a day number, `time`) in the calendar (EDIT-108).
    OpenDay(i64),
    /// "Copy into the vault" on an outside embed: the link target whose file is to be copied (MEDIA-021)
    CopyOutside(String),
    /// Confirm or Reject on the possible matches of a Zammad contact with the own address book (ZAM-064, ZAM-066)
    MatchContact(crate::contacts::matching::Decision),
    /// an answer to a value that waits, at its note (NAV-085)
    Waiting(Box<crate::people::waiting::Entry>, crate::people::waiting::answer::Answer),
}

mod details;
#[cfg(test)]
mod details_tests;
mod text_embed;
mod thesis;
#[cfg(test)]
mod thesis_tests;
mod transclude;

/// What the reading view shows besides the text: the numbers of the headings by line (LINK-014)
/// and the line of a heading to scroll to (LINK-015).
#[derive(Default)]
pub struct Extras<'a> {
    pub numbers: HashMap<usize, String>,
    pub scroll_to: Option<usize>,
    /// a line a jump is landing on (EDIT-333): where its block is drawn is written to the cell
    pub landing: Option<(usize, &'a std::cell::Cell<Option<egui::Rect>>)>,
    /// where the line at the top of the visible part is written, for the outline (LINK-028)
    pub top: Option<&'a std::cell::Cell<Option<usize>>>,
    /// how the front matter is drawn (CFG-050)
    pub properties: crate::config::PropertiesView,
    /// the most lines of the properties card before it scrolls (CFG-088); 0: the default
    pub card_lines: usize,
    /// the folds of the note, shared with its editor (EDIT-095)
    pub folds: Option<RefCell<ReaderFolds<'a>>>,
    /// the document of the note: its numbers, and its citations formatted (EDIT-127)
    pub thesis: Option<std::sync::Arc<crate::thesis::View>>,
    /// a right click on a formula opens its menu (EDIT-151): on in the reading view of a note, off in a preview and in an embedded note
    pub formula_menu: bool,
    /// the text is a piece of a note, not a note (an article in the reading pane of an add-on's view, EXT-123): a `---` line at its start
    /// is text, not front matter, and no `lang` of such a block changes how callouts are titled
    pub body_only: bool,
    /// the text is the body of a callout of a note in this language, its quote marks taken off (EDIT-159): it has no
    /// properties, no folds, no jump of a footnote and no labels by line, and the footnotes are the note's
    pub(crate) nested: Option<Nested>,
}

impl Extras<'_> {
    /// The block of the line `line` was drawn: the view goes to it when it is asked for, and a landing is told where it is.
    fn arrive(&self, line: usize, block: &egui::Response) {
        if let Some((_, at)) = self.landing.filter(|(wanted, _)| *wanted == line) {
            at.set(Some(block.rect));
        }
        if self.scroll_to == Some(line) {
            block.scroll_to_me_animation(Some(egui::Align::TOP), egui::style::ScrollAnimation::none());
        }
    }
}

/// Where the body of a callout is drawn (EDIT-159): the language of the note and the id of the callout.
#[derive(Clone, Copy)]
pub(crate) struct Nested {
    lang: crate::thesis::Lang,
    id: egui::Id,
    /// the body of an attendee list (EDIT-469): its tick boxes say who is present and are no tasks
    attends: bool,
    /// inside a callout: a tick box gets an outline that stands out from the tint (EDIT-469)
    boxed: bool,
}

impl Nested {
    /// A block inside the body that `outer` is: what was said of the callout around it stays.
    fn within(outer: Option<Nested>, lang: crate::thesis::Lang, id: egui::Id) -> Self {
        Self { lang, id, attends: outer.is_some_and(|n| n.attends), boxed: outer.is_some_and(|n| n.boxed) }
    }
}

impl Extras<'_> {
    /// The numbers of the headings of `text` by line; none when numbering is off for the note
    /// (`vault_default` is the setting, the front matter can override it, CFG-040).
    pub fn numbers_of(text: &str, vault_default: bool) -> HashMap<usize, String> {
        if !markdown::headings_numbered(text, vault_default) {
            return HashMap::new();
        }
        markdown::heading_numbers(text).into_iter().filter_map(|(line, _, _, n)| n.map(|n| (line, n))).collect()
    }

    /// [`Extras::numbers_of`] for a note that may belong to a book: there the numbers are those the
    /// exports print (BOOK-025), else the note's own.
    pub fn numbers_in(text: &str, vault_default: bool, thesis: &crate::thesis::View) -> HashMap<usize, String> {
        Self::numbers_with(text, vault_default, thesis.heading_numbers())
    }

    /// [`Extras::numbers_in`] with the book's numbers of the note given (none: it stands alone), the
    /// one rule of the editor, the reading view, the outline and the link preview (BOOK-025).
    pub fn numbers_with(text: &str, vault_default: bool, book: Option<&HashMap<usize, String>>) -> HashMap<usize, String> {
        match book {
            Some(book) if markdown::headings_numbered(text, vault_default) => book.clone(),
            Some(_) => HashMap::new(),
            None => Self::numbers_of(text, vault_default),
        }
    }

    /// The number of the heading at `line`: none when numbering is off for the note, else the book's when the note belongs to one
    /// (none: it stands alone) and the heading's own `own` otherwise (BOOK-025). The rule of [`Extras::numbers_with`] for one heading, for a caller
    /// that has the headings already (the outline, PERF-051).
    pub fn number_for<'a>(numbered: bool, book: Option<&'a HashMap<usize, String>>, line: usize, own: Option<&'a String>) -> Option<&'a String> {
        if !numbered {
            return None;
        }
        match book {
            Some(book) => book.get(&line),
            None => own,
        }
    }
}

/// What the reading view draws embeds from.
pub struct Caches<'a> {
    pub scenes: &'a mut SceneCache,
    pub media: &'a crate::media::MediaPlayer,
}

/// How long a drawing is trusted without asking the disk whether the file changed (MEDIA-024): a
/// frame must not `stat` a file of a vault on a share, #516.
const SCENE_RECHECK: std::time::Duration = std::time::Duration::from_secs(2);

/// Parsed drawings, re-read when the file changes (looked at again after `SCENE_RECHECK`).
#[derive(Default)]
pub struct SceneCache {
    map: HashMap<PathBuf, (Option<SystemTime>, Scene, std::time::Instant)>,
}

impl SceneCache {
    pub fn get(&mut self, vault: &Vault, rel: &Path) -> Option<&Scene> {
        self.get_at(vault, rel, std::time::Instant::now())
    }

    /// `get` at a given time, so that the interval can be tested without waiting for it.
    fn get_at(&mut self, vault: &Vault, rel: &Path, now: std::time::Instant) -> Option<&Scene> {
        let fresh = self.map.get(rel).is_some_and(|(_, _, at)| now.saturating_duration_since(*at) < SCENE_RECHECK);
        if !fresh {
            let abs = vault.abs(rel);
            let mtime = std::fs::metadata(&abs).and_then(|m| m.modified()).ok();
            let stale = self.map.get(rel).map(|(m, _, _)| *m != mtime).unwrap_or(true);
            if stale {
                let scene = Scene::read_file(&abs).ok()?;
                self.map.insert(rel.to_path_buf(), (mtime, scene, now));
            } else if let Some(e) = self.map.get_mut(rel) {
                e.2 = now;
            }
        }
        self.map.get(rel).map(|(_, s, _)| s)
    }
    pub fn put(&mut self, rel: &Path, scene: Scene) {
        self.map.insert(rel.to_path_buf(), (None, scene, std::time::Instant::now()));
    }
}

/// A drawing file, parsed once per file version and kept in egui's memory (used by the editor).
pub fn scene_cached(ctx: &egui::Context, abs: &Path) -> Option<std::sync::Arc<Scene>> {
    let mtime = std::fs::metadata(abs).and_then(|m| m.modified()).ok();
    let id = egui::Id::unique(("shale-scene", abs.to_path_buf(), mtime));
    if let Some(s) = ctx.data(|d| d.get_temp::<Option<std::sync::Arc<Scene>>>(id)) {
        return s;
    }
    let scene = Scene::read_file(abs).ok().map(std::sync::Arc::new);
    ctx.data_mut(|d| d.insert_temp(id, scene.clone()));
    scene
}

/// The markers Shale wrote on `line`: where their text starts, where their word and date start, where they end.
fn own_marks(line: &str, runs: &[colour_tags::Run]) -> Vec<(usize, usize, usize)> {
    let words = crate::people::groups::markers::Words::current();
    let marks = runs.iter().filter(|r| r.kind == colour_tags::Kind::Mark);
    marks.filter_map(|r| crate::people::groups::markers::own_stamp(&line[r.inner()], r.rgba, &words).map(|at| (r.inner().start, r.inner().start + at, r.inner().end))).collect()
}

/// The background of the `<mark>` around `st` and the colour of the text on it; `screen`: on the page of the theme, else on paper. The word
/// and date of a marker of Shale's are small (EDIT-479).
fn on_marked(st: &Inline, screen: bool, f: &mut TextFormat) {
    let Some(bg) = st.bg else { return };
    let page = if screen { theme::palette().bg_primary } else { Color32::WHITE };
    let ink = if st.own_mark == 2 { theme::palette().muted } else { f.color };
    (f.background, f.color) = crate::themes::on_mark(bg, page, ink, st.own_mark > 0, st.fg.is_some());
    if st.own_mark == 2 {
        f.font_id.size *= 0.8;
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
struct Inline {
    bold: bool,
    italic: bool,
    strike: bool,
    code: bool,
    highlight: bool,
    /// the innermost `<mark style="background: …">` and `<span style="color: …">` here (EDIT-028)
    bg: Option<[u8; 4]>,
    fg: Option<[u8; 4]>,
    /// inside a marker that Shale wrote for a group (EDIT-479): 1 its text, 2 its word and date
    own_mark: u8,
    /// inside `<u>` (EDIT-051)
    under: bool,
    /// inside `<sub>` or `<sup>`, the innermost of them
    script: Option<colour_tags::Kind>,
}

/// What a footnote link span stands for (EDIT-050): spans of the layout of a line that are not
/// links, but marks that jump to the other end of a footnote.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Foot {
    /// the mark of a reference: goes to the definition
    #[default]
    Reference,
    /// the label of a definition: goes back to the first reference
    Definition,
}

/// The mark of a span that stands for an inline footnote `^[text]` (EDIT-167): its `alias` is the
/// number it shows and its `target` the text, which is its tooltip.
pub(crate) const INLINE_NOTE: &str = "\u{1}inline-footnote";

/// The spans of the inline footnotes of a note (EDIT-167), each drawn in the place of its text as its
/// number, raised, with the text as its tooltip.
fn inline_note_spans(text: &str, notes: &markdown::Footnotes) -> Vec<(LinkSpan, bool)> {
    let lines = markdown::lines_with_offsets(text);
    notes
        .inline
        .iter()
        .map(|n| {
            let at = lines[n.line].0;
            let range = at + n.range.start..at + n.range.end;
            (
                LinkSpan {
                    target_range: range.clone(),
                    range,
                    target: text[at + n.text.start..at + n.text.end].trim().to_string(),
                    heading: Some(INLINE_NOTE.to_string()),
                    alias: Some(n.number.to_string()),
                    embed: false,
                    markdown_style: false,
                    title: None,
                },
                true,
            )
        })
        .collect()
}

const FOOT_REF: &str = "\u{1}footnote-reference";
const FOOT_DEF: &str = "\u{1}footnote-definition";

fn footnote_span(range: Range<usize>, label: &str, kind: Foot) -> LinkSpan {
    LinkSpan { target_range: range.clone(), range, target: label.to_string(), heading: Some(if kind == Foot::Reference { FOOT_REF } else { FOOT_DEF }.to_string()), alias: None, embed: false, markdown_style: false, title: None }
}

/// The footnote a link span of [`inline_painted`] stands for: what it is and its label.
pub(crate) fn footnote_of(l: &LinkSpan) -> Option<(Foot, &str)> {
    match l.heading.as_deref() {
        Some(FOOT_REF) => Some((Foot::Reference, &l.target)),
        Some(FOOT_DEF) => Some((Foot::Definition, &l.target)),
        _ => None,
    }
}

/// Where a line's text got its own colours (EDIT-029): its bytes in the job's text, the background
/// and the text colour as written. The PDF export draws these exactly as written.
pub(crate) type Paint = (Range<usize>, Option<[u8; 4]>, Option<[u8; 4]>);

/// A formula in a line (EDIT-048): where its TeX stands in the job's text (hidden when it was
/// typeset, with room for the formula before it; shown as code when not), what came of it and the
/// colour and size it is drawn in.
#[derive(Clone)]
pub(crate) struct MathAt {
    pub range: Range<usize>,
    pub formula: crate::math::Typeset,
    pub color: Color32,
    pub size: f32,
    /// the TeX of a formula SVG that the hidden text is the embed of (EDIT-146); none for a formula written in the text
    pub svg_tex: Option<String>,
    /// the TeX without delimiters and whether it is display math (the `display` flag of a formula SVG): what a right click on it works with (EDIT-151)
    pub tex: String,
    pub display: bool,
}

/// A picture embed that is drawn inside a line of text instead of its link text (EDIT-114,
/// PDF-030): where the file is, its own size in pixels and, on the screen, its texture.
#[derive(Clone)]
pub(crate) struct InlinePicture {
    pub path: PathBuf,
    pub size: Vec2,
    pub texture: Option<egui::TextureId>,
}

/// How high a picture inside a line is, in lines (EDIT-114, TEX-031).
pub(crate) const PICTURE_HEIGHT: f32 = 0.9;

/// How far the bottom of a picture inside a line is below the baseline, in lines.
pub(crate) const PICTURE_DROP: f32 = 0.2;

/// The size of a picture inside a line `line` points high: [`PICTURE_HEIGHT`] of it high, as wide
/// as its proportions say, scaled down with them to fit `max_width`.
pub(crate) fn inline_picture_size(natural: Vec2, line: f32, max_width: f32) -> Vec2 {
    let height = line * PICTURE_HEIGHT;
    let width = height * natural.x / natural.y.max(1.0);
    let k = if width > max_width { max_width / width } else { 1.0 };
    Vec2::new(width * k, height * k)
}

/// The size of the picture of the embed `l` inside a line `line` points high: the size its link
/// gives it when that is small (`![[icon.png|18]]`, EDIT-191), else [`inline_picture_size`]; at
/// most `max_width` wide in both cases, in proportion.
pub(crate) fn inline_picture_size_of(natural: Vec2, l: &LinkSpan, line: f32, max_width: f32) -> Vec2 {
    let ask = l.embed_ask();
    match crate::embed_size::inline_size(natural, ask.width, ask.height, line) {
        Some(size) => size * (max_width / size.x).min(1.0),
        None => inline_picture_size(natural, line, max_width),
    }
}

/// Whether the picture of the embed `l` stands in a line `line` points high at the small size of its link (EDIT-191).
fn is_small_inline(natural: Vec2, l: &LinkSpan, line: f32) -> bool {
    let ask = l.embed_ask();
    crate::embed_size::inline_size(natural, ask.width, ask.height, line).is_some()
}

#[derive(Default)]
struct PicturesInScope {
    by_target: HashMap<String, InlinePicture>,
    max_width: f32,
}

thread_local! {
    /// The pictures that are drawn inside lines of the note being laid out (EDIT-114).
    static PICTURES: RefCell<PicturesInScope> = RefCell::new(PicturesInScope::default());
}

/// The pictures of a note by the target of the embed as written, and the width a picture is at
/// most, in force while this value lives: [`painted`] leaves the room of a picture in the line for
/// an embed named here, and shows every other as its link text. Without one nothing is named, so
/// the LaTeX export, the task list and the outline keep the link text. The pictures before come
/// back when it is dropped.
pub(crate) struct InlinePictures(PicturesInScope);

impl InlinePictures {
    pub fn set(by_target: HashMap<String, InlinePicture>, max_width: f32) -> Self {
        InlinePictures(PICTURES.with(|p| std::mem::replace(&mut *p.borrow_mut(), PicturesInScope { by_target, max_width })))
    }
}

impl Drop for InlinePictures {
    fn drop(&mut self) {
        PICTURES.with(|p| *p.borrow_mut() = std::mem::take(&mut self.0));
    }
}

/// The picture the embed of `target` is drawn as inside a line, and the width it is at most (see [`InlinePictures`]).
pub(crate) fn inline_picture(target: &str) -> Option<(InlinePicture, f32)> {
    PICTURES.with(|p| {
        let p = p.borrow();
        p.by_target.get(target).map(|pic| (pic.clone(), p.max_width))
    })
}

/// The link text of a picture inside a line as hidden text of a row `line` points high, with
/// `room` points for the picture before it. The first character is a section of its own: the room
/// is the leading space of the rest, which the text layout drops at the start of a row. A blank
/// is no place to break the text, and the text is two characters at least.
fn append_picture_room(job: &mut LayoutJob, shown: &str, room: f32, line: f32, extra: f32) {
    let mut text: String = shown.chars().map(|c| if c.is_whitespace() { '_' } else { c }).collect();
    while text.chars().count() < 2 {
        text.push('_');
    }
    let format = TextFormat { font_id: FontId::proportional(crate::math::paint::HIDDEN_SIZE), color: Color32::TRANSPARENT, line_height: Some(line), ..Default::default() };
    let first = crate::math::paint::room_starts(&text);
    // a picture taller than the line makes the row taller through the first character, so the line height of the rest stays the line's (EDIT-191)
    job.append(&text[..first], 0.0, TextFormat { line_height: Some(line + extra), ..format.clone() });
    job.append(&text[first..], room, format);
}

/// A line as a layout job, the links in it and its formulas.
pub(crate) type InlineJob = (LayoutJob, Vec<(Range<usize>, LinkSpan, bool)>, Vec<MathAt>);

/// A line as a layout job, the links in it, its coloured text and its formulas.
pub(crate) type Painted = (LayoutJob, Vec<(Range<usize>, LinkSpan, bool)>, Vec<Paint>, Vec<MathAt>);

/// The text of a fenced code block, coloured by its language (EDIT-032; plain when there is none).
fn code_job(word: &str, code: &str, size: f32) -> LayoutJob {
    let format = |color| TextFormat { font_id: FontId::new(size, FontFamily::Monospace), color, ..Default::default() };
    let mut job = LayoutJob::default();
    let mut at = 0;
    for (r, kind) in syntax::highlight_shown(word, code).spans.iter() {
        job.append(&code[at..r.start], 0.0, format(theme::palette().code));
        job.append(&code[r.clone()], 0.0, format(theme::palette().syntax(*kind)));
        at = r.end;
    }
    job.append(&code[at..], 0.0, format(theme::palette().code));
    job
}

/// Turn one line of markdown into display text with formats and link positions.
pub(crate) fn inline_job(line: &str, links: &[(LinkSpan, bool)], size: f32, base_color: Color32, strike_all: bool) -> InlineJob {
    let (job, spans, _, maths) = painted(line, links, size, base_color, strike_all, false, true);
    (job, spans, maths)
}

/// `inline_job`, and the text that has colours of its own. A link to a person is drawn like any other link: the exports that read the
/// spans (the PDF) colour it themselves with [`person_look`] (PPL-013, #1188).
pub(crate) fn inline_painted(line: &str, links: &[(LinkSpan, bool)], size: f32, base_color: Color32, strike_all: bool) -> Painted {
    painted(line, links, size, base_color, strike_all, false, false)
}

/// The text of a table cell as `inline_painted` lays it out, with `<br>` as a line break (EDIT-045).
pub(crate) fn cell_painted(line: &str, links: &[(LinkSpan, bool)], size: f32, base_color: Color32) -> Painted {
    painted(line, links, size, base_color, false, true, false)
}

/// [`cell_painted`] for the screen: a link to a person is drawn in the person's colour (PPL-013).
pub(crate) fn cell_painted_people(line: &str, links: &[(LinkSpan, bool)], size: f32, base_color: Color32) -> Painted {
    painted(line, links, size, base_color, false, true, true)
}

/// The web links and event links of a line as link spans whose target is the address.
fn web_spans(line: &str) -> Vec<(LinkSpan, bool)> {
    crate::link_preview::links_in(line).into_iter().map(|w| (LinkSpan { range: w.range, target_range: w.label_range, target: w.url, heading: None, alias: Some(w.label), embed: false, markdown_style: true, title: None }, true)).collect()
}

/// The pointer on a link to a calendar event (CAL-056): its title and time as a tooltip, and a click follows it.
fn follow_event(ui: &Ui, resp: &egui::Response, address: &str, out: &mut Option<ReaderAction>) {
    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    resp.clone().on_hover_ui_at_pointer(|ui| {
        crate::event_link::hover_ui(ui, address);
        ui.label(egui::RichText::new(crate::i18n::tr("calendar-link-hint")).color(theme::palette().muted));
    });
    if resp.clicked() || resp.middle_clicked() {
        *out = Some(ReaderAction::OpenUrl(address.to_string()));
    }
}

/// What a link to a person looks like (PPL-013): the link span `l` of a line (`ok`: the note exists) points to a person with a colour in
/// the vault's snapshot `people` (`colour::with_colours()`, `None` when nobody has a colour). The reading view draws the look; the spans of
/// [`inline_painted`] carry the link (`LinkSpan::target`, as written), which is all an export needs to ask the same of its own colours.
pub(crate) fn person_look(people: Option<&crate::people::colour::Snapshot>, l: &LinkSpan, ok: bool) -> Option<crate::people::colour::Look> {
    if !ok || l.embed || crate::lists::is_web_url(&l.target) {
        return None;
    }
    crate::people::colour::look(&people?.of_link(&l.target))
}

/// The colour and the underline of a link (`ok`: the note exists), `person` for a link to a person with a colour. A split colour has
/// its underline painted over the text, in two colours ([`paint_people_underlines`]). A chip has the colour of its state and no underline.
fn link_look(person: Option<crate::people::colour::Look>, ok: bool, chip: Option<crate::link_chip::Tone>) -> (Color32, Stroke) {
    if let Some(tone) = chip {
        return (crate::link_chip::colour_of(tone), Stroke::NONE);
    }
    let color = if ok { person.map_or(theme::palette().link, |k| k.text) } else { theme::palette().link_missing };
    let split = person.is_some_and(|k| k.split.is_some());
    (color, if split { Stroke::NONE } else { Stroke::new(1.0, color.gamma_multiply(LINK_UNDERLINE)) })
}

/// The underline of the links of `spans` to people with a split colour, drawn over the galley at `pos` (PPL-013): the layout has no
/// underline for them (a text format has one colour), so this is the only one.
pub(crate) fn paint_people_underlines(painter: &egui::Painter, galley: &Galley, pos: Pos2, spans: &[(Range<usize>, LinkSpan, bool)]) {
    let Some(people) = crate::people::colour::with_colours() else { return };
    for (range, l, ok) in spans {
        let Some((left, right)) = person_look(Some(people.as_ref()), l, *ok).and_then(|k| k.split) else { continue };
        let text = &galley.job.text;
        let (a, b) = (markdown::byte_to_char(text, range.start.min(text.len())), markdown::byte_to_char(text, range.end.min(text.len())));
        let rects = crate::find_bar::match_rects(galley, pos, a, b);
        painter.extend(crate::people::colour::paint::split_underline(&rects, left, right, LINK_UNDERLINE));
    }
}

/// How much of the colour of a link its underline shows.
const LINK_UNDERLINE: f32 = 0.5;

/// The length of the line break tag (`<br>`, `<br/>`, `<br />`, any case) at the start of `s`.
fn br_len(s: &str) -> Option<usize> {
    let rest = s.get(..3).filter(|t| t.starts_with('<') && t[1..].eq_ignore_ascii_case("br")).map(|_| &s[3..])?;
    let blanks = rest.len() - rest.trim_start().len();
    let rest = &rest[blanks..];
    let slash = usize::from(rest.starts_with('/'));
    rest[slash..].starts_with('>').then_some(3 + blanks + slash + 1)
}

/// `people`: a link to a person is drawn in the person's colour (the screen); the exports draw links as the theme says and colour them from
/// the spans (PPL-013).
fn painted(line: &str, links: &[(LinkSpan, bool)], size: f32, base_color: Color32, strike_all: bool, breaks: bool, people: bool) -> Painted {
    let (screen, people) = (people, people.then(crate::people::colour::with_colours).flatten());
    let mut job = LayoutJob::default();
    let mut paints: Vec<Paint> = Vec::new();
    let runs = colour_tags::find(line);
    let marked = own_marks(line, &runs);
    let mut link_spans = Vec::new();
    let mut maths: Vec<MathAt> = Vec::new();
    let formulas = markdown::find_math(line);
    let tags = markdown::find_tags(line);
    let notes: Vec<(Range<usize>, String)> = markdown::footnote_refs_in_line(line).into_iter().filter(|(_, label)| markdown::footnote_is_defined(label)).collect();
    let mut st = Inline { strike: strike_all, ..Default::default() };
    let fmt = |st: &Inline, color: Color32| {
        // bold and italic in the font's own faces where it has them (CFG-039)
        let styled = crate::fonts::styled(st.bold && !st.code, st.italic && !st.code);
        let mut f = TextFormat {
            font_id: if st.code { FontId::new(size * 0.92, FontFamily::Monospace) } else { FontId::new(size, styled.family.clone()) },
            color: if st.code {
                theme::palette().code
            } else if st.bold && !crate::fonts::is_shale_bold(&styled.family) {
                theme::palette().text_strong
            } else {
                color
            },
            italics: if st.code { st.italic } else { styled.fake_italic },
            line_height: Some(size * 1.5),
            ..Default::default()
        };
        if st.code {
            f.background = theme::palette().code_bg;
        }
        if st.highlight {
            f.background = theme::palette().highlight_bg;
        }
        if st.strike {
            f.strikethrough = Stroke::new(1.0, theme::palette().done);
            f.color = theme::palette().done;
        }
        if st.bold && (st.code || styled.fake_bold) {
            f.extra_letter_spacing = 0.3;
        }
        // a font colour, and a coloured highlight (EDIT-029) with text that can be read on it (EDIT-479, EDIT-480)
        if let Some(fg) = st.fg {
            f.color = Color32::from_rgba_unmultiplied(fg[0], fg[1], fg[2], fg[3]);
        }
        on_marked(st, screen, &mut f);
        if st.under {
            f.underline = Stroke::new(1.0, f.color);
        }
        if let Some(script) = st.script {
            f = script_format(f, script == colour_tags::Kind::Sup);
        }
        f
    };
    // web links ride along as link spans whose target is the URL
    let web = web_spans(line);
    let b = line.as_bytes();
    let mut i = 0;
    // the text appended since the last look and the colours it was given
    let mut prev: (usize, Option<[u8; 4]>, Option<[u8; 4]>) = (0, None, None);
    let flush = |job: &LayoutJob, paints: &mut Vec<Paint>, prev: &mut (usize, Option<[u8; 4]>, Option<[u8; 4]>)| {
        let end = job.text.len();
        if (prev.1.is_some() || prev.2.is_some()) && end > prev.0 {
            match paints.last_mut() {
                Some(last) if last.0.end == prev.0 && last.1 == prev.1 && last.2 == prev.2 => last.0.end = end,
                _ => paints.push((prev.0..end, prev.1, prev.2)),
            }
        }
        *prev = (end, None, None);
    };
    while i < line.len() {
        flush(&job, &mut paints, &mut prev);
        // the tags of colours are not shown; the text between them gets the colour
        if let Some(r) = runs.iter().find(|r| r.open.start == i).map(|r| r.open.clone()).or_else(|| runs.iter().find(|r| r.close.start == i).map(|r| r.close.clone())) {
            i = r.end;
            continue;
        }
        (st.bg, st.fg) = colour_tags::colours_at(&runs, i);
        st.own_mark = marked.iter().find(|(from, _, to)| (*from..*to).contains(&i)).map_or(0, |(_, stamp, _)| if i < *stamp { 1 } else { 2 });
        (st.under, st.script) = colour_tags::style_at(&runs, i);
        st.code = colour_tags::kbd_at(&runs, i);
        prev = (job.text.len(), st.bg, st.fg);
        if let Some((r, label)) = notes.iter().find(|(r, _)| r.start == i) {
            // the mark of a footnote: its label, raised, in the colour of links
            let start = job.text.len();
            let mut f = fmt(&st, theme::palette().link);
            f.color = theme::palette().link;
            job.append(markdown::footnote_mark_text(label), 0.0, script_format(f, true));
            link_spans.push((start..job.text.len(), footnote_span(r.clone(), label, Foot::Reference), true));
            i = r.end;
            continue;
        }
        if let Some(m) = formulas.iter().find(|m| m.range.start == i) {
            // a formula: its TeX stays in the text, hidden, with room for the typeset formula before it
            // (EDIT-047); one that cannot be typeset is shown as code, and says why on hover (EDIT-049)
            let f = fmt(&st, base_color);
            let formula = crate::math::typeset(&line[m.tex.clone()], size, m.display);
            let start = job.text.len();
            match &formula {
                Ok(done) => crate::math::paint::append_hidden(&mut job, &line[m.range.clone()], done, size),
                Err(_) => {
                    let mut s2 = st;
                    s2.code = true;
                    job.append(&line[m.range.clone()], 0.0, fmt(&s2, base_color));
                }
            }
            maths.push(MathAt { range: start..job.text.len(), formula, color: f.color, size, svg_tex: None, tex: line[m.tex.clone()].to_string(), display: m.display });
            i = m.range.end;
            continue;
        }
        // a backslash before punctuation: the character is text, the backslash is not shown (EDIT-171); where a
        // link or a formula starts after it, the backslash stays as it was
        if b[i] == b'\\' && b.get(i + 1).is_some_and(u8::is_ascii_punctuation) && !formulas.iter().any(|m| m.range.start == i + 1) && !links.iter().chain(web.iter()).any(|(l, _)| l.range.start == i + 1) {
            job.append(&line[i + 1..i + 2], 0.0, fmt(&st, base_color));
            i += 2;
            continue;
        }
        if breaks {
            if let Some(len) = br_len(&line[i..]) {
                job.append("\n", 0.0, fmt(&st, base_color));
                i += len;
                continue;
            }
        }
        if let Some((l, ok)) = links.iter().chain(web.iter()).find(|(l, _)| l.range.start == i) {
            let (shown, chip) = link_words(l, line);
            let start = job.text.len();
            // a formula SVG: the math of its TeX in place of the embed, which stays in the text, hidden (EDIT-146)
            if let Some((svg, done)) = l.embed.then(|| crate::math::svg::embedded(&l.target)).flatten().and_then(|svg| crate::math::typeset(&svg.tex, size, false).ok().map(|done| (svg, done))) {
                crate::math::paint::append_hidden(&mut job, &line[l.range.clone()], &done, size);
                maths.push(MathAt { range: start..job.text.len(), formula: Ok(done), color: fmt(&st, base_color).color, size, svg_tex: Some(svg.tex.clone()), tex: svg.tex.clone(), display: svg.display });
                i = l.range.end;
                continue;
            }
            if l.heading.as_deref() == Some(INLINE_NOTE) {
                // an inline footnote: its number, raised, in the colour of links (EDIT-167)
                let mut f = fmt(&st, theme::palette().link);
                f.color = theme::palette().link;
                job.append(&shown, 0.0, script_format(f, true));
            } else if let Some((pic, max_width)) = l.embed.then(|| inline_picture(&l.target)).flatten() {
                // a picture inside the line: its link text stays, hidden, with room for the picture before it (EDIT-114)
                let drawn = inline_picture_size_of(pic.size, l, size * 1.5, max_width);
                let extra = if is_small_inline(pic.size, l, size * 1.5) { crate::embed_size::inline_row_extra(drawn, size * 1.5) } else { 0.0 };
                append_picture_room(&mut job, &shown, drawn.x, size * 1.5, extra);
            } else {
                // (an address an add-on knows is a chip: its state in colour, glyph and words, FRG-206; a chip is a web address, never a person)
                let (color, underline) = link_look(person_look(people.as_deref(), l, *ok), *ok, chip);
                let mut f = TextFormat { color: if st.strike { theme::palette().done } else { color }, ..fmt(&st, color) };
                // the colour of a link or a person gives way where it cannot be read on a mark (EDIT-480)
                on_marked(&st, screen, &mut f);
                chip_look(&mut f, underline, chip.is_some());
                job.append(&shown, 0.0, f);
            }
            link_spans.push((start..job.text.len(), l.clone(), *ok));
            i = l.range.end;
            continue;
        }
        if let Some((r, _)) = tags.iter().find(|(r, _)| r.start == i) {
            let mut f = fmt(&st, theme::palette().tag);
            f.background = theme::palette().tag_bg;
            job.append(&line[r.clone()], 0.0, f);
            i = r.end;
            continue;
        }
        let rest = &line[i..];
        if b[i] == b'`' {
            if let Some(e) = rest[1..].find('`') {
                let mut s2 = st;
                s2.code = true;
                let code = &rest[1..1 + e];
                let plain = fmt(&s2, base_color);
                let mut at = 0;
                for (r, kind) in syntax::highlight_inline(code) {
                    job.append(&code[at..r.start], 0.0, plain.clone());
                    job.append(&code[r.clone()], 0.0, TextFormat { color: theme::palette().syntax(kind), ..plain.clone() });
                    at = r.end;
                }
                job.append(&code[at..], 0.0, plain);
                i += e + 2;
                continue;
            }
        }
        if (rest.starts_with("**") || rest.starts_with("__")) && (st.bold || rest[2..].contains(&rest[..2])) {
            st.bold = !st.bold;
            i += 2;
            continue;
        }
        if rest.starts_with("~~") && (st.strike && !strike_all || rest[2..].contains("~~")) {
            st.strike = !st.strike;
            i += 2;
            continue;
        }
        if rest.starts_with("==") && (st.highlight || rest[2..].contains("==")) {
            st.highlight = !st.highlight;
            i += 2;
            continue;
        }
        if (b[i] == b'*' || b[i] == b'_') && (st.italic || (rest.len() > 1 && b[i + 1] != b' ' && rest[1..].contains(b[i] as char))) {
            let word_inner = b[i] == b'_' && i > 0 && b[i - 1].is_ascii_alphanumeric() && !st.italic;
            if !word_inner {
                st.italic = !st.italic;
                i += 1;
                continue;
            }
        }
        let ch = rest.chars().next().unwrap();
        job.append(&ch.to_string(), 0.0, fmt(&st, base_color));
        i += ch.len_utf8();
    }
    flush(&job, &mut paints, &mut prev);
    if job.text.is_empty() {
        job.append(" ", 0.0, fmt(&st, base_color));
    }
    // a formula that reaches below the text needs lines of text with more room below (EDIT-048)
    let extra = maths.iter().filter_map(|m| m.formula.as_ref().ok().map(|f| crate::math::paint::room_for(f, size).0)).fold(0.0, f32::max);
    if extra > 0.0 {
        for s in job.sections.iter_mut().filter(|s| !crate::math::paint::is_hidden_formula(&s.format)) {
            s.format.line_height = s.format.line_height.map(|h| h + extra);
        }
    }
    (job, link_spans, paints, maths)
}

/// The words a link is drawn with, and the tone of its chip: the words of the link, or for an address an add-on knows (FRG-206) the state as glyph and words in front of the
/// words of the link, or in place of a bare address. Only the look: the text of the note is the same.
fn link_words(l: &LinkSpan, line: &str) -> (String, Option<crate::link_chip::Tone>) {
    let shown = l.display();
    // (a picture `![alt](address)` is found among the web links too: it is no chip)
    if l.embed || !crate::lists::is_web_url(&l.target) || line.get(l.range.start..).is_some_and(|t| t.starts_with('!')) {
        return (shown, None);
    }
    match crate::link_chip::chip(&l.target) {
        Some(chip) => {
            let words = if l.alias.as_deref() == Some(l.target.as_str()) { chip.bare } else { shown };
            (format!("{} {words}", chip.icon), Some(chip.tone))
        }
        None => (shown, None),
    }
}

/// The look of a link's text: with its `underline`, or for a chip on a background of its own.
fn chip_look(f: &mut TextFormat, underline: Stroke, chip: bool) {
    if chip {
        f.background = theme::palette().faint_bg;
    } else {
        f.underline = underline;
    }
}

/// `f` as sub or superscript (EDIT-051): smaller, placed at the top or the bottom of the row, which
/// needs the text not to have a line height of its own.
fn script_format(mut f: TextFormat, raised: bool) -> TextFormat {
    f.font_id.size *= SCRIPT_SCALE;
    f.line_height = None;
    f.valign = if raised { egui::Align::TOP } else { egui::Align::BOTTOM };
    f
}

/// Whether the text of a section of a layout is a sub or superscript (EDIT-051): `Some(true)` when
/// raised, `Some(false)` when lowered. Their format has no line height of its own (see
/// [`script_format`]), and no other text of a line has none. The TeX export reads it back (TEX-029).
pub(crate) fn script_of(f: &TextFormat) -> Option<bool> {
    f.line_height.is_none().then_some(f.valign == egui::Align::TOP)
}

/// Whether the text of a section of a layout is underlined by `<u>` (EDIT-051): its line has the
/// colour of the text; a link's line is a paler one. The TeX export reads it back (TEX-029).
pub(crate) fn underlined(f: &TextFormat) -> bool {
    f.underline.width > 0.0 && f.underline.color == f.color
}

/// The first line of a footnote definition (EDIT-050): its label raised, then the text a little
/// smaller. `line` is the whole line, `marker` the range of `[^label]:` in it.
pub(crate) fn footnote_def_painted(line: &str, label: &str, marker: &Range<usize>, links: &[(LinkSpan, bool)], size: f32, color: Color32, people: bool) -> Painted {
    let lead = line[marker.end..].len() - line[marker.end..].trim_start().len();
    let by = marker.end + lead;
    let (job, spans, paints, maths) = painted(&line[by..], &shift(links, by), size * FOOTNOTE_TEXT, color, false, false, people);
    let mark = TextFormat { font_id: FontId::new(size * FOOTNOTE_TEXT, crate::fonts::styled(false, false).family), color: theme::palette().link, ..Default::default() };
    let gap = mark.clone();
    let mut out = LayoutJob::default();
    let shown = markdown::footnote_mark_text(label);
    out.append(shown, 0.0, script_format(mark, true));
    out.append(" ", 0.0, gap);
    let head = out.text.len();
    let at = |r: &Range<usize>| r.start + head..r.end + head;
    out.text.push_str(&job.text);
    for sec in job.sections {
        out.sections.push(egui::text::LayoutSection { leading_space: sec.leading_space, byte_range: egui::text::ByteIndex(sec.byte_range.start.0 + head)..egui::text::ByteIndex(sec.byte_range.end.0 + head), format: sec.format });
    }
    let mut all = vec![(0..shown.len(), footnote_span(0..shown.len(), label, Foot::Definition), true)];
    all.extend(spans.into_iter().map(|(r, l, ok)| (at(&r), l, ok)));
    (out, all, paints.into_iter().map(|(r, bg, fg)| (at(&r), bg, fg)).collect(), maths.into_iter().map(|m| MathAt { range: at(&m.range), ..m }).collect())
}

/// An indented line that goes on with a footnote definition: its text a little smaller.
pub(crate) fn footnote_text_painted(line: &str, links: &[(LinkSpan, bool)], size: f32, color: Color32, people: bool) -> Painted {
    let by = line.len() - line.trim_start().len();
    painted(&line[by..], &shift(links, by), size * FOOTNOTE_TEXT, color, false, false, people)
}

/// Paint an inline job as a wrapped block and handle link clicks; its formulas are drawn in the
/// room they have in the text (EDIT-048), and one that failed says why on hover (EDIT-049).
/// `hint` gives an extra tooltip line for a link target (LINK-008, LINK-012).
fn inline_block(ui: &mut Ui, job: LayoutJob, spans: &[(Range<usize>, LinkSpan, bool)], maths: &[MathAt], links: &Links, site: Option<&Site>, out: &mut Option<ReaderAction>) -> egui::Response {
    inline_block_aligned(ui, job, spans, maths, links, (site, None), out)
}

/// [`inline_block`] laid out centred, to the right or justified over the width of the column when
/// `align` says so (PDF-028, EDIT-110).
fn inline_block_aligned(ui: &mut Ui, job: LayoutJob, spans: &[(Range<usize>, LinkSpan, bool)], maths: &[MathAt], links: &Links, (site, align): (Option<&Site>, Option<markdown::Align>), out: &mut Option<ReaderAction>) -> egui::Response {
    let mut job = job;
    job.wrap.max_width = ui.available_width();
    match align {
        Some(markdown::Align::Center) => job.halign = egui::Align::Center,
        Some(markdown::Align::Right) => job.halign = egui::Align::RIGHT,
        Some(markdown::Align::Justify) => job.justify = true,
        _ => {}
    }
    let galley = ui.ctx().fonts_mut(|f| f.layout_job(job));
    let aligned = matches!(align, Some(markdown::Align::Center | markdown::Align::Right | markdown::Align::Justify));
    let size = if aligned { Vec2::new(ui.available_width().max(galley.size().x), galley.size().y) } else { galley.size() };
    let sense = crate::text_select::sense(ui, Sense::click());
    let (rect, resp) = ui.allocate_exact_size(size, sense);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::GenericContainer, true, TEXT_WITH_LINKS));
    // where the galley's origin is: its middle or its right edge when it is laid out around them
    let anchor = match align {
        Some(markdown::Align::Center) => Pos2::new(rect.center().x, rect.min.y),
        Some(markdown::Align::Right) => Pos2::new(rect.right(), rect.min.y),
        _ => rect.min,
    };
    crate::text_select::paint(ui, &resp, anchor, galley.clone(), theme::palette().text);
    crate::text_select::spots_at_bytes(ui.ctx(), &galley, anchor, || spans.iter().map(|s| s.0.start).chain(maths.iter().map(|m| m.range.start)));
    crate::reader_find::paint_block(ui, &galley, anchor, None);
    paint_maths(ui, &galley, anchor, maths);
    paint_pictures(ui.painter(), &galley, anchor, spans);
    paint_people_underlines(ui.painter(), &galley, anchor, spans);
    if let Some(site) = site.filter(|_| resp.secondary_clicked()) {
        if let Some((p, hit)) = resp.interact_pointer_pos().and_then(|p| math_hit(&galley, anchor, maths, 0, p, &site.region).map(|h| (p, h))) {
            crate::formula_menu::open(ui.ctx(), p, site.rel, hit);
        }
    }
    if let Some(hp) = ui.input(|i| i.pointer.hover_pos()).filter(|p| rect.contains(*p)) {
        if let Some(c) = char_under(&galley, anchor, hp) {
            let byte = markdown::char_to_byte(&galley.job.text, c);
            if let Some(Err(why)) = maths.iter().find(|m| m.range.contains(&byte)).map(|m| &m.formula) {
                resp.clone().on_hover_text(format!("This formula cannot be typeset: {why}"));
            }
            follow_span(ui, &resp, (byte, row_at(&galley, anchor, c, hp.x)), spans, links, out);
        }
    }
    resp
}

/// Where the lines being drawn are in the note, when a right click on a formula in them opens a menu (EDIT-151).
pub(crate) struct Site<'a> {
    pub rel: &'a Path,
    /// the bytes of the note that the block comes from
    pub region: Range<usize>,
}

/// What the hidden text of a formula of a laid-out block says: the formula as written in the note.
fn source_of<'a>(galley: &'a Galley, m: &MathAt) -> &'a str {
    galley.job.text.get(m.range.clone()).unwrap_or("")
}

/// The formula of `maths` under the point `p` of the screen (the galley is at `pos`): where it is drawn, or for one that did
/// not typeset, the code that shows it.
pub(crate) fn math_under(galley: &Galley, pos: Pos2, maths: &[MathAt], p: Pos2) -> Option<usize> {
    let text = &galley.job.text;
    maths.iter().position(|m| match &m.formula {
        Ok(f) => crate::math::paint::rect_in_galley(galley, pos, markdown::byte_to_char(text, m.range.start.min(text.len())), f).is_some_and(|r| r.expand(1.0).contains(p)),
        Err(_) => char_under(galley, pos, p).is_some_and(|c| m.range.contains(&markdown::char_to_byte(text, c))),
    })
}

/// The right click at `p` on a formula of `maths`, as a [`crate::formula_menu::Hit`] in `region` of the note: `before` formulas
/// of the region with the same source come earlier than this block's.
pub(crate) fn math_hit(galley: &Galley, pos: Pos2, maths: &[MathAt], before: usize, p: Pos2, region: &Range<usize>) -> Option<crate::formula_menu::Hit> {
    let i = math_under(galley, pos, maths, p)?;
    let (m, source) = (&maths[i], source_of(galley, &maths[i]));
    let nth = before + maths[..i].iter().filter(|o| source_of(galley, o) == source).count();
    Some(crate::formula_menu::Hit::new(source, &m.tex, m.display, m.svg_tex.is_some(), region.clone(), nth))
}

/// The right click at `p` on a formula in a cell of the laid-out table at `origin`, as a hit in `region` of the note (the bytes of
/// the table): the cells are in the order of the text, so the same formula in cells before it counts.
pub(crate) fn table_math_hit(laid: &crate::table::Laid, origin: Pos2, p: Pos2, region: &Range<usize>) -> Option<crate::formula_menu::Hit> {
    let (row, col, anchor) = laid.cell_at(origin, p)?;
    let cell = &laid.cells[row][col];
    let under = cell.maths.get(math_under(&cell.galley, anchor, &cell.maths, p)?)?;
    let source = source_of(&cell.galley, under);
    let before = laid
        .cells
        .iter()
        .enumerate()
        .flat_map(|(r, cells)| cells.iter().enumerate().map(move |(c, cell)| (r, c, cell)))
        .take_while(|(r, c, _)| (*r, *c) != (row, col))
        .map(|(_, _, cell)| cell.maths.iter().filter(|m| source_of(&cell.galley, m) == source).count())
        .sum();
    math_hit(&cell.galley, anchor, &cell.maths, before, p, region)
}

/// Draw the formulas of a laid-out line in the room their hidden TeX has (EDIT-048).
pub(crate) fn paint_maths(ui: &Ui, galley: &Galley, pos: Pos2, maths: &[MathAt]) {
    for m in maths {
        if let Ok(f) = &m.formula {
            let at = markdown::byte_to_char(&galley.job.text, m.range.start.min(galley.job.text.len()));
            crate::math::paint::paint_in_galley(ui.painter(), galley, pos, at, f, m.color);
        }
    }
}

/// Draw the pictures of a laid-out line in the room their hidden link text has (EDIT-114): the
/// spans of the line say where they are. A picture is [`PICTURE_HEIGHT`] of the row's line high (or
/// as high as a small size in its link says, EDIT-191), its bottom [`PICTURE_DROP`] of it below the baseline of the text of the row.
pub(crate) fn paint_pictures(painter: &egui::Painter, galley: &Galley, pos: Pos2, spans: &[(Range<usize>, LinkSpan, bool)]) {
    for (range, l, _) in spans.iter().filter(|(_, l, _)| l.embed) {
        let Some((pic, max_width)) = inline_picture(&l.target) else { continue };
        // the line height is that of the second character of the hidden link text: the first may make the row taller (EDIT-191)
        let second = range.start + galley.job.text[range.start..].chars().next().map_or(0, char::len_utf8);
        let Some(line) = galley.job.format_at_byte(egui::text::ByteIndex(second)).line_height else { continue };
        let at = markdown::byte_to_char(&galley.job.text, range.start.min(galley.job.text.len()));
        let Some((x, baseline)) = crate::math::paint::place_in_row(galley, at, |height| height * 0.75) else { continue };
        let size = inline_picture_size_of(pic.size, l, line, max_width);
        let rect = crate::embed_size::inline_rect(Pos2::new(pos.x + x, pos.y + baseline), line, size);
        let Some(texture) = pic.texture else {
            // not decoded yet: a faint tile where it will be (MEDIA-029)
            painter.rect_filled(rect, CornerRadius::same(2), theme::palette().bg_hover);
            continue;
        };
        painter.image(texture, rect, egui::Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
    }
}

/// A formula alone on its lines: centred in its own row in display style, or its TeX as code with
/// the reason on hover when it cannot be typeset (EDIT-047, EDIT-049).
fn math_block(ui: &mut Ui, tex: &str, base: f32, number: Option<&str>, menu: Option<(&Path, &dyn Fn() -> crate::formula_menu::Hit)>) {
    match crate::math::typeset(tex, base * crate::math::DISPLAY_SCALE, true) {
        Ok(f) => {
            let size = crate::math::paint::size(&f);
            let width = ui.available_width();
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(width.max(size.x), size.y + base * 0.8), Sense::click());
            crate::clickable::focus_ring(ui, &resp);
            if let Some(n) = number {
                thesis::paint_equation_number(ui, rect, n, base);
            }
            let left = rect.min.x + ((width - size.x) / 2.0).max(0.0);
            let pos = Pos2::new(left, rect.min.y + base * 0.4 + f.layout.ascent);
            crate::math::paint::paint(&ui.painter().with_clip_rect(ui.clip_rect()), &f, pos, theme::palette().text);
            // the formula itself is what a right click opens the menu on (EDIT-151)
            let drawn = Rect::from_min_size(pos - Vec2::new(0.0, f.layout.ascent), size);
            crate::text_select::gather(ui.ctx(), rect, None, tex.trim());
            if let Some((rel, hit)) = menu.filter(|_| resp.has_focus() && crate::clickable::menu_key::take(ui.ctx())) {
                crate::formula_menu::open_by_key(ui.ctx(), drawn.left_bottom(), rel, hit());
            }
            if let (Some((rel, hit)), true) = (menu, resp.secondary_clicked()) {
                if let Some(p) = resp.interact_pointer_pos().filter(|p| drawn.contains(*p)) {
                    crate::formula_menu::open(ui.ctx(), p, rel, hit());
                }
            }
        }
        Err(why) => {
            let shown = egui::Frame::new().fill(theme::palette().code_bg).corner_radius(CornerRadius::same(6)).inner_margin(10).show(ui, |ui| {
                ui.set_width(ui.available_width());
                crate::text_select::label(ui, egui::Label::new(code_job("", tex.trim_end(), base * 0.9))).on_hover_text(format!("This formula cannot be typeset: {why}"));
            });
            if let Some((rel, hit)) = menu {
                let resp = ui.interact(shown.response.rect, shown.response.id.with("formula-menu"), Sense::click());
                crate::clickable::focus_ring(ui, &resp);
                if resp.has_focus() && crate::clickable::menu_key::take(ui.ctx()) {
                    crate::formula_menu::open_by_key(ui.ctx(), resp.rect.left_bottom(), rel, hit());
                }
                if let Some(p) = resp.interact_pointer_pos().filter(|_| resp.secondary_clicked()) {
                    crate::formula_menu::open(ui.ctx(), p, rel, hit());
                }
            }
            ui.add_space(6.0);
        }
    }
}

/// What the links of a block need: the extra tooltip line for a target (LINK-008, LINK-012) and the path of the note the block is
/// drawn from, which the preview of a hovered link resolves its target against.
#[derive(Clone, Copy)]
struct Links<'a> {
    hint: &'a dyn Fn(&str) -> Option<String>,
    from: &'a Path,
    /// Where a byte of the text a span was found in is in the text of the note (LINK-043, LINK-044): none when the text is
    /// no part of the note (a line of the task list). A cell of a table gives its own map; the body of a callout is
    /// moved into the note's offsets by its caller, as the offsets of a task are.
    place: Option<&'a dyn Fn(usize) -> Option<usize>>,
}

/// A byte of the text a block is drawn from, as it is: the place of a link of the text of the note itself.
fn same_place(byte: usize) -> Option<usize> {
    Some(byte)
}

/// The row of the text at character `c` of a laid-out block, as a rect on the screen at the pointer's `x`: where a preview hangs.
fn row_at(galley: &Galley, anchor: Pos2, c: usize, x: f32) -> Rect {
    let row = galley.pos_from_cursor(egui::text::CCursor::new(c));
    Rect::from_min_max(Pos2::new(x, anchor.y + row.min.y), Pos2::new(x, anchor.y + row.max.y))
}

/// Hover and click on the link at byte `byte` of a block's text (if there is one): the pointer,
/// the tooltip and the action (web links open the browser, notes open or are created).
fn follow_span(ui: &Ui, resp: &egui::Response, (byte, row): (usize, Rect), spans: &[(Range<usize>, LinkSpan, bool)], links: &Links, out: &mut Option<ReaderAction>) {
    if let Some(tip) = spans.iter().find(|(r, ..)| r.contains(&byte)).and_then(|(_, l, _)| thesis::tip_of(l)) {
        // a citation or a reference: its entry or caption, and nothing to follow (EDIT-127)
        if !tip.is_empty() {
            resp.clone().on_hover_text(tip);
        }
    } else if let Some((kind, label)) = spans.iter().find(|(r, ..)| r.contains(&byte)).and_then(|(_, l, _)| footnote_of(l)) {
        // a footnote mark goes to the other end of its footnote, in the next frame (EDIT-050)
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        resp.clone().on_hover_text(if kind == Foot::Reference { "Go to the footnote" } else { "Back to the text" });
        if resp.clicked() {
            ui.ctx().data_mut(|d| d.insert_temp(jump_id(), (kind, label.to_string())));
            ui.ctx().request_repaint();
        }
    } else if let Some((_, l, _)) = spans.iter().find(|(r, l, _)| r.contains(&byte) && crate::event_link::is_address(&l.target)) {
        follow_event(ui, resp, &l.target, out);
    } else if let Some((_, l, _)) = spans.iter().find(|(r, l, _)| r.contains(&byte) && crate::lists::is_web_url(&l.target)) {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        // a link to the vault's Paperless server: a preview of the document and a menu (DMS-058, DMS-059)
        let paperless = crate::dms::links::recognise_in(ui.ctx(), &l.target);
        // an address an add-on knows (a chip, FRG-206): its card says what it is; a click opens it there, Ctrl+click (Cmd on a Mac) or a middle click the browser
        let card = if l.embed { Vec::new() } else { crate::link_chip::card(&l.target) };
        // the pointer's stay on a web link opens its card, when it has one (EXT-438)
        if !l.embed {
            crate::link_preview::report_hover(ui.ctx(), crate::link_preview::Hover { target: crate::link_preview::Target::Web { url: l.target.clone() }, anchor: row });
        }
        if !crate::link_preview::card_is_open(ui.ctx(), &l.target) {
            resp.clone().on_hover_ui_at_pointer(|ui| {
                if let Some(doc) = &paperless {
                    crate::dms::links::preview_ui(ui, &crate::dms::links::peek_in(ui.ctx(), doc), l.alias.as_deref().unwrap_or(&l.target));
                }
                crate::link_chip::card_ui(ui, &card, &l.target);
                let hint = if card.is_empty() { "Opens in your browser".to_string() } else { crate::i18n::tr("link-chip-hint") };
                ui.label(egui::RichText::new(hint).color(theme::palette().muted));
            });
        }
        if let (true, true, Some(p)) = (paperless.is_some(), resp.secondary_clicked(), ui.input(|i| i.pointer.interact_pos())) {
            crate::dms::links::open_menu(ui.ctx(), p, links.from, &l.target);
        }
        if resp.clicked() || resp.middle_clicked() {
            let browser = resp.middle_clicked() || ui.input(|i| i.modifiers.command);
            *out = Some(if card.is_empty() || browser { ReaderAction::OpenUrl(l.target.clone()) } else { ReaderAction::OpenChip(l.target.clone()) });
        }
    } else if let Some((_, l, ok)) = spans.iter().find(|(r, _, _)| r.contains(&byte)) {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        let tip = if *ok { format!("Open “{}”", l.target) } else { format!("Create note “{}”", l.target) };
        let colour = if *ok { theme::palette().link } else { theme::palette().link_missing };
        let note = (links.hint)(&l.target);
        // a note that is there: the pointer's stay on its link opens the preview below the row of the link (EDIT-168)
        if *ok {
            let target = crate::link_preview::Target::Link { target: l.target.clone(), heading: l.heading.clone(), from: links.from.to_path_buf() };
            crate::link_preview::report_hover(ui.ctx(), crate::link_preview::Hover { target, anchor: row });
        }
        // (the tooltip gives way to an open preview)
        if !crate::link_preview::is_open(ui.ctx()) {
            resp.clone().on_hover_ui_at_pointer(|ui| {
                ui.label(egui::RichText::new(tip).color(colour));
                if let Some(n) = &note {
                    ui.label(egui::RichText::new(n).color(theme::palette().text));
                }
            });
        }
        if resp.clicked() || resp.middle_clicked() {
            let new_tab = resp.middle_clicked() || ui.input(|i| i.modifiers.command);
            *out = Some(ReaderAction::OpenLink { target: l.target.clone(), heading: l.heading.clone(), new_tab, at: links.place.and_then(|place| place(l.target_range.start)) });
        }
    }
}

/// One line of markdown with clickable links (used by the task list).
/// Returns a link action, and whether the text outside links was clicked.
/// The accessible name of a paragraph that senses clicks for the links inside it: the links are
/// the buttons (`follow_span` shows the pointing hand over one), the text between them is not.
pub(crate) const TEXT_WITH_LINKS: &str = "Text (its links are clickable)";

pub fn inline_line(ui: &mut Ui, text: &str, vault: &Vault, from: &Path, base: f32, done: bool) -> (Option<ReaderAction>, bool) {
    let links: Vec<(LinkSpan, bool)> = markdown::find_links(text)
        .into_iter()
        .map(|l| {
            let ok = vault.exists(&l.target, Some(from));
            (l, ok)
        })
        .collect();
    let (job, spans, maths) = inline_job(text, &links, base, theme::palette().text, done);
    let mut out = None;
    let resp = inline_block(ui, job, &spans, &maths, &Links { hint: &|t| vault.link_hint(t, Some(from)), from, place: None }, None, &mut out);
    let plain_click = resp.clicked() && out.is_none();
    (out, plain_click)
}

/// Whether the embed at `range` of `text` has text around it on its line: one that is alone on its
/// line is a block of its own, which is not drawn inside a line (EDIT-114, PDF-030).
pub(crate) fn embed_is_in_a_line(text: &str, range: &Range<usize>) -> bool {
    let start = text[..range.start].rfind('\n').map_or(0, |p| p + 1);
    let end = text[range.end..].find('\n').map_or(text.len(), |p| range.end + p);
    text[start..end].trim().len() != range.len()
}

/// The picture embeds of `text` that stand inside a line and can be shown there, by their target:
/// a picture of the vault (EDIT-114, PDF-030). `resolve` finds the file of a link (a frame looks it
/// up in the background, MEDIA-024; an export asks the disk). `load` is given its file and says its
/// size in pixels and its texture; one it cannot read (or cannot yet) is left out and stays its link
/// text. A picture outside the vault counts (MEDIA-016).
pub(crate) fn pictures_in_lines(
    text: &str,
    links: &[(LinkSpan, bool)],
    vault: &Vault,
    resolve: impl Fn(&str) -> crate::vault::Shown,
    mut load: impl FnMut(&Path) -> Option<(Vec2, Option<egui::TextureId>)>,
) -> HashMap<String, InlinePicture> {
    let mut out = HashMap::new();
    for (l, _) in links.iter().filter(|(l, ok)| l.embed && *ok) {
        if out.contains_key(&l.target) || !embed_is_in_a_line(text, &l.range) {
            continue;
        }
        let Some(path) = resolve(&l.target).file(vault).filter(|(f, _)| crate::media::is_image(f)).map(|(_, abs)| abs) else { continue };
        if let Some((size, texture)) = load(&path) {
            out.insert(l.target.clone(), InlinePicture { path, size, texture });
        }
    }
    out
}

/// A click on a footnote mark waiting for the next frame: where it goes and the label.
fn jump_id() -> egui::Id {
    egui::Id::unique("shale-footnote-jump")
}

/// The line a waiting footnote jump goes to (EDIT-050): the definition, or the first reference.
/// The jump is taken: it is done once.
fn jump_target(ctx: &egui::Context, notes: &markdown::Footnotes) -> Option<usize> {
    let (kind, label): (Foot, String) = ctx.data_mut(|d| d.remove_temp(jump_id()))?;
    match kind {
        Foot::Reference => notes.def(&label).map(|d| d.lines.start),
        Foot::Definition => notes.first_ref(&label).map(|r| r.line),
    }
}

/// The thin dashed rule of a page-break marker with the small label "Page break" in its middle,
/// from `x0` to `x1` at height `y` (EDIT-065); the reading view and the editor's preview draw it.
pub(crate) fn paint_page_break(painter: &egui::Painter, x0: f32, x1: f32, y: f32) {
    let label = painter.layout_no_wrap("Page break".to_string(), theme::mark_font(), theme::palette().muted);
    let (mid, gap) = ((x0 + x1) / 2.0, label.size().x / 2.0 + 8.0);
    let stroke = egui::Stroke::new(1.0, theme::palette().border);
    for (a, b) in [(x0, mid - gap), (mid + gap, x1)] {
        if b > a {
            painter.extend(egui::Shape::dashed_line(&[Pos2::new(a, y), Pos2::new(b, y)], stroke, 5.0, 4.0));
        }
    }
    painter.galley(Pos2::new(mid - label.size().x / 2.0, y - label.size().y / 2.0), label, theme::palette().muted);
}

/// Draw a note. `look` is the text size and whether drawings get a dark canvas.
///
/// With `extras.folds` (EDIT-095) the blocks that are folded are drawn as their first line and a badge and
/// every foldable block has its marker; without, nothing is folded and no marker is drawn.
pub fn show(ui: &mut Ui, text: &str, vault: &Vault, rel: &Path, caches: &mut Caches, look: (f32, bool), extras: &Extras) -> Option<ReaderAction> {
    // the whole text is one thing that Select all and the right-click menu are about, unless it is a part of one (TXT-003)
    if extras.nested.is_some() || crate::text_select::inside_region(ui.ctx()) {
        return show_blocks(ui, text, vault, rel, caches, look, extras);
    }
    crate::text_select::region(ui, egui::Id::unique(("note-text", rel)), |ui| show_blocks(ui, text, vault, rel, caches, look, extras))
}

fn show_blocks(ui: &mut Ui, text: &str, vault: &Vault, rel: &Path, caches: &mut Caches, look: (f32, bool), extras: &Extras) -> Option<ReaderAction> {
    let nested = extras.nested;
    let attends = nested.is_some_and(|n| n.attends);
    // the comments are not shown (EDIT-155): written as spaces, so every offset into the text stays
    let masked = markdown::comments::mask(text);
    // the `^id` of a block is not shown either (LINK-009)
    // (then the check line is not shown, and a version of the person's is drawn as its text under "Your version", OWN-021; every offset stays)
    let masked = crate::own::output::mask_for_reading(&markdown::blocks::mask(&masked)).into_owned();
    let text = &*masked;
    let mut folds = extras.folds.as_ref().map(|f| f.borrow_mut());
    let (base, dark_canvas) = look;
    let mut out = None;
    let notes = markdown::find_footnotes(text);
    let _defined = nested.is_none().then(|| markdown::DefinedFootnotes::set(notes.defined()));
    let target = if nested.is_some() { None } else { jump_target(ui.ctx(), &notes) };
    // the folds: fold all / unfold all by key first, then whatever hides a line that is asked for (a footnote
    // jump, a heading of the outline) is unfolded (EDIT-097)
    let props = folds.as_ref().map_or(crate::config::PropertiesView::Raw, |f| f.props);
    let mut frame = folds.as_mut().map(|f| {
        f.ui.widgets.clear();
        f.ui.begin(rel, text, props)
    });
    if let (Some(f), Some(fr)) = (folds.as_mut(), frame.as_mut()) {
        if let Some(cmd) = f.ui.request.filter(|c| matches!(c, FoldCmd::FoldAll | FoldCmd::UnfoldAll)) {
            f.ui.request = None;
            f.ui.apply(rel, fr, cmd, 0);
            *fr = f.ui.begin(rel, text, props);
        }
        for line in target.into_iter().chain(extras.scroll_to) {
            if f.ui.reveal_line(rel, fr, line) {
                *fr = f.ui.begin(rel, text, props);
            }
        }
    }
    let hint = |t: &str| vault.link_hint(t, Some(rel));
    let links = Links { hint: &hint, from: rel, place: Some(&same_place) };
    let all_links: Vec<(LinkSpan, bool)> = markdown::find_links(text)
        .into_iter()
        .map(|l| {
            let ok = vault.exists(&l.target, Some(rel));
            (l, ok)
        })
        .collect();
    // the citations, references and labels of the thesis syntax ride along as spans (EDIT-127)
    let thesis = extras.thesis.as_deref();
    // what is found by the line of the note: not in the body of a callout, whose lines are its own
    let labelled = thesis.filter(|_| nested.is_none());
    let thesis_spans = match thesis {
        Some(view) if text.contains('@') || text.contains("{#") => thesis::spans(text, view),
        _ => Vec::new(),
    };
    // the inline footnotes `^[text]` are drawn as their numbers; what lies in their text is not drawn (EDIT-167)
    let inline_spans = inline_note_spans(text, &notes);
    let (all_links, thesis_spans) = if inline_spans.is_empty() {
        (all_links, thesis_spans)
    } else {
        let inside = |r: &Range<usize>| inline_spans.iter().any(|(n, _)| n.range.start < r.end && r.start < n.range.end);
        let mut spans: Vec<(LinkSpan, bool)> = thesis_spans.into_iter().filter(|(s, _)| !inside(&s.range)).collect();
        spans.extend(inline_spans.iter().cloned());
        (all_links.into_iter().filter(|(l, _)| !inside(&l.range)).collect(), spans)
    };
    let all_links = if thesis_spans.is_empty() { all_links } else { thesis::merge(all_links, thesis_spans.clone()) };
    let mut bibliography_drawn = false;
    let pictures = pictures_in_lines(
        text,
        &all_links,
        vault,
        |t| vault.look_media(ui.ctx(), t, Some(rel)),
        |abs| match crate::media::picture(ui.ctx(), abs) {
            crate::media::look::Pic::Ready(t) => Some((t.size_vec2(), Some(t.id()))),
            // the room is left from the size in the header, the picture comes in it (MEDIA-029)
            crate::media::look::Pic::Loading(known) => known.map(|size| (size, None)),
            crate::media::look::Pic::Broken => None,
        },
    );
    let _pictures = InlinePictures::set(pictures, ui.available_width());
    // the formula SVGs of the note are typeset from their TeX, never drawn as pictures (EDIT-146)
    let _formulas = crate::math::svg::Scope::set(crate::math::svg::embeds_of(&all_links, |t| vault.resolve(t, Some(rel)).map(|r| vault.abs(&r))));
    let fenced = markdown::fenced_code_lines(text);
    let lines = markdown::lines_with_offsets(text);
    // the blocks that define abbreviations and terms are not text to read: the lists print them (TEX-050, PDF-041)
    let glossary_blocks = crate::thesis::glossary::blocks(text);
    let mut i = 0;
    // front matter
    if nested.is_none() && !extras.body_only && lines.first().map(|(_, l)| l.trim() == "---").unwrap_or(false) {
        if let Some(end) = lines.iter().skip(1).position(|(_, l)| l.trim() == "---") {
            let raw: Vec<&str> = lines[1..end + 1].iter().map(|(_, l)| *l).collect();
            crate::properties_ui::show(ui, text, &raw, (extras.properties, if extras.card_lines == 0 { crate::config::DEFAULT_CARD_LINES } else { extras.card_lines }), vault, rel, &mut out);
            ui.add_space(8.0);
            i = end + 2;
        }
    }
    let tables = crate::table::find_tables(text);
    let carousels = crate::carousel::find(text);
    let query_blocks = crate::query_block::find(text);
    let callouts: Vec<_> = crate::callout::model::find(text).into_iter().filter(|c| c.depth == 0).collect();
    let detail_blocks: Vec<_> = markdown::details::find(text).into_iter().filter(|d| d.depth == 0).collect();
    let lang = nested.map_or_else(|| if extras.body_only { crate::thesis::Lang::default() } else { crate::thesis::Lang::property(text).unwrap_or_default() }, |n| n.lang);
    let formulas = markdown::find_math(text);
    let page_breaks = markdown::page_break_lines(text);
    let wrappers = markdown::align_blocks(text);
    // a very large note: what is far from the visible part is not drawn, a space of the height it had is left (EDIT-102)
    // (while Select all holds, or a selection is made in the note, everything is drawn, so that a copy lacks nothing, TXT-005)
    let heights = (nested.is_none() && lines.len() >= CULL_LINES && !crate::text_select::keeps_all(ui)).then(|| {
        let key = HeightsKey { text: crate::fold_ui::hash_of(text), width: ui.available_width().to_bits(), base: base.to_bits(), badges: frame.as_ref().map(|f| f.view.badges.clone()).unwrap_or_default() };
        let id = ui.scope_id().with(("reader-heights", rel));
        let shared = ui.data_mut(|d| d.get_temp::<std::sync::Arc<std::sync::Mutex<Heights>>>(id)).unwrap_or_default();
        {
            let mut h = shared.lock().unwrap_or_else(|e| e.into_inner());
            if h.key.as_ref() != Some(&key) {
                *h = Heights { key: Some(key), segs: HashMap::new() };
            }
        }
        ui.data_mut(|d| d.insert_temp(id, shared.clone()));
        shared
    });
    let wanted: Vec<usize> = target.into_iter().chain(extras.scroll_to).chain(extras.landing.map(|(line, _)| line)).collect();
    // the Mermaid blocks of the text (MERM-008): in the body, in list items and in quotes
    let mermaid_blocks = crate::mermaid::blocks::find(text);
    // the reasons that a block in a quote stays code, to be told under its last line: its end line and why
    let mut quote_notes: Vec<(usize, String)> = Vec::new();
    while i < lines.len() {
        while let Some(k) = quote_notes.iter().position(|(end, _)| *end == i) {
            mermaid_not_drawn(ui, &quote_notes.remove(k).1, base);
        }
        if let Some(h) = frame.as_ref().and_then(|f| f.view.hidden_at(i)) {
            // what a fold hides is not drawn (EDIT-095)
            i = h.end;
            continue;
        }
        let (start, top) = (i, ui.cursor().min.y);
        // the line at the top of the view is that of the last block that starts at or above it (LINK-028)
        let seen_before = extras.top.map(|t| t.get());
        if let Some(t) = extras.top.filter(|t| t.get().is_none() || top <= ui.clip_rect().min.y + 1.0) {
            t.set(Some(start));
        }
        if let Some(h) = &heights {
            let known = h.lock().unwrap_or_else(|e| e.into_inner()).segs.get(&i).copied();
            if let Some((end, height)) = known {
                let clip = ui.clip_rect();
                let far = top + height < clip.min.y - clip.height() || top > clip.max.y + clip.height();
                if far && !wanted.iter().any(|t| (i..end).contains(t)) {
                    ui.add_space((height - ui.spacing().item_spacing.y).max(0.0));
                    i = end;
                    continue;
                }
            }
        }
        // the badge of a folded code block, drawn in its box (EDIT-098): where it is and whether it was clicked
        let mut in_box: Option<(egui::Rect, bool)> = None;
        'line: {
            let span = tables.iter().find(|b| b.lines.start == i).map_or(i + 1, |b| b.lines.end);
            if target.is_some_and(|t| (i..span).contains(&t)) {
                // the end of a footnote jump (EDIT-050): this is the line
                ui.scroll_to_rect(egui::Rect::from_min_size(ui.cursor().min, Vec2::new(1.0, base * 1.5)), Some(egui::Align::TOP));
            }
            if let Some(b) = tables.iter().find(|b| b.lines.start == i) {
                // the caption line `: Caption {#tbl:x}` right below the table is drawn as "Table 2: Caption", above or below it
                let caption = labelled.and_then(|t| t.label_on(markdown::citations::Kind::Table, b.lines.end).map(|e| (t, e)));
                let above = caption.is_some_and(|(t, _)| t.caption_above(markdown::citations::Kind::Table));
                if let Some((t, e)) = caption.filter(|_| above) {
                    thesis::caption(ui, e, t, base);
                }
                let region = extras.formula_menu.then(|| crate::table::byte_range(text, &b.lines));
                table_block(ui, b, (vault, rel, base), (text, &thesis_spans), &links, region.as_ref(), &mut out);
                if let Some((t, e)) = caption.filter(|_| !above) {
                    thesis::caption(ui, e, t, base);
                }
                i = b.lines.end + usize::from(caption.is_some());
                break 'line;
            }
            // a carousel of images: one at a time, the rest of the quote is not drawn (EDIT-143)
            if let Some(c) = carousels.iter().find(|c| c.lines.start == i) {
                let id = ui.scope_id().with(("carousel", rel, i));
                crate::carousel::show(ui, id, c, |ui, slide| {
                    // a text file and a note are drawn as they are on a line of their own (EDIT-208, EDIT-205, LINK-019)
                    let look = (base, dark_canvas);
                    if text_embed::show(ui, vault, rel, &slide.link, look, &mut out) || transclude::show(ui, vault, rel, &slide.link, caches, look, &mut out) {
                        return;
                    }
                    let drawn = block_embed(ui, (vault, rel), (&slide.target, slide.ask, slide.link.heading.as_deref()), caches, (base, dark_canvas), &mut out, |_| {});
                    if matches!(drawn, Block::Nothing) {
                        // a file that is not there: its link in the colour of a missing link, as on a line of its own
                        crate::text_select::label(ui, egui::Label::new(egui::RichText::new(format!("![[{}]]", slide.target)).color(theme::palette().link_missing)));
                    }
                });
                i = c.lines.end;
                break 'line;
            }
            // a `<details>` block: a title with a chevron, its body drawn as the note text it is (EDIT-188)
            if let Some(d) = detail_blocks.iter().find(|d| d.lines.start == i) {
                let id = nested.map_or_else(|| ui.scope_id(), |n| n.id).with(("details", rel, i));
                // the body is a piece of the note: what it asks for is told in the offsets of the note
                let from = lines[d.body.start].0;
                let body = &text[from..lines[d.body.end].0.saturating_sub(1).max(from)];
                let inner = Extras { properties: extras.properties, thesis: extras.thesis.clone(), nested: Some(Nested::within(nested, lang, id)), ..Default::default() };
                let (mut from_title, mut from_body) = (None, None);
                details::show(
                    ui,
                    id,
                    d,
                    base,
                    |ui| {
                        let (action, plain_click) = inline_line(ui, &format!("**{}**", d.summary), vault, rel, base, false);
                        from_title = action;
                        plain_click
                    },
                    |ui| from_body = show(ui, body, vault, rel, caches, look, &inner),
                );
                out = from_body.map(|a| lifted(a, |o| from + o)).or(from_title).or(out.take());
                i = d.lines.end;
                break 'line;
            }
            // a callout: a box with its title, its body drawn as the note text it is (EDIT-159)
            if let Some(c) = callouts.iter().find(|c| c.lines.start == i) {
                let id = nested.map_or_else(|| ui.scope_id(), |n| n.id).with(("callout", rel, i));
                let body = crate::callout::model::body(text, c);
                let own = c.kind == crate::callout::Kind::Attendees;
                // a group block inside an attendee list is part of it (PPL-042)
                let attends = own || (c.word.eq_ignore_ascii_case("group") && nested.is_some_and(|n| n.attends));
                let inner = Extras { properties: extras.properties, thesis: extras.thesis.clone(), nested: Some(Nested { lang, id, attends, boxed: true }), ..Default::default() };
                let mut from_body = None;
                let mut attend = own.then(|| crate::callout::view::Attend { count: crate::callout::attendees::count_label(text, c, lang), button: extras.formula_menu, add: false });
                let flipped = crate::callout::view::show(ui, id, c, (lang, base), attend.as_mut(), |ui| from_body = show(ui, &body.text, vault, rel, caches, look, &inner));
                // what the body asks for is told in the offsets of the body: they are the note's again
                out = from_body.map(|a| lifted(a, |o| body.original(o))).or(out.take());
                if let (Some(to), Some(mark)) = (flipped, crate::callout::model::mark_in_line(lines[i].1)) {
                    out = Some(ReaderAction::ToggleCallout { offset: lines[i].0 + mark, to });
                }
                if attend.is_some_and(|a| a.add) {
                    out = Some(ReaderAction::AddAttendee { offset: lines[i].0 });
                }
                i = c.lines.end;
                break 'line;
            }
            // a query block: the notes its query matches, drawn and never written into the note (QUERY-033)
            if let Some(b) = query_blocks.iter().find(|b| b.lines.start == i) {
                let qlook = crate::query_block::ui::Look::of(ui.ctx(), rel, b, base);
                let drawn = crate::query_block::ui::draw(ui, rel, b, &qlook, None, None);
                if let Some((note, new_tab)) = drawn.open {
                    out = Some(ReaderAction::OpenLink { target: crate::query_block::target_of(&note), heading: None, new_tab, at: None });
                }
                ui.add_space(6.0);
                i = b.lines.end;
                break 'line;
            }
            // a formula on lines of its own: `$$` lines, a `math` fence, `$$…$$` alone (EDIT-046)
            if let Some(m) = formulas.iter().find(|m| m.block && m.lines.start == i) {
                let hit = || crate::formula_menu::Hit::new(&text[m.range.clone()], &text[m.tex.clone()], m.display, false, m.range.clone(), 0);
                math_block(ui, &text[m.tex.clone()], base, labelled.and_then(|t| t.equation_number(&m.lines)).as_deref(), extras.formula_menu.then_some((rel, &hit as &dyn Fn() -> crate::formula_menu::Hit)));
                i = m.lines.end;
                break 'line;
            }
            let (off, line) = lines[i];
            let site = extras.formula_menu.then(|| Site { rel, region: off..off + line.len() });
            // the links are in the order of the text: only the ones from this line on
            let line_links: Vec<(LinkSpan, bool)> = all_links[all_links.partition_point(|(l, _)| l.range.start < off)..]
                .iter()
                .take_while(|(l, _)| l.range.start <= off + line.len())
                .filter(|(l, _)| l.range.start >= off && l.range.end <= off + line.len())
                .map(|(l, ok)| {
                    let mut l = l.clone();
                    l.range = l.range.start - off..l.range.end - off;
                    (l, *ok)
                })
                .collect();
            // a Mermaid diagram in a quote (MERM-008): the lines carry the marks of the quote, so it is no fenced block of the
            // body; it is drawn with the bars of its quote, and while it is pending, failed or opened as code its lines are quote text
            if let Some(b) = mermaid_blocks.iter().find(|b| b.level > 0 && b.lines.start == i) {
                if !frame.as_ref().is_some_and(|f| f.view.badges.binary_search_by_key(&i, |k| k.0).is_ok()) {
                    let level = b.level.min(crate::quote_levels::MAX_DRAWN);
                    let mut shown = None;
                    let left = (4.0 + QUOTE_STEP * level as f32) as i8;
                    egui::Frame::new().inner_margin(egui::Margin { left, right: 4, top: 2, bottom: 2 }).show(ui, |ui| {
                        shown = Some(crate::mermaid::view::reader_block(ui, ui.scope_id().with(("mermaid", rel, i)), &b.code, base));
                        if matches!(shown, Some(crate::mermaid::view::Shown::Diagram)) {
                            let (r, p) = (ui.min_rect(), theme::palette());
                            for k in 1..=level {
                                let x = r.left() - 10.0 - QUOTE_STEP * (level - k) as f32;
                                ui.painter().line_segment([Pos2::new(x, r.top()), Pos2::new(x, r.bottom())], Stroke::new(crate::quote_levels::bar_width(k), crate::quote_levels::bar_colour(&p, k)));
                            }
                        }
                    });
                    match shown {
                        Some(crate::mermaid::view::Shown::Diagram) => {
                            ui.add_space(6.0);
                            i = b.lines.end;
                            break 'line;
                        }
                        Some(crate::mermaid::view::Shown::Code(Some(note))) => quote_notes.push((b.lines.end, note)),
                        _ => {}
                    }
                }
            }
            // fenced code block
            if let Some(block) = glossary_blocks.iter().find(|b| b.lines.start == i) {
                i = block.lines.end;
                break 'line;
            }
            if fenced.get(i).copied().unwrap_or(false) {
                let mut code = String::new();
                let word = syntax::fence_language(line);
                let open = i;
                i += 1;
                let close = markdown::fence_close_line(lines.len(), i - 1, |k| lines[k].1);
                while i < close {
                    code.push_str(lines[i].1);
                    code.push('\n');
                    i += 1;
                }
                i += 1;
                // a Mermaid diagram instead of its block (MERM-007); while it is pending, when it failed and when the person
                // opened its code, the block below is shown, with the reason under it
                let mut mermaid_note = None;
                let diagram = mermaid_blocks.iter().find(|b| b.level == 0 && b.lines.start == open);
                if let Some(b) = diagram.filter(|_| !frame.as_ref().is_some_and(|f| f.view.badges.binary_search_by_key(&open, |b| b.0).is_ok())) {
                    match crate::mermaid::view::reader_block(ui, ui.scope_id().with(("mermaid", rel, open)), &b.code, base) {
                        crate::mermaid::view::Shown::Diagram => {
                            ui.add_space(6.0);
                            break 'line;
                        }
                        crate::mermaid::view::Shown::Code(note) => mermaid_note = note,
                    }
                }
                // the box of EDIT-080: a border, and the language (or "code") in a badge at the top right
                let folded = frame.as_ref().and_then(|f| f.view.badges.binary_search_by_key(&open, |b| b.0).ok().map(|k| (f.view.badges[k].1, f.mail)));
                egui::Frame::new().fill(theme::palette().code_bg).stroke(egui::Stroke::new(1.0, theme::palette().border)).corner_radius(CornerRadius::same(6)).inner_margin(10).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let badge = syntax::badge_language(&word).unwrap_or_else(|| "code".to_string());
                    let box_rect = ui.max_rect();
                    let row_y = ui
                        .with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| {
                            let badge = ui.label(egui::RichText::new(badge).monospace().size((base * 0.75).max(9.0)).color(theme::palette().faint));
                            // the copy button (EDIT-093): left of the badge, while the pointer is over the box
                            let id = crate::code_box::copy_id(ui.scope_id(), rel, open);
                            let shown = ui.input(|i| i.pointer.hover_pos()).is_some_and(|p| box_rect.expand(10.0).contains(p));
                            crate::code_box::copy_button(ui, id, badge.rect.left() - 6.0, badge.rect.center().y, shown, || {
                                let all: Vec<&str> = lines.iter().map(|l| l.1).collect();
                                crate::code_box::code_of(&all, open).unwrap_or_default()
                            });
                            badge.rect.center().y
                        })
                        .inner;
                    match folded {
                        // a folded block is its first line in the box: the badge in the row, no body (EDIT-095, EDIT-098)
                        Some((n, mail)) => {
                            let g = ui.painter().layout_no_wrap(crate::fold::badge_label(FoldKind::Code, mail, n), FontId::proportional((base * 0.8).max(9.0)), theme::palette().muted);
                            let rect = egui::Rect::from_min_size(Pos2::new(box_rect.left(), row_y - (g.size().y + 2.0) / 2.0), g.size() + Vec2::new(10.0, 2.0));
                            let resp = crate::clickable::ringed(ui, ui.interact(rect, ui.scope_id().with(("fold-badge-in-box", rel, open)), Sense::click()));
                            ui.painter().rect_filled(rect, 4.0, if resp.hovered() { theme::palette().bg_active } else { theme::palette().bg_secondary });
                            ui.painter().galley(rect.center() - g.size() / 2.0, g, theme::palette().muted);
                            if resp.hovered() {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                            in_box = Some((rect, resp.on_hover_text("Unfold").clicked()));
                        }
                        None => {
                            let sense = crate::text_select::sense(ui, Sense::hover());
                            let (pos, galley, resp) = egui::Label::new(code_job(&word, code.trim_end(), base * 0.9)).sense(sense).layout_in_ui(ui);
                            crate::text_select::paint(ui, &resp, pos, galley.clone(), theme::palette().text);
                            crate::reader_find::paint_block(ui, &galley, pos, None);
                        }
                    }
                });
                if let Some(note) = mermaid_note {
                    mermaid_not_drawn(ui, &note, base);
                }
                ui.add_space(6.0);
                break 'line;
            }
            let trimmed = line.trim();
            let indent = (line.len() - line.trim_start().len()) as f32 * 7.0;
            // embed on its own line
            // (a label `{#fig:x}` after it is not text: it is hidden and numbers the figure, EDIT-127)
            let real: Vec<&(LinkSpan, bool)> = line_links.iter().filter(|(l, _)| thesis::tip_of(l).is_none()).collect();
            let alone = real.len() == 1 && real[0].0.embed && {
                let mut bare = line.to_string();
                for (l, _) in line_links.iter().rev().filter(|(l, _)| thesis::tip_of(l).is_some() && l.alias.as_deref() == Some("")) {
                    bare.replace_range(l.range.clone(), "");
                }
                bare.trim().len() == real[0].0.range.len()
            };
            let figure = labelled.and_then(|t| t.label_on(markdown::citations::Kind::Figure, i).map(|e| (t, e)));
            let caption_above = figure.is_some_and(|(t, _)| t.caption_above(markdown::citations::Kind::Figure));
            // an image from the web alone on its line: a box to click, or the picture (#741, EDIT-176)
            if let Some(w) = crate::web_images::alone(line).filter(|_| real.is_empty()) {
                web_image_block(ui, &w, &mut out);
                i += 1;
                break 'line;
            }
            if alone {
                let (l, ok) = real[0];
                // a text file embedded as code (EDIT-205)
                if text_embed::show(ui, vault, rel, l, (base, dark_canvas), &mut out) {
                    i += 1;
                    break 'line;
                }
                // a note embedded as text: the note, its section or its block (LINK-017)
                if transclude::show(ui, vault, rel, l, caches, (base, dark_canvas), &mut out) {
                    i += 1;
                    break 'line;
                }
                if let Some(svg) = ok.then(|| crate::math::svg::embedded(&l.target)).flatten() {
                    // alone on its line, a formula SVG is display math, centred (EDIT-146)
                    let (range, display) = (off + l.range.start..off + l.range.end, svg.display);
                    let hit = || crate::formula_menu::Hit::new(&text[range.clone()], &svg.tex, display, true, range.clone(), 0);
                    math_block(ui, &svg.tex, base, None, extras.formula_menu.then_some((rel, &hit as &dyn Fn() -> crate::formula_menu::Hit)));
                    i += 1;
                    break 'line;
                }
                if *ok {
                    let before = |ui: &mut Ui| {
                        if let Some((t, e)) = figure.filter(|_| caption_above) {
                            thesis::caption(ui, e, t, base);
                        }
                    };
                    match block_embed(ui, (vault, rel), (&l.target, l.embed_ask(), l.heading.as_deref()), caches, (base, dark_canvas), &mut out, before) {
                        Block::File => {
                            if let Some((t, e)) = figure.filter(|_| !caption_above) {
                                thesis::caption(ui, e, t, base);
                            }
                            i += 1;
                            break 'line;
                        }
                        Block::Strip => {
                            i += 1;
                            break 'line;
                        }
                        Block::Nothing => {}
                    }
                }
            }
            // how the paragraph or heading on this line is laid out (PDF-028): the wrapper it is in
            let align = markdown::align_at(&wrappers, i);
            if trimmed.is_empty() {
                // the blank line a wrapper has inside, next to its tag, makes no gap (EDIT-110)
                if !wrappers.iter().any(|b| b.holds(i) && (i == b.open + 1 || i + 1 == b.close)) {
                    ui.add_space(base * 0.6);
                }
            } else if markdown::is_align_edge(&wrappers, i) {
                // the tag of a wrapper is not shown (EDIT-110)
            } else if labelled.is_some() && crate::thesis::Marker::of(trimmed) == Some(crate::thesis::Marker::Bibliography) {
                // `<!-- shale: bibliography -->`: the list of references goes here instead of at the end
                bibliography_drawn = true;
                if let Some(t) = thesis {
                    thesis::bibliography(ui, t, base);
                }
            } else if page_breaks.contains(&i) {
                // a page-break marker: a dashed rule with its label (EDIT-065)
                let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), base * 1.6), egui::Sense::hover());
                paint_page_break(ui.painter(), rect.left(), rect.right(), rect.center().y);
            } else if trimmed == "---" || trimmed == "***" || trimmed == "___" {
                ui.add_space(4.0);
                ui.separator();
                ui.add_space(4.0);
            } else if let Some(def) = notes.def_at(i) {
                // a footnote definition: its label raised, its text a little smaller (EDIT-050)
                let (job, spans, _, maths) = footnote_def_painted(line, &def.label, &def.marker, &line_links, base, theme::palette().text, true);
                inline_block(ui, job, &spans, &maths, &links, site.as_ref(), &mut out);
            } else if notes.is_continuation(i) {
                let (job, spans, _, maths) = footnote_text_painted(line, &line_links, base, theme::palette().text, true);
                ui.horizontal_top(|ui| {
                    ui.add_space(base * 1.2);
                    inline_block(ui, job, &spans, &maths, &links, site.as_ref(), &mut out);
                });
            } else if let Some(level) = markdown::heading_level(line) {
                ui.add_space(base * 0.5);
                let size = base * heading_scale(level as u8);
                let (job, spans, maths) = inline_job(line[level..].trim_start(), &shift(&line_links, level + (line[level..].len() - line[level..].trim_start().len())), size, theme::palette().heading, false);
                let shown = ui.horizontal_top(|ui| {
                    if let Some(n) = extras.numbers.get(&i) {
                        crate::text_select::label(ui, egui::Label::new(egui::RichText::new(n).size(size).color(theme::palette().muted)));
                    }
                    inline_block_aligned(ui, job, &spans, &maths, &links, (site.as_ref(), align), &mut out)
                });
                extras.arrive(i, &shown.response);
                // the space above a heading belongs to the section before it (the first block of the note has none before it)
                if let (Some(t), Some(Some(before))) = (extras.top, seen_before) {
                    if shown.response.rect.min.y > ui.clip_rect().min.y + 1.0 {
                        t.set(Some(before));
                    }
                }
                ui.add_space(base * 0.2);
            } else if let Some((check, done, rest, _)) = markdown::parse_task_line(line).filter(|_| !attends || crate::callout::attendees::presence(line).is_some()) {
                let row = task_row(ui, (line, rest, indent), (off + check, done, attends, nested.is_some_and(|n| n.boxed)), base, (&line_links, &links, site.as_ref()), &mut out);
                if nested.is_none() && ui.rect_contains_pointer(row.rect) {
                    note_hovered_task(ui.ctx(), None, off + check);
                }
            } else if let Some((marker, rest_off)) = list_marker(line) {
                ui.horizontal_top(|ui| {
                    ui.add_space(indent + 4.0);
                    crate::text_select::label(ui, egui::Label::new(egui::RichText::new(marker).size(base).color(theme::palette().accent)));
                    let (job, spans, maths) = inline_job(&line[rest_off..], &shift(&line_links, rest_off), base, theme::palette().text, false);
                    inline_block(ui, job, &spans, &maths, &links, site.as_ref(), &mut out);
                });
            } else if trimmed.starts_with('>') {
                // a bar for each level of the quote (ZAM-020), the text after all of the marks
                let (level, content_off) = crate::quote_levels::split_marks(line);
                let content = &line[content_off..];
                let lead = content.len() - content.trim_start().len();
                let left = (4.0 + QUOTE_STEP * level.min(crate::quote_levels::MAX_DRAWN) as f32) as i8;
                egui::Frame::new().inner_margin(egui::Margin { left, right: 4, top: 2, bottom: 2 }).show(ui, |ui| {
                    let (job, spans, maths) = inline_job(content.trim_start(), &shift(&line_links, content_off + lead), base, theme::palette().quote, false);
                    inline_block(ui, job, &spans, &maths, &links, site.as_ref(), &mut out);
                    let r = ui.min_rect();
                    let p = theme::palette();
                    for k in 1..=level.min(crate::quote_levels::MAX_DRAWN) {
                        let x = r.left() - 10.0 - QUOTE_STEP * (level.min(crate::quote_levels::MAX_DRAWN) - k) as f32;
                        ui.painter().line_segment([Pos2::new(x, r.top()), Pos2::new(x, r.bottom())], Stroke::new(crate::quote_levels::bar_width(k), crate::quote_levels::bar_colour(&p, k)));
                    }
                });
            } else {
                let (job, spans, maths) = inline_job(line, &line_links, base, theme::palette().text, false);
                inline_block_aligned(ui, job, &spans, &maths, &links, (site.as_ref(), align), &mut out);
            }
            i += 1;
        }
        if let (Some(f), Some(fr)) = (folds.as_mut(), frame.as_ref()) {
            fold_widgets(ui, f.ui, rel, fr, (start, top), base, in_box);
        }
        if let Some(h) = &heights {
            h.lock().unwrap_or_else(|e| e.into_inner()).segs.insert(start, (i, ui.cursor().min.y - top));
        }
    }
    for (_, note) in quote_notes {
        mermaid_not_drawn(ui, &note, base);
    }
    // the references of a note that stands alone come at its end, unless a marker put them elsewhere; a chapter of a book has them where the book says
    if let Some(t) = labelled.filter(|t| t.book.is_none() && !bibliography_drawn) {
        thesis::bibliography(ui, t, base);
    }
    out
}

/// A list line with a tick box: a task, its box at byte `offset` of the text. In an attendee list (`attends`) the box says who
/// is present (EDIT-469): a green tick, or the name in grey, never struck through.
fn task_row(
    ui: &mut Ui,
    (line, rest, indent): (&str, &str, f32),
    (offset, done, attends, boxed): (usize, bool, bool, bool),
    base: f32,
    (line_links, links, site): (&[(LinkSpan, bool)], &Links, Option<&Site>),
    out: &mut Option<ReaderAction>,
) -> egui::Response {
    let row = ui.horizontal_top(|ui| {
        ui.add_space(indent);
        let t = line.trim_start();
        let digits = t.bytes().take_while(|c| c.is_ascii_digit()).count();
        if digits > 0 {
            crate::text_select::label(ui, egui::Label::new(egui::RichText::new(format!("{}.", &t[..digits])).size(base).color(theme::palette().accent)));
        }
        let mut d = done;
        let tick = ui.scope(|ui| {
            if boxed {
                let p = theme::palette();
                let w = &mut ui.visuals_mut().widgets;
                for v in [&mut w.inactive, &mut w.hovered, &mut w.active] {
                    v.bg_stroke = egui::Stroke::new(1.0, p.muted);
                    if attends {
                        v.fg_stroke.color = p.good;
                    }
                }
            }
            ui.checkbox(&mut d, "")
        });
        if crate::clickable::pointer(tick.inner).clicked() {
            *out = Some(ReaderAction::ToggleTask(offset));
        }
        let (mut job, spans, maths) = inline_job(rest, &shift(line_links, line.len() - rest.len()), base, theme::palette().text, done && !attends);
        if attends && !done {
            job.sections.iter_mut().for_each(|s| s.format.color = theme::palette().muted);
        }
        inline_block(ui, job, &spans, &maths, links, site, out);
    });
    row.response
}

/// The line under a Mermaid block that stays code, with the reason (MERM-003).
fn mermaid_not_drawn(ui: &mut Ui, why: &str, base: f32) {
    crate::text_select::label(ui, egui::Label::new(egui::RichText::new(format!("Not drawn as a diagram: {why}.")).size((base * 0.8).max(9.0)).color(theme::palette().faint)));
}

/// How far one level of a quote is from the next in the reading view.
const QUOTE_STEP: f32 = 8.0;

/// From this many lines on, the reading view does not draw what is far from the visible part (EDIT-102).
const CULL_LINES: usize = 2000;

/// What the heights of a note's parts were drawn for: they are valid for the same text, width, size and folds.
#[derive(Clone, PartialEq)]
struct HeightsKey {
    text: u64,
    width: u32,
    base: u32,
    badges: Vec<(usize, usize)>,
}

/// The height of each part of the reading view (a line, a table, a code block...) by the line it starts at,
/// and the line after it.
#[derive(Default)]
struct Heights {
    key: Option<HeightsKey>,
    segs: HashMap<usize, (usize, f32)>,
}

/// The marker and the badge of the foldable blocks that start at `line` of the reading view (EDIT-096), drawn
/// after the line: `at` is the line and `top`, where it began. The front matter is the properties card, with its own toggle
/// (EDIT-063), and has none. A folded code block drew its badge in its box (`in_box`, EDIT-098).
fn fold_widgets(ui: &mut Ui, folds: &mut FoldUi, rel: &Path, frame: &Frame, at: (usize, f32), base: f32, in_box: Option<(egui::Rect, bool)>) {
    let (line, top) = at;
    // the blocks are in the order of their headers
    let first = frame.blocks.partition_point(|b| b.header < line);
    let here: Vec<usize> = (first..frame.blocks.len()).take_while(|&i| frame.blocks[i].header == line).filter(|&i| frame.blocks[i].kind != FoldKind::Front).collect();
    if here.is_empty() {
        return;
    }
    let col = ui.max_rect();
    let bottom = ui.cursor().min.y;
    let folded = here.iter().any(|i| frame.folded.binary_search(i).is_ok());
    let hover = ui.input(|i| i.pointer.hover_pos());
    let hot = hover.is_some_and(|p| p.y >= top && p.y <= bottom && p.x >= col.left() - 24.0 && p.x <= col.right());
    let mut clicked = None;
    let mut widget = Widget { line, marker: None, badge: None, copy: None };
    let clip = ui.clip_rect();
    if (folded || hot) && bottom >= clip.min.y && top <= clip.max.y {
        let first = &frame.blocks[here[0]];
        let y = match (first.kind, markdown::heading_level(&first.title)) {
            (FoldKind::Heading, Some(level)) => top + base * 0.5 + base * heading_scale(level as u8) * 0.65,
            (FoldKind::Code, _) => top + 10.0 + base * 0.55,
            _ => top + base * 0.7,
        };
        let rect = egui::Rect::from_center_size(Pos2::new(col.left() - crate::fold_ui::MARKER / 2.0 - 4.0, y), Vec2::splat(crate::fold_ui::MARKER));
        if crate::fold_ui::marker_button(ui, ui.scope_id().with(("reader-fold-marker", rel, line)), rect, folded) {
            clicked = Some(FoldCmd::Toggle);
        }
        widget.marker = Some(rect);
    }
    if let Some(&(_, n)) = frame.view.badges.binary_search_by_key(&line, |b| b.0).ok().map(|i| &frame.view.badges[i]) {
        let (rect, clicked_badge) = match in_box {
            Some(drawn) => drawn,
            None => {
                let kind = frame.folded.iter().map(|&i| &frame.blocks[i]).filter(|b| b.header == line).max_by_key(|b| b.end).map_or(FoldKind::Heading, |b| b.kind);
                let g = ui.painter().layout_no_wrap(crate::fold::badge_label(kind, frame.mail, n), FontId::proportional((base * 0.8).max(9.0)), theme::palette().muted);
                let (rect, resp) = ui.allocate_exact_size(g.size() + Vec2::new(10.0, 2.0), Sense::click());
                crate::clickable::focus_ring(ui, &resp);
                ui.painter().rect_filled(rect, 4.0, if resp.hovered() { theme::palette().bg_active } else { theme::palette().bg_secondary });
                ui.painter().galley(rect.center() - g.size() / 2.0, g, theme::palette().muted);
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                (rect, resp.on_hover_text("Unfold").clicked())
            }
        };
        if clicked_badge {
            clicked = Some(FoldCmd::Unfold);
        }
        widget.badge = Some(rect);
    }
    folds.widgets.push(widget);
    if let Some(cmd) = clicked {
        folds.apply(rel, frame, cmd, line);
        ui.ctx().request_repaint();
    }
}

/// A table drawn as a grid (EDIT-024); links in its cells work as everywhere in the reading view.
/// The table's comment line (EDIT-030) is not shown; its sizes (EDIT-031) are used.
fn table_block(ui: &mut Ui, b: &crate::table::Block, (vault, rel, base): (&Vault, &Path, f32), (text, thesis): (&str, &[(LinkSpan, bool)]), links: &Links, region: Option<&Range<usize>>, out: &mut Option<ReaderAction>) {
    // the citations, references and hidden labels of the cells: the spans of the note that lie in a cell, moved to the cell's own text (#667)
    let maps: Vec<Vec<Vec<usize>>> = if thesis.is_empty() {
        Vec::new()
    } else {
        let lines = markdown::lines_with_offsets(text);
        let first = b.table_lines().start;
        (0..=b.table.rows.len())
            .map(|r| lines.get(first + if r == 0 { 0 } else { r + 1 }).map(|(off, line)| crate::table::cell_maps(line).into_iter().map(|m| m.into_iter().map(|at| off + at).collect()).collect()).unwrap_or_default())
            .collect()
    };
    let more = |r: usize, c: usize, links: Vec<(LinkSpan, bool)>| {
        let Some(map) = maps.get(r).and_then(|row| row.get(c)) else { return links };
        let (first, last) = (map.first().copied().unwrap_or(0), map.last().copied().unwrap_or(0));
        // a place of the note as a place in the text of the cell: where `\|` was one byte more than the text has
        let place = |at: usize| Some(map.partition_point(|m| *m < at)).filter(|i| map.get(*i) == Some(&at));
        let inside: Vec<(LinkSpan, bool)> = thesis.iter().filter(|(s, _)| s.range.start >= first && s.range.end <= last).filter_map(|(s, ok)| Some((moved(s, place(s.range.start)?..place(s.range.end)?), *ok))).collect();
        thesis::merge(links, inside)
    };
    let laid = crate::table::layout_with(ui.ctx(), &b.table, &b.meta.sizes, base, ui.available_width(), &|l| vault.exists(&l.target, Some(rel)), &more);
    // the cells sense a drag below the table: a click, the hover and the right click stay the table's
    let (id, rect) = ui.allocate_space(laid.size());
    paint_table(ui, id, rect.min, &laid);
    let resp = ui.interact(rect, id, Sense::click());
    crate::clickable::focus_ring(ui, &resp);
    // the matches of the find bar in the cells (EDIT-138)
    for (r, row) in laid.cells.iter().enumerate() {
        for (c, cell) in row.iter().enumerate() {
            crate::reader_find::paint_block(ui, &cell.galley, laid.anchor(rect.min, r, c), Some(laid.cell_rect(rect.min, r, c)));
        }
    }
    // a right click on a formula of a cell (EDIT-151)
    if let Some(region) = region.filter(|_| resp.secondary_clicked()) {
        if let Some((p, hit)) = resp.interact_pointer_pos().and_then(|p| crate::reader::table_math_hit(&laid, rect.min, p, region).map(|h| (p, h))) {
            crate::formula_menu::open(ui.ctx(), p, rel, hit);
        }
    }
    if let Some(hp) = ui.input(|i| i.pointer.hover_pos()).filter(|p| rect.contains(*p)) {
        if let Some((r, c, anchor)) = laid.cell_at(rect.min, hp) {
            let cell = &laid.cells[r][c];
            if let Some(ch) = char_under(&cell.galley, anchor, hp) {
                let byte = markdown::char_to_byte(&cell.galley.job.text, ch);
                // a link of the cell is at the place its text has in the line of the table (LINK-044)
                let cell_place = |at: usize| table_cell_place(text, b, (r, c), at);
                // a formula of the cell that failed says why (EDIT-049)
                if let Some(Err(why)) = cell.maths.iter().find(|m| m.range.contains(&byte)).map(|m| &m.formula) {
                    resp.clone().on_hover_text(format!("This formula cannot be typeset: {why}"));
                }
                follow_span(ui, &resp, (byte, row_at(&cell.galley, anchor, ch, hp.x)), &cell.spans, &Links { place: links.place.map(|_| &cell_place as &dyn Fn(usize) -> Option<usize>), ..*links }, out);
            }
        }
    }
    ui.add_space(base * 0.4);
}

/// [`crate::table::paint`] with cells whose text can be selected; the copied cells of a row are apart by a tab (TXT-004).
fn paint_table(ui: &mut Ui, table: egui::Id, origin: Pos2, laid: &crate::table::Laid) {
    let (painter, clip) = (ui.painter().clone(), ui.clip_rect());
    let sense = crate::text_select::sense(ui, Sense::hover());
    crate::table::paint_with(&painter, origin, laid, |_, anchor, cell, (r, c)| {
        let room = laid.cell_rect(origin, r, c);
        let response = ui.interact(room, table.with((r, c)), sense);
        let galley = if c + 1 < laid.cells[r].len() { crate::text_select::cell_tail(&cell.galley, ui.ctx()) } else { cell.galley.clone() };
        ui.set_clip_rect(clip.intersect(room));
        crate::text_select::paint(ui, &response, anchor, galley.clone(), egui::Color32::PLACEHOLDER);
        crate::text_select::spots_at_bytes(ui.ctx(), &galley, anchor, || cell.spans.iter().map(|s| s.0.start).chain(cell.maths.iter().map(|m| m.range.start)));
        ui.set_clip_rect(clip);
    });
}

/// The action of the body of a callout or a `<details>` block, told in the offsets of the note: `to_note` moves a byte of the body there.
fn lifted(action: ReaderAction, to_note: impl Fn(usize) -> usize) -> ReaderAction {
    placed(action, |o| Some(to_note(o))).expect("every byte of a body has its place in the note")
}

/// The action with its place in another text, which `to` finds: none when it works at a place that `to` does not find. A link is followed without
/// its place, and an action without a place (a property by its name) stays as it is.
pub(crate) fn placed(action: ReaderAction, to: impl Fn(usize) -> Option<usize>) -> Option<ReaderAction> {
    Some(match action {
        ReaderAction::ToggleTask(o) => ReaderAction::ToggleTask(to(o)?),
        ReaderAction::ToggleCallout { offset, to: fold } => ReaderAction::ToggleCallout { offset: to(offset)?, to: fold },
        ReaderAction::AddAttendee { offset } => ReaderAction::AddAttendee { offset: to(offset)? },
        ReaderAction::OpenLink { target, heading, new_tab, at: Some(o) } => ReaderAction::OpenLink { target, heading, new_tab, at: to(o) },
        other => other,
    })
}

/// The byte of `text` that byte `at` of the text of the cell (`row`, `col`) of the table `b` is (LINK-044): the map of the cell
/// knows the `\|` that took a byte more in the line, and the blanks that were cut off.
fn table_cell_place(text: &str, b: &crate::table::Block, (row, col): (usize, usize), at: usize) -> Option<usize> {
    let lines = markdown::lines_with_offsets(text);
    let (start, line) = lines.get(b.table_lines().start + if row == 0 { 0 } else { row + 1 })?;
    crate::table::cell_maps(line).get(col)?.get(at).map(|m| start + m)
}

/// A span of the note as a span of the text of a cell, where it is `range`.
fn moved(span: &LinkSpan, range: Range<usize>) -> LinkSpan {
    let mut s = span.clone();
    s.range = range;
    s.target_range = s.range.clone();
    s
}

fn shift(links: &[(LinkSpan, bool)], by: usize) -> Vec<(LinkSpan, bool)> {
    links
        .iter()
        .filter(|(l, _)| l.range.start >= by)
        .map(|(l, ok)| {
            let mut l = l.clone();
            l.range = l.range.start - by..l.range.end - by;
            (l, *ok)
        })
        .collect()
}

fn list_marker(line: &str) -> Option<(String, usize)> {
    let t = line.trim_start();
    let ind = line.len() - t.len();
    if t.starts_with("- ") || t.starts_with("* ") || t.starts_with("+ ") {
        return Some(("•".into(), ind + 2));
    }
    let digits = t.bytes().take_while(|c| c.is_ascii_digit()).count();
    if digits > 0 && (t[digits..].starts_with(". ") || t[digits..].starts_with(") ")) {
        return Some((format!("{}.", &t[..digits]), ind + digits + 2));
    }
    None
}

/// The line under the player of an outside file: it says the file is not synced (MEDIA-023) and
/// has "Copy into the vault" (MEDIA-021).
fn outside_row(ui: &mut Ui, target: &str, out: &mut Option<ReaderAction>) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(crate::media::outside::NOT_SYNCED).color(theme::palette().muted));
        if ui.small_button(crate::media::outside::COPY_LABEL).on_hover_text(COPY_HINT).clicked() {
            *out = Some(ReaderAction::CopyOutside(target.to_string()));
        }
    });
}

const COPY_HINT: &str = "Copy the file into the vault, in the media folder, and link the copy. Files outside the vault are not synced.";

/// What `block_embed` drew.
enum Block {
    /// the file of the embed: a picture, a player, a drawing, ...
    File,
    /// a strip: the file is not there, not set up or still being looked at (MEDIA-016, MEDIA-024)
    Strip,
    /// nothing: the link is shown as text
    Nothing,
}

/// The embed of `target` as a block of its own, the way the reading view shows an embed alone on
/// its line (EDIT-114) and a slide of a carousel (EDIT-143); `before` draws what goes above a
/// file (the caption of a figure).
fn block_embed(
    ui: &mut Ui,
    (vault, rel): (&Vault, &Path),
    (target, ask, heading): (&str, crate::markdown::EmbedAsk, Option<&str>),
    caches: &mut Caches,
    look: (f32, bool),
    out: &mut Option<ReaderAction>,
    before: impl FnOnce(&mut Ui),
) -> Block {
    let width = ask.width;
    let shown = vault.look_media(ui.ctx(), target, Some(rel));
    let outside = matches!(shown, crate::vault::Shown::Outside(_));
    if let Some((file, abs)) = shown.file(vault) {
        before(ui);
        if crate::media::is_media(&file) {
            // a sound is a player of its own, without the frame (MEDIA-001)
            crate::media::widget::show(ui, caches.media, &abs, rel, width);
            if outside {
                outside_row(ui, target, out);
            }
            ui.add_space(6.0);
        } else {
            // a file that a usable format of an add-on claims is a diagram: its page painted from its display list, also `a.x.svg`; the longest suffix decides (EXT-388)
            match diagram_face(ui, vault, (&file, &abs), (heading, ask), outside) {
                Some(face) => diagram_block(ui, face, (&file, heading), out),
                None => embed(ui, vault, (&file, &abs, outside.then_some(target)), ask, caches, look, out),
            }
        }
        return Block::File;
    }
    // a library that is not set up, a file that is not there (MEDIA-016)
    if let Some(text) = shown.notice() {
        embed_notice(ui, &text);
        return Block::Strip;
    }
    // the first look at the file is on its way (MEDIA-024)
    if let Some(abs) = shown.checking() {
        embed_loading(ui, abs);
        return Block::Strip;
    }
    Block::Nothing
}

/// An image from the web as a block of its own (#741, EDIT-176): with the setting off a box that says where
/// it comes from and loads it on a click, else the picture (a click on it opens the address), or a strip
/// while it loads or when it cannot be.
fn web_image_block(ui: &mut Ui, w: &crate::web_images::Found, out: &mut Option<ReaderAction>) {
    use crate::web_images::Web;
    match crate::web_images::look(ui.ctx(), &w.url) {
        Web::Click => {
            let host = crate::web_images::host_of(&w.url);
            let label = if w.alt.is_empty() { format!("Click to load the image from {host}") } else { format!("Click to load the image “{}” from {host}", w.alt) };
            let resp = egui::Frame::new()
                .fill(theme::palette().bg_secondary)
                .stroke(Stroke::new(1.0, theme::palette().border))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(8)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    crate::clickable::clickable(ui, egui::Label::new(egui::RichText::new(label).color(theme::palette().link)))
                })
                .inner;
            if resp.on_hover_text(&w.url).clicked() {
                crate::web_images::allow(ui.ctx(), &w.url);
            }
            ui.add_space(6.0);
        }
        Web::Loading => embed_loading(ui, Path::new(&w.url)),
        Web::Failed(why) => embed_notice(ui, &why),
        Web::Ready(abs) => match crate::media::picture(ui.ctx(), &abs) {
            crate::media::look::Pic::Ready(tex) => {
                let size = tex.size_vec2();
                let k = (ui.available_width() / size.x).min(1.0);
                let resp = ui.add(egui::Image::from_texture(egui::load::SizedTexture::new(tex.id(), size * k)).sense(Sense::click()));
                crate::clickable::focus_ring(ui, &resp);
                if resp.on_hover_text(format!("{} · click to open in your browser", w.url)).clicked() {
                    *out = Some(ReaderAction::OpenUrl(w.url.clone()));
                }
                ui.add_space(6.0);
            }
            crate::media::look::Pic::Loading(_) => embed_loading(ui, Path::new(&w.url)),
            crate::media::look::Pic::Broken => embed_notice(ui, "This picture can't be shown (unsupported or damaged file)."),
        },
    }
}

/// What the diagram that the embed of `file` is shows, when a usable format claims the file (EXT-388): none for any other file, for an outside file (it is not in the vault), and not for a
/// picture, a sound or a text file whose add-on cannot open it now: those stay what they are.
fn diagram_face(ui: &Ui, vault: &Vault, (file, abs): (&Path, &Path), (heading, ask): (Option<&str>, crate::markdown::EmbedAsk), outside: bool) -> Option<crate::diagram_embed::Face> {
    use crate::diagram_embed::{face, Face, Place};
    let kind = vault.file(file).map(|f| f.kind).unwrap_or(FileKind::Other);
    if outside || !matches!(kind, FileKind::Other | FileKind::Text) {
        return None;
    }
    let max_w = (ui.available_width() - 20.0).max(40.0);
    // (the top of the embed on the screen: the page of an embed that is scrolled out of sight is not asked for)
    let visible = ui.is_rect_visible(Rect::from_min_size(ui.next_widget_position(), Vec2::new(max_w, 240.0)));
    let place = Place { rel: file, abs, stamp: vault.file(file).and_then(|f| f.modified), heading, width: ask.width, height: ask.height, max_w, visible };
    face(ui.ctx(), &place).filter(|f| !matches!(f, Face::Unavailable(_)) || (kind == FileKind::Other && crate::media::media_kind(file).is_none()))
}

/// The frame of a diagram embed, like the one of a drawing: the name and "Open" above, the page below, a click on which opens the tab at the page the link names (EXT-388); or the strip
/// while it is on its way; or the sentence. An add-on that cannot open the file now leaves the file an unknown file, with the reason after it (EXT-365).
fn diagram_block(ui: &mut Ui, face: crate::diagram_embed::Face, (file, heading): (&Path, Option<&str>), out: &mut Option<ReaderAction>) {
    use crate::diagram_embed::Face;
    let name = vault_name(file);
    let open = || ReaderAction::OpenLink { target: crate::vault::rel_to_string(file), heading: heading.map(str::to_string), new_tab: false, at: None };
    let frame = egui::Frame::new().fill(theme::palette().bg_secondary).stroke(Stroke::new(1.0, theme::palette().border)).corner_radius(CornerRadius::same(8)).inner_margin(8);
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(&name).color(theme::palette().muted));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button(crate::i18n::tr("diagram-embed-open-button")).clicked() {
                    *out = Some(open());
                }
            });
        });
        match face {
            Face::Page(held, size) => {
                let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
                crate::clickable::focus_ring(ui, &resp);
                crate::diagram_embed::paint(ui.painter(), ui.ctx(), rect, &held);
                if crate::clickable::pointer(resp).on_hover_text(crate::i18n::tr("diagram-embed-open")).clicked() {
                    *out = Some(open());
                }
            }
            // (the spinner asks for frames: only a strip that is on the screen has one, and that is an embed whose job has started)
            Face::Loading => {
                let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), Sense::hover());
                if ui.is_rect_visible(rect) {
                    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| crate::media::widget::show_loading(ui, &name));
                }
            }
            Face::Notice(words) => {
                crate::media::widget::show_notice(ui, &words);
            }
            Face::Unavailable(words) => {
                ui.label(egui::RichText::new("This kind of file can't be shown here yet.").color(theme::palette().muted));
                crate::media::widget::show_notice(ui, &words);
            }
        }
    });
    ui.add_space(6.0);
}

/// The name of a file of the vault for the frame of its embed.
fn vault_name(file: &Path) -> String {
    file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// The strip that stands in place of an outside file that cannot be shown (MEDIA-016).
fn embed_notice(ui: &mut Ui, text: &str) {
    egui::Frame::new().fill(theme::palette().bg_secondary).stroke(Stroke::new(1.0, theme::palette().border)).corner_radius(CornerRadius::same(8)).inner_margin(8).show(ui, |ui| {
        ui.set_width(ui.available_width());
        crate::media::widget::show_notice(ui, text);
    });
    ui.add_space(6.0);
}

/// The quiet strip of an embed whose file is looked up or whose picture is decoded on a worker (MEDIA-024);
/// as high as the strip of an outside file that is not found, so the page hardly moves.
fn embed_loading(ui: &mut Ui, abs: &Path) {
    egui::Frame::new().fill(theme::palette().bg_secondary).stroke(Stroke::new(1.0, theme::palette().border)).corner_radius(CornerRadius::same(8)).inner_margin(8).show(ui, |ui| {
        ui.set_width(ui.available_width());
        crate::media::widget::show_loading(ui, &abs.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
    });
    ui.add_space(6.0);
}

/// `width` is what the link asks for (`![[pic.png|300]]`, EDIT-052); `text` is the text size and
/// whether drawings get a dark canvas.
/// `file` is the file's path (in the vault, or the absolute path of an outside file), where it is, and for an
/// outside file the link's target.
fn embed(ui: &mut Ui, vault: &Vault, (target, abs, outside): (&Path, &Path, Option<&str>), ask: crate::markdown::EmbedAsk, caches: &mut Caches, text: (f32, bool), out: &mut Option<ReaderAction>) {
    let width = ask.width;
    let (base, dark) = text;
    // a click opens the file: a file of the vault in its program or tab, an outside one through its link (MEDIA-017)
    let open = || match outside {
        Some(link) => ReaderAction::OpenLink { target: link.to_string(), heading: None, new_tab: false, at: None },
        None => ReaderAction::OpenFile(target.to_path_buf()),
    };
    let kind = vault.file(target).map(|f| f.kind).unwrap_or(FileKind::Other);
    let name = vault.file(target).map(|f| f.display_name()).unwrap_or_else(|| abs.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
    let frame = egui::Frame::new().fill(theme::palette().bg_secondary).stroke(Stroke::new(1.0, theme::palette().border)).corner_radius(CornerRadius::same(8)).inner_margin(8);
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let label = crate::text_select::label(ui, egui::Label::new(egui::RichText::new(&name).color(theme::palette().muted)));
            if outside.is_some() {
                label.on_hover_text(crate::media::outside::NOT_SYNCED);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("Open").clicked() {
                    *out = Some(open());
                }
                if let Some(link) = outside {
                    if ui.small_button(crate::media::outside::COPY_LABEL).on_hover_text(COPY_HINT).clicked() {
                        *out = Some(ReaderAction::CopyOutside(link.to_string()));
                    }
                }
            });
        });
        match kind {
            FileKind::Drawing => {
                let h = 240.0;
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), h), Sense::click());
                let resp = crate::clickable::ringed(ui, resp);
                let bg = if dark { Color32::from_rgb(18, 18, 18) } else { Color32::WHITE };
                ui.painter().rect_filled(rect, CornerRadius::same(6), bg);
                if let Some(scene) = caches.scenes.get(vault, target) {
                    let pics = crate::drawing::pictures::textures(ui.ctx(), scene, vault, target);
                    drawing::paint_thumbnail(ui.painter(), scene, rect.shrink(6.0), dark, &pics);
                }
                if resp.on_hover_text("Open drawing").on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    *out = Some(open());
                }
            }
            FileKind::Note => {
                // a note on a slide of a carousel: its name, which opens it (a note embedded on a line of its own is drawn by `transclude`, LINK-019)
                let name = vault.file(target).map(|f| f.display_name()).unwrap_or_default();
                if crate::text_select::link(ui, egui::Label::new(egui::RichText::new(name).size(base * 0.95).color(theme::palette().link))).on_hover_text("Open the note").clicked() {
                    *out = Some(open());
                }
            }
            FileKind::Other if crate::pdf::view::is_pdf(target) => {
                let w = ui.available_width();
                // still a Git LFS pointer: "Not downloaded (12 MB) — Download" (SYNC-020, SYNC-096)
                if crate::media::widget::show_not_downloaded(ui, caches.media, abs).is_some() {
                    ui.add_space(6.0);
                    return;
                }
                match crate::pdf::view::pdf_pages(ui.ctx(), abs, crate::pdf::view::Which::of(ask.page, 50)) {
                    crate::pdf::view::PdfState::Ready { pages, first, total, stopped } => {
                        // `#page=3` renders that page only (the last one when the file has fewer), `#height=400` at most that high (PDF-045)
                        for (i, tex) in pages.iter().enumerate().map(|(i, t)| (first + i, t)) {
                            let [tw, th] = tex.size_vec2().into();
                            let k = (w / tw).min(ask.height.unwrap_or(f32::INFINITY) / th).min(1.0);
                            let resp = crate::clickable::add_ringed(ui, egui::Image::from_texture(egui::load::SizedTexture::new(tex.id(), egui::vec2(tw * k, th * k))).sense(Sense::click()));
                            if resp.on_hover_text(format!("Page {} of {total} · click to open in your PDF viewer", i + 1)).clicked() {
                                *out = Some(open());
                            }
                            ui.add_space(4.0);
                        }
                        if total > pages.len() && ask.page.is_none() {
                            // pages left out by the limits of one document say why (PDF-048); else the first 50 are all that is asked for
                            let words = stopped.map_or_else(|| format!("{} more pages — open the PDF to see them all", total - pages.len()), |why| crate::pdf::view::stopped_line(why, total - pages.len()));
                            crate::text_select::label(ui, egui::Label::new(egui::RichText::new(words).color(theme::palette().muted)));
                        }
                    }
                    crate::pdf::view::PdfState::Loading => {
                        ui.horizontal(|ui| {
                            ui.add(crate::spinner::Spinner::new());
                            crate::text_select::label(ui, egui::Label::new(egui::RichText::new("Rendering PDF…").color(theme::palette().muted)));
                        });
                        ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
                    }
                    crate::pdf::view::PdfState::Failed(e) => {
                        crate::text_select::label(ui, egui::Label::new(egui::RichText::new(format!("This PDF can't be shown: {e}")).color(theme::palette().muted)));
                    }
                }
            }
            FileKind::Other if crate::media::is_image(target) => {
                let w = ui.available_width();
                // still a Git LFS pointer: "Not downloaded (12 MB) — Download" (SYNC-020)
                if crate::media::widget::show_not_downloaded(ui, caches.media, abs).is_some() {
                    ui.add_space(6.0);
                    return;
                }
                match crate::media::picture(ui.ctx(), abs) {
                    crate::media::look::Pic::Ready(tex) => {
                        let img = match (width, ask.height) {
                            // `|300x200`: exactly that size (EDIT-165)
                            (Some(_), Some(_)) => egui::Image::from_texture(egui::load::SizedTexture::new(tex.id(), crate::embed_size::picture_asked(tex.size_vec2(), width, ask.height, w))),
                            (Some(asked), None) => crate::media::fitted(&tex, asked.min(w), f32::INFINITY),
                            (None, _) => crate::media::fitted(&tex, w, 520.0),
                        };
                        let resp = crate::clickable::add_ringed(ui, img.corner_radius(CornerRadius::same(4)).sense(Sense::click()));
                        if resp.on_hover_text("Open with your image viewer").clicked() {
                            *out = Some(open());
                        }
                    }
                    // the size from the header: a tile as big as the picture will be, so the page does not jump (MEDIA-029)
                    crate::media::look::Pic::Loading(Some(natural)) => {
                        let size = crate::embed_size::fit(natural, width.map_or(w, |asked| asked.min(w)), if width.is_some() { f32::INFINITY } else { 520.0 });
                        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                        ui.painter().rect_filled(rect, CornerRadius::same(4), theme::palette().bg_hover);
                        ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| crate::media::widget::show_loading(ui, &name));
                    }
                    crate::media::look::Pic::Loading(None) => {
                        crate::media::widget::show_loading(ui, &name);
                    }
                    crate::media::look::Pic::Broken => {
                        ui.label(egui::RichText::new("This picture can't be shown (unsupported or damaged file).").color(theme::palette().muted));
                    }
                }
            }
            FileKind::Base | FileKind::Text | FileKind::Other => {
                ui.label(egui::RichText::new("This kind of file can't be shown here yet.").color(theme::palette().muted));
            }
        }
    });
    ui.add_space(6.0);
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use eframe::egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect};

    // spec: MEDIA-024
    #[test]
    fn a_drawing_is_not_asked_of_the_disk_in_every_frame_but_again_after_a_while() {
        let d = test_dir::TestDir::new("scene-recheck");
        let v = Vault::open(&d).unwrap();
        let one = r#"{"type":"excalidraw","version":2,"elements":[]}"#;
        std::fs::write(d.join("a.excalidraw"), one).unwrap();
        let rel = Path::new("a.excalidraw");
        let mut cache = SceneCache::default();
        let t0 = std::time::Instant::now();
        assert_eq!(cache.get_at(&v, rel, t0).unwrap().elements.len(), 0);
        // the file now has an element (a longer file, so its time or size differs on any file system)
        let two = drawing::SAMPLE_SCENE;
        std::fs::write(d.join("a.excalidraw"), two).unwrap();
        let more = Scene::parse(two).unwrap().elements.len();
        assert!(more > 0);
        assert_eq!(cache.get_at(&v, rel, t0 + std::time::Duration::from_millis(500)).unwrap().elements.len(), 0, "within the interval the disk is not asked");
        let mtime_differs = std::fs::metadata(d.join("a.excalidraw")).and_then(|m| m.modified()).ok() != cache.map[rel].0;
        if mtime_differs {
            assert_eq!(cache.get_at(&v, rel, t0 + SCENE_RECHECK + std::time::Duration::from_millis(1)).unwrap().elements.len(), more, "after it the change is seen");
        }
    }

    // spec: EDIT-032
    #[test]
    fn the_reading_view_colours_code_blocks_by_language_and_inline_code() {
        let colours = |job: &LayoutJob, needle: &str| {
            let at = job.text.find(needle).unwrap();
            job.sections.iter().find(|s| s.byte_range.start.0 <= at && at < s.byte_range.end.0).unwrap().format.color
        };
        let code = "console.log(\"foooo\")";
        let job = code_job("js", code, 14.0);
        assert_eq!(job.text, code, "the text is the code, nothing else");
        assert_eq!(colours(&job, "\"foooo\""), theme::palette().syntax(syntax::Kind::String));
        assert_ne!(colours(&job, "\"foooo\""), colours(&job, "console"));
        let plain = code_job("klingon", code, 14.0);
        assert_eq!((plain.text.as_str(), colours(&plain, "\"foooo\"")), (code, theme::palette().code), "an unknown language is plain monospace");
        assert_eq!(code_job("", "", 14.0).text, "", "an empty block");

        let line = "see `console.log(\"fooo\")` and `x`";
        let (job, _, _) = inline_job(line, &[], 14.0, theme::palette().text, false);
        assert_eq!(job.text, "see console.log(\"fooo\") and x", "the backticks are gone");
        assert_eq!(colours(&job, "\"fooo\""), theme::palette().syntax(syntax::Kind::String));
        assert_eq!(colours(&job, "log"), theme::palette().syntax(syntax::Kind::Function));
        assert_eq!(colours(&job, "x"), theme::palette().code);
    }

    // spec: EDIT-121
    #[test]
    fn edit_121_the_reading_view_shows_a_long_block_plain_and_then_coloured_in_the_same_text_and_size() {
        let code: String = (0..syntax::ASYNC_LINES + 10).map(|i| format!("const read119_{i}: number = {i};\n")).collect();
        let keyword = theme::palette().syntax(syntax::Kind::Keyword);
        let coloured = |job: &LayoutJob| job.sections.iter().any(|s| s.format.color == keyword);
        let plain = code_job("ts", &code, 14.0);
        assert!(!coloured(&plain), "plain at first");
        let end = std::time::Instant::now() + test_dir::HANG_GUARD;
        let done = loop {
            let job = code_job("ts", &code, 14.0);
            if coloured(&job) || std::time::Instant::now() > end {
                break job;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        assert!(coloured(&done), "coloured when the worker is done");
        assert_eq!(done.text, plain.text);
        assert!(done.sections.iter().chain(&plain.sections).all(|s| s.format.font_id == FontId::new(14.0, FontFamily::Monospace)), "the same monospace font in both");
    }

    pub(crate) fn shapes_text(shapes: &[egui::epaint::ClippedShape]) -> Vec<(String, Rect)> {
        fn walk(s: &egui::Shape, out: &mut Vec<(String, Rect)>) {
            match s {
                egui::Shape::Text(t) => out.push((t.galley.job.text.clone(), t.visual_bounding_rect())),
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                _ => {}
            }
        }
        let mut out = Vec::new();
        shapes.iter().for_each(|c| walk(&c.shape, &mut out));
        out
    }

    // spec: EDIT-024, EDIT-030, EDIT-031
    #[test]
    fn the_reading_view_draws_a_table_as_a_grid_and_its_links_work() {
        let d = test_dir::TestDir::new("reader-table");
        crate::userguide::write_demo_vault(&d).unwrap();
        let v = Vault::open(&d).unwrap();
        // the table's comment line (EDIT-030) is not shown
        let text = "before\n\n<!-- shale-table edit=raw cols=200,90 -->\n| Name | Note |\n|---|:-:|\n| `a|b` | [[Notes and links]] |\n\nafter";
        let (mut scenes, media) = (SceneCache::default(), crate::media::MediaPlayer::default());
        let ctx = egui::Context::default();
        // bold text is drawn in a face of its own (CFG-039)
        crate::theme::install_fonts(&ctx);
        let mut time = 0.0;
        let mut frame = |events: Vec<Event>| {
            time += 0.05;
            let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::Vec2::new(700.0, 500.0))), time: Some(time), events, ..Default::default() };
            let mut action = None;
            let mut out = ctx.run_ui(raw, |ui| {
                action = show(ui, text, &v, Path::new("Start here.md"), &mut Caches { scenes: &mut scenes, media: &media }, (15.0, true), &Extras::default());
            });
            out.textures_delta.clear();
            (action, shapes_text(&out.shapes))
        };
        frame(vec![]);
        let (_, painted) = frame(vec![]);
        let names: Vec<&str> = painted.iter().map(|(t, _)| t.as_str()).collect();
        for cell in ["Name", "Note", "a|b", "Notes and links", "before", "after"] {
            assert!(names.contains(&cell), "{cell} is painted on its own: {names:?}");
        }
        assert!(!names.iter().any(|t| t.contains('|') && t.len() > 3), "no raw table text: {names:?}");
        assert!(!names.iter().any(|t| t.contains("shale-table")), "no comment line: {names:?}");
        // its sizes are used (EDIT-031): the first column is 200 points wide
        let (name, note) = (painted.iter().find(|(t, _)| t == "Name").unwrap().1, painted.iter().find(|(t, _)| t == "Note").unwrap().1);
        assert!(note.center().x - name.left() > 200.0, "{name:?} {note:?}");
        let at = painted.iter().find(|(t, _)| t == "Notes and links").unwrap().1.center();
        let click = |pressed| vec![Event::PointerMoved(at), Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }];
        frame(click(true));
        match frame(click(false)).0 {
            Some(ReaderAction::OpenLink { target, .. }) => assert_eq!(target, "Notes and links"),
            _ => panic!("clicking the link in the table did nothing"),
        }
    }

    /// Draw `text` in the reading view of a 700 x 500 window (in a scroll area, like the app's)
    /// for some frames (a scroll is animated); returns the last action and what was painted.
    pub(super) fn read(v: &Vault, text: &str, extras: &Extras, frames: Vec<Vec<Event>>) -> (Option<ReaderAction>, Vec<(String, Rect)>) {
        let (action, shapes) = read_shapes(v, text, extras, frames);
        (action, shapes_text(&shapes))
    }

    /// [`read`] with the shapes of the last frame as they are.
    fn read_shapes(v: &Vault, text: &str, extras: &Extras, frames: Vec<Vec<Event>>) -> (Option<ReaderAction>, Vec<egui::epaint::ClippedShape>) {
        let (mut scenes, media) = (SceneCache::default(), crate::media::MediaPlayer::default());
        let ctx = egui::Context::default();
        // bold text is drawn in a face of its own (CFG-039)
        crate::theme::install_fonts(&ctx);
        let mut time = 0.0;
        let mut last = (None, vec![]);
        for (n, events) in std::iter::repeat_with(Vec::new).take(3).chain(frames).chain(std::iter::repeat_with(Vec::new).take(20)).enumerate() {
            time += 0.05;
            let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::Vec2::new(700.0, 500.0))), time: Some(time), events, ..Default::default() };
            let mut action = None;
            let mut out = ctx.run_ui(raw, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    // the target is asked for in the first frame only, as the app does
                    let e = Extras {
                        numbers: extras.numbers.clone(),
                        scroll_to: extras.scroll_to.filter(|_| n == 0),
                        landing: extras.landing.filter(|_| n == 0),
                        top: None,
                        properties: extras.properties,
                        card_lines: extras.card_lines,
                        folds: None,
                        thesis: extras.thesis.clone(),
                        formula_menu: extras.formula_menu,
                        body_only: false,
                        nested: None,
                    };
                    action = show(ui, text, v, Path::new("Start here.md"), &mut Caches { scenes: &mut scenes, media: &media }, (15.0, true), &e);
                });
            });
            out.textures_delta.clear();
            last = (action.or(last.0), out.shapes);
        }
        last
    }

    /// Where `shown` is painted: one rectangle for each place, in the order of the shapes. A text that has more in its line (a paragraph with a
    /// link in it is one galley) gives the rectangle of `shown` inside it.
    fn places_of(shapes: &[egui::epaint::ClippedShape], shown: &str) -> Vec<Rect> {
        fn walk(s: &egui::Shape, shown: &str, out: &mut Vec<Rect>) {
            match s {
                egui::Shape::Text(t) => {
                    if let Some(at) = t.galley.job.text.find(shown) {
                        let from = t.galley.job.text[..at].chars().count();
                        let (a, b) = (t.galley.pos_from_cursor(egui::text::CCursor::new(from)), t.galley.pos_from_cursor(egui::text::CCursor::new(from + shown.chars().count())));
                        out.push(Rect::from_min_max(a.min, b.max).translate(t.pos.to_vec2()));
                    }
                }
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, shown, out)),
                _ => {}
            }
        }
        let mut out = Vec::new();
        shapes.iter().for_each(|c| walk(&c.shape, shown, &mut out));
        out
    }

    // spec: LINK-014
    #[test]
    fn the_reading_view_draws_the_numbers_of_the_headings_before_their_text() {
        let d = test_dir::TestDir::new("reader-numbers");
        crate::userguide::write_demo_vault(&d).unwrap();
        let v = Vault::open(&d).unwrap();
        let text = "# Title\n## Plan\n### Step\n## Next\n";
        let (_, painted) = read(&v, text, &Extras { numbers: Extras::numbers_of(text, true), scroll_to: None, ..Default::default() }, vec![vec![]]);
        for (n, title) in [("1", "Title"), ("1.1", "Plan"), ("1.1.1", "Step"), ("1.2", "Next")] {
            let number = painted.iter().find(|(t, _)| t == n).unwrap_or_else(|| panic!("{n} is painted: {painted:?}")).1;
            let title = painted.iter().find(|(t, _)| t == title).unwrap().1;
            assert!(number.max.x <= title.min.x + 0.5 && (number.center().y - title.center().y).abs() < 6.0, "{n} is left of {title:?} on its row: {number:?}");
        }
        assert!(!painted.iter().any(|(t, _)| t == "0"), "no heading is numbered 0");
        let (_, painted) = read(&v, text, &Extras { numbers: Extras::numbers_of(text, false), scroll_to: None, ..Default::default() }, vec![vec![]]);
        assert!(!painted.iter().any(|(t, _)| t == "1" || t == "1.1"), "numbering off: {painted:?}");
        let on = "---\nnumbered-headings: yes\n---\n## Plan\n";
        assert_eq!(Extras::numbers_of(on, false).get(&3).map(String::as_str), Some("1"), "front matter turns it on (line 3, after the properties)");
    }

    // spec: LINK-015
    #[test]
    fn a_heading_link_in_the_reading_view_carries_its_heading_and_the_view_scrolls_to_a_heading() {
        let d = test_dir::TestDir::new("reader-heading");
        crate::userguide::write_demo_vault(&d).unwrap();
        let v = Vault::open(&d).unwrap();
        for (link, shown) in [("[[Notes and links#Top part]]", "Notes and links > Top part"), ("[to](Notes and links.md#Top%20part)", "to")] {
            let (_, painted) = read(&v, link, &Extras::default(), vec![vec![]]);
            let at = painted.iter().find(|(t, _)| t == shown).unwrap_or_else(|| panic!("{shown} is painted: {painted:?}")).1.center();
            let click = |pressed| vec![Event::PointerMoved(at), Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }];
            match read(&v, link, &Extras::default(), vec![click(true), click(false)]).0 {
                Some(ReaderAction::OpenLink { target, heading, .. }) => assert_eq!((target.as_str(), heading.as_deref()), ("Notes and links", Some("Top part")), "{link}"),
                _ => panic!("clicking {link} did nothing"),
            }
        }
        // the heading far down is at the top of the view after the scroll
        let text: String = (0..80).map(|i| format!("line {i}\n")).collect::<String>() + "## Down here\n" + "after\n".repeat(60).as_str();
        let line = text.lines().position(|l| l == "## Down here").unwrap();
        let (_, before) = read(&v, &text, &Extras::default(), vec![vec![]]);
        assert!(before.iter().find(|(t, _)| t == "Down here").unwrap().1.min.y > 1000.0, "far below the window");
        let (_, after) = read(&v, &text, &Extras { numbers: Default::default(), scroll_to: Some(line), ..Default::default() }, vec![vec![]]);
        let y = after.iter().find(|(t, _)| t == "Down here").unwrap().1.min.y;
        assert!((0.0..40.0).contains(&y), "the heading is at the top of the view: {y}");
    }

    // spec: LINK-043
    #[test]
    fn link_043_a_click_in_the_reading_view_carries_the_place_of_its_link() {
        let d = test_dir::TestDir::new("reader-link-place");
        crate::userguide::write_demo_vault(&d).unwrap();
        let v = Vault::open(&d).unwrap();
        // the same name in the attendee list and in the body: each click says which of the two it was
        let text = "## Attendees\n\n- [[Zed Missing]]\n\n## Notes\n\nSee [[Zed Missing]] today.\n";
        let places: Vec<usize> = text.match_indices("[[Zed Missing]]").map(|(i, _)| i).collect();
        let (_, shapes) = read_shapes(&v, text, &Extras::default(), vec![vec![]]);
        let mut rows = places_of(&shapes, "Zed Missing");
        rows.sort_by(|a, b| a.min.y.total_cmp(&b.min.y));
        assert_eq!(rows.len(), 2, "both links are painted: {rows:?}");
        for (row, place) in rows.iter().zip(&places) {
            let at = row.center();
            let click = |pressed| vec![Event::PointerMoved(at), Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }];
            match read(&v, text, &Extras::default(), vec![click(true), click(false)]).0 {
                Some(ReaderAction::OpenLink { target, at: Some(found), .. }) => {
                    assert_eq!(target, "Zed Missing");
                    assert!((*place..*place + "[[Zed Missing]]".len()).contains(&found), "{found} is inside the link at {place}");
                }
                _ => panic!("the click carries the place of its link"),
            }
        }
    }

    /// The place in the note that a click on the link shown as `shown` carries, and whether it is inside the link written `written`.
    fn clicked_inside(v: &Vault, text: &str, shown: &str, written: &str) -> bool {
        let (_, shapes) = read_shapes(v, text, &Extras::default(), vec![vec![]]);
        let at = places_of(&shapes, shown).first().unwrap_or_else(|| panic!("{shown} is painted")).center();
        let click = |pressed| vec![Event::PointerMoved(at), Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }];
        let start = text.find(written).unwrap_or_else(|| panic!("{written} is in the text"));
        match read(v, text, &Extras::default(), vec![click(true), click(false)]).0 {
            Some(ReaderAction::OpenLink { at: Some(found), .. }) => (start..start + written.len()).contains(&found),
            other => panic!("the click on {shown} carries the place of its link, not {:?}", other.map(|a| matches!(a, ReaderAction::OpenLink { .. }))),
        }
    }

    // spec: LINK-044
    #[test]
    fn link_044_a_click_in_a_callout_carries_the_place_of_its_link_in_the_note() {
        let d = test_dir::TestDir::new("reader-link-place-callout");
        crate::userguide::write_demo_vault(&d).unwrap();
        let v = Vault::open(&d).unwrap();
        // the same name in the body, in the list of a callout under a heading of its own, and in a callout titled with the word
        let text = "See [[Zed Missing|Body]] today.\n\n> [!info] Meeting\n> ## Attendees\n> - [[Zed Missing|Listed]]\n\n> [!note] Teilnehmer\n> - [[Zed Missing|Titled]]\n";
        for (shown, written) in [("Body", "[[Zed Missing|Body]]"), ("Listed", "[[Zed Missing|Listed]]"), ("Titled", "[[Zed Missing|Titled]]")] {
            assert!(clicked_inside(&v, text, shown, written), "{shown}");
        }
    }

    // spec: LINK-044
    #[test]
    fn link_044_a_click_in_a_nested_callout_carries_the_place_of_its_link_in_the_note() {
        let d = test_dir::TestDir::new("reader-link-place-nested");
        crate::userguide::write_demo_vault(&d).unwrap();
        let v = Vault::open(&d).unwrap();
        let text = "# Top\n\n> [!info] Outer\n> See [[Zed Missing|Outer link]] here.\n>\n> > [!tip] Attendees\n> > - [[Zed Missing|Deep]]\n";
        for (shown, written) in [("Outer link", "[[Zed Missing|Outer link]]"), ("Deep", "[[Zed Missing|Deep]]")] {
            assert!(clicked_inside(&v, text, shown, written), "{shown}");
        }
    }

    // spec: LINK-044
    #[test]
    fn link_044_a_click_in_a_table_cell_carries_the_place_of_its_link_in_the_note() {
        let d = test_dir::TestDir::new("reader-link-place-table");
        crate::userguide::write_demo_vault(&d).unwrap();
        let v = Vault::open(&d).unwrap();
        // a `\|` in an earlier cell takes a byte more in the line than in the text of the cell, and the alias of a link in a cell is written with one
        let text = "## Attendees\n\n| Name | Link |\n| --- | --- |\n| a \\| b | [[Zed Missing\\|Cell one]] |\n| c | [[Zed Missing\\|Cell two]] |\n\n> [!info] Attendees\n> | Name |\n> | --- |\n> | [[Zed Missing]] |\n";
        for (shown, written) in [("Cell one", "[[Zed Missing\\|Cell one]]"), ("Cell two", "[[Zed Missing\\|Cell two]]"), ("Zed Missing", "[[Zed Missing]]")] {
            assert!(clicked_inside(&v, text, shown, written), "{shown}");
        }
    }

    // spec: EDIT-029
    #[test]
    fn the_reading_view_colours_the_text_and_hides_the_tags() {
        let line = "a <mark style=\"background: #FFFF00;\">hi <span style=\"color: #FF0000;\">there</span></mark> **b** <mark style=\"background: #FFFF00\">open";
        let (job, _, paints, _) = inline_painted(line, &[], 15.0, theme::palette().text, false);
        assert_eq!(job.text, "a hi there b <mark style=\"background: #FFFF00\">open", "the tags are gone; an unclosed one is text");
        let at = |w: &str| {
            let b = job.text.find(w).unwrap();
            job.sections.iter().find(|s| s.byte_range.start.0 <= b && b < s.byte_range.end.0).unwrap().format.clone()
        };
        let yellow = Color32::from_rgb(255, 255, 0);
        assert_eq!((at("hi").background, at("hi").color), (yellow, Color32::BLACK));
        assert_eq!((at("there").background, at("there").color), (yellow, Color32::from_rgb(255, 0, 0)));
        assert_eq!(at("b ").background, Color32::TRANSPARENT);
        assert!(crate::fonts::is_shale_bold(&at("b ").font_id.family), "bold after the mark is still bold");
        // the paints say where the colours are, for the PDF
        let hi = job.text.find("hi ").unwrap();
        let there = job.text.find("there").unwrap();
        assert_eq!(paints, vec![(hi..there, Some([255, 255, 0, 255]), None), (there..there + 5, Some([255, 255, 0, 255]), Some([255, 0, 0, 255]))]);
    }

    // spec: EDIT-479
    #[test]
    fn edit_479_the_reading_view_draws_shales_marker_as_a_tint_with_a_small_date() {
        let line = "<mark style=\"background: #c6efce;\">Anna (added 2026-12-21)</mark>";
        let (job, _, _, _) = inline_painted(line, &[], 15.0, theme::palette().text, false);
        let at = |w: &str| format_at(&job, w);
        assert_ne!(at("Anna").background, Color32::from_rgb(0xc6, 0xef, 0xce));
        assert!(crate::themes::contrast(at("Anna").color, at("Anna").background) >= 4.5);
        assert!(at("added").font_id.size < at("Anna").font_id.size);
    }

    fn format_at(job: &LayoutJob, word: &str) -> TextFormat {
        let b = job.text.find(word).unwrap_or_else(|| panic!("{word} is not in {:?}", job.text));
        job.sections.iter().find(|s| s.byte_range.start.0 <= b && b < s.byte_range.end.0).unwrap().format.clone()
    }

    // spec: EDIT-051
    #[test]
    fn the_reading_view_underlines_lowers_and_raises_and_hides_the_tags() {
        let line = "Plain <u>under</u> H<sub>2</sub>O x<sup>2</sup> <U>a <SUP>b</SUP></U> <u>open `<sub>x</sub>`";
        let (job, _, paints, _) = inline_painted(line, &[], 15.0, theme::palette().text, false);
        assert_eq!(job.text, "Plain under H2O x2 a b <u>open <sub>x</sub>", "the tags are gone; an unclosed one and one in code are text");
        assert_eq!(format_at(&job, "under").underline.width, 1.0);
        assert_eq!(format_at(&job, "Plain").underline.width, 0.0);
        let (sub, sup) = (format_at(&job, "2O"), format_at(&job, "2 a"));
        assert_eq!((sub.font_id.size, sub.valign, sub.line_height), (15.0 * SCRIPT_SCALE, egui::Align::BOTTOM, None));
        assert_eq!((sup.font_id.size, sup.valign, sup.line_height), (15.0 * SCRIPT_SCALE, egui::Align::TOP, None));
        assert_eq!(format_at(&job, "O x").font_id.size, 15.0);
        let b = format_at(&job, "b <u>");
        assert_eq!((b.underline.width, b.valign), (1.0, egui::Align::TOP), "nested: underlined and raised");
        assert_eq!(format_at(&job, "<u>open").underline.width, 0.0);
        assert!(paints.is_empty(), "they are no colours");
    }

    // spec: EDIT-050
    #[test]
    fn a_reference_with_a_definition_is_a_raised_mark_and_one_without_stays_as_written() {
        let line = "Note[^1] and[^2] and `[^1]`";
        let _defined = markdown::DefinedFootnotes::set(["1".to_string()].into());
        let (job, spans, _, _) = inline_painted(line, &[], 15.0, theme::palette().text, false);
        assert_eq!(job.text, "Note1 and[^2] and [^1]");
        let mark = format_at(&job, "1 and");
        assert_eq!((mark.valign, mark.font_id.size, mark.color, mark.line_height), (egui::Align::TOP, 15.0 * SCRIPT_SCALE, theme::palette().link, None));
        assert_eq!(spans.len(), 1);
        assert_eq!((spans[0].0.clone(), footnote_of(&spans[0].1)), (4..5, Some((Foot::Reference, "1"))));
        assert_eq!(format_at(&job, "[^2]").valign, egui::Align::BOTTOM);
        // the same line without any definition
        drop(_defined);
        let (job, spans, _, _) = inline_painted(line, &[], 15.0, theme::palette().text, false);
        assert_eq!(job.text, "Note[^1] and[^2] and [^1]");
        assert!(spans.is_empty());
    }

    // spec: EDIT-173
    #[test]
    fn edit_173_kbd_is_drawn_as_code_and_its_tags_are_not_shown() {
        let (job, _, _, _) = inline_painted("press <kbd>Ctrl</kbd> now", &[], 15.0, theme::palette().text, false);
        assert_eq!(job.text, "press Ctrl now");
        assert_eq!(format_at(&job, "Ctrl").font_id.family, FontFamily::Monospace);
        assert_eq!(format_at(&job, "Ctrl").background, theme::palette().code_bg);
        assert_ne!(format_at(&job, "now").font_id.family, FontFamily::Monospace);
    }

    // spec: EDIT-171
    #[test]
    fn edit_171_a_backslash_before_punctuation_makes_the_character_text() {
        let line = r"a \*b\* c \# d \\ e 1\. f `\*` g \q";
        let (job, _, _, _) = inline_painted(line, &[], 15.0, theme::palette().text, false);
        assert_eq!(job.text, r"a *b* c # d \ e 1. f \* g \q", "the backslash goes, in code and before a letter it stays");
        // the same without the backslashes is italic, and the stars are gone
        let (job, _, _, _) = inline_painted("*b*", &[], 15.0, theme::palette().text, false);
        assert_eq!(job.text, "b");
    }

    // spec: EDIT-167
    #[test]
    fn edit_167_an_inline_footnote_is_its_number_raised_with_its_text_as_the_tooltip() {
        let text = "A^[see [[x]] here] b[^1] c^[two]\n\n[^1]: d\n";
        let notes = markdown::find_footnotes(text);
        let spans = inline_note_spans(text, &notes);
        assert_eq!(spans.len(), 2);
        assert_eq!((spans[0].0.range.clone(), spans[0].0.display()), (1..18, "1".to_string()));
        assert_eq!((thesis::tip_of(&spans[0].0), thesis::tip_of(&spans[1].0)), (Some("see [[x]] here"), Some("two")));
        assert_eq!(spans[1].0.display(), "3", "numbered with the reference between them");
        let line = text.lines().next().unwrap();
        let _defined = markdown::DefinedFootnotes::set(notes.defined());
        let (job, drawn, _, _) = inline_painted(line, &spans, 15.0, theme::palette().text, false);
        assert_eq!(job.text, "A1 b1 c3", "the number is drawn in the place of the text, a reference shows its label");
        let mark = format_at(&job, "1 b");
        assert_eq!((mark.valign, mark.font_id.size, mark.color, mark.line_height), (egui::Align::TOP, 15.0 * SCRIPT_SCALE, theme::palette().link, None));
        assert_eq!(drawn.len(), 3);
        assert_eq!(drawn[0].0, 1..2, "the span is the number in the layout");
    }

    // spec: EDIT-050
    #[test]
    fn a_definition_shows_its_label_raised_and_its_text_smaller_with_its_links_working() {
        let line = "[^a]:   See **bold** [[Notes and links]] and[^a]";
        let notes = markdown::find_footnotes(line);
        let _defined = markdown::DefinedFootnotes::set(notes.defined());
        let links: Vec<(LinkSpan, bool)> = markdown::find_links(line).into_iter().map(|l| (l, true)).collect();
        let def = &notes.defs[0];
        let (job, spans, _, _) = footnote_def_painted(line, &def.label, &def.marker, &links, 15.0, theme::palette().text, false);
        assert_eq!(job.text, "a See bold Notes and links anda");
        let label = format_at(&job, "a See");
        assert_eq!((label.valign, label.color, label.font_id.size), (egui::Align::TOP, theme::palette().link, 15.0 * FOOTNOTE_TEXT * SCRIPT_SCALE));
        assert_eq!(format_at(&job, "See").font_id.size, 15.0 * FOOTNOTE_TEXT);
        assert!(crate::fonts::is_shale_bold(&format_at(&job, "bold").font_id.family), "bold is the bold face");
        let kinds: Vec<(Range<usize>, Option<Foot>, String)> = spans.iter().map(|(r, l, _)| (r.clone(), footnote_of(l).map(|f| f.0), l.target.clone())).collect();
        assert_eq!(kinds, [(0..1, Some(Foot::Definition), "a".to_string()), (11..26, None, "Notes and links".to_string()), (30..31, Some(Foot::Reference), "a".to_string())]);
        // an indented line that goes on with it is smaller text
        let (job, _, _, _) = footnote_text_painted("    more *text*", &[], 15.0, theme::palette().text, false);
        assert_eq!(job.text, "more text");
        assert_eq!(format_at(&job, "more").font_id.size, 15.0 * FOOTNOTE_TEXT);
    }

    // spec: EDIT-045
    #[test]
    fn br_in_a_table_cell_is_a_line_break_and_elsewhere_it_is_text() {
        for tag in ["<br>", "<br/>", "<br />", "<BR>", "<Br  / >"] {
            let line = format!("• a{tag}• b");
            let (job, _, _, _) = cell_painted(&line, &[], 15.0, theme::palette().text);
            let want = if tag == "<Br  / >" { line.clone() } else { "• a\n• b".to_string() };
            assert_eq!(job.text, want, "{tag}");
        }
        let (job, _, _, _) = cell_painted("a `x<br>y` b<br>", &[], 15.0, theme::palette().text);
        assert_eq!(job.text, "a x<br>y b\n", "not in code");
        let (job, _, _, _) = inline_painted("a<br>b", &[], 15.0, theme::palette().text, false);
        assert_eq!(job.text, "a<br>b", "outside a table the tag is text");
        assert_eq!(br_len("<br>x"), Some(4));
        assert_eq!(br_len("<br />"), Some(6));
        assert_eq!(br_len("<b>"), None);
        assert_eq!(br_len("<bro>"), None);
        assert_eq!(br_len("<br"), None);
        assert_eq!(br_len("é<br>"), None);
    }

    // spec: EDIT-176, CFG-089
    #[test]
    fn edit_176_a_web_image_is_a_box_that_loads_that_image_on_a_click_or_loads_at_once_with_the_setting_on() {
        let d = test_dir::TestDir::new("reader-web-image");
        crate::userguide::write_demo_vault(&d).unwrap();
        let v = Vault::open(&d).unwrap();
        let text = "Intro\n\n![Sea](https://example.invalid/a.png)\n\n![](https://example.invalid/b.png)\n\ninline ![x](https://example.invalid/c.png) stays a link\n";
        let (mut scenes, media) = (SceneCache::default(), crate::media::MediaPlayer::default());
        let ctx = egui::Context::default();
        // bold text is drawn in a face of its own (CFG-039)
        crate::theme::install_fonts(&ctx);
        let mut time = 0.0;
        let mut frame = |events: Vec<Event>, n: usize| {
            let mut last = vec![];
            for k in 0..n {
                time += 0.05;
                let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::Vec2::new(700.0, 500.0))), time: Some(time), events: if k == 0 { events.clone() } else { vec![] }, ..Default::default() };
                let mut out = ctx.run_ui(raw, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        show(ui, text, &v, Path::new("Start here.md"), &mut Caches { scenes: &mut scenes, media: &media }, (15.0, true), &Extras::default());
                    });
                });
                out.textures_delta.clear();
                last = shapes_text(&out.shapes);
            }
            last
        };
        let click = |at: egui::Pos2, pressed| vec![Event::PointerMoved(at), Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }];
        let find = |p: &[(String, Rect)], t: &str| p.iter().find(|(s, _)| s.contains(t)).map(|(_, r)| *r);
        frame(vec![], 3);
        let before = frame(vec![], 1);
        // the setting is off: a box with the address' host for each image alone on its line, and nothing fetched
        let sea = find(&before, "Click to load the image “Sea” from example.invalid").unwrap_or_else(|| panic!("{before:?}"));
        assert!(find(&before, "Click to load the image from example.invalid").is_some(), "{before:?}");
        assert!(!before.iter().any(|(t, _)| t.contains("![Sea]")), "the markup is not shown: {before:?}");
        // a click loads that one image: its box goes (here the loader has no folder, which it says), the other stays
        frame(click(sea.center(), true), 1);
        let after = frame(click(sea.center(), false), 3);
        assert!(find(&after, "“Sea”").is_none(), "{after:?}");
        assert!(find(&after, "no folder").is_some(), "{after:?}");
        assert!(find(&after, "Click to load the image from example.invalid").is_some(), "the other image still waits: {after:?}");
        // with the setting on both load without a click
        crate::web_images::configure(&ctx, true, d.join("pictures"));
        let on = frame(vec![], 3);
        assert!(find(&on, "Click to load").is_none(), "{on:?}");
    }

    // spec: EDIT-050
    #[test]
    fn a_click_on_a_footnote_mark_scrolls_to_its_definition_and_back() {
        let d = test_dir::TestDir::new("reader-footnote");
        crate::userguide::write_demo_vault(&d).unwrap();
        let v = Vault::open(&d).unwrap();
        let text = "Claim[^1] here.\n\n".to_string() + "filler\n".repeat(80).as_str() + "\n[^1]: The body\n    and more\n\n" + "after\n".repeat(40).as_str();
        let (mut scenes, media) = (SceneCache::default(), crate::media::MediaPlayer::default());
        let ctx = egui::Context::default();
        // bold text is drawn in a face of its own (CFG-039)
        crate::theme::install_fonts(&ctx);
        let mut time = 0.0;
        let mut frame = |events: Vec<Event>, n: usize| {
            let mut last = vec![];
            for k in 0..n {
                time += 0.05;
                let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::Vec2::new(700.0, 500.0))), time: Some(time), events: if k == 0 { events.clone() } else { vec![] }, ..Default::default() };
                let mut out = ctx.run_ui(raw, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        show(ui, &text, &v, Path::new("Start here.md"), &mut Caches { scenes: &mut scenes, media: &media }, (15.0, true), &Extras::default());
                    });
                });
                out.textures_delta.clear();
                last = shapes_text(&out.shapes);
            }
            last
        };
        let click = |at: egui::Pos2, pressed| vec![Event::PointerMoved(at), Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }];
        let find = |p: &[(String, Rect)], t: &str| p.iter().find(|(s, _)| s == t).map(|(_, r)| *r);
        frame(vec![], 3);
        let before = frame(vec![], 1);
        assert!(!before.iter().any(|(t, _)| t.contains("[^")), "no raw footnote markup: {before:?}");
        assert!(find(&before, "1 The body").is_none_or(|r| r.min.y > 1000.0), "the definition is far below the window");
        // the mark is a part of the text of its paragraph: the middle of its character
        let claim = find(&before, "Claim1 here.").unwrap_or_else(|| panic!("the paragraph is painted: {before:?}"));
        let mark = {
            let _defined = markdown::DefinedFootnotes::set(["1".to_string()].into());
            let (job, _, _, _) = inline_painted("Claim[^1] here.", &[], 15.0, theme::palette().text, false);
            let galley = ctx.fonts_mut(|f| f.layout_job(job));
            claim.min + galley.pos_from_cursor(egui::text::CCursor::new(5)).center().to_vec2() + egui::Vec2::new(2.0, 0.0)
        };
        frame(click(mark, true), 1);
        let after = frame(click(mark, false), 25);
        let body = find(&after, "1 The body").unwrap_or_else(|| panic!("the definition is painted after the jump: {after:?}"));
        assert!((0.0..60.0).contains(&body.min.y), "the definition is at the top of the view: {body:?}");
        assert!(find(&after, "and more").is_some(), "its continuation line is shown: {after:?}");
        // the label of the definition goes back to the reference
        let label = body.min + egui::Vec2::new(2.0, body.height() / 2.0);
        frame(click(label, true), 1);
        let back = frame(click(label, false), 25);
        let claim = find(&back, "Claim1 here.").unwrap_or_else(|| panic!("the reference is painted again: {back:?}"));
        assert!((0.0..60.0).contains(&claim.min.y), "the reference is at the top of the view again: {claim:?}");
    }

    // spec: CFG-039
    #[test]
    fn cfg_039_the_reading_view_draws_bold_and_italic_in_the_font_s_own_faces() {
        use crate::fonts::{AreaFont, Faces};
        let fam = |n: &str| FontFamily::Name(n.into());
        let line = "**bold** *it* `code`";
        let at = |job: &LayoutJob, w: &str| {
            let b = job.text.find(w).unwrap();
            job.sections.iter().find(|s| s.byte_range.start.0 <= b && b < s.byte_range.end.0).unwrap().format.clone()
        };
        let font = AreaFont { family: fam("system:X"), size: 15.0, faces: Faces { bold: true, italic: true, bold_italic: false } };
        let (job, _, _) = crate::fonts::with_family(&font, || inline_job(line, &[], 15.0, theme::palette().text, false));
        assert_eq!((at(&job, "bold").font_id.family, at(&job, "bold").extra_letter_spacing), (fam("system:X:bold"), 0.0));
        assert_eq!((at(&job, "it").font_id.family, at(&job, "it").italics), (fam("system:X:italic"), false));
        assert_eq!(at(&job, "code").font_id.family, FontFamily::Monospace);
        // Shale's own font has a bold face: no spacing and no stronger colour; italic is slanted
        let (job, _, _) = inline_job(line, &[], 15.0, theme::palette().text, false);
        let bold = at(&job, "bold");
        assert_eq!((bold.font_id.family, bold.extra_letter_spacing, bold.color), (fam(theme::BOLD_FONT), 0.0, theme::palette().text));
        assert!(at(&job, "it").italics);
    }

    fn icon_scope(max_width: f32) -> InlinePictures {
        InlinePictures::set([("icon.png".to_string(), InlinePicture { path: PathBuf::from("/vault/icon.png"), size: Vec2::new(40.0, 30.0), texture: None })].into(), max_width)
    }

    fn embed_links(line: &str) -> Vec<(LinkSpan, bool)> {
        markdown::find_links(line).into_iter().map(|l| (l, true)).collect()
    }

    // spec: EDIT-114
    #[test]
    fn edit_114_inline_pictures_hide_the_link_text_and_keep_room_for_the_picture() {
        let line = "an icon ![[icon.png]] here";
        let links = embed_links(line);
        let _scope = icon_scope(500.0);
        let (job, spans, _, _) = inline_painted(line, &links, 14.0, theme::palette().text, false);
        let hidden: Vec<_> = job.sections.iter().filter(|s| crate::math::paint::is_hidden_formula(&s.format)).collect();
        assert_eq!(hidden.len(), 2, "the link text is two hidden sections: {:?}", job.sections);
        let text = |s: &egui::text::LayoutSection| &job.text[s.byte_range.start.0..s.byte_range.end.0];
        assert_eq!((text(hidden[0]), text(hidden[1])), ("i", "con.png"));
        // the room is the picture's width at 0.9 of the line (1.5 text sizes) of 14 points: 40 x 30 px
        let room = 14.0 * 1.5 * PICTURE_HEIGHT * 40.0 / 30.0;
        assert_eq!((hidden[0].leading_space, hidden[1].leading_space), (0.0, room));
        assert!(hidden.iter().all(|s| s.format.line_height == Some(21.0)), "the row is no taller for it");
        assert_eq!(&job.text[spans[0].0.clone()], "icon.png", "the link still has its span");
        assert!(spans[0].1.embed);
        // the other text is as it was
        assert!(job.text.starts_with("an icon ") && job.text.ends_with(" here"));
        // a link that is no embed, and an embed of something else, are link text
        let (job, ..) = inline_painted("a [[icon.png]] b ![[other.png]] c", &embed_links("a [[icon.png]] b ![[other.png]] c"), 14.0, theme::palette().text, false);
        assert!(job.sections.iter().all(|s| !crate::math::paint::is_hidden_formula(&s.format) && s.leading_space == 0.0));
    }

    // spec: EDIT-191
    #[test]
    fn edit_191_a_small_size_in_the_link_is_the_size_of_the_picture_in_the_line() {
        let _scope = icon_scope(500.0);
        // the room before the rest of the hidden link text, for a line of text 14 points high (the line is 21)
        let room = |line: &str| {
            let (job, ..) = inline_painted(line, &embed_links(line), 14.0, theme::palette().text, false);
            job.sections.iter().filter(|s| crate::math::paint::is_hidden_formula(&s.format)).map(|s| s.leading_space).fold(0.0, f32::max)
        };
        assert_eq!(room("an icon ![[icon.png|18]] here"), 18.0, "|18 is 18 wide");
        assert_eq!(room("an icon ![[icon.png|Spell icon|18]] here"), 18.0, "an alias before the size stays");
        assert_eq!(room("an icon ![[icon.png|18x18]] here"), 18.0, "|18x18");
        assert_eq!(room("an icon ![[icon.png|20x12]] here"), 20.0, "the width of a width and a height");
        // not small, or no size: 0.9 of the line as before (EDIT-114)
        let usual = 21.0 * PICTURE_HEIGHT * 40.0 / 30.0;
        assert_eq!(room("an icon ![[icon.png]] here"), usual, "no size");
        assert_eq!(room("an icon ![[icon.png|40]] here"), 40.0, "40 wide is 30 high: 1.5 lines (31.5) hold it");
        assert_eq!(room("an icon ![[icon.png|50]] here"), usual, "50 wide is 37.5 high: more than 1.5 lines");
        assert_eq!(room("an icon ![[icon.png|Spell icon]] here"), usual, "words are no size");
        // Obsidian's Markdown form takes the size from its label, after a `|` (#861); a number alone is an alt text
        assert_eq!(room("an icon ![alt|18](icon.png) here"), 18.0, "![alt|18](icon.png)");
        assert_eq!(room("an icon ![alt|18x18](icon.png) here"), 18.0, "![alt|18x18](icon.png)");
        assert_eq!(room("an icon ![18](icon.png) here"), usual, "a label of a number is no size");
        assert_eq!(room("an icon ![alt](icon.png) here"), usual, "no size");
        // on a heading line the limit is 1.5 of the heading's lines (1.75 times as high at the first level): 50 wide is 37.5 high
        let head = |line: &str| {
            let (job, ..) = inline_painted(line, &embed_links(line), 14.0 * 1.75, theme::palette().text, false);
            job.sections.iter().filter(|s| crate::math::paint::is_hidden_formula(&s.format)).map(|s| s.leading_space).fold(0.0, f32::max)
        };
        assert_eq!(head("an icon ![[icon.png|50]] here"), 50.0, "small against the heading's line");
        // the picture is drawn at that size too
        let l = &embed_links("an icon ![[icon.png|18]] here")[0].0;
        assert_eq!(inline_picture_size_of(Vec2::new(40.0, 30.0), l, 21.0, 500.0), Vec2::new(18.0, 13.5));
        assert_eq!(inline_picture_size_of(Vec2::new(40.0, 30.0), l, 21.0, 9.0), Vec2::new(9.0, 6.75), "never wider than the column");
    }

    // spec: EDIT-114
    #[test]
    fn edit_114_a_wide_picture_is_scaled_down_to_the_width_and_a_short_name_keeps_its_room() {
        let wide = |max| {
            let _scope = InlinePictures::set([("w.png".to_string(), InlinePicture { path: PathBuf::new(), size: Vec2::new(1000.0, 10.0), texture: None })].into(), max);
            let line = "x ![[w.png|q]] y";
            let (job, ..) = inline_painted(line, &embed_links(line), 14.0, theme::palette().text, false);
            let hidden: Vec<_> = job.sections.iter().filter(|s| crate::math::paint::is_hidden_formula(&s.format)).map(|s| (job.text[s.byte_range.start.0..s.byte_range.end.0].to_string(), s.leading_space)).collect();
            hidden
        };
        assert_eq!(wide(80.0), [("q".to_string(), 0.0), ("_".to_string(), 80.0)], "never wider than the line; one character is padded to two");
        let size = inline_picture_size(Vec2::new(1000.0, 10.0), 21.0, 80.0);
        assert!((size.x / size.y - 100.0).abs() < 0.01 && size.x == 80.0, "proportions kept: {size:?}");
        assert_eq!(inline_picture_size(Vec2::new(30.0, 30.0), 20.0, 500.0), Vec2::splat(18.0), "0.9 of the line, square");
        let blank = {
            let _scope = icon_scope(500.0);
            let line = "x ![[icon.png|a b]] y";
            let (job, ..) = inline_painted(line, &embed_links(line), 14.0, theme::palette().text, false);
            job.sections.iter().filter(|s| crate::math::paint::is_hidden_formula(&s.format)).map(|s| job.text[s.byte_range.start.0..s.byte_range.end.0].to_string()).collect::<Vec<_>>()
        };
        assert_eq!(blank, ["a", "_b"], "a blank is no place to break the line");
    }

    // spec: EDIT-114
    #[test]
    fn edit_114_without_a_scope_an_embed_in_a_line_is_its_link_text() {
        let line = "an icon ![[icon.png]] here";
        let links = embed_links(line);
        let plain = |links: &[(LinkSpan, bool)]| {
            let (job, spans, ..) = inline_painted(line, links, 14.0, theme::palette().text, false);
            assert!(job.text.contains("icon.png") && job.sections.iter().all(|s| !crate::math::paint::is_hidden_formula(&s.format) && s.leading_space == 0.0), "link text, no room: {:?}", job.sections);
            assert_eq!(spans.len(), 1);
        };
        plain(&links);
        // the scope ends with its guard, and the one before it comes back
        {
            let _outer = icon_scope(500.0);
            assert!(inline_picture("icon.png").is_some());
            {
                let _inner = InlinePictures::set(HashMap::new(), 10.0);
                assert!(inline_picture("icon.png").is_none());
            }
            assert_eq!(inline_picture("icon.png").map(|(_, max)| max), Some(500.0));
        }
        assert!(inline_picture("icon.png").is_none());
        plain(&links);
    }

    // spec: BOOK-025, PERF-051
    #[test]
    fn book_025_one_rule_gives_the_number_of_a_heading_to_the_outline_and_to_the_editor() {
        let own = "# One\n## Two\n# Three\n";
        // the book's numbers are those of the heading lines of the note
        let book_of = |text: &str| -> HashMap<usize, String> { markdown::heading_numbers(text).iter().map(|(l, ..)| (*l, format!("B{l}"))).collect() };
        for (text, default) in [(own.to_string(), true), (own.to_string(), false), (format!("---\nnumbered-headings: true\n---\n{own}"), false), (format!("---\nnumbered-headings: false\n---\n{own}"), true)] {
            let book = book_of(&text);
            for b in [None, Some(&book)] {
                let numbered = markdown::headings_numbered(&text, default);
                let by_line: HashMap<usize, String> = markdown::heading_numbers(&text).iter().filter_map(|(l, _, _, own)| Extras::number_for(numbered, b, *l, own.as_ref()).map(|n| (*l, n.clone()))).collect();
                assert_eq!(by_line, Extras::numbers_with(&text, default, b), "{text:?} default {default} book {}", b.is_some());
            }
        }
        assert!(Extras::numbers_with(own, true, None).len() == 3 && Extras::numbers_with(own, false, Some(&book_of(own))).is_empty());
    }

    // spec: EDIT-114
    #[test]
    fn edit_114_an_embed_alone_on_its_line_is_no_picture_in_a_line() {
        let t = "![[a.png]]\n\ntext ![[a.png]]\n\n - ![[b.png]]\n  ![[c.png|x]]  \n";
        let links = markdown::find_links(t);
        let in_line: Vec<bool> = links.iter().map(|l| embed_is_in_a_line(t, &l.range)).collect();
        assert_eq!(in_line, [false, true, true, false]);
    }

    /// A line with links to the people of `testing::people_vault`, each existing but `[[Nobody]]`.
    const PEOPLE_LINE: &str = "See [[Anna Berg]], [[Annie|the alias]], [[Adressbuch/Anna Berg]], [[Bob Berg]], [[Notes/Other]] and [[Nobody]].";

    fn people_links() -> Vec<(LinkSpan, bool)> {
        markdown::find_links(PEOPLE_LINE).into_iter().map(|l| (l.target != "Nobody", l)).map(|(ok, l)| (l, ok)).collect()
    }

    // spec: PPL-013
    #[test]
    fn ppl_013_the_reading_view_draws_a_link_to_a_person_in_the_colour_of_the_person() {
        use crate::people::colour::{testing, Mode};
        let (_v, _d) = testing::people_vault("reader-links", Mode::Auto);
        let (p, links) = (theme::palette(), people_links());
        let blue = testing::blue().text(&p).unwrap();
        let (job, spans, _) = inline_job(PEOPLE_LINE, &links, 14.0, p.text, false);
        // by name, by alias and by path: the text in the colour, the underline paler, as for any link
        for word in ["Anna Berg", "the alias", "Adressbuch/Anna Berg"] {
            let f = format_at(&job, word);
            assert_eq!((f.color, f.underline.color, f.underline.width), (blue, blue.gamma_multiply(0.5), 1.0), "{word}");
        }
        // a person with no colour, a note that is no person and a missing note keep the colours of links
        for (word, colour) in [("Bob Berg", p.link), ("Notes/Other", p.link), ("Nobody", p.link_missing)] {
            let f = format_at(&job, word);
            assert_eq!((f.color, f.underline.color), (colour, colour.gamma_multiply(0.5)), "{word}");
        }
        // the spans are the ones of before: the link as written, whether it exists; what a person looks like is asked of them
        assert_eq!(spans.len(), 6);
        assert_eq!((spans[0].1.target.as_str(), spans[0].2), ("Anna Berg", true));
        let people = crate::people::colour::with_colours();
        let looks: Vec<Option<Color32>> = spans.iter().map(|(_, l, ok)| person_look(people.as_deref(), l, *ok).map(|k| k.text)).collect();
        assert_eq!(looks, [Some(blue), Some(blue), Some(blue), None, None, None]);
    }

    // spec: PPL-013
    #[test]
    fn ppl_013_a_table_cell_draws_it_too_and_the_painter_of_the_exports_does_not() {
        use crate::people::colour::{testing, Mode};
        let (_v, _d) = testing::people_vault("reader-cells", Mode::Auto);
        let (p, links) = (theme::palette(), people_links());
        let blue = testing::blue().text(&p).unwrap();
        assert_eq!(format_at(&cell_painted_people(PEOPLE_LINE, &links, 14.0, p.text).0, "Anna Berg").color, blue);
        // the PDF reads these painters and maps the theme's link colour to paper: it sees the colour of links as before
        for (job, ..) in [inline_painted(PEOPLE_LINE, &links, 14.0, p.text, false), cell_painted(PEOPLE_LINE, &links, 14.0, p.text), footnote_text_painted(PEOPLE_LINE, &links, 14.0, p.text, false)] {
            assert_eq!(format_at(&job, "Anna Berg").color, p.link);
        }
        // the footnotes of the reading view are coloured
        assert_eq!(format_at(&footnote_text_painted(PEOPLE_LINE, &links, 14.0, p.text, true).0, "Anna Berg").color, blue);
    }

    // spec: PPL-013, PPL-011
    #[test]
    fn ppl_013_with_the_setting_off_no_link_is_coloured_in_the_reading_view() {
        use crate::people::colour::{testing, Mode};
        let (_v, _d) = testing::people_vault("reader-off", Mode::Off);
        let (p, links) = (theme::palette(), people_links());
        let (job, ..) = inline_job(PEOPLE_LINE, &links, 14.0, p.text, false);
        for word in ["Anna Berg", "the alias", "Adressbuch/Anna Berg"] {
            assert_eq!(format_at(&job, word).color, p.link, "{word}");
        }
        assert!(crate::people::colour::with_colours().is_none());
    }

    /// Knows the addresses of one host and says their state in words and with a glyph: what an add-on's decorator does for the chips of the reading view.
    struct Chips(&'static str);

    impl crate::link_chip::Decorator for Chips {
        fn chip(&self, url: &str) -> Option<crate::link_chip::Chip> {
            url.contains(self.0).then(|| crate::link_chip::Chip { icon: "●", bare: "shale#1062 Add-on search, open".into(), tone: crate::link_chip::Tone::Good })
        }

        fn card(&self, url: &str) -> Vec<String> {
            if url.contains(self.0) {
                vec!["Add-on search".to_string(), "● open".to_string()]
            } else {
                Vec::new()
            }
        }
    }

    fn painted_line(line: &str) -> (String, Vec<(Range<usize>, LinkSpan, bool)>) {
        let (job, spans, _, _) = inline_painted(line, &[], 15.0, theme::palette().text, false);
        (job.text, spans)
    }

    // spec: EDIT-476
    #[test]
    fn edit_476_the_reading_view_shows_an_address_in_angle_brackets_without_them() {
        let (text, spans) = painted_line("**Join:** <https://a.org/x_y_z> or <ada@b.org>");
        assert_eq!(text, "Join: https://a.org/x_y_z or ada@b.org");
        assert_eq!(spans.iter().map(|s| s.1.target.as_str()).collect::<Vec<_>>(), ["https://a.org/x_y_z", "mailto:ada@b.org"]);
        assert_eq!(painted_line("`<https://a.org>`").0, "<https://a.org>", "code stays as written");
    }

    // spec: EXT-316, FRG-206
    #[test]
    fn frg_206_a_bare_address_an_add_on_knows_is_a_chip_with_the_state_and_the_words_of_a_link_keep_their_state_in_front() {
        crate::link_chip::this_is_the_window();
        crate::link_chip::register("reader-chip-test", std::sync::Arc::new(Chips("readerchip.example")));
        let known = "https://readerchip.example.test/ada/shale/issues/1062";
        let (text, spans) = painted_line(&format!("see {known} now"));
        assert_eq!(text, "see ● shale#1062 Add-on search, open now", "the address is drawn as the chip");
        assert_eq!((spans.len(), spans[0].1.target.as_str()), (1, known), "a click on it still has the address to follow");
        // the person's own words stay, with the state before them
        let (text, spans) = painted_line(&format!("see [my words]({known}) now"));
        assert_eq!(text, "see ● my words now");
        assert_eq!(spans[0].1.target, known);
        // an address nobody knows, a link of a note, an embed and code are what they were
        let unknown = "https://elsewhere.example.test/ada/shale/issues/1062";
        assert_eq!(painted_line(&format!("see {unknown} now")).0, format!("see {unknown} now"));
        assert_eq!(painted_line(&format!("[words]({unknown})")).0, "words");
        assert_eq!(painted_line(&format!("`{known}`")).0, known, "in code nothing is a link");
        assert_eq!(painted_line(&format!("![pic]({known})")).0, "pic", "a picture is no chip");
        // the export to PDF and TeX paints with the same function on a job of its own: it gets the plain link
        let plain = format!("see {known} now");
        let on_a_job = plain.clone();
        assert_eq!(std::thread::spawn(move || painted_line(&on_a_job).0).join().unwrap(), plain, "what is exported does not change");
        crate::link_chip::unregister("reader-chip-test");
        assert_eq!(painted_line(&plain).0, plain, "with the add-on off the link is the plain link of today");
    }

    // spec: FRG-206
    #[test]
    fn frg_206_the_find_bar_of_the_reading_view_looks_in_the_words_a_chip_draws_and_the_source_of_the_note_keeps_the_address() {
        crate::link_chip::this_is_the_window();
        crate::link_chip::register("reader-chip-find", std::sync::Arc::new(Chips("readerfind.example")));
        let source = "see https://readerfind.example.test/ada/shale/issues/1062 now";
        let (drawn, _) = painted_line(source);
        let by = |text: &str, needle: &str| crate::find::find_all(text, &crate::find::Query::literal(needle)).unwrap().matches.len();
        assert_eq!((by(&drawn, "add-on search"), by(&drawn, "issues/1062")), (1, 0), "the reading view finds the words of the chip and not the address behind it");
        assert_eq!(by(source, "issues/1062"), 1, "the text of the note, which the editor, the search over everything and the export read, still has the address");
        crate::link_chip::unregister("reader-chip-find");
    }
}
