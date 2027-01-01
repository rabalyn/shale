//! The shape panel and the shape picker of the drawing editor (SHAPE-018 to SHAPE-020, SHAPE-022). The panel stands at the right of the
//! board, so the canvas is the part it does not cover. It knows the catalogue of shapes and reaches the open file only through
//! [`Document`]; the window hands both in. A click puts a shape in the middle of the visible board, a drag where it is let go.

mod card;
mod names;
#[cfg(test)]
mod names_tests;
mod person;
#[cfg(test)]
mod person_tests;
mod picker;
mod rows;
mod update;
mod update_list;
#[cfg(test)]
pub use update_list::cost;

use super::{Document, Editor};
use crate::diagram_canvas::{keep_point, UiRects};
use crate::shapes::board_file::{Ask, Edit, PlacedShape, Point, Step};
use crate::shapes::Catalogue;
use crate::virtual_list::RowHeights;
pub(super) use card::{line, text_height};
use card::{Act, Lines};
use eframe::egui::{self, Pos2, Rect, Ui, Vec2};
pub(super) use names::shown_kind;
use person::Person;
use picker::{Outcome, Picker};
use rows::{Find, Hit, Row};
use std::collections::HashMap;
use std::path::PathBuf;

/// The key of the picker in the drawing editor.
pub const PICKER_KEY: egui::Key = egui::Key::I;
/// The step between the places looked at around a device that is in the way.
const GAP: f32 = 24.0;
/// The room a new shape keeps to the ones beside it.
const CLEAR: f32 = 12.0;
/// How many of the devices in reach say where a shape can be moved to.
const NEAR: usize = 8;
/// How far around the asked place a free one is looked for, in shapes.
const RINGS: u8 = 6;

/// What the editor and the panel ask of each other, kept with the editor of one open file.
#[derive(Default)]
pub struct Requests {
    /// the panel is offered, and whether it is open: the toolbar shows its button and the key opens the picker
    pub button: Option<bool>,
    /// the button was pressed
    pub toggle: bool,
    /// the key of the picker was pressed
    pub pick: bool,
    /// "Update shapes" was chosen
    pub update: bool,
    /// why that entry of the open menu is off (SHAPE-119)
    pub update_off: Option<String>,
}

/// The catalogue as the window has it: none until it was read, and its revision.
pub type Shapes<'a> = Option<(&'a Catalogue, u64)>;

/// What the lines were made from.
#[derive(PartialEq)]
struct Made {
    revision: u64,
    changes: u64,
    board: u64,
    find: Find,
}

/// What the chips offer: what the catalogue has.
#[derive(Default)]
struct Chips {
    libraries: Vec<((crate::shapes::Origin, String), String)>,
    /// id and shown name, in the order of the names
    roles: Vec<(&'static str, String)>,
    kinds: Vec<(String, String)>,
}

#[derive(Default)]
pub struct ShapePanel {
    /// where the state is kept; none: the data folder of this device
    path: Option<PathBuf>,
    person: Person,
    /// the state as the file has it
    saved: Person,
    loaded: bool,
    writable: bool,
    /// counts every change of the state that the lines show
    changes: u64,
    find: Find,
    rows: Vec<Row>,
    made: Option<Made>,
    chips: Chips,
    heights: RowHeights,
    articles: HashMap<String, String>,
    /// why the last shape was not put in, or why the state was not kept
    message: Option<String>,
    /// the shape being dragged, and the revision it belongs to
    dragging: Option<(Hit, u64)>,
    picker: Option<Picker>,
    /// the preview of "Update shapes" (SHAPE-119), and what the menu was told about it
    update: Option<update::Preview>,
    update_asked: update::Asked,
    ask_update: bool,
    /// the command of the picker was run
    ask_pick: bool,
    /// where the controls were drawn in the last frame (used by the UI tests)
    pub ui_rects: UiRects,
    /// how often the lines were made
    #[cfg(test)]
    pub builds: u32,
}

impl ShapePanel {
    /// A panel that keeps its state in `path`.
    #[cfg(test)]
    pub fn at(path: PathBuf) -> ShapePanel {
        ShapePanel { path: Some(path), ..ShapePanel::default() }
    }

    fn load(&mut self) {
        if self.loaded {
            return;
        }
        self.loaded = true;
        self.path = self.path.take().or_else(person::state_path);
        let Some(path) = &self.path else { return };
        let read = crate::vault_state::load::<Person>(path);
        (self.person, self.writable, self.message) = (read.value, read.writable, read.problem);
        self.saved = self.person.clone();
    }

    /// Writes the state when it changed and no button of the mouse is held (the width changes in every frame of a drag).
    fn save(&mut self, ctx: &egui::Context) {
        if self.person == self.saved || ctx.input(|i| i.pointer.any_down()) {
            return;
        }
        self.saved = self.person.clone();
        let Some(path) = &self.path else { return };
        if let Err(e) = crate::vault_state::save(path, &self.person, self.writable) {
            self.message = Some(crate::i18n::tr_args("shapes-not-saved", &[("why", &e.to_string())]));
        }
    }

    /// The command of the panel: open or close it.
    pub fn toggle(&mut self) {
        self.load();
        self.person.open = !self.person.open;
    }

    /// The command of the picker: it opens with the next frame of a drawing.
    pub fn ask_picker(&mut self) {
        self.ask_pick = true;
    }

    /// The command of "Update shapes": its preview opens with the next frame of a drawing.
    pub fn ask_update(&mut self) {
        self.ask_update = true;
    }

    /// One frame, before the board is drawn into `ui`: the panel takes its part at the right. Returns a device page to open.
    pub fn show<D: Document>(&mut self, ui: &mut Ui, doc: &mut D, shapes: Shapes, dark: bool) -> Option<String> {
        self.load();
        self.ui_rects.clear();
        let owner = ui.scope_id().with("shapes");
        let asked = std::mem::take(&mut doc.editor_mut().shapes);
        if asked.toggle {
            self.person.open = !self.person.open;
        }
        doc.editor_mut().shapes.button = Some(self.person.open);
        if asked.pick || std::mem::take(&mut self.ask_pick) {
            self.open_picker(ui.ctx(), doc, owner);
        }
        if asked.update || std::mem::take(&mut self.ask_update) {
            self.open_update(ui, doc, shapes, owner);
        }
        if doc.editor().menu.is_some() {
            doc.editor_mut().shapes.update_off = self.update_off(ui.ctx(), doc, shapes);
        }
        let mut link = None;
        if self.person.open {
            link = self.side(ui, doc, shapes);
        }
        self.drag(ui.ctx(), doc, shapes, dark);
        self.picking(ui.ctx(), doc, shapes, owner);
        self.updating(ui.ctx(), doc, shapes, owner);
        self.save(ui.ctx());
        link
    }

    /// The panel itself. A narrow window leaves the board more than half of the width.
    fn side<D: Document>(&mut self, ui: &mut Ui, doc: &mut D, shapes: Shapes) -> Option<String> {
        let most = (ui.available_width() * 0.45).clamp(*person::WIDTH.start() * 0.7, *person::WIDTH.end());
        let least = person::WIDTH.start().min(most);
        let shown = egui::Panel::right(ui.scope_id().with("shape-panel")).default_size(self.person.width.min(most)).size_range(least..=most).show(ui, |ui| {
            ui.strong(crate::i18n::tr("shapes-title"));
            self.content(ui, doc, shapes)
        });
        let rect = shown.response.rect;
        self.ui_rects.push("panel", rect);
        // the width the person dragged it to, not the one a narrow window gave it
        if ui.input(|i| i.pointer.any_down()) && (rect.width() - self.person.width.min(most)).abs() > 1.0 {
            self.person.width = rect.width().clamp(*person::WIDTH.start(), *person::WIDTH.end());
        }
        shown.inner
    }

    fn content<D: Document>(&mut self, ui: &mut Ui, doc: &mut D, shapes: Shapes) -> Option<String> {
        if let Err(why) = self.offer(doc, shapes) {
            ui.label(why);
        }
        let (catalogue, revision) = shapes.filter(|_| doc.refuses(Ask::Devices).is_none())?;
        let field = ui.add(egui::TextEdit::singleline(&mut self.find.text).hint_text(crate::i18n::tr("shapes-search-hint")).desired_width(f32::INFINITY));
        self.ui_rects.push("search", field.rect);
        self.refresh(catalogue, revision, doc);
        self.chips(ui);
        if let Some(message) = &self.message {
            ui.colored_label(crate::diagram_canvas::panel_warning(ui.visuals()), message);
        }
        ui.separator();
        let acts = self.list(ui, catalogue);
        self.apply(ui.ctx(), doc, catalogue, revision, acts)
    }

    /// The shapes that can be put into the file now, or the sentence that says why there are none.
    fn offer<'a, D: Document>(&self, doc: &D, shapes: Shapes<'a>) -> Result<(&'a Catalogue, u64), String> {
        if let Some(why) = doc.refuses(Ask::Devices) {
            return Err(names::refusal(why));
        }
        let Some((catalogue, revision)) = shapes else { return Err(crate::i18n::tr("shapes-loading")) };
        if catalogue.sets.is_empty() {
            Err(crate::i18n::tr("shapes-none"))
        } else if catalogue.sets.iter().all(|s| self.person.off.contains(&rows::library_key(s))) {
            Err(crate::i18n::tr("shapes-all-off"))
        } else {
            Ok((catalogue, revision))
        }
    }

    /// Makes the lines and the chips again when the catalogue, what is typed or chosen, the state or the board changed.
    fn refresh<D: Document>(&mut self, catalogue: &Catalogue, revision: u64, doc: &D) {
        let made = Made { revision, changes: self.changes, board: doc.stamp(), find: self.find.clone() };
        if self.made.as_ref() == Some(&made) {
            return;
        }
        if self.made.as_ref().is_none_or(|m| m.revision != revision) {
            self.chips = chips_of(catalogue);
        }
        self.rows = rows::panel_rows(catalogue, &self.person, &self.find, &doc.board());
        self.made = Some(made);
        #[cfg(test)]
        {
            self.builds += 1;
        }
    }

    /// The filters by library, role and kind of port.
    fn chips(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            let libraries: Vec<(Option<(crate::shapes::Origin, String)>, &str)> = self.chips.libraries.iter().map(|(k, name)| (Some(k.clone()), name.as_str())).collect();
            chip(ui, &mut self.ui_rects, "library", &crate::i18n::tr("shapes-all-libraries"), &libraries, &mut self.find.set);
            let roles: Vec<(Option<String>, &str)> = self.chips.roles.iter().map(|(r, name)| (Some(r.to_string()), name.as_str())).collect();
            chip(ui, &mut self.ui_rects, "role", &crate::i18n::tr("shapes-all-roles"), &roles, &mut self.find.role);
            let kinds: Vec<(Option<String>, &str)> = self.chips.kinds.iter().map(|(k, name)| (Some(k.clone()), name.as_str())).collect();
            chip(ui, &mut self.ui_rects, "kind", &crate::i18n::tr("shapes-all-ports"), &kinds, &mut self.find.kind);
        });
    }

    fn list(&mut self, ui: &mut Ui, catalogue: &Catalogue) -> Vec<Act> {
        let mut lines = Lines { catalogue, person: &self.person, articles: &self.articles, rects: &mut self.ui_rects, acts: vec![] };
        let (rows, heights) = (&self.rows, &mut self.heights);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let estimate = card::head_height(ui);
            let key = |i| egui::Id::unique(rows::identity(rows, i));
            heights.show_keyed(ui, rows.len(), estimate, key, |ui, i| lines.show(ui, &rows[i]));
        });
        lines.acts
    }

    fn apply<D: Document>(&mut self, ctx: &egui::Context, doc: &mut D, catalogue: &Catalogue, revision: u64, acts: Vec<Act>) -> Option<String> {
        let mut link = None;
        for act in acts {
            match act {
                Act::Fold(key) => self.fold(&key),
                Act::Switch(key) => person::toggle(&mut self.person.off, &key),
                Act::Star(key) => person::toggle(&mut self.person.favourites, &key),
                Act::Article(key, article) => {
                    self.articles.insert(key, article);
                }
                Act::Place(hit) => {
                    let at = self.spot(ctx, doc, catalogue, hit, middle(doc.editor()));
                    self.place(ctx, doc, catalogue, hit, at);
                }
                Act::Drag(hit) => self.dragging = Some((hit, revision)),
                Act::Link(url) => link = Some(url),
            }
            self.changes += 1;
            ctx.request_repaint();
        }
        link
    }

    /// A heading under a search is always open, and a search keeps the folds as they are.
    fn fold(&mut self, key: &str) {
        if !key.starts_with("hits|") {
            person::toggle(&mut self.person.folds, key);
        }
    }

    /// Where a click or the picker puts the shape: at `at`, or beside the devices that are already there.
    fn spot<D: Document>(&self, ctx: &egui::Context, doc: &D, catalogue: &Catalogue, hit: Hit, at: Pos2) -> Pos2 {
        let Some((set, shape)) = hit.shape(catalogue) else { return at };
        let key = person::shape_key(&set.origin, shape);
        let size = doc.shape_size(ctx, shape, card::chosen_article(&self.articles, &key, shape));
        let ed = doc.editor();
        let (view, seen) = (ed.camera.view(ed.canvas), visible(ed));
        free_spot(&doc.device_boxes(), Rect::from_min_max(view.to_world(seen.min), view.to_world(seen.max)), at, size)
    }

    /// Puts the shape at `at` of the board and keeps it among the ones used last.
    fn place<D: Document>(&mut self, ctx: &egui::Context, doc: &mut D, catalogue: &Catalogue, hit: Hit, at: Pos2) {
        let Some((set, shape)) = hit.shape(catalogue) else { return };
        let key = person::shape_key(&set.origin, shape);
        let board = doc.board();
        let Some(page) = board.pages.first().map(|p| p.handle.clone()) else { return };
        let at = keep_point(at);
        let article = card::chosen_article(&self.articles, &key, shape).map(str::to_string);
        let placed = PlacedShape::of(set, shape, article);
        let step = Step { on: board.stamp, edits: vec![Edit::Place { page, shape: placed, at: Point { x: at.x, y: at.y } }] };
        let measure = doc.measure(ctx);
        match doc.apply_step(&step, &*measure) {
            Ok(()) => {
                self.message = None;
                person::used(&mut self.person.recent, key);
                self.changes += 1;
                doc.editor_mut().take_keys = true;
            }
            Err(why) => self.message = Some(names::refusal(why)),
        }
        ctx.request_repaint();
    }

    /// A dragged shape shows its name at the pointer and is put where the button is let go over the board.
    fn drag<D: Document>(&mut self, ctx: &egui::Context, doc: &mut D, shapes: Shapes, dark: bool) {
        let Some((hit, revision)) = self.dragging else { return };
        let Some((catalogue, _)) = shapes.filter(|(_, r)| *r == revision) else {
            self.dragging = None;
            return;
        };
        let (pointer, released, down) = ctx.input(|i| (i.pointer.latest_pos(), i.pointer.any_released(), i.pointer.any_down()));
        if let (Some(p), Some((_, shape))) = (pointer, hit.shape(catalogue)) {
            let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("shape-drag")));
            painter.text(p + Vec2::new(14.0, 10.0), egui::Align2::LEFT_TOP, &shape.name, crate::theme::body_font(), crate::diagram_canvas::canvas_ink(dark));
        }
        if released {
            self.dragging = None;
            let ed = doc.editor();
            if let Some(at) = pointer.filter(|p| on_board(ed, *p)).map(|p| ed.camera.view(ed.canvas).to_world(p)) {
                self.place(ctx, doc, catalogue, hit, at);
            }
        } else if !down {
            self.dragging = None;
        }
    }

    /// Opens the picker at the pointer, in the middle of the board when the pointer is elsewhere. A view without a board (a canvas
    /// shown read-only) opens it too, in the middle of the window, to say why it takes no shape.
    fn open_picker<D: Document>(&mut self, ctx: &egui::Context, doc: &D, owner: egui::Id) {
        let ed = doc.editor();
        let board = ed.canvas.is_positive();
        if !board && doc.refuses(Ask::Devices).is_none() {
            return;
        }
        let pointer = ctx.input(|i| i.pointer.latest_pos()).filter(|p| on_board(ed, *p));
        let screen = pointer.unwrap_or_else(|| if board { visible(ed).center() } else { ctx.content_rect().center() });
        let world = pointer.map_or_else(|| middle(ed), |p| ed.camera.view(ed.canvas).to_world(p));
        self.picker = Some(Picker::new(owner, screen, world));
    }

    fn picking<D: Document>(&mut self, ctx: &egui::Context, doc: &mut D, shapes: Shapes, owner: egui::Id) {
        // a picker of another file is dropped
        let Some(mut picker) = self.picker.take().filter(|p| p.owner == owner) else { return };
        let from = self.offer(doc, shapes);
        let catalogue = from.as_ref().ok().map(|(c, _)| *c);
        match picker.show(ctx, !doc.editor().keys_elsewhere, from, &self.person, &self.articles, &mut self.ui_rects) {
            Outcome::Open => self.picker = Some(picker),
            Outcome::Close => doc.editor_mut().take_keys = true,
            Outcome::Insert(hit, article) => {
                if let Some(catalogue) = catalogue {
                    if let (Some(article), Some((set, shape))) = (article, hit.shape(catalogue)) {
                        self.articles.insert(person::shape_key(&set.origin, shape), article);
                    }
                    let at = self.spot(ctx, doc, catalogue, hit, picker.world);
                    self.place(ctx, doc, catalogue, hit, at);
                }
            }
        }
    }
}

/// One filter: a list with "all" on top.
fn chip<T: PartialEq + Clone>(ui: &mut Ui, rects: &mut UiRects, name: &str, all: &str, choices: &[(Option<T>, &str)], chosen: &mut Option<T>) {
    use crate::clickable::ComboBoxPointer;
    let selected = chosen.as_ref().and_then(|c| choices.iter().find(|(k, _)| k.as_ref() == Some(c))).map_or(all, |(_, text)| *text);
    // as high as the window has room below the box, and with a bar that is seen when that is not enough
    let room = ui.ctx().content_rect().bottom() - ui.cursor().top() - 2.0 * ui.spacing().interact_size.y;
    let solid = egui::style::StyleModifier::new(|style| style.spacing.scroll = egui::style::ScrollStyle::solid());
    let combo = egui::ComboBox::from_id_salt(("shape-chip", name)).selected_text(selected).width(80.0).truncate();
    let combo = combo.height(room.max(ui.spacing().combo_height)).popup_style(solid);
    // egui sizes a new popup by the context's default for areas, which a long list would not fit in. `ComboBox` gives
    // no way to its area and the popup's own style is applied inside it, too late, so the global style is changed, and
    // only in a frame in which this list is open or may open: a change copies the whole style.
    let id = ui.make_persistent_id(egui::IdSalt::new(("shape-chip", name)));
    let may_open = ui.input(|i| i.pointer.any_click() || i.key_pressed(egui::Key::Enter) || i.key_pressed(egui::Key::Space));
    let usual = (may_open || egui::ComboBox::is_open(ui.ctx(), id)).then(|| ui.ctx().global_style().spacing.default_area_size);
    if let Some(usual) = usual {
        ui.ctx().global_style_mut(|style| style.spacing.default_area_size.y = room.max(usual.y));
    }
    let shown = combo.show_pointer(ui, |ui| {
        ui.selectable_value(chosen, None, all);
        for (key, text) in choices {
            let line = ui.selectable_label(chosen == key, *text);
            if ui.is_rect_visible(line.rect) {
                rects.push(format!("choice:{name}:{text}"), line.rect);
            }
            if line.clicked() {
                chosen.clone_from(key);
            }
        }
    });
    if let Some(usual) = usual {
        ui.ctx().global_style_mut(|style| style.spacing.default_area_size = usual);
    }
    rects.push(format!("chip:{name}"), shown.response.rect);
}

fn chips_of(catalogue: &Catalogue) -> Chips {
    let libraries = catalogue.sets.iter().map(|s| ((s.origin.clone(), s.id.clone()), s.name.clone())).collect();
    let shapes = || catalogue.sets.iter().flat_map(|s| &s.families).flat_map(|f| &f.shapes);
    let roles: std::collections::BTreeSet<&'static str> = shapes().map(|s| s.role).collect();
    let kinds: std::collections::BTreeSet<&String> = shapes().flat_map(|s| &s.ports).flat_map(|p| std::iter::once(&p.kind).chain(&p.modes)).collect();
    let mut roles: Vec<_> = roles.into_iter().map(|r| (r, names::role_name(r))).collect();
    let mut kinds: Vec<_> = kinds.into_iter().map(|k| (k.clone(), names::kind_choice(k))).collect();
    roles.sort_by_cached_key(|(_, name)| name.to_lowercase());
    kinds.sort_by_cached_key(|(_, name)| name.to_lowercase());
    Chips { libraries, roles, kinds }
}

/// The part of the canvas that the style panel does not cover.
pub(super) fn visible(ed: &Editor) -> Rect {
    let mut area = ed.canvas;
    if let Some(props) = ed.props_rect.filter(|p| p.intersects(area)) {
        area.min.x = props.max.x.min(area.max.x);
    }
    area
}

fn on_board(ed: &Editor, p: Pos2) -> bool {
    ed.canvas.contains(p) && !ed.props_rect.is_some_and(|r| r.contains(p))
}

/// The point of the board in the middle of what is visible.
fn middle(ed: &Editor) -> Pos2 {
    ed.camera.view(ed.canvas).to_world(visible(ed).center())
}

/// The middle of a new item of `size` that Enter puts (DRAW-072): right of the box `by`, else below it, else as [`free_spot`]
/// finds a place from the right of it; without a box, from the middle of the view.
pub(super) fn free_room(ed: &Editor, taken: &[Rect], by: Option<Rect>, size: Vec2) -> Pos2 {
    let seen = visible(ed);
    let view = ed.camera.view(ed.canvas);
    let seen = Rect::from_min_max(view.to_world(seen.min), view.to_world(seen.max));
    let Some(by) = by else { return free_spot(taken, seen, middle(ed), size) };
    let off = size / 2.0 + Vec2::splat(CLEAR + 1.0);
    let right = Pos2::new(by.max.x + off.x, by.center().y);
    let below = Pos2::new(by.center().x, by.max.y + off.y);
    if !is_free(taken, right, size) && is_free(taken, below, size) {
        return below;
    }
    free_spot(taken, seen, right, size)
}

/// Whether a shape of `size` with its middle at `p` keeps clear of the `taken` boxes.
fn is_free(taken: &[Rect], p: Pos2, size: Vec2) -> bool {
    let shape = Rect::from_center_size(p, size);
    !taken.iter().any(|t| {
        #[cfg(test)]
        LOOKED.with(|n| n.set(n.get() + 1));
        t.expand(CLEAR).intersects(shape)
    })
}

#[cfg(test)]
thread_local! {
    /// the boxes a free place was compared with, counted by the tests
    pub static LOOKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// `at` when a shape of `size` there keeps clear of the `taken` boxes. When `at` is on free ground, the nearest place that does;
/// when a device is at `at`, the nearest such place around it. Both only in `view`; with no free place there it is put a little aside
/// of the shape that is exactly there.
fn free_spot(taken: &[Rect], view: Rect, at: Pos2, size: Vec2) -> Pos2 {
    let free = |p: Pos2| is_free(taken, p, size);
    if free(at) {
        return at;
    }
    let fits = |p: Pos2| view.contains_rect(Rect::from_center_size(p, size)) && free(p);
    if !taken.iter().any(|t| t.contains(at)) {
        if let Some(p) = beside(taken, at, size).filter(|p| fits(*p)).min_by(|a, b| a.distance_sq(at).total_cmp(&b.distance_sq(at))) {
            return p;
        }
    }
    // right, below, left, above, then the corners
    const CELLS: [(f32, f32); 8] = [(1.0, 0.0), (0.0, 1.0), (-1.0, 0.0), (0.0, -1.0), (1.0, 1.0), (-1.0, 1.0), (1.0, -1.0), (-1.0, -1.0)];
    let step = size + Vec2::splat(GAP);
    let mut around = (1..=RINGS).flat_map(|ring| CELLS.map(|(x, y)| at + Vec2::new(x * step.x, y * step.y) * f32::from(ring)));
    around.find(|p| fits(*p)).unwrap_or_else(|| aside(taken, at))
}

/// The places near `at` where a shape of `size` stands just clear of the sides of the devices in its reach.
fn beside(taken: &[Rect], at: Pos2, size: Vec2) -> impl Iterator<Item = Pos2> {
    let reach = Rect::from_center_size(at, size * 3.0);
    let mut near: Vec<&Rect> = taken.iter().filter(|t| t.intersects(reach)).collect();
    near.sort_by(|a, b| a.distance_sq_to_pos(at).total_cmp(&b.distance_sq_to_pos(at)));
    near.truncate(NEAR);
    // one more than the room: the corner of a shape is rounded to whole points
    let off = size / 2.0 + Vec2::splat(CLEAR + 1.0);
    let xs: Vec<f32> = std::iter::once(at.x).chain(near.iter().flat_map(|t| [t.min.x - off.x, t.max.x + off.x])).collect();
    let ys: Vec<f32> = std::iter::once(at.y).chain(near.iter().flat_map(|t| [t.min.y - off.y, t.max.y + off.y])).collect();
    xs.into_iter().flat_map(move |x| ys.clone().into_iter().map(move |y| Pos2::new(x, y)))
}

fn aside(taken: &[Rect], mut at: Pos2) -> Pos2 {
    for _ in 0..=taken.len() {
        if !taken.iter().any(|t| t.center().distance(at) < GAP / 2.0) {
            break;
        }
        at += Vec2::splat(GAP);
    }
    at
}
