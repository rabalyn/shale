//! What the window keeps for the report of a crash and what it shows because of one (CRASH-002, CRASH-006, CRASH-008, #1451).
//!
//! * [`ShaleApp::note_for_crash`]: every pass, the kind of the open view and the facts of DEV-131, put where the report of a crash finds them. The report is written
//!   after the window is gone, from plain values; nothing here is touched then.
//! * [`ShaleApp::paint_crash_notice`]: a crash window that could not open leaves a mark on the report, and the next start says so until the notice is dismissed.
//! * [`ShaleApp::drop_tabs_for_crash`]: "Start without the open tabs", with the copy of the old list first.

use super::events::view_kind;
use super::ShaleApp;
use crate::i18n::{tr, tr_args};
use crate::theme;
use eframe::egui;
use std::path::Path;

/// The line of facts for a report: the facts of DEV-131 as one line of JSON, without the settings that differ when the line would be too long for a report.
fn facts_line(mut meta: crate::diag::Meta) -> String {
    let mut json = serde_json::to_string(&meta).unwrap_or_default();
    if json.len() > crate::crash_report::MAX_FACTS_BYTES {
        meta.settings.clear();
        json = serde_json::to_string(&meta).unwrap_or_default();
    }
    json
}

impl ShaleApp {
    /// Every pass of the window: say what is open and what the facts are, for the report of a crash. The line of facts is made only when the kind of the open view or
    /// the size class of the vault changed, and nothing is done when the panic hook is not installed (tests, pictures, commands).
    pub(crate) fn note_for_crash(&self, ctx: &egui::Context) {
        if !crate::crash::installed() {
            return;
        }
        let view = self.tabbar.tabs.get(self.tabbar.active).map_or_else(|| "none".to_string(), |t| view_kind(&t.view));
        let class = crate::diag::size_class(self.vault.as_ref().map(|v| v.notes.len()));
        crate::crash::note_facts(&view, class, || facts_line(self.run_facts(ctx)));
    }

    /// The notice of a crash whose window could not be shown (CRASH-006): where the report is, a way to open the folder, and "Dismiss". It stays until it is dismissed.
    pub(crate) fn paint_crash_notice(&mut self, ui: &mut egui::Ui) {
        let Some(report) = self.crash_notice.clone() else { return };
        let (mut open, mut dismissed) = (false, false);
        crate::notice_stack::notice(&ui.ctx().clone(), "crash", crate::notice_stack::Look::Error, |ui| {
            ui.label(egui::RichText::new(tr("crash-notice")).color(theme::palette().text));
            ui.label(egui::RichText::new(report.display().to_string()).size(11.5).color(theme::palette().muted));
            ui.horizontal(|ui| {
                open = ui.link(tr("crash-notice-open")).clicked();
                dismissed = ui.link(tr("crash-notice-dismiss")).clicked();
            });
        });
        if open {
            let folder = crate::crash_report::default_dir();
            if let Err(e) = crate::opener::open_crash_folder(&folder, &folder) {
                self.toast(e);
            }
        }
        if dismissed {
            crate::crash_report::dismiss(&report);
            self.crash_notice = None;
        }
    }

    /// The notice that the last run did not end properly, without a reason (CRASH-009): it stays until it is closed, and does not come back.
    pub(crate) fn paint_unclean_notice(&mut self, ui: &mut egui::Ui) {
        if !self.unclean_notice {
            return;
        }
        let mut dismissed = false;
        crate::notice_stack::notice(&ui.ctx().clone(), "unclean", crate::notice_stack::Look::Error, |ui| {
            ui.label(egui::RichText::new(tr("crash-unclean")).color(theme::palette().text));
            dismissed = ui.link(tr("crash-notice-dismiss")).clicked();
        });
        if dismissed {
            crate::run_mark::dismiss_notice(&crate::run_mark::dir());
            self.unclean_notice = false;
        }
    }

    /// "Start without the open tabs" (CRASH-008): true when the vault `root`, the first one this start opens, is to open no tab. The old list is first written completely to
    /// a file of its own; when that fails the tabs are restored as usual and the person is told.
    pub(crate) fn drop_tabs_for_crash(&mut self, root: &Path) -> bool {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        self.drop_tabs_into(root, &crate::crash_report::tab_copies_dir(), now)
    }

    /// [`drop_tabs_for_crash`](Self::drop_tabs_for_crash) with the folder of the copies and the time named.
    pub(crate) fn drop_tabs_into(&mut self, root: &Path, copies: &Path, now: u64) -> bool {
        if !crate::crash::tabs::take_without_tabs() {
            return false;
        }
        match crate::crash::tabs::keep_copy(copies, root, &self.vdata.state, now) {
            Ok(path) => {
                self.toast(tr_args("crash-tabs-skipped", &[("path", &path.display().to_string())]));
                true
            }
            Err(why) => {
                self.toast(tr_args("crash-tabs-kept", &[("why", &why)]));
                false
            }
        }
    }
}
