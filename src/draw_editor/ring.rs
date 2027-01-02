//! The keyboard ring of the canvas (DRAW-069): where the keys are. It asks the document for the items only when a key was pressed or
//! the file changed, keeps the ringed one by its id and place, and writes nothing: what it changes is the selection and the view.

use super::commands::Command;
use super::{bars, connect, library, menu, nudge, place, Document, Editor, Tool};
use crate::i18n::{tr, tr_args};
use eframe::egui::{self, Color32, CornerRadius, Id, Key, Modifiers, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Ui, Vec2};
use std::collections::HashSet;

/// How far a press of Shift and an arrow moves the view, and the room kept around the ringed item.
const PAN: f32 = 40.0;
/// How far an arrow moves or resizes the selection, in the drawing's units; with Shift ten times that.
const STEP: f32 = 1.0;
/// The zoom of one press of `+`.
const ZOOM: f32 = 1.2;

/// Something the ring can stand on: an item, or a group of them that counts as one.
pub struct RingItem {
    /// one of its members: a pick of it takes the whole of it
    pub id: String,
    pub members: Vec<String>,
    pub area: Rect,
    /// what a line is attached to; a line with an end attached is reached by Tab only
    pub ends: Vec<String>,
}

/// The ringed item as it was last looked at.
struct At {
    item: RingItem,
    name: String,
    stamp: u64,
}

#[derive(Default)]
pub struct Ring {
    at: Option<At>,
    /// the order Tab goes through, while it does
    walk: Vec<String>,
    /// what was selected, as last seen: what changes it otherwise ends the ring
    seen: Vec<String>,
    /// what was selected last
    last: Option<String>,
    /// Space is down, and its release adds or takes out the ringed item
    space: bool,
    /// the text box that was opened by the keys: the canvas takes the keyboard back when it closes
    back: Option<Id>,
    /// whether "Connect…" works on the items named, as last asked, and the state of the file then
    connects: Option<(u64, Vec<String>, bool)>,
    /// how often the items were asked for
    #[cfg(test)]
    pub searches: usize,
    /// how often the order of Tab was made
    #[cfg(test)]
    pub walks: usize,
}

impl Ring {
    /// The id and the name of the ringed item.
    #[cfg(test)]
    pub fn ringed(&self) -> Option<(&str, &str)> {
        self.at.as_ref().map(|a| (a.item.id.as_str(), a.name.as_str()))
    }

    fn drop_ring(&mut self) {
        self.at = None;
        self.walk.clear();
        self.space = false;
    }

    /// The keys began to type in the box `box_id`.
    pub(super) fn typing_in(&mut self, box_id: Id) {
        self.back = Some(box_id);
    }
}

/// The items in reading order.
fn search<D: Document>(doc: &mut D) -> Vec<RingItem> {
    #[cfg(test)]
    {
        doc.editor_mut().ring.searches += 1;
    }
    let mut items = doc.ring_items();
    items.sort_by(|a, b| a.area.min.y.total_cmp(&b.area.min.y).then(a.area.min.x.total_cmp(&b.area.min.x)));
    items
}

fn holding(items: &[RingItem], id: &str) -> Option<usize> {
    items.iter().position(|i| i.members.iter().any(|m| m == id))
}

/// Keep what is selected now as seen: a change of it made by the ring is not one that ends it.
fn note(ed: &mut Editor) {
    ed.ring.seen.clone_from(&ed.selection);
    if let Some(last) = ed.selection.last() {
        ed.ring.last = Some(last.clone());
    }
}

/// What changed without the ring: another selection ends the ring, and it starts there next; a changed file is looked at again.
fn follow<D: Document>(doc: &mut D, ui: &Ui) {
    let stamp = doc.stamp();
    let ed = doc.editor_mut();
    if ed.selection != ed.ring.seen {
        ed.ring.drop_ring();
        note(ed);
        return;
    }
    // (while a text is typed every key changes the file: it is looked at again once, when the box has closed)
    if ed.ring.at.as_ref().is_none_or(|a| a.stamp == stamp) || ed.editing_text.is_some() || ui.input(|i| i.pointer.any_down()) {
        return;
    }
    let Some(old) = ed.ring.at.take() else { return };
    ed.ring.walk.clear();
    let mut items = search(doc);
    if let Some(n) = holding(&items, &old.item.id) {
        put(doc, items.swap_remove(n));
    }
}

/// Put the ring on `item`.
fn put<D: Document>(doc: &mut D, item: RingItem) {
    let name = doc.ring_name(&item);
    let stamp = doc.stamp();
    doc.editor_mut().ring.at = Some(At { item, name, stamp });
}

/// Put the ring on `item` and bring it into view.
fn go_to<D: Document>(doc: &mut D, item: RingItem) {
    let ed = doc.editor_mut();
    let view = ed.camera.view(ed.canvas);
    let on_screen = Rect::from_min_max(view.to_screen(item.area.min), view.to_screen(item.area.max));
    let room = ed.canvas.shrink(PAN);
    let by = Vec2::new(into(on_screen.x_range(), room.x_range()), into(on_screen.y_range(), room.y_range()));
    ed.camera.pan(by);
    put(doc, item);
}

/// The view goes after what the keys move: only as far as needed, and not while something larger than the view is still in it (DRAW-070).
pub(super) fn keep_in_view(ed: &mut Editor, area: Rect) {
    keep_within(ed, area, ed.canvas);
}

/// The same with `room`, a part of the canvas, as what it has to lie in.
pub(super) fn keep_within(ed: &mut Editor, area: Rect, room: Rect) {
    let view = ed.camera.view(ed.canvas);
    let on_screen = Rect::from_min_max(view.to_screen(area.min), view.to_screen(area.max));
    let room = room.shrink(PAN);
    let needed = |span: egui::Rangef, room: egui::Rangef| if span.span() > room.span() && span.min < room.max && span.max > room.min { 0.0 } else { into(span, room) };
    ed.camera.pan(Vec2::new(needed(on_screen.x_range(), room.x_range()), needed(on_screen.y_range(), room.y_range())));
}

/// How far a span has to move to lie in `room`; one that is longer is centred.
fn into(span: egui::Rangef, room: egui::Rangef) -> f32 {
    if span.span() > room.span() {
        room.center() - span.center()
    } else if span.min < room.min {
        room.min - span.min
    } else if span.max > room.max {
        room.max - span.max
    } else {
        0.0
    }
}

/// Where the ring starts: the item of what was selected last, else the one nearest the middle of the view.
fn start<D: Document>(doc: &D, items: &[RingItem]) -> Option<usize> {
    let ed = doc.editor();
    if let Some(n) = ed.ring.last.as_ref().and_then(|id| holding(items, id)) {
        return Some(n);
    }
    let middle = ed.camera.view(ed.canvas).to_world(ed.canvas.center());
    let near = |n: &usize| items[*n].area.center().distance_sq(middle);
    let shapes = (0..items.len()).filter(|n| items[*n].ends.is_empty());
    shapes.min_by(|a, b| near(a).total_cmp(&near(b))).or_else(|| (!items.is_empty()).then_some(0))
}

/// The ringed item among `items`.
fn current<D: Document>(doc: &D, items: &[RingItem]) -> Option<usize> {
    doc.editor().ring.at.as_ref().and_then(|a| holding(items, &a.item.id))
}

/// An arrow: to the nearest shape that way; without a ring, the ring appears.
fn arrow<D: Document>(doc: &mut D, dir: (f32, f32)) {
    let mut items = search(doc);
    let next = match current(doc, &items) {
        Some(from) => {
            let shapes: Vec<usize> = (0..items.len()).filter(|n| *n == from || items[*n].ends.is_empty()).collect();
            let place = |k: usize| (items[shapes[k]].area.center().x, items[shapes[k]].area.center().y);
            let at = shapes.iter().position(|n| *n == from).unwrap_or(0);
            crate::ring::nearest_towards(shapes.len(), place, at, dir).map(|k| shapes[k])
        }
        None => start(doc, &items),
    };
    doc.editor_mut().ring.walk.clear();
    if let Some(n) = next {
        go_to(doc, items.swap_remove(n));
    }
}

/// Tab: along the cables from where the walk began, then all the rest.
fn tab<D: Document>(doc: &mut D, forward: bool) {
    let mut items = search(doc);
    let Some(from) = current(doc, &items) else { return };
    let id = items[from].id.clone();
    if !doc.editor().ring.walk.contains(&id) {
        let of: std::collections::HashMap<&str, usize> = items.iter().enumerate().flat_map(|(n, i)| i.members.iter().map(move |m| (m.as_str(), n))).collect();
        let edges: Vec<(usize, usize)> = items.iter().enumerate().flat_map(|(n, i)| i.ends.iter().filter_map(|e| of.get(e.as_str()).map(|&to| (n, to))).collect::<Vec<_>>()).collect();
        let walk: Vec<String> = crate::ring::walk_order(items.len(), &edges, &[], from).into_iter().map(|n| items[n].id.clone()).collect();
        doc.editor_mut().ring.walk = walk;
        #[cfg(test)]
        {
            doc.editor_mut().ring.walks += 1;
        }
    }
    let walk = &doc.editor().ring.walk;
    let Some(at) = walk.iter().position(|w| *w == id) else { return };
    let next = (at + if forward { 1 } else { walk.len() - 1 }) % walk.len();
    if let Some(n) = holding(&items, &walk[next]) {
        go_to(doc, items.swap_remove(n));
    }
}

/// Whether the selection is the ringed item and nothing else.
fn alone(ed: &Editor) -> bool {
    let Some(at) = &ed.ring.at else { return false };
    let members: HashSet<&str> = at.item.members.iter().map(String::as_str).collect();
    ed.selection.len() == members.len() && ed.selection.iter().all(|s| members.contains(s.as_str()))
}

/// Enter: select the ringed item; again, go into it or type its text.
fn enter<D: Document>(doc: &mut D) {
    let Some(id) = doc.editor().ring.at.as_ref().map(|a| a.item.id.clone()) else { return };
    if !alone(doc.editor()) {
        doc.pick(&id, false);
    } else if doc.enter_group(&id) {
        doc.deselect();
        doc.editor_mut().ring.drop_ring();
        let items = search(doc);
        if let Some(first) = items.into_iter().next() {
            go_to(doc, first);
        }
    } else if let Some(text) = doc.text_to_edit(None) {
        doc.edit_text(&text);
    }
    note(doc.editor_mut());
}

/// Enter without a ring, with one thing selected by the pointer: the ring goes on it, and Enter does what it does there.
fn ring_on_selection<D: Document>(doc: &mut D) {
    let Some(first) = doc.editor().selection.first().cloned() else { return };
    let mut items = search(doc);
    let Some(n) = holding(&items, &first) else { return };
    put(doc, items.swap_remove(n));
    // several are not one thing: as without a ring
    if !alone(doc.editor()) {
        doc.editor_mut().ring.drop_ring();
    }
}

fn enter_key<D: Document>(doc: &mut D, ui: &mut Ui) {
    if doc.editor().ring.at.is_none() && ui.input(|i| i.key_pressed(Key::Enter) && !i.modifiers.command) {
        ring_on_selection(doc);
    }
    if doc.editor().ring.at.is_some() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
        enter(doc);
    }
}

/// Space: the ringed item is added or taken out when the key is let go, unless the pointer used it to move the view. The
/// release is [`let_go`]'s.
fn space<D: Document>(doc: &mut D, ui: &mut Ui) {
    let ringed = doc.editor().ring.at.is_some();
    let pointer = ui.input(|i| i.pointer.any_down() || i.pointer.any_pressed());
    let pressed = !pointer && ringed && ui.input_mut(take_space);
    let ed = doc.editor_mut();
    ed.ring.space = (ed.ring.space || pressed) && !pointer;
}

/// The press of Space. A release that stands before it is an older press's, and must not let this one go.
fn take_space(input: &mut egui::InputState) -> bool {
    let at = input.events.iter().position(|e| matches!(e, egui::Event::Key { key: Key::Space, pressed: true, .. }));
    if !input.consume_key(Modifiers::NONE, Key::Space) {
        return false;
    }
    let mut before = at.unwrap_or_default();
    input.events.retain(|e| {
        let older = before > 0 && is_space_release(e);
        before = before.saturating_sub(1);
        !older
    });
    true
}

fn is_space_release(e: &egui::Event) -> bool {
    matches!(e, egui::Event::Key { key: Key::Space, pressed: false, .. })
}

/// Space was let go: the ringed item is added or taken out. Asked before the keys of a press act, so that it is the item
/// that was ringed then, and once more when all presses have acted (DRAW-074). `older`: only a release that stands before
/// the first press in the input counts, for a frame with one press shows what came after it too.
pub(super) fn let_go<D: Document>(doc: &mut D, ui: &Ui, older: bool) {
    let released = |i: &egui::InputState| {
        let press = |e: &&egui::Event| matches!(e, egui::Event::Key { pressed: true, .. });
        i.events.iter().take_while(|e| !(older && press(e))).any(is_space_release)
    };
    if !doc.editor().ring.space || !ui.input(released) {
        return;
    }
    let pointer = ui.input(|i| i.pointer.any_down() || i.pointer.any_pressed());
    let ringed = doc.editor().ring.at.as_ref().map(|a| a.item.id.clone());
    doc.editor_mut().ring.space = false;
    if let Some(id) = ringed.filter(|_| !pointer) {
        doc.pick(&id, true);
        note(doc.editor_mut());
    }
}

/// Esc: one level back; the picked point has taken its Esc before.
fn back<D: Document>(doc: &mut D) {
    let inside = doc.is_inside();
    if !doc.editor().selection.is_empty() {
        if inside {
            doc.deselect();
        } else {
            doc.clear_selection();
        }
    } else if inside {
        doc.leave_group();
        doc.editor_mut().ring.drop_ring();
        let mut items = search(doc);
        if let Some(n) = doc.editor().selection.first().and_then(|id| holding(&items, id)) {
            go_to(doc, items.swap_remove(n));
        }
    } else if doc.editor().ring.at.is_some() {
        doc.editor_mut().ring.drop_ring();
    } else {
        return;
    }
    doc.editor_mut().tool = Tool::Select;
    note(doc.editor_mut());
}

/// `+`, `-` and, for a file that is only shown, the key of "Fit to view".
fn view_keys<D: Document>(doc: &mut D, ui: &mut Ui) {
    let (inward, outward) = ui.input_mut(|i| {
        let inward = i.consume_key(Modifiers::NONE, Key::Plus) | i.consume_key(Modifiers::NONE, Key::Equals);
        (inward, i.consume_key(Modifiers::NONE, Key::Minus))
    });
    let ed = doc.editor_mut();
    for (pressed, factor) in [(inward, ZOOM), (outward, 1.0 / ZOOM)] {
        if pressed {
            ed.camera.zoom_about(ed.canvas, factor);
        }
    }
    // a file that can be changed runs the command with the other commands
    let fit = doc.history().is_none() && ui.input(|i| !i.modifiers.command && Command::Fit.shortcuts().any(|s| i.key_pressed(s.logical_key)));
    if fit {
        Command::Fit.run(doc, None);
    }
}

const ARROWS: [(Key, (f32, f32)); 4] = [(Key::ArrowLeft, (-1.0, 0.0)), (Key::ArrowRight, (1.0, 0.0)), (Key::ArrowUp, (0.0, -1.0)), (Key::ArrowDown, (0.0, 1.0))];

fn arrows<D: Document>(doc: &mut D, ui: &mut Ui) {
    // Shift is asked first: egui takes a key with Shift as the key without it too
    const COMMAND_SHIFT: Modifiers = Modifiers { shift: true, ..Modifiers::COMMAND };
    let held = [(COMMAND_SHIFT, true, true), (Modifiers::COMMAND, true, false), (Modifiers::SHIFT, false, true), (Modifiers::NONE, false, false)];
    for (key, dir) in ARROWS {
        for (modifiers, resize, shifted) in held {
            let presses = ui.input_mut(|i| i.count_and_consume_key(modifiers, key));
            if presses == 0 {
                continue;
            }
            let dir = Vec2::new(dir.0, dir.1);
            if !doc.editor().selection.is_empty() {
                // a picked point has taken its arrows before; what is only shown is not changed
                if doc.editor().picked_point.is_none() && doc.history().is_some() {
                    let step = if shifted { STEP * 10.0 } else { STEP };
                    nudge::press(doc, ui.ctx(), key, resize, dir * (step * presses as f32));
                }
            } else if shifted && !resize {
                doc.editor_mut().camera.pan(dir * -PAN);
            } else if !resize {
                arrow(doc, (dir.x, dir.y));
            }
        }
    }
}

/// The keys of the ring, for the canvas that has the keyboard. Those with Alt are the app's.
pub(super) fn keys<D: Document>(doc: &mut D, ui: &mut Ui) {
    follow(doc, ui);
    if ui.input(|i| i.modifiers.alt) {
        return;
    }
    // before what this press does: the release is older than it
    let_go(doc, ui, true);
    view_keys(doc, ui);
    arrows(doc, ui);
    // without a ring Tab leaves the canvas, also with something selected: that is the way to the toolbar and the style panel
    if doc.editor().ring.at.is_some() {
        for (modifiers, forward) in [(Modifiers::SHIFT, false), (Modifiers::NONE, true)] {
            if ui.input_mut(|i| i.consume_key(modifiers, Key::Tab)) {
                tab(doc, forward);
            }
        }
    }
    // what is only shown selects nothing
    if doc.history().is_some() {
        enter_key(doc, ui);
        space(doc, ui);
    }
    let level = !doc.editor().selection.is_empty() || doc.is_inside() || doc.editor().ring.at.is_some();
    if level && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        back(doc);
    }
}

/// The box of the ringed item.
pub(super) fn area(ed: &Editor) -> Option<Rect> {
    ed.ring.at.as_ref().map(|a| a.item.area)
}

/// What Enter has just made is selected: the ring goes on it and the view follows (DRAW-072). One made outside the group that is
/// gone into is no item of the ring, as after a click.
pub(super) fn placed<D: Document>(doc: &mut D) {
    note(doc.editor_mut());
    doc.editor_mut().ring.drop_ring();
    let Some(id) = doc.editor().selection.first().cloned() else { return };
    let mut items = search(doc);
    let Some(n) = holding(&items, &id) else { return };
    let item = items.swap_remove(n);
    let ed = doc.editor_mut();
    let room = library::visible(ed);
    keep_within(ed, item.area, room);
    put(doc, item);
}

/// The members of the ringed item; none without one.
pub(super) fn ringed(ed: &Editor) -> Vec<String> {
    ed.ring.at.as_ref().map(|a| a.item.members.clone()).unwrap_or_default()
}

/// The menu key with nothing selected: the ringed item is selected, so that the menu is about it. The place of the menu.
pub(super) fn menu_place<D: Document>(doc: &mut D) -> Option<Pos2> {
    let ringed = doc.editor().ring.at.as_ref().map(|a| (a.item.id.clone(), a.item.area.center()));
    if doc.editor().selection.is_empty() && doc.history().is_some() {
        if let Some((id, _)) = &ringed {
            doc.pick(id, false);
            note(doc.editor_mut());
        }
    }
    doc.selection_bounds().map(|b| b.center()).or_else(|| ringed.map(|r| r.1))
}

/// Which keys stay with the canvas instead of moving the focus: the arrows always, Tab only with a ring and Esc only while it has
/// something to do, so that Tab leaves the canvas otherwise.
fn hold_keys<D: Document>(doc: &D, ui: &Ui, resp: &egui::Response) {
    let ed = doc.editor();
    let tab = ed.ring.at.is_some();
    let escape = tab || !ed.selection.is_empty() || ed.picked_point.is_some() || ed.tool != Tool::Select || doc.is_inside();
    let filter = egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, tab, escape };
    ui.memory_mut(|m| m.set_focus_lock_filter(resp.id, filter));
}

/// A press on the canvas gives it the keyboard, unless a text box or the menu has it.
pub(super) fn take_keyboard<D: Document>(doc: &D, resp: &egui::Response) {
    let ed = doc.editor();
    let free = ed.editing_text.is_none() && !menu::is_open(ed);
    if free && (resp.is_pointer_button_down_on() || resp.clicked() || resp.drag_stopped()) {
        resp.request_focus();
    }
}

/// The keyboard comes back to the canvas when a text box that the keys opened has closed and nothing else has taken it.
pub(super) fn give_back<D: Document>(doc: &mut D, ui: &Ui, resp: &egui::Response) {
    if doc.editor().editing_text.is_some() {
        return;
    }
    if let Some(box_id) = doc.editor_mut().ring.back.take() {
        if ui.memory(|m| m.focused()).is_none_or(|f| f == box_id) {
            resp.request_focus();
        }
    }
}

/// The ring and its name and the line of the keys that work now, while the canvas has the keyboard; and which keys it keeps.
/// With the keyboard in the style panel, its line alone.
pub(super) fn paint<D: Document>(doc: &mut D, ui: &mut Ui, resp: &egui::Response, painter: &Painter) {
    follow(doc, ui);
    if !resp.has_focus() {
        // the style panel has the line too, with keys of its own (DRAW-073)
        if doc.editor().panel_keys.has() {
            key_line(doc, ui, painter);
        }
        return;
    }
    crate::clickable::canvas_focus::mark(ui.ctx(), resp.id);
    hold_keys(doc, ui, resp);
    let ed = doc.editor_mut();
    if let Some(at) = &ed.ring.at {
        let view = ed.camera.view(ed.canvas);
        let r = Rect::from_min_max(view.to_screen(at.item.area.min), view.to_screen(at.item.area.max)).expand(8.0);
        // dashed, so that it is told apart from the frame of a selection without its colour
        let stroke = Stroke::new(2.0, ui.visuals().selection.stroke.color);
        let corners = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
        painter.extend(Shape::dashed_line(&corners, stroke, 6.0, 4.0));
        let name = plate(ui, painter, &at.name, r.left_top(), egui::Align2::LEFT_BOTTOM, f32::INFINITY);
        ed.ui_rects.push("ring", r);
        ed.ui_rects.push("ring-name", name);
    }
    key_line(doc, ui, painter);
}

/// A short text on a ground of its own; where it was drawn.
fn plate(ui: &Ui, painter: &Painter, words: &str, at: Pos2, anchor: egui::Align2, width: f32) -> Rect {
    let galley = painter.layout(words.to_string(), crate::theme::mark_font(), ui.visuals().text_color(), width);
    let ground = anchor.anchor_size(at, galley.size() + Vec2::splat(8.0));
    painter.rect_filled(ground, CornerRadius::same(3), ui.visuals().window_fill);
    painter.rect_stroke(ground, CornerRadius::same(3), ui.visuals().window_stroke, StrokeKind::Outside);
    painter.galley(ground.min + Vec2::splat(4.0), galley, Color32::PLACEHOLDER);
    ground
}

/// Whether "Connect…" works on what is selected or ringed; asked of the file only when that or the file changed.
fn connects<D: Document>(doc: &mut D) -> bool {
    let stamp = doc.stamp();
    let ids = connect::chosen(doc.editor());
    if let Some((_, _, yes)) = doc.editor().ring.connects.as_ref().filter(|(s, of, _)| *s == stamp && *of == ids) {
        return *yes;
    }
    let yes = connect::why_off(doc).is_none();
    doc.editor_mut().ring.connects = Some((stamp, ids, yes));
    yes
}

/// The words for the keys that work now, above the bars at the lower edge.
fn key_words<D: Document>(doc: &D, menu: &str, connects: bool) -> String {
    let ed = doc.editor();
    let fit = Command::Fit.shortcuts().next().map(|s| s.logical_key.name()).unwrap_or_default();
    let keys = if ed.picked_point.is_some() {
        tr("draw-ring-keys-point")
    } else if doc.history().is_none() {
        tr_args("draw-ring-keys-shown", &[("menu", menu)])
    } else if place::puts(ed.tool) {
        tr("draw-ring-keys-tool")
    } else if matches!(ed.tool, Tool::Draw | Tool::Eraser) {
        tr("draw-ring-keys-pointer")
    } else if !ed.selection.is_empty() {
        let command = if cfg!(target_os = "macos") { "Cmd" } else { "Ctrl" };
        tr_args("draw-ring-keys-selected", &[("menu", menu), ("command", command)])
    } else if ed.ring.at.is_some() {
        tr_args("draw-ring-keys-ring", &[("menu", menu)])
    } else {
        tr("draw-ring-keys-none")
    };
    let key = Command::Connect.shortcuts().next().map(|s| s.logical_key.name()).unwrap_or_default();
    let mine = ed.picked_point.is_none() && doc.history().is_some() && connects;
    let connect = if mine { format!(" · {}", tr_args("draw-ring-keys-connect", &[("key", key)])) } else { String::new() };
    format!("{keys}{connect} · {}", tr_args("draw-ring-keys-view", &[("fit", fit)]))
}

fn key_line<D: Document>(doc: &mut D, ui: &Ui, painter: &Painter) {
    let words = if doc.editor().panel_keys.has() {
        tr("draw-ring-keys-style")
    } else {
        let connects = connects(doc);
        key_words(doc, &crate::clickable::menu_key::name(ui.ctx()), connects)
    };
    let ed = doc.editor_mut();
    let canvas = ed.canvas;
    let bottom = canvas.max.y - bars::bottom_room(canvas, ed.bar_sizes.zoom, ed.bar_sizes.arrange) - 4.0;
    // beside the style panel where it reaches down, and short of the legend
    let panel = ed.props_rect.filter(|p| p.max.y > bottom - 60.0).map(|p| p.max.x);
    let left = panel.map_or(canvas.min.x + 8.0, |x| x + 8.0);
    let width = (canvas.max.x - 24.0 - ed.bar_sizes.legend.x - left).max(120.0);
    let drawn = plate(ui, painter, &words, Pos2::new(left, bottom), egui::Align2::LEFT_BOTTOM, width);
    ed.ui_rects.push("keyline", drawn);
}
