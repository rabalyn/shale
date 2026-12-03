//! The Data and caches tab.

use super::anchor::anchor;
use super::Asks;
use crate::app::ShaleApp;
use crate::clickable::CollapsingPointer;
use eframe::egui::{self, Ui};

impl ShaleApp {
    pub(super) fn data_tab(&mut self, ui: &mut Ui, asks: &mut Asks) -> bool {
        let mut changed = false;
        anchor(ui, "data.usage", |ui| {
            ui.horizontal(|ui| {
                if ui.button("Data usage…").on_hover_text("What Shale keeps on disk, and its caches").clicked() {
                    asks.usage = true;
                }
                let total = self.usage.total().map(|t| format!("caches: {}", crate::data_usage::human_bytes(t))).unwrap_or_else(|| "caches: not counted yet".into());
                crate::theme::hint(ui, total);
            });
        });
        anchor(ui, "data.retention", |ui| {
            egui::CollapsingHeader::new("How long caches are kept").id_salt("settings-retention").show_pointer(ui, |ui| {
                for id in crate::data_usage::CacheId::all().into_iter().filter(|id| !id.kept_current()) {
                    ui.label(id.name());
                    ui.indent(("retention", id), |ui| {
                        if crate::data_usage::dialog::retention_ui(ui, id, &mut self.cfg.caches) {
                            self.usage.setting_changed(id);
                            changed = true;
                        }
                    });
                }
                // the windows that are fixed in the program, next to the settings (USE-032)
                for (_, source, text) in crate::data_usage::dialog::fixed_windows() {
                    ui.label(format!("{source}: data-collection window"));
                    ui.indent(("window", source), |ui| crate::theme::prose(ui, crate::app::muted(text).size(12.0)));
                }
            });
        });
        changed
    }
}
