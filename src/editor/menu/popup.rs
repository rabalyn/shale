//! The popup of the editor's right-click menu (EDIT-321, EDIT-322). The editor [`open`]s it on the place that was clicked,
//! the app draws it once a frame with [`show`] and does the [`Pick`]; the menus of a formula, a Paperless link and a label
//! keep their entries and draw these below them with [`more_entries`].

use super::{off, Entry, Why};
use crate::format::Cmd;
use crate::i18n::tr;
use crate::keys::Action;
use crate::layout::paint_named;
use crate::note_entries::{self, lists, row, row::Columns, Item};
use crate::thesis_bar::edit::Insertion;
use eframe::egui::containers::menu::SubMenuButton;
use eframe::egui::{self, Pos2, Ui};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Where the menu was opened.
#[derive(Clone, Debug)]
pub struct Target {
    /// the id of the editor's text box
    pub editor: egui::Id,
    pub rel: PathBuf,
    /// the note as it was: an entry is done to this text or not at all
    pub text: Arc<String>,
    /// the selection, or the clicked place (bytes)
    pub sel: Range<usize>,
    /// a cell of a table drawn as a grid: there is no cursor to cut, copy or paste at
    pub grid: bool,
}

/// What a chosen entry asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    /// "Contact group…" (EDIT-484)
    Group,
    /// "Put in its people" for a line holding only a link to a group (EDIT-482)
    GroupPeople,
    Entry(Entry),
    Cut,
    Copy,
    Paste,
    SelectAll,
    CopyCode,
    Formula,
    Cite,
    Reference,
    Label,
    /// the template with this id
    Template(String),
    /// the search list of notes, of people or of a link source at the place (an owner for `open_link_list`)
    LinkList(String),
    /// the list of the link source of this owner with Download chosen (EXT-445)
    LinkDownload(String),
    /// Turn selection into note (EDIT-450)
    TurnIntoNote,
    /// Change type to: the `type:` value (EDIT-460)
    ChangeType(&'static str),
}

#[derive(Clone, Debug)]
pub struct Pick {
    pub what: What,
    pub at: Target,
}

/// The entries of Insert ▸ Template, drawn by the app (the templates are its own).
pub type Templates = Arc<dyn Fn(&mut Ui) -> Option<String> + Send + Sync>;

impl Default for Env {
    fn default() -> Self {
        Env { templates: Arc::new(|_| None), thesis: false, keys: Arc::default(), highlight: Vec::new(), font: Vec::new(), types: Arc::default(), type_off: None, group_line: false }
    }
}

/// What the menu shows that only the app knows.
#[derive(Clone)]
pub struct Env {
    /// draws Insert ▸ Template and returns the id of the one chosen
    pub templates: Templates,
    /// the thesis bar is shown for the note (EDIT-130)
    pub thesis: bool,
    pub keys: Arc<Vec<(Action, String)>>,
    pub highlight: Vec<[u8; 3]>,
    pub font: Vec<[u8; 3]>,
    /// the types of Change type: the value, its name and whether the note is of it
    pub types: Arc<Vec<(&'static str, String, bool)>>,
    /// why the type cannot be changed
    pub type_off: Option<String>,
    /// the clicked line of an attendee list holds a link to a group and nothing else (EDIT-482)
    pub group_line: bool,
}

#[derive(Clone)]
struct State {
    pos: Pos2,
    at: Target,
    /// no mouse button was down since it was opened: the release of the click that opened it does not close it
    armed: bool,
    /// the pass in which another menu drew these entries below its own
    hosted: Option<u64>,
    /// the entry under the pointer or reached by the keys, whose outcome the note shows (EDIT-327)
    hover: Option<Entry>,
    /// the first button, where the arrow keys enter the menu
    first: Option<egui::Id>,
    /// the keys are in the menu: the text gets them back when it closes
    keyboard: bool,
}

/// What the buttons drawn in a pass said of themselves.
#[derive(Clone, Copy, Default)]
struct Drawn {
    pass: u64,
    hover: Option<Entry>,
    first: Option<egui::Id>,
}

fn drawn_id() -> egui::Id {
    egui::Id::unique("editor-menu-drawn")
}

fn drawn(ctx: &egui::Context) -> Drawn {
    let pass = ctx.cumulative_pass_nr();
    ctx.data(|d| d.get_temp::<Drawn>(drawn_id())).filter(|d| d.pass == pass).unwrap_or(Drawn { pass, ..Drawn::default() })
}

/// Note a button of the menu: where the keys may go, and whether it is the one whose outcome is to be shown.
fn seen(ui: &Ui, response: &egui::Response, preview: Option<Entry>) {
    let mut now = drawn(ui.ctx());
    if response.enabled() {
        now.first = now.first.or(Some(response.id));
        if response.hovered() || response.has_focus() {
            now.hover = preview.filter(|e| super::preview::has_one(*e));
        }
    }
    ui.ctx().data_mut(|d| d.insert_temp(drawn_id(), now));
}

/// Take what the buttons of this pass said into the state, and draw again when the preview is another one.
fn sync(ctx: &egui::Context, s: &mut State) {
    let now = drawn(ctx);
    if now.hover != s.hover {
        s.hover = now.hover;
        ctx.request_repaint();
    }
    s.first = now.first.or(s.first);
}

/// The entry to preview in the editor `editor`, and the selection it would work on; only for the text the menu was
/// opened on.
pub(super) fn previewed(ctx: &egui::Context, editor: egui::Id, rel: &Path, text: &str) -> Option<(Entry, Range<usize>, Arc<String>)> {
    let s = state(ctx)?;
    let here = s.at.editor == editor && s.at.rel == rel && text == s.at.text.as_str();
    s.hover.filter(|_| here).map(|e| (e, s.at.sel, s.at.text))
}

/// The arrow keys go into the open menu of `editor`, not into its text: called before the text box sees the keys.
pub(crate) fn take_keys(ui: &mut Ui, editor: egui::Id) {
    let Some(mut s) = state(ui.ctx()).filter(|s| s.at.editor == editor) else { return };
    let Some(first) = s.first.filter(|_| ui.memory(|m| m.has_focus(editor))) else { return };
    let pressed = ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) | i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp));
    if pressed {
        ui.memory_mut(|m| m.request_focus(first));
        s.keyboard = true;
        store(ui.ctx(), Some(s));
        ui.ctx().request_repaint();
    }
}

fn state_id() -> egui::Id {
    egui::Id::unique("editor-menu")
}

fn state(ctx: &egui::Context) -> Option<State> {
    ctx.data(|d| d.get_temp::<Option<State>>(state_id()).flatten())
}

fn store(ctx: &egui::Context, s: Option<State>) {
    ctx.data_mut(|d| d.insert_temp(state_id(), s));
}

pub fn open(ctx: &egui::Context, pos: Pos2, at: Target) {
    store(ctx, Some(State { pos, at, armed: false, hosted: None, hover: None, first: None, keyboard: false }));
    ctx.request_repaint();
}

pub fn close(ctx: &egui::Context) {
    store(ctx, None);
}

/// Where the open menu was opened.
pub fn target(ctx: &egui::Context) -> Option<Target> {
    state(ctx).map(|s| s.at)
}

/// Bring `at` to the note's text `now`; false when it does not fit it any more. A save stamps the properties of a note
/// while its menu may be open: a change that lies wholly in them moves the place with the text behind them (EDIT-327).
pub(crate) fn carry(at: &mut Target, now: &str) -> bool {
    if now == at.text.as_str() {
        return true;
    }
    let head = |text: &str| text.len() - crate::editor::front_matter_extent(text).1;
    let (old, new) = (head(&at.text), head(now));
    if at.sel.start < old || at.text[old..] != now[new..] {
        return false;
    }
    at.sel = at.sel.start - old + new..at.sel.end - old + new;
    at.text = Arc::new(now.to_string());
    true
}

/// Whether `p` is on a popup, such as a submenu of these entries: a press there is not one outside the menu below.
pub fn on_popup(ctx: &egui::Context, p: Pos2) -> bool {
    ctx.layer_id_at(p).is_some_and(|l| matches!(l.order, egui::Order::Foreground | egui::Order::Tooltip))
}

fn chosen_id() -> egui::Id {
    egui::Id::unique("editor-menu-chosen")
}

fn env_id() -> egui::Id {
    egui::Id::unique("editor-menu-env")
}

/// The entries below those of the menu that is being drawn in `ui`; true when one was chosen, so that menu closes.
pub fn more_entries(ui: &mut Ui) -> bool {
    let ctx = ui.ctx().clone();
    let Some(mut s) = state(&ctx) else { return false };
    s.hosted = Some(ctx.cumulative_pass_nr());
    store(&ctx, Some(s.clone()));
    let Some(env) = ctx.data(|d| d.get_temp::<Env>(env_id())) else {
        ctx.request_repaint();
        return false;
    };
    ui.separator();
    let Some(what) = entries(ui, &s.at, &env) else { return false };
    ctx.data_mut(|d| d.insert_temp(chosen_id(), Some(Pick { what, at: s.at })));
    ctx.request_repaint();
    true
}

/// Draw the menu (once a frame, after the menus that may host its entries) and return what was chosen. It closes on a choice,
/// Escape, a press elsewhere, and when `now`, the text of the note, is no longer the text it was opened on.
pub fn show(ctx: &egui::Context, env: Env, now: Option<(&Path, egui::Id, &str)>) -> Option<Pick> {
    ctx.data_mut(|d| d.insert_temp(env_id(), env.clone()));
    let picked = ctx.data_mut(|d| d.remove_temp::<Option<Pick>>(chosen_id())).flatten();
    let mut s = state(ctx)?;
    let now = now.filter(|(rel, editor, _)| *rel == s.at.rel && *editor == s.at.editor).map(|n| n.2);
    let before = Arc::clone(&s.at.text);
    let same = now.is_some_and(|text| carry(&mut s.at, text));
    if same && !Arc::ptr_eq(&before, &s.at.text) {
        ctx.request_repaint();
    }
    let host_gone = s.hosted.is_some_and(|pass| pass != ctx.cumulative_pass_nr());
    let left = ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::WindowFocused(false))));
    if picked.is_some() || !same || host_gone || left {
        close(ctx);
        return picked.and_then(|mut p| now.is_some_and(|text| carry(&mut p.at, text)).then_some(p));
    }
    if s.hosted.is_some() {
        sync(ctx, &mut s);
        store(ctx, Some(s));
        return None;
    }
    let (down, idle) = ctx.input(|i| (i.pointer.any_down(), !i.pointer.any_down() && !i.pointer.any_released()));
    // the click that opened it is still going on
    if !s.armed && down {
        return None;
    }
    let mut open = true;
    let mut what = None;
    // The layer given to the popup is the one it is opened from, not its own: egui shows no hover text in a layer with an open
    // popup, and the reason of a greyed entry is one (EDIT-326).
    let from = ctx.read_response(s.at.editor).map_or_else(egui::LayerId::background, |r| r.layer_id);
    egui::Popup::new(state_id().with("popup"), ctx.clone(), egui::PopupAnchor::Position(s.pos), from)
        .kind(egui::PopupKind::Menu)
        .layout(egui::Layout::top_down_justified(egui::Align::LEFT))
        .gap(0.0)
        .open_bool(&mut open)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.set_min_width(200.0);
            what = entries(ui, &s.at, &env);
        });
    if what.is_some() || (!open && s.armed) {
        close(ctx);
        if s.keyboard {
            ctx.memory_mut(|m| m.request_focus(s.at.editor));
        }
    } else {
        if !s.armed && idle {
            s.armed = true;
        } else if !s.armed {
            ctx.request_repaint();
        }
        sync(ctx, &mut s);
        store(ctx, Some(s.clone()));
    }
    what.map(|what| Pick { what, at: s.at })
}

fn reason(why: Why) -> String {
    match why {
        Why::FrontMatter => tr("menu-off-front-matter"),
        Why::CodeBlock => tr("menu-off-code-block"),
        Why::Formula => tr("menu-off-formula"),
        Why::TableCell => tr("menu-off-table-cell"),
        Why::Exists => tr("menu-off-exists"),
        Why::Nothing => tr("menu-off-nothing"),
    }
}

fn hint(env: &Env, action: Option<Action>) -> String {
    note_entries::key_of(&env.keys, action)
}

fn button(ui: &mut Ui, label: String, keys: String, why: Option<String>) -> bool {
    stated(ui, egui::Button::new(label).shortcut_text(keys), why, None).clicked()
}

/// A button of the menu that is off for the reason `why`, and whose outcome `preview` the note can show.
fn stated(ui: &mut Ui, button: egui::Button, why: Option<String>, preview: Option<Entry>) -> egui::Response {
    let response = ui.add_enabled(why.is_none(), button);
    let response = match why {
        Some(why) => response.on_disabled_hover_text(why),
        None => response,
    };
    seen(ui, &response, preview);
    response
}

/// An entry of the clicked place or of the thesis: its name and what is typed for it.
fn entry(ui: &mut Ui, at: &Target, (e, name, typed): (Entry, String, &str), columns: Columns, out: &mut Option<What>) {
    let button = egui::Button::new(row::atoms(ui, name, "", (typed, ""), columns, false));
    if stated(ui, button, off(e, &at.text, at.sel.clone()).map(reason), Some(e)).clicked() {
        *out = Some(What::Entry(e));
    }
}

/// The row of an entry of the lists that does the command `cmd`: off with its reason, with its key.
fn command(ui: &mut Ui, at: &Target, env: &Env, (item, cmd, columns): (&Item, Cmd, Columns), out: &mut Option<What>) {
    let e = Entry::Cmd(cmd);
    let button = row::button(ui, &env.keys, item, item.name.clone(), "", columns);
    let response = stated(ui, button, off(e, &at.text, at.sel.clone()).map(reason), Some(e));
    row::dress(ui, &response, &item.label(&env.keys), item.picture().as_ref(), &paint_named);
    if response.clicked() {
        *out = Some(What::Entry(e));
    }
}

/// Why an entry that asks the app is off: where nothing can be put, and in a table cell when `cell_off`.
fn closed(at: &Target, cell_off: bool) -> Option<String> {
    let (a, b) = (super::Place::of(&at.text, at.sel.start), super::Place::of(&at.text, at.sel.end));
    a.closed().or_else(|| b.closed()).or_else(|| (cell_off && (a.table || b.table)).then_some(Why::TableCell)).map(reason)
}

/// The row of an entry that asks the app for `what`.
fn ask(ui: &mut Ui, at: &Target, env: &Env, (what, item, cell_off, columns): (What, &Item, bool, Columns), out: &mut Option<What>) {
    let button = row::button(ui, &env.keys, item, item.name.clone(), "", columns);
    let response = stated(ui, button, closed(at, cell_off), None);
    row::dress(ui, &response, &item.label(&env.keys), item.picture().as_ref(), &paint_named);
    if response.clicked() {
        *out = Some(what);
    }
}

/// The row of an entry of a list, whatever it does.
fn pick(ui: &mut Ui, at: &Target, env: &Env, (item, columns): (&Item, Columns), out: &mut Option<What>) {
    let table = super::Place::of(&at.text, at.sel.start).table || super::Place::of(&at.text, at.sel.end).table;
    match &item.what {
        note_entries::What::Cmd(c) => command(ui, at, env, (item, *c, columns), out),
        // a cell of a grid has no place for a list to write at: the note link goes around the words, as its key does
        note_entries::What::LinkNote if at.grid => command(ui, at, env, (item, Cmd::WikiLink, columns), out),
        note_entries::What::LinkNote => ask(ui, at, env, (What::LinkList(crate::link_assist::NOTES.into()), item, false, columns), out),
        note_entries::What::LinkPerson => ask(ui, at, env, (What::LinkList(crate::link_assist::PEOPLE.into()), item, table && at.grid, columns), out),
        note_entries::What::Source(owner) => ask(ui, at, env, (What::LinkList(owner.clone()), item, at.grid, columns), out),
        note_entries::What::Formula => ask(ui, at, env, (What::Formula, item, false, columns), out),
        note_entries::What::Insert(owner) => ask(ui, at, env, (What::LinkDownload(owner.clone()), item, at.grid, columns), out),
        note_entries::What::Group => ask(ui, at, env, (What::Group, item, table || at.grid, columns), out),
        // the templates are a list of their own
        note_entries::What::Template => {}
    }
}

/// The row that opens a list, and the list.
fn submenu(ui: &mut Ui, at: &Target, env: &Env, (sub, columns): (lists::Sub, Columns), out: &mut Option<What>) {
    let item = sub.item();
    let response = row::opener(ui, &env.keys, &item, columns, |ui| match sub {
        lists::Sub::Headings => headings(ui, at, env, out),
        lists::Sub::Lists => walk(ui, at, env, &lists::list_menu(), out),
        lists::Sub::Callouts => walk(ui, at, env, &lists::callout_menu(), out),
        lists::Sub::Highlight => walk(ui, at, env, &lists::colour_menu(false, presets(&env.highlight)), out),
        lists::Sub::Font => walk(ui, at, env, &lists::colour_menu(true, presets(&env.font)), out),
        lists::Sub::Templates => {
            let why = super::Place::of(&at.text, at.sel.start);
            let why = why.closed().or(why.table.then_some(Why::TableCell));
            if let Some(why) = why {
                ui.label(reason(why));
            } else if let Some(id) = (env.templates)(ui) {
                *out = Some(What::Template(id));
            }
        }
    });
    row::dress(ui, &response, &item.label(&env.keys), item.picture().as_ref(), &paint_named);
}

fn presets(all: &[[u8; 3]]) -> &[[u8; 3]] {
    &all[..all.len().min(crate::format_bar::MAX_PRESETS)]
}

fn walk(ui: &mut Ui, at: &Target, env: &Env, lines: &[lists::Line], out: &mut Option<What>) {
    lists::walk(ui, lines, |ui, line, columns| match line {
        lists::Line::Entry(item) => pick(ui, at, env, (item, columns), out),
        lists::Line::Sub(sub) => submenu(ui, at, env, (*sub, columns), out),
        lists::Line::Rule => {}
    });
    if out.is_some() {
        ui.close();
    }
}

fn context_label(e: Entry) -> String {
    match e {
        Entry::RowAbove => tr("menu-row-above"),
        Entry::RowBelow => tr("menu-row-below"),
        Entry::ColumnLeft => tr("menu-column-left"),
        Entry::ColumnRight => tr("menu-column-right"),
        Entry::AnotherItem => tr("menu-another-item"),
        Entry::SubItem => tr("menu-sub-item"),
        Entry::QuoteLine => tr("menu-quote-line"),
        Entry::NestedCallout => tr("menu-nested-callout"),
        Entry::HeadingSame => tr("menu-heading-same"),
        Entry::HeadingDeeper => tr("menu-heading-deeper"),
        Entry::Caption => tr("menu-caption"),
        Entry::MakeCarousel => tr("menu-make-carousel"),
        Entry::MakeAttendees => tr("menu-make-attendees"),
        _ => tr("menu-another-slide"),
    }
}

/// What is typed for an entry that fits the place (EDIT-324), for those that are Markdown and not a key of the editor.
fn context_syntax(text: &str, at: usize, e: Entry) -> String {
    let level = || super::heading_levels(text, at).0.unwrap_or(1);
    match e {
        Entry::HeadingSame => note_entries::of(Cmd::Heading(level())).syntax,
        Entry::HeadingDeeper => note_entries::of(Cmd::Heading(level() + 1)).syntax,
        Entry::QuoteLine => "> ".into(),
        Entry::NestedCallout => "> > [!note]".into(),
        Entry::MakeCarousel => "> [!carousel]".into(),
        Entry::MakeAttendees => format!("> [!{}]", crate::callout::attendees::write_word()),
        Entry::AnotherItem => "- ".into(),
        Entry::Marker(m) => Insertion::Marker(m).typed(),
        Entry::Block(b) => Insertion::Block(b).typed(),
        _ => String::new(),
    }
}

fn entries(ui: &mut Ui, at: &Target, env: &Env) -> Option<What> {
    let mut out = None;
    let context = super::context(&at.text, at.sel.start);
    let typed: Vec<String> = context.iter().map(|e| context_syntax(&at.text, at.sel.start, *e)).collect();
    let columns = Columns::new(ui, false, false, typed.iter().map(String::as_str));
    for (e, typed) in context.iter().zip(&typed) {
        entry(ui, at, (*e, context_label(*e), typed), columns, &mut out);
    }
    if env.group_line && button(ui, tr("menu-group-people"), String::new(), at.grid.then(|| tr("menu-off-grid"))) {
        out = Some(What::GroupPeople);
    }
    let code = super::Place::of(&at.text, at.sel.start).code;
    if code && button(ui, tr("menu-copy-code"), hint(env, Some(Action::NoteCopyCode)), None) {
        out = Some(What::CopyCode);
    }
    if code || env.group_line || !context.is_empty() {
        ui.separator();
    }

    let selected = !at.sel.is_empty();
    let system = |ui: &mut Ui, key: egui::Key| ui.ctx().format_shortcut(&egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, key));
    let none = (!selected).then(|| tr("menu-off-no-selection"));
    let grid = at.grid.then(|| tr("menu-off-grid"));
    for (what, label, key, why) in
        [(What::Cut, tr("menu-cut"), egui::Key::X, none.clone()), (What::Copy, tr("menu-copy"), egui::Key::C, none), (What::Paste, tr("menu-paste"), egui::Key::V, grid), (What::SelectAll, tr("menu-select-all"), egui::Key::A, None)]
    {
        let keys = system(ui, key);
        if button(ui, label, keys, why) {
            out = Some(what);
        }
    }
    ui.separator();
    let response = ui.menu_button(tr("menu-link-to"), |ui| link_to(ui, at, env, &mut out)).response;
    seen(ui, &response, None);
    let response = ui.menu_button(tr("menu-insert"), |ui| insert(ui, at, env, &mut out)).response;
    seen(ui, &response, None);
    let response = ui.menu_button(tr("menu-format"), |ui| format(ui, at, env, &mut out)).response;
    seen(ui, &response, None);
    ui.separator();
    note_entries_of_the_app(ui, at, env, &mut out);
    if out.is_some() {
        ui.close();
    }
    out
}

/// Turn selection into note and Change type to ▸ (EDIT-450, EDIT-460): what the app does with the note.
fn note_entries_of_the_app(ui: &mut Ui, at: &Target, env: &Env, out: &mut Option<What>) {
    let why = if at.grid {
        Some(tr("menu-off-grid"))
    } else if at.sel.is_empty() {
        Some(tr("menu-off-no-selection"))
    } else {
        (super::Place::of(&at.text, at.sel.start).closed() == Some(Why::FrontMatter)).then(|| reason(Why::FrontMatter))
    };
    if button(ui, tr("menu-turn-into-note"), hint(env, Some(Action::NoteTurnIntoNote)), why) {
        *out = Some(What::TurnIntoNote);
    }
    let keys = hint(env, Some(Action::NoteChangeType));
    let response = ui.add_enabled_ui(env.type_off.is_none(), |ui| {
        ui.menu_button(tr("menu-change-type"), |ui| {
            for (value, name, current) in env.types.iter() {
                if stated(ui, egui::Button::selectable(*current, name), None, None).clicked() {
                    *out = Some(What::ChangeType(value));
                }
            }
        })
        .response
    });
    let response = match &env.type_off {
        Some(why) => response.inner.on_disabled_hover_text(why),
        None if !keys.is_empty() => response.inner.on_hover_text(keys),
        None => response.inner,
    };
    seen(ui, &response, None);
}

/// Link to ▸ (EDIT-330): the list behind the toolbar's Link ▾.
fn link_to(ui: &mut Ui, at: &Target, env: &Env, out: &mut Option<What>) {
    walk(ui, at, env, &lists::link_menu(), out);
}

/// Insert ▸: the lines a heading, a list or a quote makes, then the list behind the toolbar's Insert ▾ (EDIT-331), and the thesis bar's entries.
fn insert(ui: &mut Ui, at: &Target, env: &Env, out: &mut Option<What>) {
    let mut lines = lists::insert_first();
    lines.extend(lists::insert_menu());
    walk(ui, at, env, &lines, out);
    if env.thesis {
        let name = tr("menu-thesis");
        let atoms = row::atoms(ui, name.clone(), "", ("", ""), lists::columns(ui, &lines), true);
        let response = SubMenuButton::from_button(egui::Button::new(atoms)).ui(ui, |ui| thesis(ui, at, env, out)).0;
        row::dress(ui, &response, &name, None, &paint_named);
    }
    if out.is_some() {
        ui.close();
    }
}

fn thesis(ui: &mut Ui, at: &Target, env: &Env, out: &mut Option<What>) {
    let asks = [(What::Cite, tr("menu-citation"), "[@", Action::NoteCite), (What::Reference, tr("menu-reference"), "[@", Action::NoteReference), (What::Label, tr("menu-label"), "{#", Action::NoteLabel)];
    // one column for the whole list: the markers of the thesis are longer than what is typed for the three above them
    let typed: Vec<String> = Insertion::menu().into_iter().flatten().map(Insertion::typed).chain(asks.iter().map(|a| a.2.to_string())).collect();
    let columns = Columns::new(ui, false, false, typed.iter().map(String::as_str));
    for (what, name, typed, action) in asks {
        ask(ui, at, env, (what, &Item::with_key(name, typed, action), true, columns), out);
    }
    ui.separator();
    for row in Insertion::menu() {
        match row {
            Some(row @ Insertion::Marker(m)) => entry(ui, at, (Entry::Marker(m), row.label().to_string(), &row.typed()), columns, out),
            Some(row @ Insertion::Block(b)) => entry(ui, at, (Entry::Block(b), row.label().to_string(), &row.typed()), columns, out),
            None => {
                ui.separator();
            }
        }
    }
}

/// Heading ▸ (EDIT-325): the level of the section is named and marked, its neighbours named, the others quieter.
fn headings(ui: &mut Ui, at: &Target, env: &Env, out: &mut Option<What>) {
    let (own, section) = super::heading_levels(&at.text, at.sel.start);
    lists::walk(ui, &lists::heading_menu(), |ui, line, columns| {
        let lists::Line::Entry(item) = line else { return };
        let note_entries::What::Cmd(Cmd::Heading(level)) = item.what else { return };
        let e = Entry::Cmd(Cmd::Heading(level));
        let mark = heading_mark(level, section);
        let mut text = crate::format_bar::heading_name(&if own == Some(level) { format!("✓ {}", item.name) } else { item.name.clone() }, level);
        match mark {
            Some(Mark::Section) => text = text.strong(),
            Some(_) => {}
            None if section.is_some() && level != 0 && own != Some(level) => text = text.weak(),
            None => {}
        }
        let note = match mark {
            Some(Mark::Section) => tr("menu-heading-section"),
            Some(Mark::Deeper) => tr("menu-heading-one-deeper"),
            Some(Mark::Higher) => tr("menu-heading-one-higher"),
            None => String::new(),
        };
        let why = off(e, &at.text, at.sel.clone()).filter(|w| *w != Why::Nothing).map(reason);
        let response = stated(ui, row::button(ui, &env.keys, item, text, &note, columns), why, Some(e));
        row::dress(ui, &response, &item.label(&env.keys), None, &paint_named);
        if response.clicked() {
            *out = Some(What::Entry(e));
        }
    });
    if out.is_some() {
        ui.close();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mark {
    Section,
    Deeper,
    Higher,
}

/// How the level `level` is marked in a section of the level `section`; normal text is never marked.
pub(super) fn heading_mark(level: u8, section: Option<u8>) -> Option<Mark> {
    let section = section?;
    match level {
        0 => None,
        l if l == section => Some(Mark::Section),
        l if l == section + 1 => Some(Mark::Deeper),
        l if l + 1 == section => Some(Mark::Higher),
        _ => None,
    }
}

/// Format ▸: the toolbar's inline commands, colours and alignment.
fn format(ui: &mut Ui, at: &Target, env: &Env, out: &mut Option<What>) {
    walk(ui, at, env, &lists::format_menu(), out);
}
