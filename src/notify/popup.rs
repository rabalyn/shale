//! The window of the bell (NOTIF-026 to NOTIF-028): it opens right above the bell with its left
//! edge at it, moved only as far as needed to stay inside Shale's window. Its top edge, the side
//! edge that is away from the bell and the corner between them change its size, which is kept on
//! this computer.

use super::Notification;
use crate::app::ShaleApp;
use crate::fonts::BoldText;
use crate::keys::Action as KeyAction;
use crate::link_preview::{Grip, GRAB};
use crate::theme;
use eframe::egui::{self, Key, Modifiers, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};

/// The usual size, which a double click on the corner gives back.
pub const DEFAULT_WIDTH: u32 = 360;
pub const DEFAULT_HEIGHT: u32 = 460;
/// The least: the buttons and one entry stay readable.
pub const MIN_WIDTH: f32 = 260.0;
pub const MIN_HEIGHT: f32 = 240.0;
/// The room kept to the edges of Shale's window.
const MARGIN: f32 = 4.0;
/// What one press of Shift and an arrow changes the size by.
const STEP: f32 = 20.0;
/// The room around the entries for the outline of the chosen one and the hover ring, which are drawn outside a row.
const RING_ROOM: i8 = 2;

/// What the window holds between two frames.
#[derive(Default)]
pub(crate) struct Popup {
    /// The size of a drag that goes on, and the side its side edge is on (-1 left, 1 right).
    drag: Option<(Vec2, i8)>,
    /// The entry the arrows chose.
    chosen: usize,
    /// Opened by its key: the keyboard goes into the window, and back to where it was after it.
    pub(crate) take_keyboard: bool,
    before: Option<egui::Id>,
}

/// What was asked for in the window this frame.
#[derive(Default)]
struct Asked {
    open: Option<u64>,
    read_all: bool,
    clear: bool,
    followed: Option<(crate::messages::Link, Option<std::path::PathBuf>)>,
}

/// The size `want` as it fits above `bell` in `screen`; a window with less room than the least wins.
pub fn fit(want: Vec2, bell: Rect, screen: Rect) -> Vec2 {
    let one = |w: f32, min: f32, room: f32| {
        let max = room.max(1.0);
        w.clamp(min.min(max), max)
    };
    Vec2::new(one(want.x, MIN_WIDTH, screen.width() - 2.0 * MARGIN), one(want.y, MIN_HEIGHT, bell.min.y - screen.min.y - 2.0 * MARGIN))
}

/// The window of `size` above the bell.
pub fn place(size: Vec2, bell: Rect, screen: Rect) -> Rect {
    let left = bell.min.x.min(screen.max.x - MARGIN - size.x).max(screen.min.x + MARGIN);
    Rect::from_min_size(Pos2::new(left, bell.min.y - MARGIN - size.y), size)
}

/// The side away from the bell: the left one when the window had to move left of it.
fn free_side(rect: Rect, bell: Rect) -> i8 {
    if rect.min.x < bell.min.x - 0.5 {
        -1
    } else {
        1
    }
}

/// The handles of the window: the top, the free side and the corner between them.
pub fn grips(side: i8) -> [Grip; 3] {
    [Grip { x: 0, y: -1 }, Grip { x: side, y: 0 }, Grip { x: side, y: -1 }]
}

impl ShaleApp {
    /// The kept size of the window.
    fn notify_popup_want(&self) -> Vec2 {
        Vec2::new(self.cfg.notifications.popup_width as f32, self.cfg.notifications.popup_height as f32)
    }

    /// Keeps `size` on this computer.
    fn notify_popup_keep(&mut self, size: Vec2) {
        let n = &mut self.cfg.notifications;
        let new = (size.x.round() as u32, size.y.round() as u32);
        if (n.popup_width, n.popup_height) != new {
            (n.popup_width, n.popup_height) = new;
            self.save_config();
        }
    }

    pub(crate) fn paint_notify_popup(&mut self, ctx: &egui::Context) {
        if !self.notify.popup_open {
            self.notify.popup = Popup::default();
            return;
        }
        let screen = ctx.content_rect();
        let bell = self.notify.bell.unwrap_or_else(|| Rect::from_min_size(Pos2::new(screen.max.x, screen.max.y - 24.0), Vec2::ZERO));
        let entries: Vec<Notification> = self.notify.entries().cloned().collect();
        let keys_id = egui::Id::unique("notify-popup-keys");
        let mut asked = Asked::default();
        let closed_by_key = self.notify_popup_keyboard(ctx, keys_id, &entries, bell, &mut asked);
        let want = self.notify.popup.drag.map_or_else(|| self.notify_popup_want(), |d| d.0);
        let size = fit(want, bell, screen);
        let rect = place(size, bell, screen);
        let side = self.notify.popup.drag.map_or_else(|| free_side(rect, bell), |d| d.1);
        let area = egui::Area::new(egui::Id::unique("notify-popup")).order(egui::Order::Foreground).fixed_pos(rect.min).show(ctx, |ui| {
            let frame = egui::Frame::popup(ui.style());
            let inner = size - frame.total_margin().sum();
            let shown = frame.show(ui, |ui| {
                ui.set_width(inner.x);
                ui.set_min_height(inner.y);
                ui.set_max_height(inner.y);
                self.notify_popup_body(ui, &entries, &mut asked);
            });
            // the keyboard rests here while the arrows choose an entry
            ui.interact(shown.response.rect, keys_id, Sense::focusable_noninteractive());
            self.notify_popup_grips(ui, shown.response.rect, size, side);
        });
        if self.notify.popup.take_keyboard {
            self.notify.popup.take_keyboard = false;
            self.notify.popup.before = ctx.memory(|m| m.focused());
            ctx.memory_mut(|m| m.request_focus(keys_id));
        }
        self.notify_popup_do(ctx, asked);
        // a click anywhere else, or Escape, closes it; a click on an edge is not elsewhere
        let outside = ctx.input(|i| i.pointer.any_pressed()) && ctx.pointer_interact_pos().is_some_and(|p| !area.response.rect.expand(GRAB).contains(p) && !bell.contains(p));
        if outside || closed_by_key || ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.notify.popup_open = false;
            if let Some(before) = self.notify.popup.before.take().filter(|_| !outside) {
                ctx.memory_mut(|m| m.request_focus(before));
            }
        }
    }

    /// The keys of the window while the keyboard is in it: the arrows choose an entry, Enter opens
    /// it, Shift and an arrow change the size, Shift+Home gives the usual size. Answers whether
    /// Esc asked to close.
    fn notify_popup_keyboard(&mut self, ctx: &egui::Context, id: egui::Id, entries: &[Notification], bell: Rect, asked: &mut Asked) -> bool {
        if !ctx.memory(|m| m.has_focus(id)) {
            return false;
        }
        ctx.memory_mut(|m| m.set_focus_lock_filter(id, egui::EventFilter { vertical_arrows: true, horizontal_arrows: true, escape: true, tab: false }));
        let press = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
        let step = [(Key::ArrowUp, Vec2::new(0.0, STEP)), (Key::ArrowDown, Vec2::new(0.0, -STEP)), (Key::ArrowRight, Vec2::new(STEP, 0.0)), (Key::ArrowLeft, Vec2::new(-STEP, 0.0))];
        for (key, by) in step {
            if press(Modifiers::SHIFT, key) {
                let screen = ctx.content_rect();
                let now = fit(self.notify_popup_want(), bell, screen);
                self.notify_popup_keep(fit(now + by, bell, screen));
            }
        }
        if press(Modifiers::SHIFT, Key::Home) {
            self.notify_popup_keep(Vec2::new(DEFAULT_WIDTH as f32, DEFAULT_HEIGHT as f32));
        }
        let last = entries.len().saturating_sub(1);
        if press(Modifiers::NONE, Key::ArrowDown) {
            self.notify.popup.chosen = self.notify.popup.chosen.saturating_add(1).min(last);
        }
        if press(Modifiers::NONE, Key::ArrowUp) {
            self.notify.popup.chosen = self.notify.popup.chosen.saturating_sub(1);
        }
        if press(Modifiers::NONE, Key::Enter) {
            asked.open = entries.get(self.notify.popup.chosen).map(|n| n.id);
        }
        press(Modifiers::NONE, Key::Escape)
    }

    /// The buttons, the switch, what is held, the entries and the messages, within the window's height.
    fn notify_popup_body(&mut self, ui: &mut Ui, entries: &[Notification], asked: &mut Asked) {
        let mut dnd = self.cfg.notifications.dnd.manual;
        let dnd_before = dnd;
        let scheduled = self.notify.dnd_on() && !dnd;
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Notifications").strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                asked.clear = crate::clickable::pointer(ui.small_button("Clear")).clicked();
                asked.read_all = crate::clickable::pointer(ui.small_button("Mark all read")).clicked();
            });
        });
        crate::clickable::pointer(ui.checkbox(&mut dnd, "Do not disturb")).on_hover_text("Notifications are listed, with no banner and no sound (Settings → Notifications sets times)");
        if scheduled {
            theme::hint(ui, "On now: the do-not-disturb time of Settings → Notifications.");
        }
        ui.separator();
        let held = self.held_section(ui);
        if entries.is_empty() {
            theme::hint(ui, "Nothing yet.");
        }
        // the two lists share what is left; without messages the entries take nearly all of it
        let left = ui.available_height();
        let line = ui.text_style_height(&egui::TextStyle::Body) + ui.spacing().item_spacing.y;
        let messages = if self.toasts.kept().next().is_some() { left * 0.4 } else { 4.0 * line };
        self.notify_popup_entries(ui, entries, (left - messages).max(24.0), asked);
        ui.separator();
        asked.followed = self.messages_section(ui).or(held);
        if dnd != dnd_before {
            self.notify_toggle_dnd();
        }
    }

    fn notify_popup_entries(&mut self, ui: &mut Ui, entries: &[Notification], height: f32, asked: &mut Asked) {
        let chosen = ui.memory(|m| m.has_focus(egui::Id::unique("notify-popup-keys"))).then_some(self.notify.popup.chosen);
        egui::ScrollArea::vertical().id_salt("entries").max_height(height).min_scrolled_height(24.0).auto_shrink([false, true]).show(ui, |ui| {
            // room inside the scroll area for the outlines drawn around a row
            egui::Frame::new().inner_margin(RING_ROOM).show(ui, |ui| self.notify_popup_rows(ui, entries, chosen, asked));
        });
    }

    fn notify_popup_rows(&mut self, ui: &mut Ui, entries: &[Notification], chosen: Option<usize>, asked: &mut Asked) {
        for (at, n) in entries.iter().enumerate() {
            let mut headline = egui::RichText::new(n.headline()).color(if n.read { theme::palette().muted } else { theme::palette().text });
            if !n.read {
                headline = headline.bold();
            }
            let inner = ui.scope(|ui| {
                ui.label(headline);
                ui.label(egui::RichText::new(format!("{} · {} · {}", n.source.label(), n.place.label(), super::when(n.time))).color(theme::palette().muted));
            });
            let resp = ui.interact(inner.response.rect, egui::Id::unique(("notify-row", n.id)), Sense::click());
            if chosen == Some(at) {
                ui.painter().rect_stroke(inner.response.rect, 4.0, Stroke::new(1.0, theme::palette().accent), StrokeKind::Outside);
                ui.scroll_to_rect(inner.response.rect.expand(f32::from(RING_ROOM)), None);
            }
            if crate::clickable::button_like(ui, resp).clicked() {
                asked.open = Some(n.id);
            }
            ui.add_space(4.0);
        }
    }

    /// The handles of the edges: dragged they change the size, a double click on the corner gives
    /// the usual one.
    fn notify_popup_grips(&mut self, ui: &mut Ui, frame: Rect, size: Vec2, side: i8) {
        for (at, grip) in grips(side).into_iter().enumerate() {
            let resp = ui.interact(grip.rect(frame), egui::Id::unique(("notify-popup-grip", at)), Sense::click_and_drag()).on_hover_and_drag_cursor(grip.cursor());
            if resp.dragged() {
                let (want, side) = self.notify.popup.drag.unwrap_or((size, side));
                let by = resp.drag_delta();
                self.notify.popup.drag = Some((want + Vec2::new(by.x * f32::from(grip.x), by.y * f32::from(grip.y)), side));
            }
            if resp.drag_stopped() {
                if let Some((want, _)) = self.notify.popup.drag.take() {
                    let screen = ui.ctx().content_rect();
                    let bell = self.notify.bell.unwrap_or(screen);
                    self.notify_popup_keep(fit(want, bell, screen));
                }
            }
            if at == 2 && resp.double_clicked() {
                self.notify_popup_keep(Vec2::new(DEFAULT_WIDTH as f32, DEFAULT_HEIGHT as f32));
            }
        }
    }

    fn notify_popup_do(&mut self, ctx: &egui::Context, asked: Asked) {
        if asked.read_all {
            self.notify.mark_all_read();
        }
        if asked.clear {
            self.notify.clear();
        }
        if let Some(id) = asked.open {
            self.notify_open(id);
        }
        if let Some(followed) = asked.followed {
            self.notify.popup_open = false;
            let new_tab = ctx.input(|i| i.modifiers.command);
            self.follow_message(followed, new_tab);
        }
    }

    /// The key of the list (KeyAction::NotifyList): opens it with the keyboard in it, and closes it.
    pub(super) fn notify_list_key(&mut self, action: Option<KeyAction>) {
        if action == Some(KeyAction::NotifyList) {
            self.notify.popup_open = !self.notify.popup_open;
            self.notify.popup.take_keyboard = self.notify.popup_open;
        }
    }
}
