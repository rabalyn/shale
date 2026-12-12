//! The Sync tab (git) and the Calendar tab.

use super::anchor::anchor;
use super::Asks;
use crate::app::ShaleApp;
use crate::i18n::tr;
use eframe::egui::{self, Ui};

impl ShaleApp {
    pub(super) fn sync_tab(&mut self, ui: &mut Ui, asks: &mut Asks) -> bool {
        let sync = self.sync_settings_ui(ui);
        self.outside_media_note(ui);
        self.history_settings_ui(ui, asks) | sync
    }

    pub(super) fn calendar_tab(&mut self, ui: &mut Ui, asks: &mut Asks) -> bool {
        anchor(ui, "calendar.accounts", |ui| {
            ui.horizontal(|ui| {
                if ui.button("Calendars…").on_hover_text("Add local calendars or CalDAV accounts").clicked() {
                    asks.calendars = true;
                }
                crate::theme::hint(ui, format!("{} configured", self.cfg.calendars.len()));
            });
        });
        let week = anchor(ui, "calendar.week_start", |ui| crate::clickable::pointer(ui.checkbox(&mut self.cfg.calendar.week_starts_monday, "Calendar weeks start on Monday (otherwise Sunday)")).changed());
        week | anchor(ui, "calendar.own_addresses", |ui| self.own_addresses_ui(ui))
    }

    /// The other addresses of the person for each CalDAV account (CAL-047): one line of addresses, separated by commas, below the name of the account.
    fn own_addresses_ui(&mut self, ui: &mut Ui) -> bool {
        use crate::calendar::store::{account_key, SourceKind};
        let mut accounts: Vec<String> = self.cfg.calendars.iter().filter_map(|c| if let SourceKind::Caldav { url, username, .. } = &c.kind { Some(account_key(url, username)) } else { None }).collect();
        accounts.sort();
        accounts.dedup();
        if accounts.is_empty() {
            return false;
        }
        let mut changed = false;
        ui.label(tr("settings-own-addresses"));
        crate::theme::hint(ui, tr("settings-own-addresses-hint"));
        for key in accounts {
            let id = egui::Id::unique(("own-addresses", key.as_str()));
            let mut text = ui.data_mut(|d| d.get_temp::<String>(id)).unwrap_or_else(|| self.cfg.calendar.calendar_own_addresses.get(&key).map(|v| v.join(", ")).unwrap_or_default());
            ui.horizontal(|ui| {
                ui.label(key.as_str());
                if ui.add(egui::TextEdit::singleline(&mut text).desired_width(320.0).hint_text(tr("settings-own-addresses-example"))).changed() {
                    let list: Vec<String> = text.split(',').map(|a| a.trim().to_string()).filter(|a| !a.is_empty()).collect();
                    if list.is_empty() {
                        self.cfg.calendar.calendar_own_addresses.remove(&key);
                    } else {
                        self.cfg.calendar.calendar_own_addresses.insert(key.clone(), list);
                    }
                    changed = true;
                }
            });
            ui.data_mut(|d| d.insert_temp(id, text));
        }
        changed
    }
}
