//! What the lists that are searched and walked by the keys have in common (the picker of shapes, SHAPE-020; connecting, DRAW-071):
//! the arrows and Enter, the scrolled rows with the chosen one marked, and the layer that takes a click beside the list.

use eframe::egui::{self, CornerRadius, Key, Modifiers, Pos2, Rect, Response, ScrollArea, Sense, Ui, Vec2};

/// The arrows and Enter, taken before the text field would take them: whether the chosen row moved, and whether Enter was pressed.
pub fn keys(ctx: &egui::Context, sel: &mut usize, len: usize) -> (bool, bool) {
    let (down, up, enter) = ctx.input_mut(|i| (i.consume_key(Modifiers::NONE, Key::ArrowDown), i.consume_key(Modifiers::NONE, Key::ArrowUp), i.consume_key(Modifiers::NONE, Key::Enter)));
    if down {
        *sel = (*sel + 1).min(len.saturating_sub(1));
    }
    if up {
        *sel = sel.saturating_sub(1);
    }
    (down || up, enter)
}

/// The scroll area of the rows, at most `height` high; with `chosen`, the row a key moved to is brought into view, also one that was
/// never drawn. `row` is the height of one row.
pub fn scroll(ui: &Ui, height: f32, row: f32, chosen: Option<usize>) -> ScrollArea {
    // the window keeps the size of its last frame: without the minimum, a list once short stays short
    let mut scroll = ScrollArea::vertical().max_height(height).min_scrolled_height(height).auto_shrink([false, true]);
    if let Some(sel) = chosen {
        let step = row + ui.spacing().item_spacing.y;
        scroll = scroll.vertical_scroll_offset((sel as f32 * step - height / 2.0).max(0.0));
    }
    scroll
}

/// One row of the list, `height` high, painted as chosen or as pointed at.
pub fn row(ui: &mut Ui, height: f32, chosen: bool) -> (Rect, Response) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::click());
    let resp = crate::clickable::pointer(resp);
    if chosen {
        ui.painter().rect_filled(rect, CornerRadius::same(4), ui.visuals().selection.bg_fill);
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(4), ui.visuals().widgets.hovered.weak_bg_fill);
    }
    (rect, resp)
}

/// What the row `i` got: the keyboard, so that it is the chosen one and Enter takes it, or a click.
pub fn took(ui: &Ui, resp: &Response, i: usize, focused: &mut Option<usize>, clicked: &mut Option<usize>) {
    crate::clickable::focus_ring(ui, resp);
    if resp.gained_focus() {
        *focused = Some(i);
    }
    if resp.clicked() {
        *clicked = Some(i);
    }
}

/// A layer under a list over the whole window: it takes a click or a drag beside the list, so that the board does not get it.
pub fn clicked_outside(ctx: &egui::Context, id: egui::Id) -> bool {
    let size = ctx.content_rect().size();
    let under = egui::Area::new(id.with("outside")).order(egui::Order::Middle).fixed_pos(Pos2::ZERO);
    let resp = under.show(ctx, |ui| ui.allocate_response(size, Sense::click_and_drag())).inner;
    resp.clicked() || resp.secondary_clicked() || resp.middle_clicked() || resp.drag_stopped()
}
