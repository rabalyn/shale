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
        anchor(ui, "data.redirects", redirect_hosts);
        changed
    }
}

/// The hosts the person allowed redirects to, for each connector, with a button that takes one away (SEC-066).
fn redirect_hosts(ui: &mut Ui) {
    egui::CollapsingHeader::new("Servers a connection may be sent on to").id_salt("settings-redirect-hosts").show_pointer(ui, |ui| {
        let lists = crate::connector_hosts::all();
        if lists.is_empty() {
            crate::theme::hint(ui, "None. When a server sends a request of a calendar, feed account, Paperless or git server on to another server, Shale asks; what you allow is listed here.");
        }
        for (key, hosts) in lists {
            ui.label(key.as_str());
            for host in hosts {
                ui.horizontal(|ui| {
                    ui.add_space(16.0);
                    ui.label(host.as_str());
                    if ui.small_button("Remove").on_hover_text("Redirects to this server are refused again (Shale asks the next time)").clicked() {
                        if let Err(e) = crate::connector_hosts::remove(&key, &host) {
                            crate::theme::problem(ui, e);
                        }
                    }
                });
            }
        }
        let refused = crate::connector_hosts::refused();
        if !refused.is_empty() {
            ui.label("Refused until Shale restarts");
            for (key, host) in refused {
                ui.horizontal(|ui| {
                    ui.add_space(16.0);
                    ui.label(format!("{key}: {host}"));
                    if ui.small_button("Ask again").on_hover_text("The next request that is sent on to this server asks the question again").clicked() {
                        crate::connector_hosts::ask_again(&key, &host);
                    }
                });
            }
        }
    });
}
