//! The window of a board (BOARD-007, BOARD-010, BOARD-012, BOARD-014): the strip of boards, the
//! lanes and their cards, the lane menu and the settings popover of a lane (QUERY-028). It draws
//! what it is given and says what the user asked for as [`Act`]s; the window carries them out
//! (`board/app.rs`), so the file and the view cannot disagree (BOARD-006).

use super::card::{day_text, Card};
use super::deps::Step;
use super::drag::{self, Dropped, Target, TreeDropped};
use super::file::{line_value, Board, Chip, Props};
use super::lanes::{drop_property, PRESETS};
use super::{Info, LaneView};
use crate::fonts::BoldText;
use crate::note_props::Priority;
use crate::reader::SceneCache;
use crate::search_all::query::Cache;
use crate::search_form::{self, Opts};
use crate::search_sources::Prefixes;
use crate::theme;
use crate::vault::Vault;
use eframe::egui::{self, Align, Color32, CornerRadius, Id, Key, LayerId, Layout, Margin, Modifiers, Order, Popup, PopupCloseBehavior, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2};
use std::path::{Path, PathBuf};

/// The width of a lane (points).
const LANE_WIDTH: f32 = 280.0;
/// The height of the picture of a drawing on its card.
const THUMB_HEIGHT: f32 = 90.0;
/// How many tags a card shows before "+n".
const MAX_TAGS: usize = 3;

/// How close to the edge of a lane or of the board (points) a dragged card makes it scroll (BOARD-034).
const EDGE: f32 = 56.0;
/// How fast the scroll is at the very edge (points per second), growing from zero at `EDGE` away from it.
const EDGE_SPEED: f32 = 900.0;

/// What the user asked for in this frame.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    /// show another board
    Switch(PathBuf),
    /// make a board note with a starter lane and show it
    NewBoard,
    /// open the board's note in the editor, in a tab
    EditFile,
    /// the export dialog of the board: a PDF of the board and its notes (BOARD-030)
    ExportPdf,
    AddLane,
    /// a lane from the preset of that place in `lanes::PRESETS` (BOARD-029)
    AddPreset(usize),
    RemoveLane(usize),
    RenameLane(usize, String),
    /// move lane `from` to the place `to`
    MoveLane(usize, usize),
    SetQuery(usize, String),
    SetSort(usize, String),
    SetDrop(usize, String),
    SetDone(usize, bool),
    /// `cards: shared` on lane `i` (BOARD-047)
    SetShared(usize, bool),
    /// `cards: every-lane` on or off
    SetEveryLane(bool),
    /// the chips of the cards
    SetShows(Vec<Chip>),
    /// select the card (arrow keys)
    Select(PathBuf),
    /// select the card and open its peek next to `Rect` (BOARD-012)
    Peek(PathBuf, Rect),
    /// open the card's note in a tab (BOARD-014)
    OpenTab(PathBuf),
    /// a card was dropped on a lane (BOARD-019 to BOARD-022)
    Drop(Dropped),
    /// `blocker` blocks `waiting`: the handle of a card was dragged onto another (BOARD-045)
    Block {
        blocker: PathBuf,
        waiting: PathBuf,
    },
    /// `blocker` does not block `waiting` any more (the card's menu, BOARD-046)
    Unblock {
        blocker: PathBuf,
        waiting: PathBuf,
    },
    /// the peek of the card with the field of "+ Add blocker" (or, with `true`, "+ Add blocked card") open (BOARD-046)
    AddBlock(PathBuf, Rect, bool),
    /// a note, drawing or folder of the file list was dropped on the board (BOARD-035 to BOARD-037)
    TreeDrop(TreeDropped),
    /// the Advanced switch of the form is a setting (QUERY-026)
    SaveSettings,
}

/// Where a lane and its cards were drawn in this frame, to find what a dragged card is over.
struct Place {
    lane: Rect,
    /// the part of the lane that shows its cards: a card beyond it is scrolled out of view
    body: Rect,
    cards: Vec<Rect>,
}

/// An arrow from a card to the card that waits for it (BOARD-025), in screen space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Arrow {
    pub from: Pos2,
    pub to: Pos2,
    /// both cards are one above the other: the arrow runs down this x, beside the cards between
    pub beside: Option<f32>,
}

/// How far an arrow between cards of one column runs outside their edge.
const BESIDE: f32 = 6.0;

/// Where an arrow meets the card `card` that is drawn in a lane whose cards show in `body`, when
/// the other end is at `toward`: on the side of the card that faces it, the right one for a card
/// in the same column. A card that is scrolled out of the lane is met at the edge of the body,
/// where it went out.
fn anchor(body: Rect, card: Rect, toward: Pos2) -> Pos2 {
    let y = card.center().y.clamp(body.top(), body.bottom());
    Pos2::new(if toward.x < card.left() { card.left() } else { card.right() }, y)
}

/// The arrow between two cards, `from` the one that is waited for `to` the one that waits.
fn arrow(from: (Rect, Rect), to: (Rect, Rect)) -> Arrow {
    let ((from_body, from), (to_body, to)) = (from, to);
    let beside = (from.left() < to.right() && to.left() < from.right()).then(|| from.right().max(to.right()) + BESIDE);
    Arrow { from: anchor(from_body, from, to.center()), to: anchor(to_body, to, from.center()), beside }
}

/// The arrows of the selected card: from each of its blockers to it, and from it to each card that
/// names it as a blocker, as far as they are cards of the board. None without a selection.
fn arrows(places: &[Place], data: &Data) -> Vec<Arrow> {
    let Some(selected) = data.selected else { return Vec::new() };
    let find = |rel: &Path| data.lanes.iter().enumerate().find_map(|(l, lane)| lane.cards.iter().position(|c| c.rel == rel).map(|c| (l, c)));
    let at = |(l, c): (usize, usize)| places.get(l).and_then(|p| p.cards.get(c).map(|r| (p.body, *r)));
    let Some(((sel_body, sel), card)) = find(selected).and_then(|(l, c)| Some((at((l, c))?, &data.lanes[l].cards[c]))) else { return Vec::new() };
    let others = |list: &[PathBuf]| list.iter().filter(|r| r.as_path() != selected).filter_map(|r| find(r).and_then(at)).collect::<Vec<_>>();
    let mut out = Vec::new();
    for other in others(&card.dep.blockers) {
        out.push(arrow(other, (sel_body, sel)));
    }
    for other in others(&card.dep.dependants) {
        out.push(arrow((sel_body, sel), other));
    }
    out
}

fn paint_arrow(ui: &Ui, a: Arrow) {
    let color = theme::palette().accent;
    let painter = ui.painter();
    let back = match a.beside {
        Some(x) => {
            let corners = [Pos2::new(x, a.from.y), Pos2::new(x, a.to.y)];
            painter.line_segment([a.from, corners[0]], Stroke::new(1.5, color));
            painter.line_segment(corners, Stroke::new(1.5, color));
            painter.line_segment([corners[1], a.to], Stroke::new(1.5, color));
            Vec2::X
        }
        None => {
            painter.line_segment([a.from, a.to], Stroke::new(1.5, color));
            (a.from - a.to).normalized()
        }
    };
    for angle in [0.45_f32, -0.45] {
        let (s, c) = angle.sin_cos();
        let side = Vec2::new(back.x * c - back.y * s, back.x * s + back.y * c);
        painter.line_segment([a.to, a.to + side * 9.0], Stroke::new(1.5, color));
    }
}

/// The lane and the place among its cards that the pointer at `pos` is over: the number of cards
/// whose middle is above it.
fn target(places: &[Place], pos: Pos2) -> Option<(usize, usize)> {
    let (i, p) = places.iter().enumerate().find(|(_, p)| p.lane.contains(pos))?;
    Some((i, p.cards.iter().filter(|r| r.center().y < pos.y).count()))
}

/// The settings popover of one lane (QUERY-028): the form edits copies of the lane's lines.
pub struct Settings {
    pub lane: usize,
    form: search_form::State,
    cache: Cache,
    query: String,
    sort: String,
    drop: String,
    /// what the lane's lines were when they were last taken over or written, as the file says them
    /// ([`line_value`]): a different text in the file is a hand edit, which the popover shows
    seen: (String, String, String),
    /// the time (of the egui clock) of the last typing that is not written yet (QUERY-028)
    pending: Option<f64>,
}

/// How long the typing in the popover pauses before it is written to the board (QUERY-028), seconds.
const DEBOUNCE: f64 = 0.5;

impl Settings {
    fn new(lane: usize, v: &LaneView) -> Settings {
        let mut form = search_form::State::default();
        form.focus();
        Settings { lane, form, cache: Cache::for_lane(), query: v.query.clone(), sort: v.sort.clone(), drop: v.drop.clone(), seen: (line_value(&v.query), line_value(&v.sort), line_value(&v.drop)), pending: None }
    }

    /// The text of the file changed by hand while the popover was open. Not while there is typing
    /// that is not written yet: what the user typed is never replaced (QUERY-028).
    fn follow(&mut self, v: &LaneView) {
        if self.pending.is_some() {
            return;
        }
        let now = (line_value(&v.query), line_value(&v.sort), line_value(&v.drop));
        if now != self.seen {
            (self.query, self.sort, self.drop) = now.clone();
            self.seen = now;
        }
    }

    /// The three boxes as they are typed (tests).
    #[cfg(test)]
    pub(super) fn typed(&self) -> (&str, &str, &str) {
        (&self.query, &self.sort, &self.drop)
    }

    /// The lines that differ from what the file says, as acts, and the typing is written.
    fn flush(&mut self) -> Vec<Act> {
        self.pending = None;
        let now = (line_value(&self.query), line_value(&self.sort), line_value(&self.drop));
        let mut acts = Vec::new();
        if now.0 != self.seen.0 {
            acts.push(Act::SetQuery(self.lane, self.query.clone()));
        }
        if now.1 != self.seen.1 {
            acts.push(Act::SetSort(self.lane, self.sort.clone()));
        }
        if now.2 != self.seen.2 {
            acts.push(Act::SetDrop(self.lane, self.drop.clone()));
        }
        self.seen = now;
        acts
    }
}

/// What the view keeps between frames.
#[derive(Default)]
pub struct State {
    pub settings: Option<Settings>,
    /// the lane that is being renamed, with the text so far
    rename: Option<(usize, String)>,
    /// the name is selected when its field first shows, so that typing replaces it
    rename_fresh: bool,
    /// the selected card is scrolled into view when it is next drawn
    reveal: bool,
    /// the lane that is asked about deleting: its place and name
    confirm: Option<(usize, String)>,
    /// the popover is to be opened for this lane in this frame (a double click on the heading)
    open_settings: Option<usize>,
    /// the card that is being dragged and the lane it was taken from (BOARD-019)
    drag: Option<(PathBuf, usize)>,
    /// where the dragged card would land now: the lane and the place among its cards
    pub(crate) over: Option<(usize, usize)>,
    /// the card whose link handle is dragged: the blocker that is being connected (BOARD-045)
    connect: Option<PathBuf>,
    /// the card the link is over now
    pub(crate) connect_over: Option<PathBuf>,
    /// where the handle of the selected card was drawn in this frame
    pub(crate) handle: Option<Rect>,
    /// where the lanes were drawn in this frame
    places: Vec<Place>,
    /// the arrows drawn in this frame (BOARD-025)
    pub(crate) arrows: Vec<Arrow>,
    /// the scroll of the lanes and of the board as they were drawn, to move them on while a card is dragged (BOARD-034)
    pub(crate) lane_offsets: Vec<f32>,
    pub(crate) board_offset: f32,
    /// the part of the window the lanes scroll in
    pub(crate) board_view: Option<Rect>,
    /// how far the drag scrolls in the next frame
    auto: AutoScroll,
    /// where the "+ Add lane" button was drawn (a folder dropped on it makes a lane, BOARD-037)
    add_lane: Option<Rect>,
    /// the frame in which a drag from the file list was over the board, which then owns it (BOARD-035)
    tree_claim: Option<u64>,
}

/// The scroll a dragged card at the edge asks for (BOARD-034).
#[derive(Default, Clone, Copy, Debug, PartialEq)]
struct AutoScroll {
    /// the board to the right (negative: left), points
    board: f32,
    /// a lane and how far it scrolls down (negative: up), points
    lane: Option<(usize, f32)>,
}

/// How far into the edge zone of the span `lo..hi` the position `at` is: from -1 (at or beyond the low edge)
/// to 1 (at or beyond the high edge), growing towards the edge, zero further than `EDGE` from both.
fn edge_pull(at: f32, lo: f32, hi: f32) -> f32 {
    let ramp = |d: f32| ((EDGE - d) / EDGE).clamp(0.0, 1.0);
    if at - lo < hi - at {
        -ramp(at - lo)
    } else {
        ramp(hi - at)
    }
}

impl State {
    /// Open the settings popover of lane `i` (the ⋯ menu and a double click on the heading).
    pub fn open_settings(&mut self, i: usize) {
        self.open_settings = Some(i);
    }

    /// Start renaming lane `i`.
    pub fn rename(&mut self, i: usize, name: &str) {
        self.rename = Some((i, name.to_string()));
        self.rename_fresh = true;
    }

    /// Is a card being dragged? Esc then cancels the drag and nothing else.
    pub fn dragging(&self) -> bool {
        self.drag.is_some() || self.connect.is_some()
    }

    /// Is a drag from the file list over the board in this frame? The window then leaves the drag to the board.
    pub fn claims_tree_drag(&self, ctx: &egui::Context) -> bool {
        self.tree_claim == Some(ctx.cumulative_frame_nr())
    }

    /// A card was selected with the keys: show it.
    pub fn reveal(&mut self) {
        self.reveal = true;
    }
}

/// What the view reads of the window.
pub struct Env<'a> {
    pub vault: &'a Vault,
    /// the search worker, for the vocabulary of the form (QUERY-030)
    pub worker: &'a mut crate::search_all::SearchWorker,
    pub scenes: &'a mut SceneCache,
    pub dark: bool,
    /// the Advanced switch of the form (QUERY-026)
    pub advanced: &'a mut bool,
}

/// What the view draws.
pub struct Data<'a> {
    pub boards: &'a [Info],
    pub current: Option<&'a Path>,
    pub props: &'a Props,
    pub lanes: &'a [LaneView],
    pub selected: Option<&'a Path>,
    /// the arrow keys and Enter move and open the selection: nothing else has the keyboard
    pub keys: bool,
}

/// Draw the board view; the answer is what was asked for.
pub fn show(ui: &mut Ui, st: &mut State, data: &Data, env: &mut Env) -> Vec<Act> {
    let mut acts = Vec::new();
    strip(ui, st, data, &mut acts);
    ui.add_space(4.0);
    if data.current.is_none() {
        ui.add_space(24.0);
        ui.vertical_centered(|ui| {
            ui.label(RichText::new("No board in this vault yet").heading().color(theme::palette().text));
            ui.add_space(6.0);
            theme::hint(ui, "A board is a note with `type: board` in its front matter. Its lanes are made from queries.");
            if ui.button("New board").clicked() {
                acts.push(Act::NewBoard);
            }
        });
        return acts;
    }
    if data.keys {
        keys(ui, st, data, &mut acts);
    }
    if let Some(i) = st.open_settings.take() {
        if let Some(l) = data.lanes.get(i) {
            st.settings = Some(Settings::new(i, l));
        }
    }
    let height = ui.available_height();
    st.places.clear();
    st.handle = None;
    st.lane_offsets.resize(data.lanes.len(), 0.0);
    let mut area = egui::ScrollArea::horizontal().id_salt("board-lanes").auto_shrink([false, false]);
    if st.auto.board != 0.0 {
        area = area.horizontal_scroll_offset((st.board_offset + st.auto.board).max(0.0));
    }
    let scrolled = area.show(ui, |ui| {
        ui.horizontal_top(|ui| {
            for (i, lane) in data.lanes.iter().enumerate() {
                ui.allocate_ui_with_layout(Vec2::new(LANE_WIDTH, height - 14.0), Layout::top_down(Align::Min), |ui| lane_ui(ui, i, lane, st, data, env, &mut acts));
                ui.add_space(6.0);
            }
        });
    });
    st.board_offset = scrolled.state.clamped_offset().x;
    st.board_view = Some(scrolled.inner_rect);
    st.auto = AutoScroll::default();
    st.arrows = arrows(&st.places, data);
    for a in &st.arrows {
        paint_arrow(ui, *a);
    }
    drag_end(ui, st, data, &mut acts);
    connect_end(ui, st, data, &mut acts);
    tree_drag_end(ui, st, data, env, &mut acts);
    confirm_delete(ui.ctx(), st, &mut acts);
    acts
}

/// The scroll of the next frame for a card dragged to `pos` (BOARD-034): the lane under it scrolls up or down near
/// the top or bottom of its cards, the board left or right near the sides of the window, the faster the closer.
fn auto_scroll(st: &State, pos: Pos2, dt: f32) -> AutoScroll {
    let step = EDGE_SPEED * dt.clamp(0.0, 0.1);
    let mut auto = AutoScroll::default();
    let Some(view) = st.board_view else { return auto };
    if pos.y >= view.top() && pos.y <= view.bottom() {
        auto.board = edge_pull(pos.x, view.left(), view.right()) * step;
        if let Some((i, p)) = st.places.iter().enumerate().find(|(_, p)| p.lane.contains(pos)) {
            let dy = edge_pull(pos.y, p.body.top(), p.body.bottom()) * step;
            auto.lane = (dy != 0.0).then_some((i, dy));
        }
    }
    auto
}

/// While a card is dragged: the lane and the place it would land in are marked and a ghost of the card
/// follows the pointer. Letting go on a lane drops the card there, Esc and letting go elsewhere do
/// nothing (BOARD-019).
fn drag_end(ui: &Ui, st: &mut State, data: &Data, acts: &mut Vec<Act>) {
    let Some((rel, from)) = st.drag.clone() else {
        st.over = None;
        return;
    };
    if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        st.drag = None;
        st.over = None;
        return;
    }
    let pos = ui.input(|i| i.pointer.interact_pos());
    st.over = pos.and_then(|p| target(&st.places, p));
    st.auto = pos.map_or_else(AutoScroll::default, |p| auto_scroll(st, p, ui.input(|i| i.stable_dt)));
    if st.auto != AutoScroll::default() {
        ui.ctx().request_repaint();
    }
    let ctx = ui.ctx();
    ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
    let pal = theme::palette();
    let painter = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::unique("board-drag")));
    if let Some((to, index)) = st.over {
        mark(&painter, &st.places[to], index);
    }
    if let (Some(p), Some(card)) = (pos, data.lanes.get(from).and_then(|l| l.cards.iter().find(|c| c.rel == rel))) {
        let galley = painter.layout_no_wrap(card.title.clone(), theme::body_font(), pal.text_strong);
        let rect = Rect::from_min_size(p + Vec2::new(12.0, 8.0), galley.size() + Vec2::new(16.0, 10.0));
        painter.rect(rect, CornerRadius::same(6), pal.bg_primary.gamma_multiply(0.9), Stroke::new(1.0, pal.accent), egui::StrokeKind::Inside);
        painter.galley(rect.min + Vec2::new(8.0, 5.0), galley, pal.text_strong);
    }
    if ui.input(|i| i.pointer.any_released()) {
        if let Some((to, index)) = st.over {
            acts.push(Act::Drop(Dropped { card: rel, from, to, index }));
        }
        st.drag = None;
        st.over = None;
    }
}

/// Where the card `rel` was drawn in this frame.
fn card_rect(places: &[Place], data: &Data, rel: &Path) -> Option<Rect> {
    places.iter().zip(data.lanes).find_map(|(p, lane)| lane.cards.iter().position(|c| c.rel == rel).and_then(|c| p.cards.get(c).copied()))
}

/// The card under `pos` that shows its cards there (a card scrolled out of its lane is not).
fn card_at(places: &[Place], data: &Data, pos: Pos2) -> Option<PathBuf> {
    places.iter().zip(data.lanes).find(|(p, _)| p.body.contains(pos)).and_then(|(p, lane)| p.cards.iter().position(|r| r.contains(pos)).and_then(|c| lane.cards.get(c)).map(|c| c.rel.clone()))
}

/// While a link is dragged from the handle of the selected card (BOARD-045): an arrow runs from the
/// card to the pointer, and a hint says what letting go makes, "A blocks B". Letting go on another
/// card makes that card wait for this one; Esc, and letting go anywhere else, do nothing.
fn connect_end(ui: &Ui, st: &mut State, data: &Data, acts: &mut Vec<Act>) {
    let Some(from) = st.connect.clone() else {
        st.connect_over = None;
        return;
    };
    if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        st.connect = None;
        st.connect_over = None;
        return;
    }
    let pos = ui.input(|i| i.pointer.interact_pos());
    st.connect_over = pos.and_then(|p| card_at(&st.places, data, p));
    let title = |rel: &Path| data.lanes.iter().flat_map(|l| &l.cards).find(|c| c.rel == rel).map(|c| c.title.clone()).unwrap_or_default();
    let ctx = ui.ctx();
    ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
    let pal = theme::palette();
    let painter = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::unique("board-connect")));
    if let (Some(p), Some(rect)) = (pos, card_rect(&st.places, data, &from)) {
        let start = Pos2::new(if p.x < rect.center().x { rect.left() } else { rect.right() }, rect.center().y);
        let end = match st.connect_over.as_ref().and_then(|o| card_rect(&st.places, data, o)) {
            Some(target) => Pos2::new(if p.x < target.center().x { target.left() } else { target.right() }, target.center().y),
            None => p,
        };
        let (back, line) = ((start - end).normalized(), Stroke::new(2.0, pal.accent));
        painter.line_segment([start, end], line);
        for angle in [0.45_f32, -0.45] {
            let (sin, cos) = angle.sin_cos();
            painter.line_segment([end, end + Vec2::new(back.x * cos - back.y * sin, back.x * sin + back.y * cos) * 10.0], line);
        }
        let text = match st.connect_over.as_ref() {
            Some(o) if *o == from => format!("{} cannot block itself", title(&from)),
            Some(o) => format!("{} blocks {}", title(&from), title(o)),
            None => format!("{} blocks …", title(&from)),
        };
        let galley = painter.layout_no_wrap(text, theme::body_font(), pal.text_strong);
        let hint = Rect::from_min_size(p + Vec2::new(14.0, 10.0), galley.size() + Vec2::new(16.0, 10.0));
        painter.rect(hint, CornerRadius::same(6), pal.bg_primary.gamma_multiply(0.95), Stroke::new(1.0, pal.accent), egui::StrokeKind::Inside);
        painter.galley(hint.min + Vec2::new(8.0, 5.0), galley, pal.text_strong);
    }
    if ui.input(|i| i.pointer.any_released()) {
        if let Some(waiting) = st.connect_over.take().filter(|o| *o != from) {
            acts.push(Act::Block { blocker: from, waiting });
        }
        st.connect = None;
    }
}

/// The lane that a drag is over is outlined and a line marks the place among its cards.
fn mark(painter: &egui::Painter, place: &Place, index: usize) {
    let pal = theme::palette();
    painter.rect_stroke(place.lane, CornerRadius::same(8), Stroke::new(2.0, pal.accent), egui::StrokeKind::Inside);
    let y = match (place.cards.get(index), place.cards.last()) {
        (Some(r), _) => r.top() - 2.0,
        (None, Some(r)) => r.bottom() + 2.0,
        (None, None) => place.lane.top() + 44.0,
    };
    painter.line_segment([Pos2::new(place.lane.left() + 10.0, y), Pos2::new(place.lane.right() - 10.0, y)], Stroke::new(3.0, pal.accent));
}

/// What a drag from the file list is over: a lane and the place among its cards, or the empty part of
/// the board and the "+ Add lane" button (BOARD-035). None outside the board.
fn tree_target(st: &State, pos: Pos2) -> Option<Target> {
    if let Some((lane, index)) = target(&st.places, pos) {
        return Some(Target::Lane { lane, index });
    }
    (st.board_view.is_some_and(|r| r.contains(pos)) || st.add_lane.is_some_and(|r| r.contains(pos))).then_some(Target::NewLane)
}

/// While a note, a drawing or a folder of the file list is dragged over the board (BOARD-035 to
/// BOARD-037): the lane and the place, or the empty board, are marked and a text at the pointer says
/// what the drop does. The board then owns the drag: letting go carries it out, Esc cancels it.
/// Outside the board the drag is the file list's own (a move into a folder).
fn tree_drag_end(ui: &Ui, st: &mut State, data: &Data, env: &Env, acts: &mut Vec<Act>) {
    let ctx = ui.ctx();
    let Some(path) = egui::DragAndDrop::payload::<crate::panels::TreeDrag>(ctx).map(|d| d.0.clone()) else { return };
    if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        egui::DragAndDrop::clear_payload(ctx);
        return;
    }
    let Some(pos) = ui.input(|i| i.pointer.latest_pos()) else { return };
    let (Some(target), Some(board_rel)) = (tree_target(st, pos), data.current) else { return };
    st.tree_claim = Some(ctx.cumulative_frame_nr());
    let board = Board::parse(env.vault.notes.get(board_rel).map(|n| n.text.as_str()).unwrap_or_default());
    let verdict = drag::tree(env.vault, board_rel, &board, data.lanes, &path, &target);
    let pal = theme::palette();
    let painter = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::unique("board-tree-drag")));
    match (&target, &verdict.todo) {
        (Target::Lane { lane, index }, Some(_)) => mark(&painter, &st.places[*lane], *index),
        (Target::NewLane, Some(_)) => {
            if let Some(r) = st.add_lane.filter(|r| r.contains(pos)).or(st.board_view) {
                painter.rect_stroke(r, CornerRadius::same(6), Stroke::new(2.0, pal.accent), egui::StrokeKind::Inside);
            }
        }
        _ => {}
    }
    let galley = painter.layout_no_wrap(verdict.hint, theme::body_font(), pal.text_strong);
    let rect = Rect::from_min_size(pos + Vec2::new(16.0, 12.0), galley.size() + Vec2::new(16.0, 10.0));
    painter.rect(rect, CornerRadius::same(6), pal.bg_secondary, Stroke::new(1.0, pal.border), egui::StrokeKind::Inside);
    painter.galley(rect.min + Vec2::new(8.0, 5.0), galley, pal.text_strong);
    st.auto = auto_scroll(st, pos, ui.input(|i| i.stable_dt));
    ctx.request_repaint();
    if ui.input(|i| i.pointer.any_released()) {
        egui::DragAndDrop::clear_payload(ctx);
        if verdict.todo.is_some() {
            acts.push(Act::TreeDrop(TreeDropped { path, target }));
        }
    }
}

/// The question before a lane is deleted: its lines go with it.
fn confirm_delete(ctx: &egui::Context, st: &mut State, acts: &mut Vec<Act>) {
    let Some((i, name)) = st.confirm.clone() else { return };
    let mut keep = true;
    let resp = crate::dialog::Dialog::new("board-delete-lane", "Delete lane?").width(400.0).show(ctx, |ui| {
        theme::paragraph(ui, format!("The lane “{name}” is taken out of the board's note, with its query and its pinned cards. The notes of the cards are not changed."));
        ui.horizontal(|ui| {
            if ui.button(RichText::new("Delete lane").color(theme::palette().link_missing)).clicked() {
                acts.push(Act::RemoveLane(i));
                keep = false;
            }
            if ui.button("Cancel").clicked() {
                keep = false;
            }
        });
    });
    if resp.should_close() || !keep {
        st.confirm = None;
    }
}

/// The boards of the vault in a row, the new-board button and the buttons of the board itself
/// (BOARD-007). What does not fit goes on to another row.
fn strip(ui: &mut Ui, st: &mut State, data: &Data, acts: &mut Vec<Act>) {
    st.add_lane = None;
    ui.horizontal_wrapped(|ui| {
        egui::ScrollArea::horizontal().id_salt("board-strip").max_width((ui.available_width() - 190.0).max(100.0)).show(ui, |ui| {
            ui.horizontal(|ui| {
                for b in data.boards {
                    let here = data.current == Some(b.rel.as_path());
                    if ui.selectable_label(here, &b.title).on_hover_text(b.rel.to_string_lossy()).clicked() && !here {
                        acts.push(Act::Switch(b.rel.clone()));
                    }
                }
            });
        });
        if ui.button("+ New board").on_hover_text("A note with type: board and one lane").clicked() {
            acts.push(Act::NewBoard);
        }
        if data.current.is_some() {
            board_buttons(ui, st, data, acts);
        }
    });
}

/// The buttons of the board itself, in the order they are seen from the left.
#[derive(Clone, Copy)]
enum Tool {
    ExportPdf,
    EditFile,
    AddLane,
    Preset,
    Board,
}

impl Tool {
    const ALL: [Tool; 5] = [Tool::ExportPdf, Tool::EditFile, Tool::AddLane, Tool::Preset, Tool::Board];

    fn text(self) -> &'static str {
        match self {
            Tool::ExportPdf => "Export PDF…",
            Tool::EditFile => "Edit file",
            Tool::AddLane => "+ Add lane",
            Tool::Preset => "▾",
            Tool::Board => "Board",
        }
    }
}

/// The space at the right of the buttons of the board.
const TOOLS_END: f32 = 8.0;

/// The buttons at the right end of the row when all fit there, else in the next free places of the wrapping row.
fn board_buttons(ui: &mut Ui, st: &mut State, data: &Data, acts: &mut Vec<Act>) {
    let wide = |ui: &Ui, t: Tool| {
        let text = egui::WidgetText::from(t.text()).into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Button);
        (text.size().x + 2.0 * ui.spacing().button_padding.x).max(ui.spacing().interact_size.x)
    };
    let need: f32 = Tool::ALL.iter().map(|&t| wide(ui, t) + ui.spacing().item_spacing.x).sum::<f32>() + TOOLS_END;
    let room = ui.available_size_before_wrap().x;
    if room >= need {
        let size = Vec2::new(room, ui.spacing().interact_size.y);
        ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), |ui| {
            ui.add_space(TOOLS_END);
            Tool::ALL.into_iter().rev().for_each(|t| board_button(ui, t, st, data, acts));
        });
    } else {
        Tool::ALL.into_iter().for_each(|t| board_button(ui, t, st, data, acts));
    }
}

fn board_button(ui: &mut Ui, tool: Tool, st: &mut State, data: &Data, acts: &mut Vec<Act>) {
    match tool {
        Tool::Board => {
            ui.menu_button(tool.text(), |ui| board_menu(ui, data, acts));
        }
        Tool::Preset => {
            ui.menu_button(tool.text(), |ui| {
                for (n, preset) in PRESETS.iter().enumerate() {
                    if ui.button(preset.name).on_hover_text(format!("A lane with query: {} and sort: {}", preset.query, preset.sort)).clicked() {
                        acts.push(Act::AddPreset(n));
                        ui.close();
                    }
                }
            })
            .response
            .on_hover_text("Add a lane from a preset");
        }
        Tool::AddLane => {
            let add = ui.button(tool.text()).on_hover_text("A lane at the end of the board; set its query with its ⋯ menu (drop a folder of the file list here for a lane of its notes)");
            st.add_lane = Some(add.rect);
            if add.clicked() {
                acts.push(Act::AddLane);
            }
        }
        Tool::EditFile => {
            if ui.button(tool.text()).on_hover_text("Open the note of the board in a tab").clicked() {
                acts.push(Act::EditFile);
            }
        }
        Tool::ExportPdf => {
            if ui.button(tool.text()).on_hover_text("The board on landscape pages, then the notes of its cards").clicked() {
                acts.push(Act::ExportPdf);
            }
        }
    }
}

/// The settings of the board in its **Board** menu.
fn board_menu(ui: &mut Ui, data: &Data, acts: &mut Vec<Act>) {
    let mut every = data.props.every_lane;
    if crate::clickable::pointer(ui.checkbox(&mut every, "A card in every lane it matches")).on_hover_text("cards: every-lane. Off: a card is in the first lane that matches it").changed() {
        acts.push(Act::SetEveryLane(every));
    }
    ui.separator();
    ui.label(RichText::new("Cards show").color(theme::palette().muted));
    for chip in Chip::ALL {
        let mut on = data.props.shows.contains(&chip);
        if crate::clickable::pointer(ui.checkbox(&mut on, chip.word())).changed() {
            let mut shows = data.props.shows.clone();
            shows.retain(|c| *c != chip);
            if on {
                shows.push(chip);
            }
            shows.sort_by_key(|c| Chip::ALL.iter().position(|a| a == c));
            acts.push(Act::SetShows(shows));
        }
    }
}

/// The arrow keys move the selection between the cards, Enter opens the selected one (BOARD-014).
fn keys(ui: &Ui, st: &mut State, data: &Data, acts: &mut Vec<Act>) {
    // only the bare keys: Alt+arrows are back / forward and the keys of BOARD-033, which are no selection moves
    let (down, up, left, right, enter) = ui.input(|i| {
        let bare = |k| i.events.iter().any(|e| matches!(e, egui::Event::Key { key, pressed: true, modifiers, .. } if *key == k && modifiers.is_none()));
        (bare(Key::ArrowDown), bare(Key::ArrowUp), bare(Key::ArrowLeft), bare(Key::ArrowRight), i.key_pressed(Key::Enter))
    });
    let at = data.selected.and_then(|s| data.lanes.iter().enumerate().find_map(|(l, lane)| lane.cards.iter().position(|c| c.rel == s).map(|c| (l, c))));
    if enter {
        if let Some(rel) = data.selected {
            acts.push(Act::OpenTab(rel.to_path_buf()));
        }
        return;
    }
    let target = match at {
        None if down || up || left || right => data.lanes.iter().enumerate().find(|(_, l)| !l.cards.is_empty()).map(|(l, _)| (l, 0)),
        Some((l, c)) if down => Some((l, (c + 1).min(data.lanes[l].cards.len() - 1))),
        Some((l, c)) if up => Some((l, c.saturating_sub(1))),
        Some((l, c)) if left || right => {
            // the next lane in that direction that has cards, at the same height or the last
            let order: Vec<usize> = if left { (0..l).rev().collect() } else { (l + 1..data.lanes.len()).collect() };
            order.into_iter().find(|n| !data.lanes[*n].cards.is_empty()).map(|n| (n, c.min(data.lanes[n].cards.len() - 1)))
        }
        _ => None,
    };
    if let Some((l, c)) = target {
        let rel = data.lanes[l].cards[c].rel.clone();
        if data.selected != Some(rel.as_path()) {
            st.reveal();
            acts.push(Act::Select(rel));
        }
    }
}

fn lane_ui(ui: &mut Ui, i: usize, lane: &LaneView, st: &mut State, data: &Data, env: &mut Env, acts: &mut Vec<Act>) {
    let mut cards = Vec::new();
    let mut body = Rect::NOTHING;
    let out = egui::Frame::new().fill(theme::palette().bg_secondary).stroke(Stroke::new(1.0, theme::palette().border)).corner_radius(CornerRadius::same(8)).inner_margin(Margin::same(8)).show(ui, |ui| {
        ui.set_width(LANE_WIDTH - 18.0);
        header(ui, i, lane, st, data, env, acts);
        if let Some(e) = &lane.error {
            theme::problem(ui, e.clone());
        }
        if let Some(n) = &lane.notice {
            theme::hint(ui, n.clone());
        }
        if !lane.missing.is_empty() {
            theme::problem(ui, format!("Not found in the vault: {}", lane.missing.join(", ")));
        }
        ui.add_space(4.0);
        let mut area = egui::ScrollArea::vertical().id_salt(("board-lane", i)).auto_shrink([false, false]);
        if let Some((_, dy)) = st.auto.lane.filter(|(n, _)| *n == i) {
            area = area.vertical_scroll_offset((st.lane_offsets[i] + dy).max(0.0));
        }
        let scroll = area.show(ui, |ui| {
            ui.set_width(ui.available_width());
            if lane.waiting && lane.cards.is_empty() {
                theme::hint(ui, "Searching…");
            } else if lane.cards.is_empty() && lane.error.is_none() {
                theme::hint(ui, "No cards");
            }
            for card in &lane.cards {
                cards.push(card_ui(ui, i, card, data, st, env, acts));
                ui.add_space(4.0);
            }
            if lane.partial {
                theme::hint(ui, "The search stopped early: the list is not complete");
            }
        });
        body = scroll.inner_rect;
        st.lane_offsets[i] = scroll.state.clamped_offset().y;
    });
    st.places.push(Place { lane: out.response.rect, body, cards });
}

/// The heading of a lane: its name (double-click for the settings), the number of cards and the ⋯ menu.
fn header(ui: &mut Ui, i: usize, lane: &LaneView, st: &mut State, data: &Data, env: &mut Env, acts: &mut Vec<Act>) {
    ui.horizontal(|ui| {
        if st.rename.as_ref().is_some_and(|(n, _)| *n == i) {
            let (_, text) = st.rename.as_mut().expect("checked");
            let id = Id::unique(("lane-rename", i));
            let r = ui.add(egui::TextEdit::singleline(text).desired_width(LANE_WIDTH - 90.0).id(id));
            r.request_focus();
            if std::mem::take(&mut st.rename_fresh) {
                crate::field_select::select_all(ui.ctx(), id, text.chars().count());
            }
            let (enter, esc) = ui.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
            if enter {
                let (_, text) = st.rename.take().expect("checked");
                acts.push(Act::RenameLane(i, text));
            } else if esc || r.lost_focus() {
                st.rename = None;
            }
        } else {
            let name = crate::clickable::clickable(ui, egui::Label::new(RichText::new(&lane.name).strong().size(theme::subheading_size()).color(theme::palette().text_strong)).truncate().selectable(false));
            if name.double_clicked() {
                st.open_settings(i);
            }
            name.on_hover_text("Double-click for the settings of the lane");
            ui.label(RichText::new(lane.cards.len().to_string()).color(theme::palette().muted));
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let more = ui.menu_button("⋯", |ui| {
                if ui.button("Settings…").clicked() {
                    st.open_settings(i);
                    ui.close();
                }
                if ui.button("Rename").clicked() {
                    st.rename(i, &lane.name);
                    ui.close();
                }
                if ui.add_enabled(i > 0, egui::Button::new("Move left")).clicked() {
                    acts.push(Act::MoveLane(i, i - 1));
                    ui.close();
                }
                if ui.add_enabled(i + 1 < data.lanes.len(), egui::Button::new("Move right")).clicked() {
                    acts.push(Act::MoveLane(i, i + 1));
                    ui.close();
                }
                if ui.button("Delete lane…").on_hover_text("Takes the lane, its query and its pinned cards out of the file").clicked() {
                    st.confirm = Some((i, lane.name.clone()));
                    ui.close();
                }
            });
            if st.settings.as_ref().is_some_and(|s| s.lane == i) {
                // the ⋯ button again closes the popover (and not the menu it would open)
                if more.response.clicked() {
                    st.settings = None;
                    egui::Popup::close_all(ui.ctx());
                    return;
                }
                settings(&more.response, st, data, i, env, acts);
            }
        });
    });
}

/// The settings popover of lane `i` (QUERY-028): the form of the filter and the sort, the `drop:`
/// property, the `done:` switch and the `cards: shared` switch. A choice of the form is written to the file at once; typing is
/// written 500 ms after the last key, when the box loses the keyboard, and when the popover closes
/// (QUERY-028), so the boxes keep exactly what is typed.
fn settings(anchor: &egui::Response, st: &mut State, data: &Data, i: usize, env: &mut Env, acts: &mut Vec<Act>) {
    let Some(lane) = data.lanes.get(i) else {
        st.settings = None;
        return;
    };
    let mut open = true;
    let Some(s) = st.settings.as_mut() else { return };
    s.follow(lane);
    let mut asked = Vec::new();
    let mut closed = false;
    let (mut typing, mut urgent) = (false, false);
    Popup::from_response(anchor).id(Id::unique(("board-lane-settings", i))).open_bool(&mut open).close_behavior(PopupCloseBehavior::IgnoreClicks).width(380.0).show(|ui| {
        // Esc closes what is open in the popover first: the list of a field, a menu, a drop-down
        if ui.input(|i| i.key_pressed(Key::Escape)) && egui::Popup::is_any_open(ui.ctx()) {
            ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
            egui::Popup::close_all(ui.ctx());
        }
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("Lane “{}”", lane.name)).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                closed = ui.small_button("✕").on_hover_text("Close (Esc)").clicked();
            });
        });
        ui.add_space(4.0);
        let count = search_form::matches_text(lane.cards.len(), lane.partial);
        let mut opts = Opts { vault: env.vault, worker: &mut *env.worker, prefixes: Prefixes::default(), host_box: false, count: Some(&count) };
        let changed = search_form::show(ui, &mut s.form, &mut s.query, &mut s.cache, env.advanced, Some(&mut s.sort), &mut opts);
        if changed.query || changed.sort {
            typing |= changed.typed;
            urgent |= !changed.typed;
        }
        if changed.advanced {
            asked.push(Act::SaveSettings);
        }
        ui.add_space(4.0);
        ui.label(RichText::new("When a card is dropped here, set").color(theme::palette().muted));
        let derived = drop_property(&s.query);
        let hint = derived.clone().unwrap_or_else(|| "a property such as status: doing".to_string());
        let r = ui.add(egui::TextEdit::singleline(&mut s.drop).id(ui.scope_id().with("lane-drop")).hint_text(hint).desired_width(f32::INFINITY));
        typing |= r.changed();
        let mut done = lane.done;
        if crate::clickable::pointer(ui.checkbox(&mut done, "Cards here are done")).changed() {
            asked.push(Act::SetDone(i, done));
        }
        let mut shared = lane.shared;
        if crate::clickable::pointer(ui.checkbox(&mut shared, "Shared: show every match, whatever other lanes show")).changed() {
            asked.push(Act::SetShared(i, shared));
        }
    });
    let ctx = &anchor.ctx;
    let now = ctx.input(|i| i.time);
    if typing {
        s.pending = Some(now);
    }
    let closing = !open || closed;
    let waited = s.pending.map(|t| now - t);
    let idle = waited.is_some() && ctx.memory(|m| m.focused()).is_none();
    if urgent || closing || idle || waited.is_some_and(|w| w >= DEBOUNCE) {
        asked.extend(s.flush());
    } else if let Some(w) = waited {
        ctx.request_repaint_after(std::time::Duration::from_secs_f64((DEBOUNCE - w).max(0.0)));
    }
    acts.extend(asked);
    if closing {
        st.settings = None;
    }
}

/// A chip: a small rounded label that is never broken up; a row of them wraps between chips.
fn chip(ui: &mut Ui, text: &str, fg: Color32, bg: Color32, tip: &str) {
    let galley = ui.painter().layout_no_wrap(text.to_string(), theme::mark_font(), fg);
    let (rect, resp) = ui.allocate_exact_size(galley.size() + Vec2::new(12.0, 2.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(8), bg);
    ui.painter().galley(rect.min + Vec2::new(6.0, 1.0), galley, fg);
    resp.on_hover_text(tip);
}

/// The names of notes for a tooltip: the file names without folder and extension.
fn names(rels: &[PathBuf]) -> String {
    rels.iter().filter_map(|r| r.file_stem()).map(|s| s.to_string_lossy().into_owned()).collect::<Vec<_>>().join(", ")
}

fn priority_colour(p: Priority) -> (Color32, Color32) {
    let pal = theme::palette();
    match p {
        Priority::Highest | Priority::High => (pal.warn, pal.warn_bg),
        Priority::Medium => (pal.text, pal.widget_bg),
        Priority::Low | Priority::Lowest => (pal.muted, pal.widget_bg),
    }
}

fn chips(ui: &mut Ui, card: &Card, props: &Props) {
    let pal = theme::palette();
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(4.0, 3.0);
        // what the dependencies say is always shown, whatever `card-shows:` says (BOARD-023, BOARD-027, BOARD-028)
        if card.dep.blocked() {
            chip(ui, "blocked", pal.link_missing, pal.bad_bg, &format!("Waiting for {}", names(&card.dep.waiting)));
        }
        match card.dep.step {
            Some(Step::Circular) => chip(ui, "circular", pal.link_missing, pal.bad_bg, "Part of a cycle of blocked-by: it cannot be put in order"),
            Some(step) => {
                if let Some(label) = step.label() {
                    chip(ui, &format!("step {label}"), pal.accent, pal.widget_bg, "Its place in the dependency order: the cards of a step can run in parallel");
                }
            }
            None => {}
        }
        for what in &props.shows {
            match what {
                Chip::Start => {
                    if let Some(day) = card.start {
                        chip(ui, &format!("start {}", day_text(day)), pal.text, pal.widget_bg, "Start");
                    }
                }
                Chip::Due => {
                    if let Some(day) = card.due {
                        let (fg, bg) = if card.overdue() { (pal.link_missing, pal.bad_bg) } else { (pal.text, pal.widget_bg) };
                        chip(ui, &day_text(day), fg, bg, if card.overdue() { "Due, overdue" } else { "Due" });
                    }
                }
                Chip::Status => {
                    if let Some(s) = &card.status {
                        chip(ui, s, pal.text, pal.widget_bg, "Status");
                    }
                }
                Chip::Priority => {
                    if let Some(p) = card.priority {
                        let (fg, bg) = priority_colour(p);
                        chip(ui, p.name(), fg, bg, "Priority");
                    }
                }
                Chip::Tags => {
                    for t in card.tags.iter().take(MAX_TAGS) {
                        chip(ui, &format!("#{t}"), pal.tag, pal.tag_bg, "Tag");
                    }
                    if card.tags.len() > MAX_TAGS {
                        chip(ui, &format!("+{}", card.tags.len() - MAX_TAGS), pal.muted, pal.widget_bg, &card.tags[MAX_TAGS..].join(", "));
                    }
                }
            }
        }
    });
}

/// One card (BOARD-010): the title, the chips, the picture of a drawing. A click selects it and
/// opens the peek, Ctrl+Click opens the note in a tab (BOARD-012, BOARD-014), a drag takes it to a
/// lane (BOARD-019). Gives where it was drawn.
fn card_ui(ui: &mut Ui, lane: usize, card: &Card, data: &Data, st: &mut State, env: &mut Env, acts: &mut Vec<Act>) -> Rect {
    let pal = theme::palette();
    let selected = data.selected == Some(card.rel.as_path());
    let stroke = if selected { Stroke::new(2.0, pal.accent) } else { Stroke::new(1.0, pal.border) };
    let out = egui::Frame::new().fill(pal.bg_primary).stroke(stroke).corner_radius(CornerRadius::same(6)).inner_margin(Margin::same(8)).show(ui, |ui| {
        ui.style_mut().interaction.selectable_labels = false;
        ui.set_width(ui.available_width());
        ui.add(egui::Label::new(RichText::new(&card.title).bold().color(pal.text_strong)).wrap());
        if card.drawing {
            let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), THUMB_HEIGHT), Sense::hover());
            let bg = if env.dark { Color32::from_rgb(18, 18, 18) } else { Color32::WHITE };
            ui.painter().rect_filled(rect, CornerRadius::same(4), bg);
            if let Some(scene) = env.scenes.get(env.vault, &card.rel) {
                let pics = crate::drawing::pictures::textures(ui.ctx(), scene, env.vault, &card.rel);
                crate::drawing::paint_thumbnail(ui.painter(), scene, rect.shrink(4.0), env.dark, &pics);
            }
        }
        chips(ui, card, data.props);
        if selected {
            // a blocker that is no card of the board has no arrow: it is named here (BOARD-025)
            let off: Vec<PathBuf> = card.dep.blockers.iter().filter(|b| !data.lanes.iter().any(|l| l.cards.iter().any(|c| c.rel == **b))).cloned().collect();
            if !off.is_empty() {
                ui.add(egui::Label::new(RichText::new(format!("Also blocked by {} (not on this board)", names(&off))).color(pal.muted)).wrap());
            }
        }
    });
    let rect = out.response.rect;
    let resp = crate::clickable::ringed(ui, ui.interact(rect, ui.scope_id().with(("board-card", &card.rel)), Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::PointingHand));
    if selected && st.reveal {
        st.reveal = false;
        ui.scroll_to_rect(rect, None);
    }
    if resp.drag_started() {
        st.drag = Some((card.rel.clone(), lane));
    }
    if selected && !card.drawing {
        link_handle(ui, rect, card, st);
    }
    crate::clickable::menu_key::context_menu(&resp, selected && ui.memory(|m| m.focused()).is_none(), |ui| {
        card_menu(ui, rect, card, env.vault, acts);
        if crate::text_select::more_entries(ui) {
            ui.close();
        }
    });
    if resp.clicked() {
        if ui.input(|i| i.modifiers.ctrl || i.modifiers.command) {
            acts.push(Act::OpenTab(card.rel.clone()));
        } else {
            acts.push(Act::Peek(card.rel.clone(), rect));
        }
    }
    rect
}

/// The handle at the top right of the selected card: dragging it onto another card makes that card wait
/// for this one (BOARD-045).
fn link_handle(ui: &mut Ui, card: Rect, c: &Card, st: &mut State) {
    let pal = theme::palette();
    let rect = Rect::from_center_size(Pos2::new(card.right() - 14.0, card.top() + 14.0), Vec2::splat(18.0));
    st.handle = Some(rect);
    let resp = ui.interact(rect, ui.scope_id().with(("board-link-handle", &c.rel)), Sense::drag()).on_hover_cursor(egui::CursorIcon::Crosshair).on_hover_text("Drag onto another card: that card waits for this one");
    let color = if resp.hovered() || resp.dragged() { pal.accent } else { pal.muted };
    let painter = ui.painter();
    painter.circle_stroke(rect.center(), 7.0, Stroke::new(1.5, color));
    painter.circle_filled(rect.center(), 2.5, color);
    if resp.drag_started() {
        st.connect = Some(c.rel.clone());
    }
}

/// The menu of a card (BOARD-046): add a blocker or a blocked card, take one away.
fn card_menu(ui: &mut Ui, rect: Rect, card: &Card, vault: &Vault, acts: &mut Vec<Act>) {
    let title = |rel: &Path| vault.file(rel).map(|f| f.title()).unwrap_or_else(|| rel.to_string_lossy().into_owned());
    // (a drawing has no front matter: it neither waits nor is waited for)
    if card.drawing {
        return;
    }
    if ui.button("Add blocker…").on_hover_text("A note this card waits for").clicked() {
        acts.push(Act::AddBlock(card.rel.clone(), rect, false));
        ui.close();
    }
    if !card.dep.blockers.is_empty() {
        ui.menu_button("Remove blocker", |ui| {
            for b in &card.dep.blockers {
                if ui.button(title(b)).clicked() {
                    acts.push(Act::Unblock { blocker: b.clone(), waiting: card.rel.clone() });
                    ui.close();
                }
            }
        });
    }
    if ui.button("Add blocked card…").on_hover_text("A card that waits for this one").clicked() {
        acts.push(Act::AddBlock(card.rel.clone(), rect, true));
        ui.close();
    }
    if !card.dep.dependants.is_empty() {
        ui.menu_button("Remove blocked card", |ui| {
            for w in &card.dep.dependants {
                if ui.button(title(w)).clicked() {
                    acts.push(Act::Unblock { blocker: card.rel.clone(), waiting: w.clone() });
                    ui.close();
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, h))
    }

    // spec: BOARD-034
    #[test]
    fn board_034_the_pull_grows_towards_the_nearer_edge_and_is_zero_away_from_both() {
        let (lo, hi) = (100.0, 700.0);
        assert_eq!(edge_pull(400.0, lo, hi), 0.0);
        assert_eq!(edge_pull(lo + EDGE, lo, hi), 0.0);
        assert_eq!(edge_pull(hi - EDGE, lo, hi), 0.0);
        let (near, nearer) = (edge_pull(hi - EDGE / 2.0, lo, hi), edge_pull(hi - 5.0, lo, hi));
        assert!(0.0 < near && near < nearer && nearer < 1.0, "{near} {nearer}");
        assert_eq!(edge_pull(hi + 30.0, lo, hi), 1.0, "beyond the edge: full speed");
        assert_eq!(edge_pull(lo + 5.0, lo, hi), -nearer, "the low edge pulls the other way");
        assert_eq!(edge_pull(lo - 30.0, lo, hi), -1.0);
    }

    // spec: BOARD-025
    #[test]
    fn board_025_an_arrow_meets_the_edge_of_the_card_that_faces_the_other_end() {
        let body = rect(0.0, 100.0, 200.0, 300.0);
        let card = rect(10.0, 200.0, 180.0, 40.0);
        assert_eq!(anchor(body, card, Pos2::new(500.0, 220.0)), Pos2::new(190.0, 220.0), "a card to the right: the right edge");
        assert_eq!(anchor(body, card, Pos2::new(-300.0, 220.0)), Pos2::new(10.0, 220.0), "to the left: the left edge");
        assert_eq!(anchor(body, card, Pos2::new(100.0, 350.0)), Pos2::new(190.0, 220.0), "below, in the same lane: the right edge too");
    }

    // spec: BOARD-025
    #[test]
    fn board_025_an_arrow_between_cards_of_one_lane_runs_beside_the_cards_between() {
        let body = rect(0.0, 100.0, 200.0, 300.0);
        let (upper, lower) = (rect(10.0, 120.0, 180.0, 40.0), rect(10.0, 300.0, 180.0, 40.0));
        let a = arrow((body, upper), (body, lower));
        assert_eq!((a.from, a.to, a.beside), (Pos2::new(190.0, 140.0), Pos2::new(190.0, 320.0), Some(190.0 + BESIDE)));
        // another lane to the right: a straight line from the right edge to the left edge
        let other = rect(300.0, 120.0, 180.0, 40.0);
        let b = arrow((body, upper), (rect(290.0, 100.0, 200.0, 300.0), other));
        assert_eq!((b.from.x, b.to.x, b.beside), (190.0, 300.0, None));
    }

    // spec: BOARD-025
    #[test]
    fn board_025_an_arrow_to_a_card_scrolled_out_of_its_lane_ends_at_the_edge_of_the_lane() {
        let body = rect(0.0, 100.0, 200.0, 300.0);
        let above = rect(10.0, 20.0, 180.0, 40.0);
        let below = rect(10.0, 500.0, 180.0, 40.0);
        let toward = Pos2::new(500.0, 250.0);
        assert_eq!(anchor(body, above, toward).y, body.top(), "scrolled out above");
        assert_eq!(anchor(body, below, toward).y, body.bottom(), "scrolled out below");
        assert_eq!(anchor(body, below, Pos2::new(100.0, 150.0)).y, body.bottom(), "the same lane too");
        assert!(body.contains(anchor(body, above, Pos2::new(100.0, 300.0))));
    }
}
