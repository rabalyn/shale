//! The Help tab: the user guide and the troubleshooting switches.

use super::anchor::anchor;
use super::Asks;
use crate::app::ShaleApp;
use eframe::egui::{self, Ui};

impl ShaleApp {
    pub(super) fn help_tab(&mut self, ui: &mut Ui, asks: &mut Asks) -> bool {
        let mut changed = false;
        if anchor(ui, "help.guide", |ui| ui.button("Open user guide (F1)").on_hover_text("The guide is a vault: a copy of it is made in Shale's data folder, once per version, and opened").clicked()) {
            asks.guide = true;
        }
        ui.horizontal(|ui| {
            if anchor(ui, "help.guide_restore", |ui| ui.button("Restore user guide…").on_hover_text("Bring back the original of the guide: your copy is kept, moved aside next to it").clicked()) {
                asks.restore_guide = true;
            }
            if anchor(ui, "help.guide_in", |ui| ui.button("Open user guide in…").on_hover_text("Unpack the guide into an empty folder you choose and open it there as a vault").clicked()) {
                asks.guide_in = true;
            }
        });
        crate::theme::section(ui, "Troubleshooting");
        if anchor(ui, "help.input_log", |ui| crate::clickable::pointer(ui.checkbox(&mut self.cfg.troubleshoot.input_log, "Record key presses and mouse moves to a file (to find keyboard problems)")).changed()) {
            if self.cfg.troubleshoot.input_log {
                self.start_input_log();
            }
            changed = true;
        }
        if self.cfg.troubleshoot.input_log {
            let p = crate::config::input_log_path();
            ui.horizontal(|ui| {
                crate::theme::hint(ui, p.to_string_lossy());
                if ui.small_button("Copy path").clicked() {
                    ui.ctx().copy_text(p.to_string_lossy().into_owned());
                }
            });
        }
        if anchor(ui, "help.recent_actions", |ui| crate::clickable::pointer(ui.checkbox(&mut self.cfg.troubleshoot.recent_actions, "Keep recent actions for bug reports")).changed()) {
            changed = true;
        }
        crate::theme::hint(ui, "Kept in memory only, without note text or typed text, and never sent by Shale.");
        if self.cfg.troubleshoot.recent_actions {
            let ready = self.events.recent.log.recent_len() > 0;
            if ui.add_enabled(ready, egui::Button::new("Copy recent actions")).on_hover_text("Shows the actions kept, to copy into a bug report").clicked() {
                self.events.recent.window = true;
            }
        }
        crate::theme::hint(ui, format!("Build {}", crate::config::build_stamp()));
        // whether the programs Shale starts on outside data are confined on this system (SEC-061)
        crate::theme::hint(ui, format!("External programs: {}", crate::sandbox::support().describe()));
        changed
    }
}
