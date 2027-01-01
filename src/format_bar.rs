//! The formatting toolbar above the text of a note (EDIT-026, EDIT-329): one row of buttons that never wraps. What does not fit, and what is not chosen for the row,
//! is in the ⋯ menu. A click returns what it asks for; what the commands do to the text is `format.rs`, their names, typed forms and keys are `note_entries`.

use crate::format::{self, Cmd};
use crate::i18n::tr;
use crate::key_badges::{Badges, Face};
use crate::keys::Action;
use crate::markdown::Align;
use crate::note_entries::{self, lists, row, row::Columns, Item, Keys, What, BUTTON_KEYS};
use crate::theme;
use eframe::egui::{self, text::LayoutJob, Color32, CornerRadius, FontId, Pos2, Rect, Response, Sense, Stroke, TextFormat, Ui, Vec2};
use std::ops::Range;

pub(crate) mod key_list;
mod key_rows;

pub use row::PaintNamed;

/// The colours the palettes offer (the settings, EDIT-028), the size of the buttons and what the menus need of the app.
pub struct Palettes<'a> {
    /// the Alt keys to show on the buttons while Alt is held (KEY-016)
    pub badges: &'a Badges,
    pub highlight: &'a [[u8; 3]],
    pub font: &'a [[u8; 3]],
    /// the buttons' size as a factor of the base size (the setting "Toolbar button size", EDIT-026)
    pub scale: f32,
    /// the text box of the note: while a palette is open, the digit keys pick unless another text field has the keyboard
    pub text: egui::Id,
    /// the keys bound now, for the tooltips and menus
    pub keys: &'a Keys,
    /// the names of the buttons chosen for the row; none: the standard row (EDIT-329)
    pub chosen: Option<&'a [String]>,
    /// draws the list of templates in the Insert menu and returns the picked one
    pub templates: &'a dyn Fn(&mut Ui) -> Option<String>,
    /// the same templates as a list of their ids and names, for the keyboard
    pub template_names: &'a dyn Fn() -> Vec<(String, String)>,
    /// paints the icon that a link source names
    pub icon: &'a PaintNamed<'a>,
}

/// What a click in the toolbar or in one of its menus asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Act {
    Do(What),
    Template(String),
    /// the new choice of buttons for the row
    Buttons(Option<Vec<String>>),
}

/// A button with a popup that a key opens (KEY-015).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Menu {
    Highlight,
    Font,
    Heading,
    Callout,
}

/// A button the row can hold.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Bold,
    Italic,
    Strike,
    Highlight,
    Code,
    HighlightColour,
    FontColour,
    Heading,
    Bullet,
    Numbered,
    Task,
    Quote,
    AlignLeft,
    AlignCenter,
    AlignRight,
    Link,
    Insert,
    Clear,
}

impl Tool {
    /// Every button, in the order of the row.
    pub const ALL: [Tool; 18] = [
        Tool::Bold,
        Tool::Italic,
        Tool::Strike,
        Tool::Highlight,
        Tool::Code,
        Tool::HighlightColour,
        Tool::FontColour,
        Tool::Heading,
        Tool::Bullet,
        Tool::Numbered,
        Tool::Task,
        Tool::Quote,
        Tool::AlignLeft,
        Tool::AlignCenter,
        Tool::AlignRight,
        Tool::Link,
        Tool::Insert,
        Tool::Clear,
    ];

    /// The order in which buttons go into ⋯ when the row is too narrow: the first goes first.
    const GIVE_WAY: [Tool; 18] = [
        Tool::Clear,
        Tool::AlignRight,
        Tool::AlignCenter,
        Tool::AlignLeft,
        Tool::Code,
        Tool::Highlight,
        Tool::Quote,
        Tool::Task,
        Tool::Numbered,
        Tool::Bullet,
        Tool::Strike,
        Tool::FontColour,
        Tool::HighlightColour,
        Tool::Italic,
        Tool::Bold,
        Tool::Heading,
        Tool::Insert,
        Tool::Link,
    ];

    /// The name the settings file has for the button.
    pub fn name(self) -> &'static str {
        match self {
            Tool::Bold => "bold",
            Tool::Italic => "italic",
            Tool::Strike => "strikethrough",
            Tool::Highlight => "highlight",
            Tool::Code => "inline_code",
            Tool::HighlightColour => "highlight_colour",
            Tool::FontColour => "font_colour",
            Tool::Heading => "heading",
            Tool::Bullet => "bullet_list",
            Tool::Numbered => "numbered_list",
            Tool::Task => "task",
            Tool::Quote => "quote",
            Tool::AlignLeft => "align_left",
            Tool::AlignCenter => "align_center",
            Tool::AlignRight => "align_right",
            Tool::Link => "link",
            Tool::Insert => "insert",
            Tool::Clear => "clear",
        }
    }

    /// Whether the button is in the row when nothing is chosen.
    pub fn standard(self) -> bool {
        !matches!(self, Tool::Highlight | Tool::Code | Tool::AlignLeft | Tool::AlignCenter | Tool::AlignRight | Tool::Clear)
    }

    /// The command of a button that runs one.
    fn cmd(self) -> Option<Cmd> {
        Some(match self {
            Tool::Bold => Cmd::Bold,
            Tool::Italic => Cmd::Italic,
            Tool::Strike => Cmd::Strike,
            Tool::Highlight => Cmd::Highlight,
            Tool::Code => Cmd::Code,
            Tool::Bullet => Cmd::Bullet,
            Tool::Numbered => Cmd::Numbered,
            Tool::Task => Cmd::Task,
            Tool::Quote => Cmd::Quote,
            Tool::AlignLeft => Cmd::Align(Align::Left),
            Tool::AlignCenter => Cmd::Align(Align::Center),
            Tool::AlignRight => Cmd::Align(Align::Right),
            Tool::Clear => Cmd::Clear,
            Tool::HighlightColour | Tool::FontColour | Tool::Heading | Tool::Link | Tool::Insert => return None,
        })
    }

    /// The group of the row the button is in: a line stands between two groups.
    fn group(self) -> u8 {
        match self {
            Tool::Heading | Tool::Bullet | Tool::Numbered | Tool::Task | Tool::Quote => 1,
            Tool::AlignLeft | Tool::AlignCenter | Tool::AlignRight => 2,
            Tool::Link | Tool::Insert => 3,
            Tool::Clear => 4,
            _ => 0,
        }
    }

    /// What the button is called: its entry of the shared list, or its own name.
    pub fn label(self) -> String {
        match self {
            Tool::HighlightColour => tr("menu-highlight-colour"),
            Tool::FontColour => tr("menu-font-colour"),
            Tool::Heading => tr("menu-heading"),
            Tool::Link => tr("toolbar-link"),
            Tool::Insert => tr("menu-insert"),
            _ => self.cmd().map_or_else(String::new, |c| note_entries::of(c).name),
        }
    }
}

/// The buttons chosen for the row: the standard ones, or the known names of the saved choice. A name this version does not know is not a button.
pub fn chosen_tools(saved: Option<&[String]>) -> Vec<Tool> {
    Tool::ALL.into_iter().filter(|t| saved.map_or(t.standard(), |s| s.iter().any(|n| n == t.name()))).collect()
}

/// The choice after `tool` is put into the row or taken out: unknown names are kept, and the standard row is no choice.
pub fn choose(saved: Option<&[String]>, tool: Tool, on: bool) -> Option<Vec<String>> {
    let mut names: Vec<String> = match saved {
        Some(s) => s.to_vec(),
        None => chosen_tools(None).into_iter().map(|t| t.name().to_string()).collect(),
    };
    names.retain(|n| n != tool.name());
    if on {
        names.push(tool.name().to_string());
    }
    let standard = Tool::ALL.into_iter().all(|t| names.iter().any(|n| n == t.name()) == t.standard());
    let unknown = names.iter().any(|n| Tool::ALL.into_iter().all(|t| t.name() != n));
    (!standard || unknown).then_some(names)
}

/// The room between two buttons and of a line between two groups.
const GAP: f32 = 1.0;
const LINE: f32 = 7.0;
/// The margin of the bar at its left and right together.
const MARGIN: f32 = 12.0;

/// The buttons of `chosen` that fit into `room` together with ⋯, and the width of that row. `width` is a button's own width.
fn fit(chosen: &[Tool], room: f32, s: f32, width: impl Fn(Tool) -> f32) -> (Vec<Tool>, f32) {
    let needed = |row: &[Tool]| {
        let lines = row.windows(2).filter(|w| w[0].group() != w[1].group()).count() + usize::from(!row.is_empty());
        MARGIN + row.iter().map(|t| width(*t) * s + GAP).sum::<f32>() + lines as f32 * (LINE * s + GAP) + BUTTON * s
    };
    let mut row = chosen.to_vec();
    for gives in Tool::GIVE_WAY {
        if needed(&row) <= room {
            break;
        }
        row.retain(|t| *t != gives);
    }
    let total = needed(&row);
    (row, total)
}

/// Whether a button for `cmd` can be pressed in a note (`cell`: in a table cell, EDIT-030): the rule of its look and its key.
pub fn enabled_in(cmd: Cmd, cell: bool) -> bool {
    !cell || format::works_in_a_cell(cmd)
}

/// The toolbar's own state: the colours of the pickers and which of them is open.
pub struct FormatBar {
    /// a popup to open in the next frame (the key of its button, KEY-015)
    open_request: Option<Menu>,
    /// the Insert or Link list opened or taken over by the keyboard (EDIT-492)
    by_keys: Option<key_list::KeyList<bool>>,
    custom_mark: Color32,
    custom_font: Color32,
    /// the colours last used, shown on the two colour buttons
    last_mark: [u8; 3],
    last_font: [u8; 3],
    picker_open: [bool; 2],
    /// what is pressed at the selection, for a text (PERF-052)
    pressed: crate::text_memo::TextMemo<format::Pressed>,
}

impl Default for FormatBar {
    fn default() -> Self {
        FormatBar {
            open_request: None,
            by_keys: None,
            custom_mark: Color32::from_rgb(255, 165, 0),
            custom_font: Color32::from_rgb(220, 20, 60),
            last_mark: crate::vault_state::DEFAULT_HIGHLIGHT,
            last_font: crate::vault_state::DEFAULT_FONT,
            picker_open: [false; 2],
            pressed: Default::default(),
        }
    }
}

/// How a button's text looks.
#[derive(Clone, Copy, Default)]
pub(crate) struct Label {
    pub(crate) mono: bool,
    pub(crate) bold: bool,
    pub(crate) italic: bool,
    pub(crate) strike: bool,
}

/// How the buttons are drawn: their scale and whether they are for the text of a table cell (EDIT-030).
#[derive(Clone, Copy)]
struct Look<'a> {
    scale: f32,
    cell: bool,
    badges: &'a Badges,
}

impl Look<'_> {
    /// Whether `cmd` can be pressed: all of them for the note, the inline ones in a cell.
    fn enabled(self, cmd: Cmd) -> bool {
        enabled_in(cmd, self.cell)
    }

    /// The Alt key of the button for `cmd` at its corner, while Alt is held and the button is enabled (KEY-016).
    fn badge(self, ui: &Ui, rect: Rect, cmd: Cmd) {
        if let Some((action, _)) = BUTTON_KEYS.iter().find(|(_, c)| *c == cmd).filter(|_| self.enabled(cmd)) {
            self.badges.paint(ui, rect, *action);
        }
    }
}

/// The height of a button at scale 1.
pub(crate) const BUTTON: f32 = 26.0;

fn rgb(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

/// The button's look: the hover and pressed backgrounds of the icon buttons, then `draw` in the
/// colour that goes with the state. Its tooltip is also its accessibility label (and the hint of scripts).
/// `width` and everything `draw` paints are at scale 1; the button and the drawing are `s` times as big.
pub(crate) fn tool(ui: &mut Ui, s: f32, width: f32, on: bool, enabled: bool, tip: &str, draw: impl FnOnce(&egui::Painter, Rect, Color32, f32)) -> Response {
    tool_part(ui, (s, width), CornerRadius::same(5), on, enabled, tip, draw)
}

/// `tool` with the rounding of the background given: the two parts of a split button are round on their outer corners only.
fn tool_part(ui: &mut Ui, (s, width): (f32, f32), round: CornerRadius, on: bool, enabled: bool, tip: &str, draw: impl FnOnce(&egui::Painter, Rect, Color32, f32)) -> Response {
    let (r, resp) = ui.allocate_exact_size(Vec2::new(width, BUTTON) * s, if enabled { Sense::click() } else { Sense::hover() });
    let hovered = enabled && resp.hovered();
    if on {
        ui.painter().rect_filled(r, round, theme::palette().bg_active);
        crate::clickable::hover_ring(ui, &resp);
    } else {
        crate::clickable::focus_ring(ui, &resp);
        if hovered {
            ui.painter().rect_filled(r, round, theme::palette().bg_hover);
        }
    }
    let c = if !enabled {
        theme::palette().faint
    } else if on {
        theme::palette().accent
    } else if hovered {
        theme::palette().text_strong
    } else {
        theme::palette().text
    };
    draw(ui.painter(), r, c, s);
    crate::script::hint(ui.ctx(), tip, r);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, tip));
    let resp = if enabled { crate::clickable::pointer(resp) } else { resp };
    resp.on_hover_text(tip)
}

pub(crate) fn text_galley(painter: &egui::Painter, text: &str, l: Label, size: f32, c: Color32) -> std::sync::Arc<egui::Galley> {
    let mut job = LayoutJob::default();
    let font_id = if l.mono {
        FontId::monospace(size)
    } else if l.bold {
        FontId::new(size, crate::fonts::AreaFont::shale(size).styled(true, false).family)
    } else {
        FontId::proportional(size)
    };
    let strike = if l.strike { Stroke::new(1.2, c) } else { Stroke::NONE };
    job.append(text, 0.0, TextFormat { font_id, color: c, italics: l.italic, strikethrough: strike, ..Default::default() });
    painter.layout_job(job)
}

/// A button with a text on it.
pub(crate) fn text_tool(ui: &mut Ui, s: f32, text: &str, l: Label, on: bool, enabled: bool, tip: &str) -> Response {
    let size = if l.mono { 12.0 } else { 14.5 };
    let w = text_galley(ui.painter(), text, l, size, theme::palette().text).size().x + 12.0;
    tool(ui, s, w.max(BUTTON), on, enabled, tip, |p, r, c, s| {
        let g = text_galley(p, text, l, size * s, c);
        let pos = r.center() - g.size() / 2.0;
        p.galley(pos, g, c);
    })
}

/// A little triangle that says "a menu".
pub(crate) fn caret(p: &egui::Painter, at: Pos2, c: Color32, s: f32) {
    p.add(egui::Shape::convex_polygon(vec![at + Vec2::new(-3.0, -1.5) * s, at + Vec2::new(3.0, -1.5) * s, at + Vec2::new(0.0, 2.0) * s], c, Stroke::NONE));
}

fn draw_bullets(p: &egui::Painter, r: Rect, c: Color32, s: f32) {
    for k in 0..3 {
        let y = r.center().y + (k as f32 - 1.0) * 5.0 * s;
        p.circle_filled(Pos2::new(r.left() + 7.0 * s, y), 1.4 * s, c);
        p.line_segment([Pos2::new(r.left() + 11.0 * s, y), Pos2::new(r.right() - 6.0 * s, y)], Stroke::new(1.3 * s, c));
    }
}

fn draw_task(p: &egui::Painter, r: Rect, c: Color32, s: f32) {
    let b = Rect::from_center_size(r.center(), Vec2::splat(12.0 * s));
    p.rect_stroke(b, 2.0 * s, Stroke::new(1.3 * s, c), egui::StrokeKind::Inside);
    p.line_segment([b.center() + Vec2::new(-3.0, 0.5) * s, b.center() + Vec2::new(-0.8, 2.8) * s], Stroke::new(1.5 * s, c));
    p.line_segment([b.center() + Vec2::new(-0.8, 2.8) * s, b.center() + Vec2::new(3.2, -2.6) * s], Stroke::new(1.5 * s, c));
}

fn draw_quote(p: &egui::Painter, r: Rect, c: Color32, s: f32) {
    let x = r.left() + 8.0 * s;
    p.line_segment([Pos2::new(x, r.center().y - 6.0 * s), Pos2::new(x, r.center().y + 6.0 * s)], Stroke::new(2.0 * s, c));
    for dy in [-3.5 * s, 3.5 * s] {
        p.line_segment([Pos2::new(x + 4.0 * s, r.center().y + dy), Pos2::new(r.right() - 6.0 * s, r.center().y + dy)], Stroke::new(1.3 * s, c));
    }
}

/// Lines of text hugging the left edge, the middle or the right edge: the alignment buttons.
fn draw_aligned(p: &egui::Painter, r: Rect, c: Color32, s: f32, a: Align) {
    let b = Rect::from_center_size(r.center(), Vec2::new(14.0, 11.0) * s);
    for (k, len) in [14.0, 8.0, 14.0, 8.0].into_iter().enumerate() {
        let y = b.top() + 1.0 * s + k as f32 * 3.0 * s;
        let w = len * s;
        let x0 = match a {
            Align::Center => b.center().x - w / 2.0,
            Align::Right => b.right() - w,
            _ => b.left(),
        };
        p.line_segment([Pos2::new(x0, y), Pos2::new(x0 + w, y)], Stroke::new(1.4 * s, c));
    }
}

fn draw_align_left(p: &egui::Painter, r: Rect, c: Color32, s: f32) {
    draw_aligned(p, r, c, s, Align::Left);
}

fn draw_align_center(p: &egui::Painter, r: Rect, c: Color32, s: f32) {
    draw_aligned(p, r, c, s, Align::Center);
}

fn draw_align_right(p: &egui::Painter, r: Rect, c: Color32, s: f32) {
    draw_aligned(p, r, c, s, Align::Right);
}

fn draw_clear(p: &egui::Painter, r: Rect, c: Color32, s: f32) {
    let m = r.center();
    p.line_segment([m + Vec2::new(-4.5, -4.5) * s, m + Vec2::new(4.5, 4.5) * s], Stroke::new(1.6 * s, c));
    p.line_segment([m + Vec2::new(-4.5, 4.5) * s, m + Vec2::new(4.5, -4.5) * s], Stroke::new(1.6 * s, c));
}

pub(crate) fn separator(ui: &mut Ui, s: f32) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(7.0, BUTTON) * s, Sense::hover());
    ui.painter().line_segment([Pos2::new(r.center().x, r.top() + 5.0 * s), Pos2::new(r.center().x, r.bottom() - 5.0 * s)], Stroke::new(1.0, theme::palette().border));
}

/// The width of a button with a text and a ▾, at scale 1.
fn menu_width(ui: &Ui, text: &str) -> f32 {
    text_galley(ui.painter(), text, Label::default(), 13.5, theme::palette().text).size().x + 26.0
}

/// The text of a button that runs a command, and how it looks; none for one that is drawn.
fn glyph(tool: Tool) -> Option<(&'static str, Label)> {
    let mono = Label { mono: true, ..Default::default() };
    Some(match tool {
        Tool::Bold => ("B", Label { bold: true, ..Default::default() }),
        Tool::Italic => ("I", Label { italic: true, ..Default::default() }),
        Tool::Strike => ("S", Label { strike: true, ..Default::default() }),
        Tool::Highlight => ("==", mono),
        Tool::Code => ("<>", mono),
        Tool::Numbered => ("1.", Label::default()),
        _ => return None,
    })
}

fn tool_width(ui: &Ui, tool: Tool) -> f32 {
    match tool {
        Tool::HighlightColour | Tool::FontColour => BUTTON + 13.0,
        Tool::Heading => BUTTON + 14.0,
        Tool::Link | Tool::Insert => menu_width(ui, &tool.label()),
        _ => glyph(tool).map_or(BUTTON, |(text, l)| {
            let size = if l.mono { 12.0 } else { 14.5 };
            (text_galley(ui.painter(), text, l, size, theme::palette().text).size().x + 12.0).max(BUTTON)
        }),
    }
}

/// A button with a text and a ▾ that opens a menu.
fn menu_tool(ui: &mut Ui, s: f32, text: &str, enabled: bool, tip: &str) -> Response {
    let w = menu_width(ui, text);
    tool(ui, s, w, false, enabled, tip, |p, r, c, s| {
        let g = text_galley(p, text, Label::default(), 13.5 * s, c);
        p.galley(Pos2::new(r.left() + 7.0 * s, r.center().y - g.size().y / 2.0), g, c);
        caret(p, Pos2::new(r.right() - 9.0 * s, r.center().y), c, s);
    })
}

/// Where the word of a [`menu_tool`] ends, for its badge (KEY-016): the caret is after it.
fn menu_face(s: f32) -> Face {
    Face::Text { pad: 19.0 * s }
}

/// A popup below `anchor`, opened and closed by `toggle`.
fn popup<'a>(anchor: &'a Response, id: egui::Id, toggle: bool) -> egui::Popup<'a> {
    egui::Popup::menu(anchor).id(id).open_memory(toggle.then_some(egui::SetOpenCommand::Toggle))
}

/// A row of a menu of the toolbar: the name, what is typed and the key, off while `enabled` is false, in the `columns` of
/// its list.
fn item_row(ui: &mut Ui, palettes: &Palettes, item: &Item, enabled: bool, columns: Columns) -> bool {
    let button = row::button(ui, palettes.keys, item, item.name.clone(), "", columns);
    let response = ui.add_enabled(enabled, button).on_disabled_hover_text(tr("menu-off-table-cell"));
    row::dress(ui, &response, &item.label(palettes.keys), item.picture().as_ref(), palettes.icon);
    crate::script::hint(ui.ctx(), &item.label(palettes.keys), response.rect);
    let clicked = response.clicked();
    if clicked {
        ui.close();
    }
    clicked
}

/// A row of a menu of the toolbar that opens a list of its own. It says what `item` is, and why it is off.
fn submenu(ui: &mut Ui, palettes: &Palettes, item: &Item, enabled: bool, columns: Columns, content: impl FnOnce(&mut Ui)) {
    ui.add_enabled_ui(enabled, |ui| {
        let response = row::opener(ui, palettes.keys, item, columns, content);
        let label = if enabled { item.label(palettes.keys) } else { format!("{}: {}", item.name, tr("menu-off-table-cell")) };
        row::dress(ui, &response, &label, item.picture().as_ref(), palettes.icon);
        crate::script::hint(ui.ctx(), &label, response.rect);
    });
}

/// The key of `action` as a further line of the hover text, so that the button keeps its name (KEY-015).
pub(crate) fn key_hover_of(resp: Response, keys: &note_entries::Keys, action: Action) -> Response {
    let key = note_entries::key_of(keys, Some(action));
    if key.is_empty() {
        resp
    } else {
        resp.on_hover_text(key)
    }
}

fn key_hover(resp: Response, palettes: &Palettes, action: Action) -> Response {
    key_hover_of(resp, palettes.keys, action)
}

/// Whether an entry of the link or insert list can be chosen: in a table cell only what keeps to its line.
fn enabled_entry(item: &Item, cell: bool) -> bool {
    match &item.what {
        What::Cmd(cmd) => enabled_in(*cmd, cell),
        What::Formula => true,
        What::Template | What::Group | What::LinkPerson | What::Source(_) | What::Insert(_) => !cell,
        What::LinkNote => true,
    }
}

/// The list behind Link ▾: a note, a person, a web address, then every link source in use (EDIT-330).
fn link_list(ui: &mut Ui, cell: bool, palettes: &Palettes) -> Option<Act> {
    let mut out = None;
    lists::walk(ui, &lists::link_menu(), |ui, line, columns| {
        if let lists::Line::Entry(item) = line {
            if item_row(ui, palettes, item, enabled_entry(item, cell), columns) {
                out = Some(Act::Do(item.what.clone()));
            }
        }
    });
    out
}

/// The 13 callout types, each with its icon (EDIT-200).
fn callout_list(ui: &mut Ui, cell: bool, palettes: &Palettes) -> Option<Act> {
    let mut out = None;
    lists::walk(ui, &lists::callout_menu(), |ui, line, columns| {
        if let lists::Line::Entry(item) = line {
            if item_row(ui, palettes, item, !cell, columns) {
                out = Some(Act::Do(item.what.clone()));
            }
        }
    });
    out
}

/// The name of a heading level in a list, as big as the level is in a note.
pub fn heading_name(name: &str, level: u8) -> egui::RichText {
    egui::RichText::new(name).size(crate::theme::body_font().size + (crate::editor::heading_scale(level) - 1.0) * 6.0)
}

/// Normal text and H1 to H6 (EDIT-026).
fn heading_list(ui: &mut Ui, palettes: &Palettes, level: u8) -> Option<Act> {
    let mut out = None;
    lists::walk(ui, &lists::heading_menu(), |ui, line, columns| {
        let lists::Line::Entry(item) = line else { return };
        let What::Cmd(Cmd::Heading(n)) = item.what else { return };
        let colour = if n == level { theme::palette().accent } else { theme::palette().text };
        let response = ui.add(row::button(ui, palettes.keys, item, heading_name(&item.name, n).color(colour), "", columns));
        row::dress(ui, &response, &item.label(palettes.keys), None, palettes.icon);
        crate::script::hint(ui.ctx(), &item.label(palettes.keys), response.rect);
        if response.clicked() {
            out = Some(Act::Do(item.what.clone()));
            ui.close();
        }
    });
    out
}

/// The list behind Insert ▾ (EDIT-331).
fn insert_list(ui: &mut Ui, cell: bool, palettes: &Palettes) -> Option<Act> {
    let mut out = None;
    lists::walk(ui, &lists::insert_menu(), |ui, line, columns| match line {
        lists::Line::Sub(sub @ lists::Sub::Callouts) => submenu(ui, palettes, &sub.item(), !cell, columns, |ui| out = callout_list(ui, cell, palettes).or(out.take())),
        lists::Line::Sub(sub @ lists::Sub::Templates) => submenu(ui, palettes, &sub.item(), !cell, columns, |ui| {
            if let Some(id) = (palettes.templates)(ui) {
                out = Some(Act::Template(id));
            }
        }),
        // headings, lists and colours are buttons of the row
        lists::Line::Sub(lists::Sub::Headings | lists::Sub::Lists | lists::Sub::Highlight | lists::Sub::Font) | lists::Line::Rule => {}
        lists::Line::Entry(item) => {
            if item_row(ui, palettes, item, enabled_entry(item, cell), columns) {
                out = Some(Act::Do(item.what.clone()));
            }
        }
    });
    if out.is_some() {
        ui.close();
    }
    out
}

/// What the frame of the bar drew: the button each popup hangs on.
struct Drawn {
    more: Response,
    heading: Option<Response>,
    mark: Option<Response>,
    font: Option<Response>,
    link: Option<Response>,
    insert: Option<Response>,
}

impl FormatBar {
    /// The current colours of the highlight and the font colour button (EDIT-054).
    pub fn colours(&self) -> [[u8; 3]; 2] {
        [self.last_mark, self.last_font]
    }

    /// Set the current colours of the two buttons (the ones the vault remembered, NAV-040).
    pub fn set_colours(&mut self, colours: [[u8; 3]; 2]) {
        [self.last_mark, self.last_font] = colours;
    }

    /// How many times the pressed buttons were worked out, not found kept (tests, PERF-052).
    #[cfg(test)]
    pub(crate) fn pressed_made(&self) -> usize {
        self.pressed.made
    }

    /// Open the popup of a button in the next frame (its key, KEY-015).
    pub fn open(&mut self, menu: Menu) {
        self.open_request = Some(menu);
    }

    /// The key of the Link list (`link`) or the Insert list: it opens with the keyboard in it, and closes again (KEY-090).
    pub fn key_list(&mut self, link: bool) {
        self.by_keys = match &self.by_keys {
            Some(open) if open.menu == link => None,
            _ => Some(key_list::KeyList::new(link)),
        };
    }

    /// Is the list that takes the keys open?
    pub fn keys_open(&self) -> bool {
        self.by_keys.is_some()
    }

    pub fn close_keys(&mut self) {
        self.by_keys = None;
    }

    /// Close the list when the note it stands over is not the one of the last frame.
    pub fn keep_keys(&mut self, note: u64, frame: u64) {
        if self.by_keys.as_mut().is_some_and(|l| !l.stays(note, frame)) {
            self.close_keys();
        }
    }

    /// One frame of the list at `at`, while there is no row of buttons to hang it on.
    pub fn keys_at(&mut self, ui: &mut Ui, at: Pos2, cell: bool, palettes: &Palettes) -> Option<Act> {
        let list = self.by_keys.as_mut()?;
        let link = list.menu;
        let rows = |inner| key_rows::rows(link, inner, cell, palettes);
        let layer = egui::Id::unique(("insert-keys", palettes.text));
        let done = list.show(ui, at, &key_list::Source { layer, rows: &rows, above: None, keys: palettes.keys, icon: palettes.icon });
        if done.close {
            self.by_keys = None;
        }
        done.act
    }

    /// An arrow pressed while the mouse's Insert or Link menu is open takes it over (EDIT-492).
    fn keys_take_over(&mut self, ctx: &egui::Context, id: impl Fn(&str) -> egui::Id) {
        for (link, name) in [(false, "insert"), (true, "link")] {
            let open = egui::Popup::is_id_open(ctx, id(name));
            if open && ctx.input(|i| i.key_pressed(egui::Key::ArrowDown) || i.key_pressed(egui::Key::ArrowUp)) {
                egui::Popup::close_id(ctx, id(name));
                self.by_keys = Some(key_list::KeyList::new(link));
            }
        }
    }

    /// Draw the toolbar; returns what a click asked for. `text` and `sel` (bytes) are the note and
    /// its selection, which say what is "on" at the cursor. `cell`: they are the text of a table cell edited
    /// in the grid (EDIT-030), and the buttons that make no sense there are greyed out.
    pub fn show(&mut self, ui: &mut Ui, text: &str, sel: Range<usize>, cell: bool, palettes: &Palettes) -> Option<Act> {
        // centred over the editor (EDIT-026), one row: what does not fit is in ⋯ (EDIT-329)
        let full = ui.available_width();
        let chosen = chosen_tools(palettes.chosen);
        let (row, width) = {
            let widths: Vec<(Tool, f32)> = chosen.iter().map(|t| (*t, tool_width(ui, *t))).collect();
            fit(&chosen, full, palettes.scale, |t| widths.iter().find(|(w, _)| *w == t).map_or(BUTTON, |(_, w)| *w))
        };
        let pad = ((full - width) / 2.0).max(0.0).floor();
        ui.horizontal_top(|ui| {
            ui.add_space(pad);
            self.frame(ui, text, &sel, cell, palettes, &row)
        })
        .inner
    }

    /// The bar's frame, buttons and popups; returns what a click asked for.
    fn frame(&mut self, ui: &mut Ui, text: &str, sel: &Range<usize>, cell: bool, palettes: &Palettes, row: &[Tool]) -> Option<Act> {
        let mut out = None;
        // what is pressed at the selection: worked out once for a text and a selection, not for each button in each frame (PERF-052)
        let pressed = self.pressed.get_with(text, |p| p.is_for(sel), |t| format::Pressed::of(t, sel));
        let (on, level): (Vec<bool>, u8) = (Tool::ALL.iter().map(|t| t.cmd().is_some_and(|c| pressed.on(c))).collect(), pressed.heading());
        let on = |t: Tool| Tool::ALL.iter().position(|a| *a == t).is_some_and(|k| on[k]);
        let bar = Look { scale: palettes.scale, cell, badges: palettes.badges };
        let sc = bar.scale;
        let drawn = egui::Frame::new().fill(theme::palette().bg_secondary).corner_radius(CornerRadius::same(6)).inner_margin(egui::Margin::symmetric(6, 3)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(GAP, 2.0);
                let (mut heading, mut mark, mut font, mut link, mut insert) = (None, None, None, None, None);
                let mut group = None;
                for &t in row {
                    if group.is_some_and(|g| g != t.group()) {
                        separator(ui, sc);
                    }
                    group = Some(t.group());
                    match t {
                        Tool::HighlightColour => mark = Some(self.split_button(ui, 0, palettes, &mut out)),
                        Tool::FontColour => font = Some(self.split_button(ui, 1, palettes, &mut out)),
                        Tool::Heading => {
                            let item = note_entries::headings();
                            let resp = tool(ui, sc, BUTTON + 14.0, level > 0, !cell, &item.tooltip(palettes.keys), |p, r, c, s| {
                                let name = if level > 0 { format!("H{level}") } else { "H".to_string() };
                                let g = text_galley(p, &name, Label { bold: true, ..Default::default() }, 14.0 * s, c);
                                p.galley(r.center() - g.size() / 2.0 - Vec2::new(4.0 * s, 0.0), g, c);
                                caret(p, Pos2::new(r.right() - 7.0 * s, r.center().y), c, s);
                            });
                            if !cell {
                                bar.badges.paint(ui, resp.rect, Action::NoteHeading);
                            }
                            heading = Some(resp);
                        }
                        Tool::Link => {
                            let resp = menu_tool(ui, sc, &t.label(), true, &tr("menu-link-to"));
                            let resp = key_hover(resp, palettes, Action::NoteLinkMenu);
                            bar.badges.paint_on(ui, resp.rect, menu_face(sc), Action::NoteLinkMenu);
                            link = Some(resp);
                        }
                        Tool::Insert => {
                            let resp = menu_tool(ui, sc, &t.label(), true, &t.label());
                            let key = note_entries::key_of(palettes.keys, Some(Action::NoteInsertMenu));
                            let resp = key_hover(resp, palettes, Action::NoteInsertMenu);
                            if !cell {
                                // one badge at the corner: the callout menu's only while the list has no key (KEY-016)
                                bar.badges.paint_on(ui, resp.rect, menu_face(sc), if key.is_empty() { Action::NoteCallout } else { Action::NoteInsertMenu });
                            }
                            insert = Some(resp);
                        }
                        _ => {
                            let Some(cmd) = t.cmd() else { continue };
                            let tip = note_entries::of(cmd).tooltip(palettes.keys);
                            let resp = match glyph(t) {
                                Some((text, l)) => text_tool(ui, sc, text, l, on(t), bar.enabled(cmd), &tip),
                                None => tool(ui, sc, BUTTON, on(t), bar.enabled(cmd), &tip, drawing(t)),
                            };
                            bar.badge(ui, resp.rect, cmd);
                            if resp.clicked() {
                                out = Some(Act::Do(What::Cmd(cmd)));
                            }
                        }
                    }
                }
                separator(ui, sc);
                let tip = tr("toolbar-more");
                let more = tool(ui, sc, BUTTON, false, true, &tip, |p, r, c, s| {
                    for k in -1..=1 {
                        p.circle_filled(r.center() + Vec2::new(k as f32 * 5.0, 0.0) * s, 1.6 * s, c);
                    }
                });
                Drawn { more, heading, mark, font, link, insert }
            })
            .inner
        });
        self.popups(&drawn.inner, row, level, cell, palettes, &mut out);
        if let Some(list) = &self.by_keys {
            let drawn = &drawn.inner;
            let anchor = if list.menu { &drawn.link } else { &drawn.insert };
            let at = anchor.as_ref().unwrap_or(&drawn.more).rect.left_bottom();
            out = self.keys_at(ui, at, cell, palettes).or(out);
        }
        out
    }

    /// The menus that hang on the buttons; a key opens one whose button is in ⋯ at ⋯.
    fn popups(&mut self, drawn: &Drawn, row: &[Tool], level: u8, cell: bool, palettes: &Palettes, out: &mut Option<Act>) {
        let open = self.open_request.take();
        let id = |name: &str| egui::Id::unique(("format-bar", palettes.text, name));
        for (which, anchor, menu) in [(0, &drawn.mark, Menu::Highlight), (1, &drawn.font, Menu::Font)] {
            let toggle = open == Some(menu) || anchor.as_ref().is_some_and(Response::clicked);
            popup(anchor.as_ref().unwrap_or(&drawn.more), id(if which == 0 { "mark" } else { "font" }), toggle).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                if let Some(cmd) = self.palette(ui, which, palettes) {
                    *out = Some(Act::Do(What::Cmd(cmd)));
                }
            });
        }
        let toggle = !cell && (open == Some(Menu::Heading) || drawn.heading.as_ref().is_some_and(Response::clicked));
        popup(drawn.heading.as_ref().unwrap_or(&drawn.more), id("heading"), toggle).show(|ui| *out = heading_list(ui, palettes, level).or(out.take()));
        let toggle = !cell && open == Some(Menu::Callout);
        popup(drawn.insert.as_ref().unwrap_or(&drawn.more), id("callout"), toggle).show(|ui| *out = callout_list(ui, cell, palettes).or(out.take()));
        if let Some(link) = &drawn.link {
            popup(link, id("link"), link.clicked()).show(|ui| *out = link_list(ui, cell, palettes).or(out.take()));
        }
        if let Some(insert) = &drawn.insert {
            popup(insert, id("insert"), insert.clicked()).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| *out = insert_list(ui, cell, palettes).or(out.take()));
        }
        popup(&drawn.more, id("more"), drawn.more.clicked()).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| *out = self.more_menu(ui, row, level, cell, palettes).or(out.take()));
        self.keys_take_over(&drawn.more.ctx, id);
    }

    /// The ⋯ menu: every button that is not in the row, and the choice of the row's buttons.
    fn more_menu(&mut self, ui: &mut Ui, row: &[Tool], level: u8, cell: bool, palettes: &Palettes) -> Option<Act> {
        let mut out = None;
        // on top, so that it stays where it is while its boxes move buttons in and out of the menu below
        ui.menu_button(tr("toolbar-choose"), |ui| {
            let chosen = chosen_tools(palettes.chosen);
            for t in Tool::ALL {
                let mut on = chosen.contains(&t);
                if ui.checkbox(&mut on, t.label()).changed() {
                    out = Some(Act::Buttons(choose(palettes.chosen, t, on)));
                }
            }
        });
        ui.separator();
        // the headings open a list from a row of this one, whose arrow the other rows leave room for
        let columns = Columns::new(ui, false, !row.contains(&Tool::Heading), []);
        for t in Tool::ALL.into_iter().filter(|t| !row.contains(t)) {
            match t {
                Tool::HighlightColour | Tool::FontColour => {
                    let which = usize::from(t == Tool::FontColour);
                    ui.menu_button(t.label(), |ui| {
                        if let Some(cmd) = self.palette(ui, which, palettes) {
                            out = Some(Act::Do(What::Cmd(cmd)));
                        }
                    });
                }
                Tool::Heading => {
                    submenu(ui, palettes, &note_entries::headings(), !cell, columns, |ui| out = heading_list(ui, palettes, level).or(out.take()));
                }
                Tool::Link => {
                    ui.menu_button(tr("menu-link-to"), |ui| out = link_list(ui, cell, palettes).or(out.take()));
                }
                Tool::Insert => {
                    ui.menu_button(t.label(), |ui| out = insert_list(ui, cell, palettes).or(out.take()));
                }
                _ => {
                    let Some(cmd) = t.cmd() else { continue };
                    if item_row(ui, palettes, &note_entries::of(cmd), enabled_in(cmd, cell), columns) {
                        out = Some(Act::Do(What::Cmd(cmd)));
                    }
                }
            }
        }
        if out.as_ref().is_some_and(|a| !matches!(a, Act::Buttons(_))) {
            ui.close();
        }
        out
    }

    /// One of the two colour buttons (0: highlight, 1: font colour), a split button (EDIT-054): the main part
    /// applies the current colour, the ▾ part opens the palette. Returns the ▾ part.
    fn split_button(&mut self, ui: &mut Ui, which: usize, palettes: &Palettes, out: &mut Option<Act>) -> Response {
        let mark = which == 0;
        let tip = if mark { tr("menu-highlight-colour") } else { tr("menu-font-colour") };
        let (apply_key, palette_key) = if mark { (Action::NoteHighlightColour, Action::NoteHighlightPalette) } else { (Action::NoteFontColour, Action::NoteFontPalette) };
        let last = if mark { self.last_mark } else { self.last_font };
        let sc = palettes.scale;
        let item = Item::with_key(tip.clone(), &crate::colour_tags::hex(last), apply_key);
        let main_tip = item.tooltip(palettes.keys);
        // the two parts of the split button sit side by side without a gap, with a divider between them
        let gap = std::mem::replace(&mut ui.spacing_mut().item_spacing.x, 0.0);
        let main = tool_part(ui, (sc, BUTTON), CornerRadius { nw: 5, sw: 5, ne: 0, se: 0 }, false, true, &main_tip, |p, r, c, s| {
            let g = Rect::from_center_size(r.center() + Vec2::new(0.0, -1.0) * s, Vec2::splat(15.0 * s));
            if mark {
                p.rect_filled(g.shrink2(Vec2::new(0.0, s)), 3.0 * s, rgb(last));
                let t = text_galley(p, "A", Label { bold: true, ..Default::default() }, 12.5 * s, if colour_dark(last) { Color32::BLACK } else { Color32::WHITE });
                p.galley(g.center() - t.size() / 2.0, t, c);
            } else {
                let t = text_galley(p, "A", Label { bold: true, ..Default::default() }, 14.5 * s, c);
                p.galley(g.center() - t.size() / 2.0 - Vec2::new(0.0, 1.5 * s), t, c);
                p.rect_filled(Rect::from_min_size(Pos2::new(g.left() + s, g.bottom() - s), Vec2::new(g.width() - 2.0 * s, 3.0 * s)), s, rgb(last));
            }
        });
        let menu_tip = if mark { tr("toolbar-highlight-colours") } else { tr("toolbar-font-colours") };
        let resp = tool_part(ui, (sc, 13.0), CornerRadius { nw: 0, sw: 0, ne: 5, se: 5 }, false, true, &menu_tip, |p, r, c, s| caret(p, r.center(), c, s));
        ui.spacing_mut().item_spacing.x = gap;
        let (m, r) = (main.rect, resp.rect);
        ui.painter().line_segment([Pos2::new(r.left(), r.top() + 4.0 * sc), Pos2::new(r.left(), r.bottom() - 4.0 * sc)], Stroke::new(1.0, theme::palette().border));
        // the key of the main part sits at its corner, left of the key of the ▾ part (KEY-016)
        palettes.badges.paint(ui, Rect::from_min_max(m.min, m.right_bottom() - Vec2::new(8.0 * sc, 0.0)), apply_key);
        palettes.badges.paint(ui, r, palette_key);
        if main.clicked() {
            *out = Some(Act::Do(What::Cmd(if mark { Cmd::HighlightColour(Some(last)) } else { Cmd::FontColour(Some(last)) })));
        }
        resp
    }

    /// The palette of a colour: the presets, none, and a colour of one's own.
    fn palette(&mut self, ui: &mut Ui, which: usize, palettes: &Palettes) -> Option<Cmd> {
        let mark = which == 0;
        let tip = if mark { tr("menu-highlight-colour") } else { tr("menu-font-colour") };
        let none_label = if mark { tr("menu-no-highlight") } else { tr("menu-default-colour") };
        // what the popup picked: a colour, or (`Some(None)`) "no colour"
        let mut pick: Option<Option<[u8; 3]>> = None;
        ui.set_min_width(190.0);
        ui.label(egui::RichText::new(&tip).color(theme::palette().muted));
        let presets = if mark { palettes.highlight } else { palettes.font };
        // the digit keys pick: 1 to 8 the swatches in order, 0 the none button (EDIT-113)
        match take_digit(ui, palettes.text) {
            Some(0) => pick = Some(None),
            Some(n) => pick = presets.get(n - 1).map(|c| Some(*c)).or(pick),
            None => {}
        }
        ui.horizontal_wrapped(|ui| {
            for (n, c) in presets.iter().enumerate().take(MAX_PRESETS) {
                let (r, sw) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
                let sw = crate::clickable::pointer(sw);
                ui.painter().rect_filled(r.shrink(1.0), 4.0, rgb(*c));
                ui.painter().rect_stroke(r.shrink(1.0), 4.0, Stroke::new(1.0, if sw.hovered() { theme::palette().text_strong } else { theme::palette().border }), egui::StrokeKind::Inside);
                let digit = text_galley(ui.painter(), &(n + 1).to_string(), Label::default(), 9.5, if colour_dark(*c) { Color32::BLACK } else { Color32::WHITE });
                ui.painter().galley(r.left_top() + Vec2::new(4.0, 2.0), digit, Color32::PLACEHOLDER);
                let hex = crate::colour_tags::hex(*c);
                let label = format!("{tip} {hex}");
                crate::script::hint(ui.ctx(), &label, r);
                sw.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label.clone()));
                if sw.on_hover_text(hex).clicked() {
                    pick = Some(Some(*c));
                }
            }
        });
        let none = ui.add(egui::Button::new(&none_label).shortcut_text("0"));
        // the label of the button is its name, without the 0 of its key
        none.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &none_label));
        if none.clicked() {
            pick = Some(None);
        }
        let open = &mut self.picker_open[which];
        if ui.button(if *open { tr("toolbar-custom-colour-open") } else { tr("toolbar-custom-colour") }).clicked() {
            *open = !*open;
        }
        if *open {
            let custom = if mark { &mut self.custom_mark } else { &mut self.custom_font };
            egui::color_picker::color_picker_color32(ui, custom, egui::color_picker::Alpha::Opaque);
            if ui.button(tr("toolbar-apply")).clicked() {
                pick = Some(Some([custom.r(), custom.g(), custom.b()]));
            }
        }
        if pick.is_some() {
            ui.close();
        }
        let colour = pick?;
        if let Some(c) = colour {
            *(if mark { &mut self.last_mark } else { &mut self.last_font }) = c;
        }
        Some(if mark { Cmd::HighlightColour(colour) } else { Cmd::FontColour(colour) })
    }
}

/// How a button without a text is drawn.
fn drawing(tool: Tool) -> fn(&egui::Painter, Rect, Color32, f32) {
    match tool {
        Tool::Bullet => draw_bullets,
        Tool::Task => draw_task,
        Tool::Quote => draw_quote,
        Tool::AlignLeft => draw_align_left,
        Tool::AlignCenter => draw_align_center,
        Tool::AlignRight => draw_align_right,
        _ => draw_clear,
    }
}

/// A digit key (0 to 9) pressed this frame without a modifier, taken out of the input together with the
/// character it types, so that neither the note nor vim-lite gets it. Nothing is taken while a text
/// field other than the note's own text box has the keyboard (the colour picker's fields, EDIT-113).
fn take_digit(ui: &Ui, text: egui::Id) -> Option<usize> {
    let ctx = ui.ctx();
    // the note's own text boxes: the text, and the box of a table cell being edited (EDIT-030)
    if ctx.text_edit_focused() && !ctx.memory(|m| m.focused()).is_some_and(|f| f == text || f == crate::table_grid::TableGrid::cell_id(text)) {
        return None;
    }
    ui.input_mut(|i| {
        let mut digit = None;
        i.events.retain(|e| match e {
            egui::Event::Key { key, pressed: true, modifiers, .. } if modifiers.is_none() && key.symbol_or_name().len() == 1 && key.symbol_or_name().as_bytes()[0].is_ascii_digit() => {
                digit.get_or_insert((key.symbol_or_name().as_bytes()[0] - b'0') as usize);
                false
            }
            _ => true,
        });
        let typed = digit?.to_string();
        if let Some(at) = i.events.iter().position(|e| matches!(e, egui::Event::Text(t) if *t == typed)) {
            i.events.remove(at);
        }
        digit
    })
}

fn colour_dark(c: [u8; 3]) -> bool {
    crate::colour_tags::dark_text_on([c[0], c[1], c[2], 255])
}

/// How many preset colours a palette can have.
pub const MAX_PRESETS: usize = 8;

/// The settings row of a palette (EDIT-028): a colour picker per preset, "−" and "+" to take one
/// away or add one, and a button to go back to the defaults. True when something changed.
pub fn preset_editor(ui: &mut Ui, label: &str, colours: &mut Vec<[u8; 3]>, defaults: &[[u8; 3]]) -> bool {
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        ui.label(label);
        let mut remove = None;
        for (i, c) in colours.iter_mut().enumerate() {
            changed |= crate::clickable::pointer(egui::color_picker::color_edit_button_srgb(ui, c)).on_hover_text(format!("{label} {}: {}", i + 1, crate::colour_tags::hex(*c))).changed();
            if ui.small_button("−").on_hover_text(tr("toolbar-preset-remove")).clicked() {
                remove = Some(i);
            }
        }
        if let Some(i) = remove {
            colours.remove(i);
            changed = true;
        }
        if colours.len() < MAX_PRESETS && ui.small_button("+").on_hover_text(tr("toolbar-preset-add")).clicked() {
            colours.push(colours.last().copied().unwrap_or([128, 128, 128]));
            changed = true;
        }
        if colours.as_slice() != defaults && ui.small_button(tr("toolbar-preset-defaults")).on_hover_text(tr("toolbar-preset-defaults-tip")).clicked() {
            *colours = defaults.to_vec();
            changed = true;
        }
    });
    changed
}
