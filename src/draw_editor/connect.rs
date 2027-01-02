//! "Connect…" (DRAW-071): a list of where a connection can start and one of where it can go, searched and walked by the keys as the
//! picker of shapes is. The order of the rows and whether two ports fit come from [`crate::shapes`]; the file is reached through
//! [`Document`] only, and the arrow is made by the requests of a drawn one (`pointer`). It names no file format.

use super::library::{line, shown_kind, text_height};
use super::{pick_list, pointer, ring, Document, Editor};
use crate::diagram_canvas::{panel_frame, UiRects};
use crate::i18n::{tr, tr_args};
use crate::shapes::board::{Area, BoardPort, Handle, Page};
use crate::shapes::{device_name, goals, port_name, ports_of, tell_apart, At, Dir, Fit, Goal, Ranked, Verdict, Why};
use crate::virtual_list::RowHeights;
use eframe::egui::{self, pos2, vec2, CornerRadius, Id, Pos2, Rect, Stroke, StrokeKind, Ui, Vec2};

const WIDTH: f32 = 340.0;
const LIST: f32 = 320.0;
/// The narrowest canvas beside the list that what is marked is brought into; else into the whole canvas.
const LEAST: f32 = 200.0;

/// What a connection can start at.
#[derive(Debug)]
pub enum Start {
    Port(Handle),
    /// a device or a shape
    Thing(Handle),
    /// a line, by its item: one of its ends is moved
    Cable(String),
}

/// A shape that is neither a device nor a part of one.
pub struct Plain {
    pub handle: Handle,
    pub area: Area,
    pub name: String,
}

/// One end of a line: what it is on, if anything, and what a person calls it.
pub struct CableEnd {
    pub on: Option<Handle>,
    pub name: String,
}

/// Where the connection that is being made comes from.
#[derive(Clone)]
enum Origin {
    Port(Handle),
    Thing(Handle),
    /// one end of the line `id` is moved; the other stays on `kept`
    End {
        id: String,
        start: bool,
        kept: Option<Handle>,
    },
}

/// The list in front.
#[derive(Clone)]
enum Step {
    /// which end of the line
    Ends { cable: String },
    /// which port of the device
    Ports { device: Handle },
    /// where it goes
    Goals(Origin),
}

/// What a row stands for.
#[derive(Clone)]
enum Target {
    End(bool),
    Port(Handle),
    Goal(Handle),
}

struct Row {
    target: Target,
    name: String,
    detail: String,
    /// it does not fit, and can be chosen still
    grey: bool,
    /// what a search looks through, in lower case
    terms: String,
    /// where it is on the board, marked while it is the chosen row
    area: Area,
}

pub struct Open {
    step: Step,
    /// the lists before the one in front, the last one first to come back
    before: Vec<Step>,
    /// the state of the board when the first list was made
    stamp: Option<u64>,
    rows: Vec<Row>,
    /// the rows that match the text, by their places in `rows`
    hits: Vec<usize>,
    text: String,
    /// the text the hits were found for
    made: Option<String>,
    sel: usize,
    heights: RowHeights,
    fresh: bool,
    /// the hit that was last brought into view
    shown: Option<usize>,
    /// where the view was
    offset: Vec2,
    /// what had the keyboard, once the first list was shown
    back: Option<Option<Id>>,
    #[cfg(test)]
    work: Work,
}

/// How often the rows were made and searched: counted by the tests.
#[cfg(test)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Work {
    pub made: usize,
    pub searched: usize,
}

#[cfg(test)]
impl Editor {
    pub fn connect_work(&self) -> Option<Work> {
        self.connect.as_ref().map(|open| open.work)
    }
}

/// What the command works on: the selection, or with nothing selected the ringed item.
pub(super) fn chosen(ed: &Editor) -> Vec<String> {
    if ed.selection.is_empty() {
        ring::ringed(ed)
    } else {
        ed.selection.clone()
    }
}

/// Why the command does nothing now; `None`: it can be done.
pub(super) fn why_off<D: Document>(doc: &D) -> Option<String> {
    doc.connect_start(&chosen(doc.editor())).err()
}

/// Open the first list. With nothing selected the ringed item is selected first, as for the menu key.
pub(super) fn open<D: Document>(doc: &mut D) {
    ring::menu_place(doc);
    let step = match doc.connect_start(&doc.editor().selection) {
        Ok(Start::Port(port)) => Step::Goals(Origin::Port(port)),
        Ok(Start::Thing(thing)) => match doc.board().pages.first().filter(|page| page.devices.iter().any(|d| d.handle == thing && !d.ports.is_empty())) {
            Some(_) => Step::Ports { device: thing },
            None => Step::Goals(Origin::Thing(thing)),
        },
        Ok(Start::Cable(cable)) => Step::Ends { cable },
        Err(why) => {
            doc.editor_mut().said = Some(why);
            return;
        }
    };
    let ed = doc.editor_mut();
    ed.connect = Some(Box::new(Open {
        step,
        before: Vec::new(),
        stamp: None,
        rows: Vec::new(),
        hits: Vec::new(),
        text: String::new(),
        made: None,
        sel: 0,
        heights: RowHeights::default(),
        fresh: true,
        shown: None,
        offset: ed.camera.offset,
        back: None,
        #[cfg(test)]
        work: Work::default(),
    }));
}

/// Draw the open list and do what was chosen. Esc goes one list back, the first one closes; so do a click beside it, and a
/// change of the board, which writes nothing.
pub(super) fn show<D: Document>(doc: &mut D, ui: &Ui) {
    let Some(mut open) = doc.editor_mut().connect.take() else { return };
    let ctx = ui.ctx().clone();
    if open.back.is_none() {
        open.back = Some(ctx.memory(|m| m.focused()));
    }
    let stamp = doc.stamp();
    if open.stamp.is_some_and(|s| s != stamp) || doc.history().is_none() {
        return leave(doc, &ctx, &open, true);
    }
    if open.stamp.replace(stamp).is_none() {
        open.make(doc);
    }
    let id = ui.scope_id().with("draw-connect");
    // where the keys are not the canvas's, the list stays in its place among the open ones and reads none (DRAW-036)
    let here = !doc.editor().keys_elsewhere;
    let esc = if here {
        crate::overlay::take_esc(&ctx, id)
    } else {
        crate::overlay::register(&ctx, id);
        false
    };
    if esc {
        let Some(step) = open.before.pop() else { return leave(doc, &ctx, &open, true) };
        open.step = step;
        open.make(doc);
    } else if pick_list::clicked_outside(&ctx, id) {
        return leave(doc, &ctx, &open, true);
    }
    open.search();
    // before the text field, which would take the arrows and Enter for itself
    let (moved, enter) = if here { pick_list::keys(&ctx, &mut open.sel, open.hits.len()) } else { (false, false) };
    let clicked = open.window(doc, ui, id, moved);
    let picked = clicked.or(enter.then_some(open.sel));
    let Some(target) = picked.and_then(|i| open.hits.get(i)).map(|&row| (open.rows[row].target.clone(), rect(open.rows[row].area))) else {
        open.mark(doc, ui);
        doc.editor_mut().connect = Some(open);
        return;
    };
    open.choose(doc, &ctx, target);
}

/// Close, give the keyboard back, and with `back_view` also the view.
fn leave<D: Document>(doc: &mut D, ctx: &egui::Context, open: &Open, back_view: bool) {
    if back_view {
        doc.editor_mut().camera.offset = open.offset;
    }
    match open.back.flatten() {
        Some(id) => ctx.memory_mut(|m| m.request_focus(id)),
        None => doc.editor_mut().take_keys = true,
    }
    ctx.request_repaint();
}

fn rect(area: Area) -> Rect {
    Rect::from_min_size(pos2(area.x, area.y), vec2(area.w, area.h))
}

impl Open {
    /// The rows of the list in front, made once when it comes to the front.
    fn make<D: Document>(&mut self, doc: &D) {
        let board = doc.board();
        let Some(page) = board.pages.first() else { return };
        self.rows = match &self.step {
            Step::Ends { cable } => end_rows(doc, cable),
            Step::Ports { device } => port_rows(page, device),
            Step::Goals(origin) => goal_rows(page, origin, &doc.connect_shapes()),
        };
        number(&mut self.rows);
        self.text.clear();
        self.made = None;
        self.heights = RowHeights::default();
        self.fresh = true;
        #[cfg(test)]
        {
            self.work.made += 1;
        }
    }

    /// Finds the hits again when the text changed: every word of it stands in the row.
    fn search(&mut self) {
        if self.made.as_ref() == Some(&self.text) {
            return;
        }
        let asked = self.text.to_lowercase();
        self.hits = (0..self.rows.len()).filter(|&i| asked.split_whitespace().all(|word| self.rows[i].terms.contains(word))).collect();
        self.made = Some(self.text.clone());
        self.sel = 0;
        self.shown = None;
        #[cfg(test)]
        {
            self.work.searched += 1;
        }
    }

    /// The window of the list at the right of the canvas; returns the hit clicked.
    fn window<D: Document>(&mut self, doc: &mut D, ui: &Ui, id: Id, moved: bool) -> Option<usize> {
        let canvas = doc.editor().canvas;
        let title = match self.step {
            Step::Ends { .. } => tr("draw-connect-which"),
            Step::Ports { .. } => tr("draw-connect-from"),
            Step::Goals(_) => tr("draw-connect-to"),
        };
        let mut clicked = None;
        let rects = &mut doc.editor_mut().ui_rects;
        let area = egui::Area::new(id).order(egui::Order::Foreground).fixed_pos(pos2(canvas.max.x - WIDTH - 24.0, canvas.min.y + 8.0)).constrain(true);
        area.show(ui.ctx(), |ui| {
            panel_frame(ui.visuals()).show(ui, |ui| {
                ui.set_width(WIDTH);
                ui.label(title);
                let field = ui.add(egui::TextEdit::singleline(&mut self.text).hint_text(tr("draw-connect-hint")).desired_width(WIDTH));
                rects.push("connect-search", field.rect);
                // the rows are found before the field is read: once more for what was just typed
                if field.changed() {
                    ui.ctx().request_repaint();
                }
                if std::mem::take(&mut self.fresh) {
                    field.request_focus();
                }
                clicked = self.list(ui, rects, moved);
            });
        });
        clicked
    }

    fn list(&mut self, ui: &mut Ui, rects: &mut UiRects, moved: bool) -> Option<usize> {
        if self.hits.is_empty() {
            ui.label(tr("draw-connect-nothing"));
            return None;
        }
        let (mut clicked, mut focused) = (None, None);
        let text_row = text_height(ui);
        let row = 2.0 * text_row + 8.0;
        let scroll = pick_list::scroll(ui, LIST, row, moved.then_some(self.sel));
        let (rows, hits, sel) = (&self.rows, &self.hits, self.sel);
        scroll.show(ui, |ui| {
            self.heights.show(ui, hits.len(), row, |ui, i| {
                let shown = &rows[hits[i]];
                let (at, resp) = pick_list::row(ui, row, i == sel);
                let colour = if shown.grey { ui.visuals().weak_text_color() } else { ui.visuals().strong_text_color() };
                let second = if shown.grey { ui.visuals().weak_text_color() } else { ui.visuals().text_color() };
                line(ui, at.min + Vec2::new(6.0, 3.0), at.width() - 12.0, &shown.name, colour);
                line(ui, at.min + Vec2::new(6.0, 5.0 + text_row), at.width() - 12.0, &shown.detail, second);
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{}, {}", shown.name, shown.detail)));
                rects.push(format!("connect-row:{}", shown.name), at);
                pick_list::took(ui, &resp, i, &mut focused, &mut clicked);
            });
        });
        self.sel = focused.unwrap_or(self.sel);
        clicked
    }

    /// The thing of the chosen row gets an outline on the canvas, and is brought into view when another row is chosen.
    fn mark<D: Document>(&mut self, doc: &mut D, ui: &Ui) {
        let Some(&row) = self.hits.get(self.sel) else { return };
        let area = rect(self.rows[row].area);
        let ed = doc.editor_mut();
        if self.shown != Some(self.sel) {
            self.shown = Some(self.sel);
            let beside = Rect::from_min_max(ed.canvas.min, pos2(ed.canvas.max.x - WIDTH - 24.0, ed.canvas.max.y));
            let room = if beside.width() < LEAST { ed.canvas } else { beside };
            ring::keep_within(ed, area, room);
            ui.ctx().request_repaint();
        }
        let view = ed.camera.view(ed.canvas);
        let on_screen = Rect::from_min_max(view.to_screen(area.min), view.to_screen(area.max)).expand(6.0);
        ui.painter_at(ed.canvas).rect_stroke(on_screen, CornerRadius::same(4), Stroke::new(3.0, ui.visuals().selection.stroke.color), StrokeKind::Outside);
        ed.ui_rects.push("connect-mark", on_screen);
    }

    /// Go on to the next list, or make the connection and close.
    fn choose<D: Document>(mut self: Box<Self>, doc: &mut D, ctx: &egui::Context, (target, area): (Target, Rect)) {
        let next = match (&self.step, target) {
            (Step::Ends { cable }, Target::End(start)) => {
                let [first, second] = doc.connect_ends(cable);
                let kept = if start { second.on } else { first.on };
                Step::Goals(Origin::End { id: cable.clone(), start, kept })
            }
            (Step::Ports { .. }, Target::Port(port)) => Step::Goals(Origin::Port(port)),
            (Step::Goals(origin), Target::Goal(goal)) => {
                connect(doc, origin, &goal, area.center());
                return leave(doc, ctx, &self, false);
            }
            _ => self.step.clone(),
        };
        self.before.push(std::mem::replace(&mut self.step, next));
        self.make(doc);
        ctx.request_repaint();
        doc.editor_mut().connect = Some(self);
    }
}

/// Make the arrow, or move the end; nothing when one of the two is gone or takes no end.
fn connect<D: Document>(doc: &mut D, origin: &Origin, goal: &Handle, toward: Pos2) {
    match origin {
        Origin::Port(from) | Origin::Thing(from) => {
            let Some(start) = doc.connect_point(from, toward) else { return };
            let Some(end) = doc.connect_point(goal, start.2) else { return };
            pointer::connect(doc, start, end);
        }
        Origin::End { id, start, .. } => {
            let Some(kept) = doc.line_ends(id).map(|ends| ends[usize::from(*start)].0) else { return };
            let Some(to) = doc.connect_point(goal, kept) else { return };
            pointer::reconnect(doc, id, *start, to);
        }
    }
}

fn row(target: Target, name: String, detail: String, words: &str, area: Area) -> Row {
    let terms = format!("{name} {words}").to_lowercase();
    Row { target, name, detail, grey: false, terms, area }
}

/// Rows of the same name say which of them each is, in reading order.
fn number(rows: &mut [Row]) {
    let told = tell_apart(&rows.iter().map(|r| (r.name.as_str(), r.area)).collect::<Vec<_>>());
    for (row, told) in rows.iter_mut().zip(told) {
        if let Some((n, total)) = told {
            row.name = format!("{} ({})", row.name, tr_args("draw-connect-of", &[("n", &n.to_string()), ("total", &total.to_string())]));
        }
    }
}

/// The two ends of the line, each with what it is on.
fn end_rows<D: Document>(doc: &D, cable: &str) -> Vec<Row> {
    let Some(places) = doc.line_ends(cable) else { return Vec::new() };
    let ends = doc.connect_ends(cable);
    [true, false]
        .into_iter()
        .zip(ends.into_iter().zip(places))
        .map(|(start, (end, (at, _)))| {
            let named: &[(&str, &str)] = &[("name", &end.name)];
            let name = if start { tr_args("draw-connect-end-start", named) } else { tr_args("draw-connect-end-end", named) };
            let area = Area { x: at.x - 8.0, y: at.y - 8.0, w: 16.0, h: 16.0 };
            row(Target::End(start), name, String::new(), "", area)
        })
        .collect()
}

/// The kinds of a port as words, and the direction.
fn port_words(port: &BoardPort) -> (String, String) {
    let kinds: Vec<&str> = port.kinds.iter().map(|k| shown_kind(k)).filter(|k| !k.is_empty()).collect();
    let way = match port.dir {
        Dir::In => tr("draw-connect-in"),
        Dir::Out => tr("draw-connect-out"),
        Dir::Both => tr("draw-connect-both"),
    };
    let search = format!("{} {}", port.kinds.join(" "), kinds.join(" "));
    let shown = if kinds.is_empty() { way } else { format!("{} · {way}", kinds.join("/")) };
    (shown, search)
}

fn port_rows(page: &Page, device: &Handle) -> Vec<Row> {
    let Some(n) = page.devices.iter().position(|d| d.handle == *device) else { return Vec::new() };
    ports_of(page, n)
        .into_iter()
        .map(|(port, used)| {
            let p = &page.devices[n].ports[port];
            let (mut detail, search) = port_words(p);
            if used {
                detail = format!("{detail} · {}", tr("draw-connect-used"));
            }
            row(Target::Port(p.handle.clone()), port_name(p), detail, &search, p.area)
        })
        .collect()
}

/// The place of a port of the page.
fn port_at(page: &Page, handle: &Handle) -> Option<At> {
    page.devices.iter().enumerate().find_map(|(device, d)| Some(At { device, port: d.ports.iter().position(|p| p.handle == *handle)? }))
}

/// What of the goals a handle is.
fn goal_of(page: &Page, plain: &[Plain], handle: &Handle) -> Option<Goal> {
    let device = || page.devices.iter().position(|d| d.handle == *handle).map(Goal::Device);
    port_at(page, handle).map(Goal::Port).or_else(device).or_else(|| plain.iter().position(|p| p.handle == *handle).map(Goal::Plain))
}

fn goal_rows(page: &Page, origin: &Origin, plain: &[Plain]) -> Vec<Row> {
    // the port the connection starts at, and what it cannot go to: where it comes from, or what the other end stays on
    let (from, skip) = match origin {
        Origin::Port(h) | Origin::Thing(h) => (port_at(page, h), goal_of(page, plain, h)),
        Origin::End { kept, .. } => (kept.as_ref().and_then(|h| port_at(page, h)), kept.as_ref().and_then(|h| goal_of(page, plain, h))),
    };
    let areas: Vec<Area> = plain.iter().map(|p| p.area).collect();
    goals(page, from, skip, &areas).into_iter().map(|ranked| goal_row(page, plain, from.is_some(), ranked)).collect()
}

fn goal_row(page: &Page, plain: &[Plain], judging: bool, ranked: Ranked) -> Row {
    let Ranked { goal, used, verdict } = ranked;
    let mut row = match goal {
        Goal::Port(at) => {
            let (device, port) = (&page.devices[at.device], &page.devices[at.device].ports[at.port]);
            let (mut detail, search) = port_words(port);
            if used {
                detail = format!("{detail} · {}", tr("draw-connect-used"));
            }
            if let Some(said) = said(&verdict, judging) {
                detail = format!("{detail} · {said}");
            }
            row(Target::Goal(port.handle.clone()), format!("{}, {}", device_name(device), port_name(port)), detail, &search, port.area)
        }
        Goal::Device(n) => {
            let device = &page.devices[n];
            row(Target::Goal(device.handle.clone()), device_name(device), String::new(), "", device.area)
        }
        Goal::Plain(n) => row(Target::Goal(plain[n].handle.clone()), plain[n].name.clone(), String::new(), "", plain[n].area),
    };
    row.grey = matches!(verdict, Verdict::Not(_));
    row
}

/// What the row says about whether the port fits; nothing for a plain fit.
fn said(verdict: &Verdict, judging: bool) -> Option<String> {
    match verdict {
        Verdict::Fits(Fit::Direct) => None,
        Verdict::Fits(Fit::DirectWithNote(note)) => Some(note.clone()),
        Verdict::Fits(Fit::Adapter) => Some(tr("draw-connect-adapter")),
        Verdict::Unknown => judging.then(|| tr("draw-connect-not-known")),
        Verdict::Not(Why::Direction) => Some(tr("draw-connect-direction")),
        Verdict::Not(Why::Kind) => Some(tr("draw-connect-kind")),
        Verdict::Not(Why::Protocol) => Some(tr("draw-connect-protocol")),
    }
}
