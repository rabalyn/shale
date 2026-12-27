//! What the person sees of the center: the banner (NOTIF-031 to NOTIF-034), the bell in the
//! status bar with the popup of the recent list (NOTIF-025 to NOTIF-028), opening an item
//! (NOTIF-041, NOTIF-042) and the three shortcuts (NOTIF-051 to NOTIF-054).

use super::{Notification, Target};
use crate::app::{Action, ShaleApp, View};
use crate::fonts::BoldText;
use crate::keys::Action as KeyAction;
use crate::theme;
use eframe::egui::{self, Align2, Color32, CornerRadius, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use std::path::PathBuf;

/// The width of a banner card and of the popup, in points.
const CARD_WIDTH: f32 = 320.0;

impl ShaleApp {
    /// The actions that open what `target` names (NOTIF-041): the open tab of the view when one
    /// shows it, else a new tab (NOTIF-042).
    pub(crate) fn notify_open_actions(&self, target: &Target) -> Vec<Action> {
        match target {
            Target::Tasks => {
                let shown = self.tabbar.tabs.iter().any(|t| t.view == View::Tasks);
                vec![if shown { Action::ShowView(View::Tasks) } else { Action::ShowViewInNewTab(View::Tasks) }]
            }
            Target::Calendar => {
                let shown = self.tabbar.tabs.iter().any(|t| t.view == View::calendar());
                vec![if shown { Action::ShowView(View::calendar()) } else { Action::ShowViewInNewTab(View::calendar()) }]
            }
            // the occurrence is found again in the current store; when it moved or is gone, the view opens
            Target::CalendarEvent { source, uid, start } => match self.calendar_occurrence(source, uid, *start) {
                Some(occ) => vec![Action::open_calendar_event(occ)],
                None => vec![Action::ShowView(View::calendar())],
            },
            Target::Feed { .. } | Target::FeedPost { .. } => self.feeds_open_actions(target),
            Target::Timer => vec![Action::ShowFocusTimer],
            // the message when the index still has it, else its folder (NOTIF-043)
            Target::Mail { account, folder, message } => {
                let open = match self.mail.message_by_id(*message) {
                    Some(m) => Action::open_mail(m),
                    None => Action::open_mail_folder(account.clone(), folder.clone()),
                };
                self.in_mail_tab(open)
            }
            // the room in the chat tab that shows it, else in the active chat tab, else in a new one (CHAT-419)
            Target::Chat { account, room, event, thread } => {
                let chat = crate::chat::ChatRef { account: account.clone(), room: room.clone() };
                vec![match event {
                    Some(event) => Action::open_chat_message(chat, event.clone(), thread.clone()),
                    None => Action::open_chat(chat, false),
                }]
            }
            // the view of the source's sidebar entry (EXT-047); a source that is not installed opens nothing (EXT-029 says why)
            Target::Extension { source, data } => match crate::sidebar_sources::SidebarSource::of_key(source) {
                Some(entry) => {
                    let view = entry.view();
                    let shown = self.tabbar.tabs.iter().any(|t| t.view == view);
                    vec![if shown { Action::ShowView(view) } else { Action::ShowViewInNewTab(view) }]
                }
                // an add-on that draws its items opens the one the notification names in the view of its family (EXT-090)
                None => crate::addon_ui::view::open_action(source.addon(), data).into_iter().collect(),
            },
            Target::MailFolder { account, folder } => self.in_mail_tab(Action::open_mail_folder(account.clone(), folder.clone())),
            Target::NoteLine { rel, line } => {
                let rel = PathBuf::from(rel);
                let shown = self.tabbar.tabs.iter().any(|t| t.view == View::Note(rel.clone()));
                let mut out = Vec::new();
                if !shown {
                    out.push(Action::Open { rel: rel.clone(), new_tab: true });
                }
                out.push(Action::GotoLine { rel, line: *line });
                out
            }
        }
    }

    /// `open` in the Mail tab: a new tab first when none shows the mail view (NOTIF-042).
    fn in_mail_tab(&self, open: Action) -> Vec<Action> {
        if self.tabbar.tabs.iter().any(|t| t.view == View::mail()) {
            vec![open]
        } else {
            vec![Action::ShowViewInNewTab(View::mail()), open]
        }
    }

    /// Opens the entry's item and marks it read (NOTIF-027, NOTIF-033).
    pub(crate) fn notify_open(&mut self, id: u64) {
        let Some(target) = self.notify.entry(id).map(|n| n.target.clone()) else { return };
        self.notify.mark_read(id);
        self.notify.banners.retain(|b| b.id != id);
        self.notify.popup_open = false;
        let actions = self.notify_open_actions(&target);
        self.actions.extend(actions);
    }

    /// The three shortcuts (NOTIF-051 to NOTIF-053).
    pub(crate) fn notify_keys(&mut self, action: Option<KeyAction>) {
        match action {
            Some(KeyAction::NotifyOpenNewest) => {
                if let Some(id) = self.notify.newest_unread() {
                    self.notify_open(id);
                }
            }
            Some(KeyAction::NotifyNext) => {
                if let Some(id) = self.notify.next_unread() {
                    self.notify_open(id);
                }
            }
            Some(KeyAction::NotifyDismissAll) => self.notify.dismiss_all(),
            Some(KeyAction::NotifyDnd) => self.notify_toggle_dnd(),
            _ => {}
        }
    }

    /// Switches do not disturb on or off (NOTIF-132); the switch is a setting, so it survives a restart.
    pub(crate) fn notify_toggle_dnd(&mut self) {
        self.cfg.notifications.dnd.manual = !self.cfg.notifications.dnd.manual;
        self.notify.policy.dnd.manual = self.cfg.notifications.dnd.manual;
        self.save_config();
    }

    /// The cards in the bottom right corner above the toasts (NOTIF-031 to NOTIF-034).
    pub(crate) fn paint_banners(&mut self, ctx: &egui::Context) {
        // a card is never drawn over the open list of the bell (NOTIF-186)
        if self.notify.banners.is_empty() || self.notify.popup_open {
            return;
        }
        let screen = ctx.content_rect();
        // above the toasts, which stand at the bottom
        let mut y = self.toasts.top.filter(|_| !self.toasts.is_empty()).map_or(screen.max.y - 40.0, |top| top - 6.0);
        let pointer = ctx.pointer_hover_pos();
        let mut hovered = vec![];
        let (mut open, mut close) = (None, None);
        for b in self.notify.banners.clone().into_iter().rev() {
            let Some(n) = self.notify.entry(b.id).cloned() else { continue };
            let pos = Pos2::new(screen.max.x - 20.0, y);
            let area = egui::Area::new(egui::Id::unique(("notify-banner", b.id))).order(egui::Order::Tooltip).pivot(Align2::RIGHT_BOTTOM).fixed_pos(pos).show(ctx, |ui| {
                egui::Frame::new().fill(theme::palette().banner_notice_bg).stroke(Stroke::new(1.0, theme::palette().accent.gamma_multiply(0.6))).corner_radius(CornerRadius::same(8)).inner_margin(egui::Margin::symmetric(12, 8)).show(
                    ui,
                    |ui| {
                        ui.set_width(CARD_WIDTH - 24.0);
                        let mut dismissed = false;
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(n.source.label()).size(11.0).color(theme::palette().muted));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                dismissed = crate::clickable::pointer(ui.small_button("×")).on_hover_text("Dismiss").clicked();
                            });
                        });
                        let line = crate::clickable::clickable(ui, egui::Label::new(egui::RichText::new(n.headline()).color(theme::palette().text)).wrap());
                        ui.label(egui::RichText::new(n.place.label()).size(11.0).color(theme::palette().muted));
                        (line, dismissed)
                    },
                )
            });
            let (line, dismissed) = area.inner.inner;
            if dismissed {
                close = Some(b.id);
            } else if line.clicked() {
                open = Some(b.id);
            }
            hovered.push((b.id, pointer.is_some_and(|p| area.response.rect.contains(p))));
            y -= area.response.rect.height() + 8.0;
        }
        for (id, on) in hovered {
            self.notify.hold_banner(id, on);
        }
        // a card that was held goes on: wake up when it ends
        if let Some(wait) = self.notify.next_banner_end() {
            ctx.request_repaint_after(wait);
        }
        if let Some(id) = close {
            self.notify.banners.retain(|b| b.id != id);
        }
        if let Some(id) = open {
            self.notify_open(id);
        }
    }

    /// The bell with the number of unread entries, in the status bar (NOTIF-025); a click opens
    /// or closes the popup.
    pub(crate) fn notify_bell(&mut self, ui: &mut Ui) {
        let unread = self.notify.unread();
        let held = self.held_count();
        let colour = if unread > 0 || held > 0 { theme::palette().accent } else { theme::palette().muted };
        let text = if unread > 0 { unread.to_string() } else { String::new() };
        let galley = ui.painter().layout_no_wrap(text, egui::FontId::proportional(11.5), colour);
        let size = Vec2::new(16.0 + if galley.size().x > 0.0 { 4.0 + galley.size().x } else { 0.0 }, 18.0);
        let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
        let bell_rect = Rect::from_min_size(rect.min, Vec2::splat(16.0)).translate(Vec2::new(0.0, 1.0));
        paint_bell(ui, bell_rect, colour);
        let dnd = self.notify.dnd_on();
        if dnd {
            paint_dnd_mark(ui, bell_rect);
        }
        if galley.size().x > 0.0 {
            ui.painter().galley(Pos2::new(rect.min.x + 20.0, rect.center().y - galley.size().y / 2.0), galley, colour);
        }
        let mut tip = if unread > 0 { format!("{unread} unread notification{}", if unread == 1 { "" } else { "s" }) } else { "Notifications".to_string() };
        if held > 0 {
            tip.push_str(&format!("; {}", crate::i18n::tr_args("held-tip", &[("count", &held.to_string())])));
        }
        if dnd {
            tip.push_str(" (do not disturb)");
        }
        let resp = crate::clickable::button_like(ui, resp).on_hover_text(tip);
        self.notify.bell = Some(rect);
        if resp.clicked() {
            self.notify.popup_open = !self.notify.popup_open;
        }
    }

    /// The popup of the recent list (NOTIF-026 to NOTIF-028).
    pub(crate) fn paint_notify_popup(&mut self, ctx: &egui::Context) {
        if !self.notify.popup_open {
            return;
        }
        let entries: Vec<Notification> = self.notify.entries().cloned().collect();
        let (mut open, mut read_all, mut clear) = (None, false, false);
        let mut followed = None;
        let mut dnd = self.cfg.notifications.dnd.manual;
        let dnd_before = dnd;
        let scheduled = self.notify.dnd_on() && !dnd;
        let area = egui::Area::new(egui::Id::unique("notify-popup")).order(egui::Order::Foreground).anchor(Align2::RIGHT_BOTTOM, Vec2::new(-12.0, -30.0)).show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_width(CARD_WIDTH + 40.0);
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Notifications").strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        clear = crate::clickable::pointer(ui.small_button("Clear")).clicked();
                        read_all = crate::clickable::pointer(ui.small_button("Mark all read")).clicked();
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
                egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                    for n in &entries {
                        let mut headline = egui::RichText::new(n.headline()).color(if n.read { theme::palette().muted } else { theme::palette().text });
                        if !n.read {
                            headline = headline.bold();
                        }
                        let inner = ui.scope(|ui| {
                            ui.label(headline);
                            ui.label(egui::RichText::new(format!("{} · {} · {}", n.source.label(), n.place.label(), when(n.time))).size(11.0).color(theme::palette().muted));
                        });
                        let resp = ui.interact(inner.response.rect, egui::Id::unique(("notify-row", n.id)), Sense::click());
                        if crate::clickable::button_like(ui, resp).clicked() {
                            open = Some(n.id);
                        }
                        ui.add_space(4.0);
                    }
                });
                ui.separator();
                followed = self.messages_section(ui).or(held);
            });
        });
        if dnd != dnd_before {
            self.notify_toggle_dnd();
        }
        if read_all {
            self.notify.mark_all_read();
        }
        if clear {
            self.notify.clear();
        }
        if let Some(id) = open {
            self.notify_open(id);
        }
        if let Some(followed) = followed {
            self.notify.popup_open = false;
            let new_tab = ctx.input(|i| i.modifiers.command);
            self.follow_message(followed, new_tab);
        }
        // a click anywhere else, or Escape, closes it
        let outside = ctx.input(|i| i.pointer.any_pressed()) && ctx.pointer_interact_pos().is_some_and(|p| !area.response.rect.contains(p) && !self.notify.bell.is_some_and(|b| b.contains(p)));
        if outside || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.notify.popup_open = false;
        }
    }
}

/// "12:05" for today, the date for another day, in the local time.
pub(crate) fn when(time: i64) -> String {
    use crate::time;
    let (day, secs) = time::utc_to_local(time);
    if day == time::today() {
        format!("{:02}:{:02}", secs / 3600, secs % 3600 / 60)
    } else {
        let (y, m, d) = time::civil_from_days(day);
        format!("{y:04}-{m:02}-{d:02}")
    }
}

/// A small do-not-disturb mark at the lower right of the bell (NOTIF-134): a red disc with a bar.
fn paint_dnd_mark(ui: &Ui, bell: Rect) {
    let c = Pos2::new(bell.max.x - 3.0, bell.max.y - 3.0);
    let p = ui.painter();
    p.circle_filled(c, 4.0, Color32::from_rgb(200, 60, 60));
    p.line_segment([Pos2::new(c.x - 2.2, c.y), Pos2::new(c.x + 2.2, c.y)], Stroke::new(1.4, Color32::WHITE));
}

/// A small bell in `rect`.
fn paint_bell(ui: &Ui, rect: Rect, colour: Color32) {
    let p = ui.painter();
    let c = rect.center();
    let s = rect.width() / 16.0;
    let at = |x: f32, y: f32| Pos2::new(c.x + x * s, c.y + y * s);
    let stroke = Stroke::new(1.3, colour);
    // the dome and the flared rim
    let outline = vec![at(-5.5, 4.0), at(-4.5, 3.0), at(-4.0, -1.0), at(-2.8, -4.2), at(0.0, -5.2), at(2.8, -4.2), at(4.0, -1.0), at(4.5, 3.0), at(5.5, 4.0)];
    p.add(egui::Shape::line(outline, stroke));
    p.line_segment([at(-5.5, 4.0), at(5.5, 4.0)], stroke);
    p.circle_filled(at(0.0, 6.2), 1.4 * s, colour);
    p.line_segment([at(0.0, -5.2), at(0.0, -6.6)], stroke);
}
