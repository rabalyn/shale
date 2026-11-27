//! The Notifications tab (NOTIF-061 to NOTIF-064): for each source that is built, an on/off box
//! and the least time between two notifications.

use super::anchor::anchor;
use crate::app::ShaleApp;
use crate::notify::{Source, SourcePolicy};
use eframe::egui::{self, Ui};

/// The box and the quiet time of one source.
fn row(ui: &mut Ui, source: Source, policy: &mut SourcePolicy) -> bool {
    ui.horizontal(|ui| {
        let mut changed = crate::clickable::pointer(ui.checkbox(&mut policy.enabled, source.label())).changed();
        ui.add_enabled_ui(policy.enabled, |ui| {
            ui.label("at most every");
            changed |= ui.add(egui::DragValue::new(&mut policy.min_minutes).range(0..=1440)).changed();
            ui.label("minutes");
        });
        changed
    })
    .inner
}

impl ShaleApp {
    /// Returns whether a setting changed. A source that is built adds one line to the list.
    pub(super) fn notifications_tab(&mut self, ui: &mut Ui) -> bool {
        crate::theme::hint(
            ui,
            "A notification says where something happened, never what a message says. Items that come in during the quiet time of a source are held and become one notification when it ends. 0 minutes: every item at once.",
        );
        let n = &mut self.cfg.notifications;
        let mut changed = anchor(ui, "notifications.tasks", |ui| row(ui, Source::Tasks, &mut n.tasks));
        changed |= anchor(ui, "notifications.calendar", |ui| row(ui, Source::Calendar, &mut n.calendar));
        changed |= anchor(ui, "notifications.feeds", |ui| row(ui, Source::Feeds, &mut n.feeds));
        changed |= anchor(ui, "notifications.timer", |ui| row(ui, Source::Timer, &mut n.timer));
        changed |= anchor(ui, "notifications.mail", |ui| row(ui, Source::Mail, &mut n.mail));
        changed
    }
}
