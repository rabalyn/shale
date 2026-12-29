//! The Drawings tab (CFG-098): the settings of drawings, whatever their file format, and the ways to it from the pages below Add-ons.

use super::anchor::anchor;
use super::SettingsTab;
use crate::app::ShaleApp;
use crate::i18n::tr;
use crate::theme;
use eframe::egui::{self, Ui};

impl ShaleApp {
    /// The settings of drawings; whether one changed. Their ids are those they had on Appearance and Editor, so that links keep working.
    pub(super) fn drawings_tab(&mut self, ui: &mut Ui) -> bool {
        let mut changed = anchor(ui, "appearance.dark_canvas", |ui| crate::clickable::pointer(ui.checkbox(&mut self.cfg.interface.dark_canvas, "Dark drawing canvas")).changed());
        changed |= anchor(ui, "editor.auto_convert_canvas", |ui| {
            crate::clickable::pointer(ui.checkbox(&mut self.cfg.auto_convert_canvas, "Convert Obsidian canvases to editable drawings when opening them (instead of asking)"))
                .on_hover_text("Off: Shale asks, and can show the canvas read-only. The canvas file is never changed.")
                .changed()
        });
        changed
    }
}

/// The button that opens the Drawings tab.
pub(super) fn drawing_settings_button(ui: &mut Ui, tab: &mut SettingsTab) {
    if crate::clickable::pointer(ui.add(egui::Button::new(tr("drawings-settings-button")))).clicked() {
        *tab = SettingsTab::Drawings;
    }
}

/// The page of the built-in Excalidraw drawings below Add-ons: what they are and the way to their settings; it changes no setting.
pub(super) fn excalidraw_page(ui: &mut Ui, tab: &mut SettingsTab) -> bool {
    theme::hint(ui, tr("excalidraw-page-built-in"));
    theme::hint(ui, tr("excalidraw-page-files"));
    drawing_settings_button(ui, tab);
    false
}
