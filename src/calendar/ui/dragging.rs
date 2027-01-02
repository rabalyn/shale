//! The view side of moving and resizing events by dragging (CAL-036 to CAL-040): the box that
//! follows the pointer, the end of a drag, the question "this date or all repeats?" and Ctrl+Z.

use super::CalAction;
use crate::calendar::drag::{Ask, Gesture, Kind, State, Target};
use crate::calendar::store::{CalendarStore, Scope};
use crate::theme;
use eframe::egui::{self, Align2, Color32, CornerRadius, Pos2, Rect, Stroke, Ui};

/// The state of a drag is the same in every place that shows events: the calendar views and the
/// sidebar's Calendar pane (CAL-041) draw it with this one code. `rects` is where the place
/// records the controls it draws (for its UI tests).
impl State {
    /// What the drag in progress, the question and the keyboard ask for this frame (the end of `show`).
    pub(crate) fn frame(&mut self, ui: &mut Ui, store: &CalendarStore, rects: &mut Vec<(String, Rect)>) -> Option<CalAction> {
        let mut action = self.drag_progress(ui, store);
        if let Some(a) = self.ask_ui(ui, store, rects) {
            action = Some(a);
        }
        // Ctrl+Z undoes the last move while the pointer is over the calendar (not in a text field, not in the editor beside it)
        let ctx = ui.ctx().clone();
        let over = ctx.pointer_hover_pos().is_some_and(|p| ui.min_rect().contains(p));
        if action.is_none() && !self.keys_elsewhere && store.undo_title().is_some() && over && !ctx.egui_wants_keyboard_input() && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Z)) {
            action = Some(CalAction::Undo);
        }
        action
    }

    /// A drag that is going on: its box, or its end. Esc cancels it.
    fn drag_progress(&mut self, ui: &mut Ui, store: &CalendarStore) -> Option<CalAction> {
        let g = self.gesture.clone()?;
        let ctx = ui.ctx().clone();
        let (released, down, esc, ptr) = ctx.input(|i| (i.pointer.primary_released(), i.pointer.primary_down(), i.key_pressed(egui::Key::Escape), i.pointer.latest_pos()));
        let ev = store.event(&g.occ).cloned();
        // egui ends the drag-and-drop on Esc itself (and takes the key): the event is no longer dragged for the import
        let esc = esc || (g.kind == Kind::Move && !released && egui::DragAndDrop::payload::<crate::calendar::ui::CalDrag>(&ctx).is_none());
        let (Some(ev), Some(p), false) = (ev, ptr, esc) else {
            // cancelled, or the event or the pointer is gone: nothing moves and nothing is imported
            self.gesture = None;
            egui::DragAndDrop::clear_payload(&ctx);
            return None;
        };
        let target = self.target(&g, &ev, p);
        if released {
            self.gesture = None;
            let tg = target?;
            // the event stays in the calendar: it is moved, not imported (CAL-036)
            egui::DragAndDrop::clear_payload(&ctx);
            return self.dropped(store, &g, tg, p);
        }
        if !down {
            self.gesture = None;
            return None;
        }
        self.paint_drag(&ctx, &g, target.as_ref(), p);
        ctx.request_repaint();
        None
    }

    /// The pointer was let go over the grid at `tg`.
    fn dropped(&mut self, store: &CalendarStore, g: &Gesture, tg: Target, pos: Pos2) -> Option<CalAction> {
        if (tg.start, tg.end) == (g.occ.start, g.occ.end) {
            return None;
        }
        if let Some(why) = &g.blocked {
            return Some(CalAction::Notice(why.clone()));
        }
        if store.asks_scope(&g.occ) {
            self.ask = Some(Ask { occ: g.occ.clone(), start: tg.start, end: tg.end, kind: g.kind, pos });
            return None;
        }
        Some(CalAction::Reschedule { occ: g.occ.clone(), start: tg.start, end: tg.end, scope: Scope::All })
    }

    /// The box where the event would go, and the time in it; for an event that cannot be moved the reason.
    fn paint_drag(&self, ctx: &egui::Context, g: &Gesture, target: Option<&Target>, p: Pos2) {
        let Some(tg) = target else { return };
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("calendar-drag-box")));
        let pal = theme::palette();
        if let Some(why) = &g.blocked {
            let galley = painter.layout_no_wrap(why.clone(), theme::body_font(), pal.link_missing);
            let r = egui::Rect::from_min_size(p + egui::vec2(14.0, 10.0), galley.size() + egui::vec2(12.0, 8.0));
            painter.rect_filled(r, CornerRadius::same(5), pal.bg_secondary);
            painter.rect_stroke(r, CornerRadius::same(5), Stroke::new(1.0, pal.link_missing), egui::StrokeKind::Inside);
            painter.galley(r.min + egui::vec2(6.0, 4.0), galley, Color32::WHITE);
            return;
        }
        if let Some(r) = tg.rect {
            painter.rect_filled(r, CornerRadius::same(4), pal.accent.gamma_multiply(0.28));
            painter.rect_stroke(r, CornerRadius::same(4), Stroke::new(1.5, pal.accent), egui::StrokeKind::Inside);
            if !tg.label.is_empty() {
                painter.text(r.min + egui::vec2(6.0, 3.0), Align2::LEFT_TOP, &tg.label, theme::body_font(), pal.text_strong);
            }
        }
    }

    /// The question after a drop on a repeating event: only this date or all repeats (CAL-038).
    fn ask_ui(&mut self, ui: &mut Ui, store: &CalendarStore, recorded: &mut Vec<(String, Rect)>) -> Option<CalAction> {
        let ask = self.ask.clone()?;
        let Some(e) = store.event(&ask.occ) else {
            self.ask = None;
            return None;
        };
        let title = if e.summary.is_empty() { "(no title)".to_string() } else { e.summary.clone() };
        let screen = ui.ctx().content_rect();
        let pos = Pos2::new(ask.pos.x.clamp(screen.min.x + 4.0, (screen.max.x - 300.0).max(screen.min.x + 4.0)), ask.pos.y.clamp(screen.min.y + 4.0, (screen.max.y - 110.0).max(screen.min.y + 4.0)));
        let mut choice: Option<Option<Scope>> = None;
        let mut rects = Vec::new();
        let area = egui::Area::new(egui::Id::unique("calendar-drag-ask")).order(egui::Order::Foreground).fixed_pos(pos).show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).inner_margin(egui::Margin::same(10)).show(ui, |ui| {
                let what = if ask.kind == Kind::Move { "Move" } else { "Change the length of" };
                ui.label(egui::RichText::new(format!("{what} “{title}”")).color(theme::palette().text_strong));
                ui.horizontal(|ui| {
                    for (key, label, tip, scope) in [
                        ("move-this", "Only this date", "It becomes an event of its own beside the repeating one", Some(Scope::This)),
                        ("move-all", "All repeats", "The whole series moves (or gets this length)", Some(Scope::All)),
                        ("move-cancel", "Cancel", "Leave everything as it is (Esc)", None),
                    ] {
                        let b = ui.button(label).on_hover_text(tip);
                        rects.push((key, b.rect));
                        if b.clicked() {
                            choice = Some(scope);
                        }
                    }
                });
            });
        });
        for (k, r) in rects {
            recorded.push((k.to_string(), r));
        }
        let r = area.response.rect;
        let (esc, pressed, ptr) = ui.input(|i| (i.key_pressed(egui::Key::Escape), i.pointer.any_pressed(), i.pointer.interact_pos()));
        if esc || (pressed && choice.is_none() && ptr.is_some_and(|p| !r.contains(p))) {
            choice = Some(None);
        }
        let scope = choice?;
        self.ask = None;
        scope.map(|scope| CalAction::Reschedule { occ: ask.occ, start: ask.start, end: ask.end, scope })
    }
}
