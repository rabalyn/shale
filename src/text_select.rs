//! Selecting and copying the text a view shows (TXT-001 to TXT-007). The selection itself is egui's own
//! (`LabelSelectionState`, also across several texts). This module adds what egui does not do:
//!
//! - [`paint`] and [`label`] draw a text so that it can be selected; views that paint their own text call them,
//! - [`region`] is one thing that "Select all" and the right-click menu are about (a note, a message, an item),
//! - the menu entries Copy and Select all ([`entries`]), also for the menus a view has already,
//! - a right click keeps the selection, a plain click leaves none, and a text field that has the keyboard keeps its
//!   copy and select-all keys,
//! - [`text_cursor`] starts the caret of the keyboard in such a text (TXT-013, `caret`).
//!
//! Select all does not rely on what happens to be laid out: while it holds, a view that leaves out what is far from
//! the visible part draws all of the region ([`all_of_region`]), and the text of every block is gathered.

mod caret;

use eframe::egui::{self, Color32, Event, Galley, Id, InnerResponse, Key, PointerButton, Pos2, Rect, Response, Sense, Ui};
use egui::text_selection::{visuals::paint_text_selection, CCursorRange, LabelSelectionState};
use std::sync::Arc;

/// "Select all" of one region.
struct All {
    region: Id,
    /// the text gathered in the last pass that drew the region
    text: String,
    /// the text being gathered in this pass
    gathering: String,
    /// where the block that was gathered last is
    last: Option<Rect>,
    /// was the region drawn in this pass
    seen: bool,
}

#[derive(Default)]
struct State {
    /// the text of the selection that was made by dragging or by a double or triple click
    selected: Option<String>,
    /// a right click was made after the selection: what egui reports from now on is not a selection of the person
    frozen: bool,
    all: Option<All>,
    /// the regions that are being drawn, the innermost last
    drawing: Vec<Id>,
    /// the region the last right click was in: the menu a view has of its own offers Select all for it
    menu_region: Option<Id>,
    /// a region inside the one being drawn took the right click of this pass
    claimed: bool,
    /// the row under the pointer at the last right click on a view, for its "Copy line"
    line: Option<(Id, String)>,
    /// where the primary button was pressed last: a selection that was dragged from there belongs to that view
    press: Option<(egui::LayerId, Pos2)>,
    /// a menu that a text has of its own (a formula, an archived page) was drawn with [`more_entries`] in this pass,
    /// and in the one before
    own_menu: bool,
    own_menu_before: bool,
    caret: caret::Caret,
}

#[derive(Default)]
struct TextSelect {
    state: State,
}

/// The separator between the text gathered before and the block at `rect`: what egui does between the texts of one
/// selection, with a tab between the cells of a table (the cells end in one).
fn separator(before: &str, last: Rect, rect: Rect, row_height: f32) -> &'static str {
    if last.bottom() <= rect.top() + 1.0 {
        return if rect.top() - last.bottom() > row_height * 0.5 { "\n\n" } else { "\n" };
    }
    if before.ends_with(char::is_whitespace) {
        ""
    } else {
        " "
    }
}

impl egui::Plugin for TextSelect {
    fn debug_name(&self) -> &'static str {
        "TextSelect"
    }

    fn input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        self.state.caret.input(ctx, input);
    }

    fn on_begin_pass(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let typing = ctx.text_edit_focused();
        let (copy, field_key, pressed, secondary, escape, pointer) = ctx.input(|i| {
            let copy = i.events.iter().any(|e| matches!(e, Event::Copy));
            let field_key = copy || i.events.iter().any(|e| matches!(e, Event::Cut | Event::Key { key: Key::A, pressed: true, .. }));
            (copy, field_key, i.pointer.primary_pressed(), i.pointer.button_pressed(PointerButton::Secondary), i.key_pressed(Key::Escape), i.pointer.interact_pos())
        });
        let s = &mut self.state;
        s.drawing.clear();
        if let Some(text) = s.caret.take_copy() {
            ui.copy_text(text);
        }
        s.claimed = false;
        s.own_menu_before = std::mem::take(&mut s.own_menu);
        // (a press on a menu is no press beside the selection)
        // (a view in a popup of its own, like the event of the calendar, is in the foreground too: only an open menu counts)
        let menu_open = egui::Popup::is_any_open(&ctx) || s.own_menu_before;
        let in_menu = menu_open && pointer.and_then(|p| ctx.layer_id_at(p)).is_some_and(|l| l.order == egui::Order::Foreground);
        if pressed && !in_menu {
            s.press = pointer.and_then(|p| ctx.layer_id_at(p).map(|l| (l, p)));
            s.frozen = false;
            s.all = None;
            s.selected = None;
            s.caret.end();
        }
        if secondary {
            s.frozen = true;
        }
        if escape {
            s.all = None;
            s.selected = None;
        }
        // a field that has the keyboard keeps its own keys: an old selection is not copied over its text
        if typing && field_key {
            s.all = None;
            s.selected = None;
            ctx.plugin::<LabelSelectionState>().lock().clear_selection();
        }
        if let Some(all) = &mut s.all {
            all.seen = false;
            if copy && !all.text.is_empty() {
                ui.copy_text(all.text.clone());
            }
        }
    }

    fn on_end_pass(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let s = &mut self.state;
        s.caret.pass_done(&ctx);
        let menu = egui::Popup::is_any_open(&ctx) || s.own_menu;
        if let Some(all) = &mut s.all {
            // a view that is not shown any more has nothing to copy
            if !all.seen {
                s.all = None;
            }
        }
        let plain_click = ctx.input(|i| i.pointer.primary_clicked() && !i.modifiers.shift && !i.pointer.button_double_clicked(PointerButton::Primary) && !i.pointer.button_triple_clicked(PointerButton::Primary));
        let selection = ctx.plugin::<LabelSelectionState>();
        if plain_click && !menu {
            // egui keeps an empty selection after a click, and copies the whole text of it
            selection.lock().clear_selection();
            s.selected = None;
            return;
        }
        if !selection.lock().has_selection() {
            // (the press on a menu entry ends egui's selection; the menu still copies it)
            if !menu {
                s.selected = None;
            }
            return;
        }
        if s.frozen || ctx.text_edit_focused() {
            return;
        }
        let settled = ctx.output(|o| {
            o.commands.iter().rev().find_map(|c| match c {
                egui::OutputCommand::TextSelectionSettled(t) => Some(t.clone()),
                _ => None,
            })
        });
        if let Some(text) = settled {
            s.selected = Some(text);
        }
    }
}

fn with<R>(ctx: &egui::Context, f: impl FnOnce(&mut State) -> R) -> R {
    let plugin = ctx.plugin_or_default::<TextSelect>();
    let mut plugin = plugin.lock();
    f(&mut plugin.state)
}

/// Whether Select all holds for the region that is being drawn: it is then drawn completely, also what is far from
/// the visible part.
pub(crate) fn all_of_region(ctx: &egui::Context) -> bool {
    with(ctx, |s| s.all.as_ref().is_some_and(|a| s.drawing.contains(&a.region)))
}

/// Whether `ui`, which leaves out what is far from the visible part, has to draw all of it: Select all holds for the
/// region that is being drawn, or a selection is being made or exists that was started in it. A block that is not drawn
/// gives no text to a copy, so it would be missing without a word (TXT-005).
pub(crate) fn keeps_all(ui: &Ui) -> bool {
    let ctx = ui.ctx();
    if all_of_region(ctx) || with(ctx, |s| s.caret.selecting(&s.drawing)) {
        return true;
    }
    let Some((layer, at)) = with(ctx, |s| s.press) else { return false };
    layer == ui.layer_id() && ui.clip_rect().contains(at) && ctx.plugin::<LabelSelectionState>().lock().has_selection()
}

/// Add `text`, shown at `rect`, to what Select all of the region that is being drawn copies; whether Select all holds
/// for it. For what is shown but not a text of its own (a typeset formula: its source).
pub(crate) fn gather(ctx: &egui::Context, rect: Rect, row_height: Option<f32>, text: &str) -> bool {
    with(ctx, |s| {
        let Some(all) = s.all.as_mut().filter(|a| s.drawing.contains(&a.region)) else { return false };
        if let Some(last) = all.last {
            let sep = separator(&all.gathering, last, rect, row_height.unwrap_or(rect.height()));
            all.gathering.push_str(sep);
        }
        all.gathering.push_str(text);
        all.last = Some(rect);
        true
    })
}

/// Whether a region is being drawn (what is drawn then is part of it).
pub(crate) fn inside_region(ctx: &egui::Context) -> bool {
    with(ctx, |s| !s.drawing.is_empty())
}

/// What a selectable text senses besides what it senses anyway: a drag, except on a touch screen, where a drag
/// scrolls. The drag makes it no stop of the Tab key (TXT-012).
pub(crate) fn sense(ui: &Ui, sense: Sense) -> Sense {
    if ui.input(|i| i.has_touch_screen()) {
        sense
    } else {
        // (`Sense::drag()` is focusable too; a text that is only selected by dragging is not a control)
        sense | (Sense::drag() - Sense::FOCUSABLE)
    }
}

/// Start the text cursor (TXT-013) in the region `region`, else in the chat message that had the keyboard last, else in
/// the first text that is drawn; `menu` are the keys that open the menu of a link or formula in it.
pub(crate) fn text_cursor(ctx: &egui::Context, region: Option<Id>, menu: Vec<(Key, egui::Modifiers)>) {
    with(ctx, |s| {
        s.selected = None;
        s.all = None;
        s.caret.start(region, menu);
    });
    ctx.plugin::<LabelSelectionState>().lock().clear_selection();
    ctx.request_repaint();
}

/// The region `region` has the keyboard: the text cursor goes there.
pub(crate) fn has_keyboard(ctx: &egui::Context, region: Id) {
    with(ctx, |s| s.caret.focused(region));
}

/// Links or formulas start at these characters of the text painted last with [`paint`]: Tab reaches them, Enter clicks
/// them and the menu key right-clicks them. `chars` is only asked for while the text cursor is there.
pub(crate) fn spots<I: IntoIterator<Item = usize>>(ctx: &egui::Context, galley: &Galley, pos: Pos2, chars: impl FnOnce() -> I) {
    with(ctx, |s| {
        if s.caret.active() {
            s.caret.spots(galley, pos, chars());
        }
    });
}

/// [`spots`] for links and formulas that are known by the bytes of the text they are in.
pub(crate) fn spots_at_bytes<I: IntoIterator<Item = usize>>(ctx: &egui::Context, galley: &Galley, pos: Pos2, bytes: impl FnOnce() -> I) {
    spots(ctx, galley, pos, || bytes().into_iter().map(|b| galley.job.text.get(..b).map_or(0, |t| t.chars().count())).collect::<Vec<_>>());
}

/// Paint `galley` at `pos` so that it can be selected. `response` is the one of the room the text has; it must sense
/// what [`sense`] says, and its click still does what it did.
pub(crate) fn paint(ui: &Ui, response: &Response, pos: Pos2, galley: Arc<Galley>, colour: Color32) {
    let all = gather(ui.ctx(), galley.rect.translate(pos.to_vec2()), galley.rows.first().map(|r| r.height()), galley.text());
    if !ui.style().interaction.selectable_labels {
        ui.painter().galley(pos, galley, colour);
        return;
    }
    if all {
        let mut marked = galley;
        let everything = CCursorRange::select_all(&marked);
        paint_text_selection(&mut marked, ui.visuals(), &everything, None);
        ui.painter().galley(pos, marked, colour);
        return;
    }
    let ctx = ui.ctx().clone();
    if with(&ctx, |s| s.caret.paint(ui, &s.drawing, pos, &galley, colour)) {
        return;
    }
    // the person takes text of a view: the keyboard is not a field's any more, so that Ctrl+C copies it
    if (response.drag_started_by(PointerButton::Primary) || response.double_clicked()) && ui.ctx().text_edit_focused() {
        if let Some(id) = ui.memory(|m| m.focused()) {
            ui.memory_mut(|m| m.surrender_focus(id));
        }
    }
    // a right click keeps the selection: egui would put the cursor where the button is pressed
    let right = ui.input(|i| i.pointer.button_down(PointerButton::Secondary) || i.pointer.button_released(PointerButton::Secondary));
    let mut response = response.clone();
    if right {
        response.flags.remove(egui::response::Flags::IS_POINTER_BUTTON_DOWN_ON);
        response.sense = Sense::click();
    }
    LabelSelectionState::label_text_selection(ui, &response, pos, galley, colour, egui::Stroke::NONE);
}

/// A label whose text can be selected, and is part of its region's Select all.
pub(crate) fn label(ui: &mut Ui, label: egui::Label) -> Response {
    let sense = sense(ui, Sense::hover());
    let (pos, galley, response) = label.sense(sense).layout_in_ui(ui);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, ui.is_enabled(), galley.text()));
    let colour = ui.visuals().text_color();
    paint(ui, &response, pos, galley, colour);
    if response.clicked() {
        let frame = ui.ctx().cumulative_frame_nr();
        ui.ctx().data_mut(|d| d.insert_temp(plain_click(), frame));
    }
    response
}

fn plain_click() -> egui::Id {
    egui::Id::unique("shale-plain-text-click")
}

/// Whether a text of [`label`], one with no click of its own, was clicked in this frame (not dragged over). It takes the
/// press from what lies under it, which asks here to act on the click all the same (EDIT-084).
pub(crate) fn plain_clicked(ctx: &egui::Context) -> bool {
    let frame = ctx.cumulative_frame_nr();
    ctx.data(|d| d.get_temp::<u64>(plain_click())) == Some(frame)
}

/// A clickable label (`crate::clickable::clickable`) whose text can also be selected: a click does what it did, a drag
/// selects, and the text is part of its region's Select all.
pub(crate) fn link(ui: &mut Ui, label: egui::Label) -> Response {
    let sense = sense(ui, Sense::click());
    let hover = ui.painter().add(egui::Shape::Noop);
    let (pos, galley, response) = label.sense(sense).layout_in_ui(ui);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Link, ui.is_enabled(), galley.text()));
    let response = crate::clickable::marked(ui, hover, response);
    let colour = ui.visuals().text_color();
    paint(ui, &response, pos, galley.clone(), colour);
    spots(ui.ctx(), &galley, pos, || [0]);
    response
}

/// Draw `add` as part of the region `id`, without a menu of its own (the view has one, and puts [`entries`] in it).
pub(crate) fn scope<R>(ui: &mut Ui, id: Id, add: impl FnOnce(&mut Ui) -> R) -> InnerResponse<R> {
    let ctx = ui.ctx().clone();
    let origin = ui.cursor().min;
    with(&ctx, |s| {
        s.drawing.push(id);
        s.caret.region(id, origin);
        if let Some(all) = s.all.as_mut().filter(|a| a.region == id) {
            all.gathering.clear();
            all.last = None;
            all.seen = true;
        }
    });
    let out = ui.scope(add);
    with(&ctx, |s| {
        s.drawing.pop();
        s.caret.region_done(id);
        if let Some(all) = s.all.as_mut().filter(|a| a.region == id) {
            all.text.clone_from(&all.gathering);
        }
    });
    if out.response.container_secondary_clicked() {
        with(&ctx, |s| {
            s.menu_region = Some(id);
            s.claimed = true;
        });
    }
    out
}

/// Draw `add` as the region `id`, with the right-click menu Copy and Select all. A click that already opened a menu
/// of something in it (a formula) does not open a second one: that menu has the [`entries`].
pub(crate) fn region<R>(ui: &mut Ui, id: Id, add: impl FnOnce(&mut Ui) -> R) -> R {
    let out = scope(ui, id, add);
    if !other_menu(ui.ctx()) {
        crate::clickable::menu_key::container_context_menu(&out.response, &out.response, |ui| {
            if entries(ui, id) {
                ui.close();
            }
        });
    }
    out.inner
}

/// The texts that were painted into the layer of `ui` since the shape `from`, in the part that is visible, as rows
/// from top to bottom, the texts of a row from left to right.
fn painted_rows(ui: &Ui, from: usize) -> Vec<Vec<(Rect, String)>> {
    fn walk(shape: &egui::Shape, clip: Rect, out: &mut Vec<(Rect, String)>) {
        match shape {
            egui::Shape::Text(t) => {
                let rect = t.galley.rect.translate(t.pos.to_vec2());
                let text = t.galley.text().trim_end();
                if !text.is_empty() && clip.intersects(rect) {
                    out.push((rect, text.to_string()));
                }
            }
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| walk(s, clip, out)),
            _ => {}
        }
    }
    let layer = ui.layer_id();
    let mut texts = Vec::new();
    ui.ctx().graphics(|g| {
        for c in g.get(layer).into_iter().flat_map(|l| l.all_entries().skip(from)) {
            walk(&c.shape, c.clip_rect, &mut texts);
        }
    });
    texts.sort_by(|a, b| a.0.top().total_cmp(&b.0.top()));
    let mut rows: Vec<Vec<(Rect, String)>> = Vec::new();
    for (rect, text) in texts {
        match rows.last_mut() {
            Some(row) if row.first().is_some_and(|(first, _)| rect.center().y < first.bottom() && first.center().y > rect.top()) => row.push((rect, text)),
            _ => rows.push(vec![(rect, text)]),
        }
    }
    rows.iter_mut().for_each(|row| row.sort_by(|a, b| a.0.left().total_cmp(&b.0.left())));
    rows
}

/// A row as a line, its parts apart by a tab.
fn line_of(row: &[(Rect, String)]) -> String {
    row.iter().map(|(_, t)| t.as_str()).collect::<Vec<_>>().join("\t")
}

/// Draw a whole view, panel or pane: its right-click menu has Copy, Copy line (the row under the pointer, where
/// nothing can be dragged over) and Select all (what is shown, as lines). An item in it that is a [`region`], and a
/// menu of the view's own, come first.
pub(crate) fn view<R>(ui: &mut Ui, id: Id, add: impl FnOnce(&mut Ui) -> R) -> R {
    let ctx = ui.ctx().clone();
    let layer = ui.layer_id();
    let from = ctx.graphics(|g| g.get(layer).map_or(0, |l| l.next_idx().0));
    let menu_before = egui::Popup::is_any_open(&ctx);
    let out = ui.scope(add);
    let response = out.response;
    let clicked = response.container_secondary_clicked();
    let claimed = clicked && with(&ctx, |s| s.claimed);
    let own = claimed || (clicked && !menu_before && egui::Popup::is_any_open(&ctx));
    let holds = with(&ctx, |s| s.all.as_ref().is_some_and(|a| a.region == id));
    if clicked || holds {
        let rows = painted_rows(ui, from);
        if clicked {
            let at = ctx.input(|i| i.pointer.interact_pos());
            let line = at.and_then(|p| rows.iter().find(|row| row.iter().any(|(r, _)| r.y_range().contains(p.y))).map(|row| line_of(row)));
            with(&ctx, |s| {
                s.line = line.map(|l| (id, l));
                // (a row's own menu has the entries of the view, an item's those of the item)
                if !claimed {
                    s.menu_region = Some(id);
                }
            });
        }
        if holds {
            let marked = ui.visuals().selection.bg_fill.gamma_multiply(0.4);
            for (rect, _) in rows.iter().flatten() {
                ui.painter().rect_filled(*rect, 0.0, marked);
            }
            let text = rows.iter().map(|row| line_of(row)).collect::<Vec<_>>().join("\n");
            with(&ctx, |s| {
                if let Some(all) = s.all.as_mut() {
                    all.seen = true;
                    all.text = text;
                }
            });
        }
    }
    if !own && !other_menu(&ctx) {
        response.container_context_menu(|ui| {
            if entries(ui, id) {
                ui.close();
            }
        });
    }
    out.inner
}

/// Whether a menu of something in a text is open (a formula, an archived page): it has the entries, a second menu
/// is not opened.
fn other_menu(ctx: &egui::Context) -> bool {
    with(ctx, |s| s.own_menu || s.own_menu_before)
}

/// The entries of a right-click menu for the text of `region`: Copy (the selection, or all of the region after
/// Select all) and Select all. Whether one was chosen: the menu then closes.
#[must_use]
pub(crate) fn entries(ui: &mut Ui, region: Id) -> bool {
    let ctx = ui.ctx().clone();
    let copy = with(&ctx, |s| s.all.as_ref().filter(|a| a.region == region).map(|a| a.text.clone()).or_else(|| s.selected.clone())).filter(|t| !t.is_empty());
    let mut chosen = false;
    if ui.add_enabled(copy.is_some(), egui::Button::new("Copy")).clicked() {
        ui.copy_text(copy.unwrap_or_default());
        chosen = true;
    }
    if let Some(line) = with(&ctx, |s| s.line.as_ref().filter(|(of, _)| *of == region).map(|(_, l)| l.clone())) {
        if ui.button("Copy line").clicked() {
            ui.copy_text(line);
            chosen = true;
        }
    }
    if ui.button("Select all").clicked() {
        ctx.plugin::<LabelSelectionState>().lock().clear_selection();
        with(&ctx, |s| {
            s.selected = None;
            s.all = Some(All { region, text: String::new(), gathering: String::new(), last: None, seen: true });
        });
        ctx.request_repaint();
        chosen = true;
    }
    chosen
}

/// [`entries`] in a group of their own, for a menu a view has already: they are about the region that the right
/// click was in. Nothing where there is none.
#[must_use]
pub(crate) fn more_entries(ui: &mut Ui) -> bool {
    with(ui.ctx(), |s| s.own_menu = true);
    let Some(region) = with(ui.ctx(), |s| s.menu_region) else { return false };
    ui.separator();
    entries(ui, region)
}

/// The tail a cell of a table gets so that the copied cells of a row are apart by a tab: a tab set so small that
/// it takes no room. Only while something is selected or being selected: otherwise the cell is as it is shown.
pub(crate) fn cell_tail(galley: &Arc<Galley>, ctx: &egui::Context) -> Arc<Galley> {
    let selecting = all_of_region(ctx) || ctx.input(|i| i.pointer.primary_down()) || ctx.plugin::<LabelSelectionState>().lock().has_selection();
    if !selecting {
        return galley.clone();
    }
    let mut job = (*galley.job).clone();
    job.append("\t", 0.0, egui::TextFormat { font_id: egui::FontId::proportional(0.1), color: Color32::TRANSPARENT, ..Default::default() });
    ctx.fonts_mut(|f| f.layout_job(job))
}

#[cfg(test)]
#[path = "text_select_tests.rs"]
pub(crate) mod ui_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::pos2;

    // spec: TXT-004
    #[test]
    fn txt_004_texts_below_each_other_are_lines_and_cells_of_a_row_are_apart() {
        let at = |y: f32| Rect::from_min_size(pos2(0.0, y), egui::vec2(50.0, 16.0));
        assert_eq!(separator("a", at(0.0), at(18.0), 16.0), "\n");
        assert_eq!(separator("a", at(0.0), at(40.0), 16.0), "\n\n", "a gap: an empty line");
        assert_eq!(separator("a", at(0.0), at(0.0), 16.0), " ", "beside each other");
        assert_eq!(separator("a\t", at(0.0), at(0.0), 16.0), "", "the tab of a cell is enough");
    }
}
