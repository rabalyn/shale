//! The Data and caches tab.

use super::anchor::anchor;
use super::Asks;
use crate::app::ShaleApp;
use crate::clickable::CollapsingPointer;
use crate::connlog::{self, Entry, Verdict};
use eframe::egui::{self, Ui};
use std::sync::Arc;

/// The most rows of the connection log that are drawn; the rest is still in the file.
const MAX_ROWS: usize = 200;
/// The log is read again after this many seconds of the window's clock while the section is open (the file can be 5 MiB).
const REFRESH_SECS: f64 = 2.0;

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
        anchor(ui, "data.connections", connections);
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

/// What the section shows of the log, and when it was read.
#[derive(Clone)]
struct Shown {
    at: f64,
    rows: Arc<Vec<Entry>>,
}

/// The log, read at most every [`REFRESH_SECS`] (or when `again`): the section draws it on every frame.
fn shown_rows(ui: &mut Ui, again: bool) -> Arc<Vec<Entry>> {
    let id = egui::Id::unique("settings-connections-rows");
    let now = ui.input(|i| i.time);
    match ui.data(|d| d.get_temp::<Shown>(id)) {
        Some(shown) if !again && now >= shown.at && now - shown.at < REFRESH_SECS => shown.rows,
        _ => {
            let rows = Arc::new(connlog::read());
            ui.data_mut(|d| d.insert_temp(id, Shown { at: now, rows: rows.clone() }));
            rows
        }
    }
}

/// One line of the log in words: "2026-12-12 10:00  caldav/dav.example  dav.example:443  allowed, 12 B sent, 3 KB received, 85 ms".
fn row_text(e: &Entry) -> String {
    let verdict = match &e.verdict {
        Verdict::Allowed => "allowed".to_string(),
        Verdict::Refused(why) => format!("refused: {why}"),
        Verdict::Closed(why) => format!("closed: {why}"),
    };
    let (sent, received) = (crate::data_usage::human_bytes(e.sent), crate::data_usage::human_bytes(e.received));
    format!("{}  {}  {}:{}  {verdict}; {sent} sent, {received} received, {} ms", crate::time::full_date(e.time), e.who, e.host, e.port, e.duration_ms)
}

/// Settings, Data, Connections: the local log of every connection Shale made or refused, newest first, with a button that
/// clears it after a question (SEC-077).
fn connections(ui: &mut Ui) {
    egui::CollapsingHeader::new("Connections").id_salt("settings-connections").show_pointer(ui, |ui| {
        crate::theme::hint(ui, "Every connection Shale makes for a calendar, feed, Paperless, git server or add-on, and every one it refuses: when, for whom, to which server and port, and how much was sent. It holds no address beyond the server's name, no login and no content, stays on this computer, and is kept for 30 days and at most 5 MB.");
        let confirm_id = egui::Id::unique("settings-connections-confirm");
        let confirming = ui.data(|d| d.get_temp::<bool>(confirm_id)).unwrap_or(false);
        let mut cleared = false;
        ui.horizontal(|ui| {
            if confirming {
                ui.label("Clear the whole log? This cannot be undone.");
                if ui.button("Yes, clear it").clicked() {
                    match connlog::clear() {
                        Ok(()) => cleared = true,
                        Err(e) => {
                            crate::theme::problem(ui, e);
                        }
                    }
                    ui.data_mut(|d| d.insert_temp(confirm_id, false));
                }
                if ui.button("Cancel").clicked() {
                    ui.data_mut(|d| d.insert_temp(confirm_id, false));
                }
            } else if ui.button("Clear").on_hover_text("Deletes the log of connections on this computer; it cannot be undone").clicked() {
                ui.data_mut(|d| d.insert_temp(confirm_id, true));
            }
        });
        let rows = shown_rows(ui, cleared);
        if rows.is_empty() {
            crate::theme::hint(ui, "No connection has been logged.");
            return;
        }
        if rows.len() > MAX_ROWS {
            crate::theme::hint(ui, format!("The newest {MAX_ROWS} of {} lines are shown.", rows.len()));
        }
        egui::ScrollArea::vertical().id_salt("settings-connections-scroll").max_height(320.0).auto_shrink([false, true]).show(ui, |ui| {
            for entry in rows.iter().take(MAX_ROWS) {
                ui.label(row_text(entry));
            }
        });
    });
}
