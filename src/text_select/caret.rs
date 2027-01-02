//! The text cursor by keyboard (TXT-013, UX-002): in the text a view shows (a reading view, a mail, a chat message) a
//! mode with a caret that the arrows move, Shift selects with and Ctrl+C copies, and in which Tab reaches the links and
//! formulas. A view does nothing for it: its texts are drawn with [`super::paint`] in a [`super::scope`], which is all
//! the mode reads. Only the drawn blocks are kept; nothing here goes over the whole text of a note.
//!
//! Enter and the menu key make a click where the link is drawn, so it is only made when the link is in sight and nothing
//! is above it; a dialog or another layer that opens ends the mode.
//!
//! Outside the mode no event is looked at.

use eframe::egui::{self, vec2, Event, Id, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2};
use egui::text::CCursor;
use egui::text_selection::{visuals::paint_text_selection, CCursorRange};
use egui::{LayerId, Order};
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

/// A block of text as it was drawn.
struct Block {
    /// where it is in its region: the same when the region is scrolled
    at: Vec2,
    galley: Arc<egui::Galley>,
    /// where it is on the screen
    pos: Pos2,
    visible: bool,
    /// what of the screen shows it
    clip: Rect,
}

/// A place in the text: a character of the block at `at`.
#[derive(Clone, Copy, PartialEq)]
struct Point {
    at: Vec2,
    chars: usize,
}

/// A link or formula in a block, and the place on the screen where a click reaches it.
struct Spot {
    point: Point,
    screen: Pos2,
}

#[derive(Default)]
struct On {
    region: Option<Id>,
    /// the keys that open the menu of a link or formula
    menu: Vec<(Key, Modifiers)>,
    /// the blocks and spots of the last pass that drew the region, and of this one
    blocks: Vec<Block>,
    next: Vec<Block>,
    spots: Vec<Spot>,
    next_spots: Vec<Spot>,
    origin: Pos2,
    /// the layer the region is drawn in
    layer: Option<LayerId>,
    /// the windows and menus that were there when the mode began (`None` before its first pass)
    under: Option<Vec<LayerId>>,
    seen: bool,
    caret: Option<Point>,
    /// where the selection began
    anchor: Option<Point>,
    /// the caret moved: it is scrolled to when it is next drawn
    moved: bool,
}

/// The region that was asked for (`None`: the first one drawn) and the menu keys.
type Wanted = (Option<Id>, Vec<(Key, Modifiers)>);

#[derive(Default)]
pub(super) struct Caret {
    on: Option<On>,
    /// the region asked for, `None` for the first that is drawn with a visible text, and the menu keys
    want: Option<Wanted>,
    /// the region that had the keyboard last (a chat message)
    focused: Option<Id>,
    focused_drawn: bool,
    /// keys are for something else: a menu is open
    blocked: bool,
    /// the events of the passes to come: the release of a click that Enter or the menu key made, and the pointer's end
    then: VecDeque<Vec<Event>>,
    copy: Option<String>,
}

impl Block {
    fn end(&self) -> usize {
        self.galley.end().index.0
    }

    fn rect_of(&self, chars: usize) -> Rect {
        self.galley.pos_from_cursor(CCursor::new(chars)).translate(self.pos.to_vec2())
    }

    fn same_text(&self, other: &Arc<egui::Galley>) -> bool {
        Arc::ptr_eq(&self.galley, other) || self.galley.text() == other.text()
    }
}

/// The order of places: blocks from top to bottom, the ones of a row from left to right.
fn order(a: Point, b: Point) -> std::cmp::Ordering {
    a.at.y.total_cmp(&b.at.y).then(a.at.x.total_cmp(&b.at.x)).then(a.chars.cmp(&b.chars))
}

fn key_of(at: Vec2) -> (i32, i32) {
    (at.x.round() as i32, at.y.round() as i32)
}

/// The windows, menus and dialogs that are shown (tooltips, toasts and notices are not in the way).
fn layers(ctx: &egui::Context) -> Vec<LayerId> {
    ctx.memory(|m| m.areas().visible_layer_ids()).into_iter().filter(|l| matches!(l.order, Order::Middle | Order::Foreground) && !crate::notice_stack::is_notice(ctx, *l)).collect()
}

/// What egui copies of a selection that goes over several texts, piece by piece: a text on a line below is on a line of
/// its own (after an empty one when there is more room), one beside is apart by a space.
fn join(out: &mut String, last: &mut Option<Rect>, piece: &str, rect: Rect, row_height: f32) {
    if piece.is_empty() {
        return;
    }
    if let Some(last) = last.filter(|_| !out.is_empty()) {
        if last.bottom() <= rect.top() {
            out.push('\n');
            if row_height * 0.5 < rect.top() - last.bottom() {
                out.push('\n');
            }
        } else if out.chars().last().is_some_and(|c| !c.is_whitespace()) && !piece.starts_with(|c: char| c.is_whitespace() || c.is_ascii_punctuation()) {
            out.push(' ');
        }
    }
    out.push_str(piece);
    *last = Some(rect);
}

impl On {
    fn find(&self, p: Point) -> Option<usize> {
        self.blocks.iter().position(|b| (b.at - p.at).length_sq() < 0.25)
    }

    /// The selection, its ends in the order of the text.
    fn range(&self) -> Option<(Point, Point)> {
        let (a, c) = (self.anchor?, self.caret?);
        match order(a, c) {
            std::cmp::Ordering::Less => Some((a, c)),
            std::cmp::Ordering::Greater => Some((c, a)),
            std::cmp::Ordering::Equal => None,
        }
    }

    /// The characters of `block` that are selected.
    fn selected(&self, block: &Block) -> Option<CCursorRange> {
        let (from, to) = self.range()?;
        let first = Point { at: block.at, chars: 0 };
        let last = Point { at: block.at, chars: block.end() };
        if order(last, from).is_le() || order(first, to).is_ge() {
            return None;
        }
        let a = if (from.at - block.at).length_sq() < 0.25 { from.chars } else { 0 };
        let b = if (to.at - block.at).length_sq() < 0.25 { to.chars } else { block.end() };
        (a < b).then(|| CCursorRange::two(CCursor::new(a), CCursor::new(b)))
    }

    /// What Ctrl+C copies.
    fn text(&self) -> String {
        let (mut out, mut last) = (String::new(), None);
        for block in &self.blocks {
            if let Some(range) = self.selected(block) {
                let rect = block.galley.rect.translate(block.at);
                let row = block.galley.rows.first().map_or(rect.height(), |r| r.height());
                join(&mut out, &mut last, range.slice_str(block.galley.text()), rect, row);
            }
        }
        out
    }

    /// Is the text under the caret or where the selection began another one in this pass?
    fn changed(&self) -> bool {
        let now: HashMap<(i32, i32), &Block> = self.next.iter().map(|b| (key_of(b.at), b)).collect();
        let mut held = [self.caret, self.anchor].into_iter().flatten().filter_map(|p| self.find(p));
        held.any(|i| now.get(&key_of(self.blocks[i].at)).is_none_or(|b| !b.same_text(&self.blocks[i].galley)))
    }

    /// Where the caret goes with `key`: within its block as in a text, from its edge into the block before or after it.
    fn step(&self, i: usize, chars: usize, os: egui::os::OperatingSystem, event: &Event) -> Option<Point> {
        let Event::Key { key, .. } = event else { return None };
        let block = &self.blocks[i];
        let galley = &block.galley;
        let here = CCursor::new(chars);
        let row = galley.layout_from_cursor(here).row;
        let x = block.rect_of(chars).center().x;
        let before = |chars_of: &dyn Fn(&Block) -> usize| i.checked_sub(1).map(|j| Point { at: self.blocks[j].at, chars: chars_of(&self.blocks[j]) });
        let after = |chars_of: &dyn Fn(&Block) -> usize| self.blocks.get(i + 1).map(|b| Point { at: b.at, chars: chars_of(b) });
        let in_row = |b: &Block, y: f32| b.galley.cursor_from_pos(vec2(x - b.pos.x, y)).index.0;
        match key {
            Key::ArrowLeft if chars == 0 => before(&|b| b.end()),
            Key::ArrowRight if chars >= block.end() => after(&|_| 0),
            Key::ArrowUp if row == 0 => before(&|b| in_row(b, b.galley.size().y - 1.0)),
            Key::ArrowDown if row + 1 >= galley.rows.len() => after(&|b| in_row(b, 1.0)),
            _ => {
                let mut range = CCursorRange::one(here);
                range.on_event(os, event, galley, Id::NULL).then_some(Point { at: block.at, chars: range.primary.index.0 })
            }
        }
    }

    /// Put the caret on a place; with `select` the selection begins or goes on.
    fn go(&mut self, to: Point, select: bool) {
        self.anchor = if select { self.anchor.or(self.caret) } else { None };
        self.caret = Some(to);
        self.moved = true;
    }

    /// The link or formula after the caret (before it with `back`), round and round.
    fn jump(&mut self, back: bool) {
        let Some(caret) = self.caret else { return };
        let next = if back { self.spots.iter().rev().find(|s| order(s.point, caret).is_lt()).or(self.spots.last()) } else { self.spots.iter().find(|s| order(s.point, caret).is_gt()).or(self.spots.first()) };
        if let Some(point) = next.map(|s| s.point) {
            self.go(point, false);
        }
    }

    /// Where a click reaches the link or formula the caret is on: only where it is in sight and nothing is above it,
    /// else the caret is scrolled to and nothing is clicked.
    fn reach(&mut self, ctx: &egui::Context) -> Option<Pos2> {
        let spot = self.spots.iter().find(|s| Some(s.point) == self.caret)?;
        let (point, screen) = (spot.point, spot.screen);
        let shown = self.find(point).is_some_and(|i| self.blocks[i].clip.contains(screen)) && ctx.layer_id_at(screen).is_none_or(|l| Some(l) == self.layer);
        self.moved |= !shown;
        shown.then_some(screen)
    }

    /// Whether a layer was opened above the region since the mode began, or a popup: the keys are for it.
    fn covered(&mut self, ctx: &egui::Context) -> bool {
        let now = layers(ctx);
        let Some(under) = self.under.as_mut() else {
            self.under = Some(now);
            return false;
        };
        let new = now.iter().any(|l| Some(*l) != self.layer && !under.contains(l));
        // (one that was closed counts as new when it opens again)
        under.retain(|l| now.contains(l));
        new || egui::Popup::is_any_open(ctx)
    }
}

impl Caret {
    /// Ask for the mode in `region`, else in the chat message that had the keyboard last, else in the first text drawn.
    pub(super) fn start(&mut self, region: Option<Id>, menu: Vec<(Key, Modifiers)>) {
        self.on = None;
        self.want = Some((region.or(self.focused), menu));
        // nothing that the resting pointer is on opens above the text while the keys have it
        self.then.push_back(vec![Event::PointerGone]);
    }

    pub(super) fn focused(&mut self, region: Id) {
        (self.focused, self.focused_drawn) = (Some(region), true);
    }

    pub(super) fn end(&mut self) {
        self.on = None;
        self.want = None;
    }

    pub(super) fn active(&self) -> bool {
        self.on.is_some()
    }

    /// Is something selected in one of the regions that are being drawn (which then draw all of their text)?
    pub(super) fn selecting(&self, drawing: &[Id]) -> bool {
        self.on.as_ref().is_some_and(|on| on.anchor.is_some() && on.region.is_some_and(|r| drawing.contains(&r)))
    }

    /// A region begins to be drawn at `origin`.
    pub(super) fn region(&mut self, id: Id, origin: Pos2) {
        self.focused_drawn |= self.focused == Some(id);
        if self.on.is_none() {
            if let Some((_, menu)) = self.want.as_ref().filter(|(want, _)| want.is_none_or(|w| w == id)) {
                self.on = Some(On { region: Some(id), menu: menu.clone(), ..Default::default() });
            }
        }
        if let Some(on) = self.on.as_mut().filter(|on| on.region == Some(id)) {
            on.origin = origin;
            on.seen = true;
            on.layer = None;
            on.next.clear();
            on.next_spots.clear();
        }
    }

    /// The region is drawn: a new mode has its caret at the first visible block, else it looks on.
    pub(super) fn region_done(&mut self, id: Id) {
        let Some(on) = self.on.as_mut().filter(|on| on.region == Some(id) && on.caret.is_none()) else { return };
        match on.next.iter().find(|b| b.visible) {
            Some(b) => {
                on.caret = Some(Point { at: b.at, chars: 0 });
                self.want = None;
            }
            None => self.on = None,
        }
    }

    /// A block of text of one of the regions in `drawing` is being painted at `pos`: it is painted with the selection and
    /// the caret, `true`, or left to be painted as ever.
    pub(super) fn paint(&mut self, ui: &egui::Ui, drawing: &[Id], pos: Pos2, galley: &Arc<egui::Galley>, colour: egui::Color32) -> bool {
        let Some(on) = self.on.as_mut().filter(|on| on.region.is_some_and(|r| drawing.contains(&r))) else { return false };
        let at = pos - on.origin;
        let visible = ui.clip_rect().intersects(galley.rect.translate(pos.to_vec2()));
        on.layer = Some(ui.layer_id());
        on.next.push(Block { at, galley: galley.clone(), pos, visible, clip: ui.clip_rect() });
        let block = on.next.last().expect("just pushed");
        let caret = on.caret.filter(|c| (c.at - at).length_sq() < 0.25);
        let selected = on.selected(block);
        if caret.is_none() && selected.is_none() {
            return false;
        }
        let mut marked = galley.clone();
        if let Some(range) = &selected {
            paint_text_selection(&mut marked, ui.visuals(), range, None);
        }
        ui.painter().galley(pos, marked, colour);
        if let Some(caret) = caret {
            let rect = block.rect_of(caret.chars);
            ui.painter().rect_filled(Rect::from_min_size(rect.min, vec2(2.0, rect.height())), 0.0, crate::theme::palette().text_strong);
            if std::mem::take(&mut on.moved) {
                ui.scroll_to_rect(rect.expand(rect.height()), None);
            }
        }
        true
    }

    /// Links or formulas start at these characters of the block painted last.
    pub(super) fn spots(&mut self, galley: &egui::Galley, pos: Pos2, chars: impl IntoIterator<Item = usize>) {
        let Some(on) = self.on.as_mut() else { return };
        let at = pos - on.origin;
        if !on.next.last().is_some_and(|b| (b.at - at).length_sq() < 0.25) {
            return;
        }
        let mut chars: Vec<usize> = chars.into_iter().collect();
        chars.sort_unstable();
        chars.dedup();
        for c in chars {
            let screen = galley.pos_from_cursor(CCursor::new(c)).translate(pos.to_vec2()).center() + vec2(3.0, 0.0);
            on.next_spots.push(Spot { point: Point { at, chars: c }, screen });
        }
    }

    /// The pass is over: what was drawn is what the keys go by from now. The mode ends when the region was not drawn or
    /// the text under the caret or the selection's start is another one.
    pub(super) fn pass_done(&mut self, ctx: &egui::Context) {
        self.blocked = egui::Popup::is_any_open(ctx);
        // a message that is not shown any more is not the one that had the keyboard
        if !std::mem::take(&mut self.focused_drawn) {
            self.focused = None;
        }
        let Some(on) = self.on.as_mut() else {
            self.want = None;
            return;
        };
        if !std::mem::take(&mut on.seen) || on.next.is_empty() {
            self.on = None;
            return;
        }
        if on.changed() || on.covered(ctx) {
            self.on = None;
            return;
        }
        let first = on.blocks.is_empty();
        on.blocks = std::mem::take(&mut on.next);
        on.spots = std::mem::take(&mut on.next_spots);
        on.spots.sort_by(|a, b| order(a.point, b.point));
        if ctx.text_edit_focused() {
            // the field that had the keyboard when the mode was asked for gives it up; one that takes it later ends it
            match ctx.memory(|m| m.focused()).filter(|_| first) {
                Some(id) => ctx.memory_mut(|m| m.surrender_focus(id)),
                None => self.on = None,
            }
        }
        if first {
            ctx.request_repaint();
        }
    }

    pub(super) fn take_copy(&mut self) -> Option<String> {
        self.copy.take()
    }

    /// The keys of the mode are taken before anything else sees them.
    pub(super) fn input(&mut self, ctx: &egui::Context, input: &mut RawInput) {
        if let Some(events) = self.then.pop_front() {
            input.events.extend(events);
            if self.then.is_empty() {
                crate::clickable::menu_key::click_is_by_key(ctx, false);
            }
            ctx.request_repaint();
        }
        if self.blocked || self.on.as_ref().is_none_or(|on| on.caret.is_none()) {
            return;
        }
        for event in std::mem::take(&mut input.events) {
            if !self.take(ctx, &event, &mut input.events) {
                input.events.push(event);
            }
        }
    }

    /// Whether `event` is the mode's; a click it stands for goes into `out`.
    fn take(&mut self, ctx: &egui::Context, event: &Event, out: &mut Vec<Event>) -> bool {
        let Some(on) = self.on.as_mut() else { return false };
        let click = match event {
            Event::Copy => {
                self.copy = Some(on.text()).filter(|t| !t.is_empty());
                None
            }
            Event::Key { key, pressed: true, modifiers, .. } => {
                let menu = on.menu.iter().any(|(k, m)| k == key && modifiers.matches_exact(*m));
                match key {
                    _ if menu => on.reach(ctx).map(|p| (p, PointerButton::Secondary)),
                    Key::Escape if modifiers.is_none() => {
                        self.on = None;
                        None
                    }
                    Key::Enter if modifiers.is_none() => on.reach(ctx).map(|p| (p, PointerButton::Primary)),
                    Key::Tab if !modifiers.ctrl && !modifiers.alt => {
                        on.jump(modifiers.shift);
                        None
                    }
                    Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown | Key::Home | Key::End if !modifiers.alt => {
                        if let Some(caret) = on.caret {
                            // a caret that was scrolled away begins again at what is visible
                            let to = match on.find(caret) {
                                Some(i) => on.step(i, caret.chars, ctx.os(), event),
                                None => on.blocks.iter().find(|b| b.visible).map(|b| Point { at: b.at, chars: 0 }),
                            };
                            if let Some(to) = to {
                                on.go(to, modifiers.shift);
                            }
                        }
                        None
                    }
                    _ => return false,
                }
            }
            _ => return false,
        };
        if let Some((pos, button)) = click {
            let press = |pressed| Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE };
            out.push(Event::PointerMoved(pos));
            out.push(press(true));
            self.then.extend([vec![press(false)], vec![Event::PointerGone]]);
            crate::clickable::menu_key::click_is_by_key(ctx, button == PointerButton::Secondary);
            // what was clicked has the keys now
            self.on = None;
        }
        ctx.request_repaint();
        true
    }
}
