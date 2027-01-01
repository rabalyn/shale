//! The Drawings tab (CFG-098): the settings of drawings, whatever their file format, and the ways to it from the pages below Add-ons.

use super::anchor::anchor;
use super::drawing_colours::cable_colour_rows;
use super::SettingsTab;
use crate::app::ShaleApp;
use crate::clickable::pointer;
use crate::config::InterfaceCfg;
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
        changed |= anchor(ui, "editor.cable_colours", |ui| opening(ui, &mut self.cfg.interface));
        changed |= anchor(ui, "drawings.cable_hues", |ui| cable_colour_rows(ui, &mut self.cfg.interface));
        changed |= anchor(ui, "appearance.signal_tints", |ui| crate::clickable::pointer(ui.checkbox(&mut self.cfg.interface.signal_tints, "Signal way tints in drawings")).changed());
        changed
    }
}

/// How a drawing is opened: one of three ways. "Without colours" keeps which way was used last, as the button of the zoom bar needs it.
fn opening(ui: &mut Ui, cfg: &mut InterfaceCfg) -> bool {
    ui.label(tr("drawings-open-how"));
    let before = match (cfg.cable_colours, cfg.cable_colours_by_kind) {
        (false, _) => 0,
        (true, false) => 1,
        (true, true) => 2,
    };
    let mut way = before;
    for (n, label) in [tr("drawings-open-plain"), tr("drawings-open-own"), tr("drawings-open-kind")].into_iter().enumerate() {
        pointer(ui.radio_value(&mut way, n, label));
    }
    if way == before {
        return false;
    }
    cfg.cable_colours = way != 0;
    if way != 0 {
        cfg.cable_colours_by_kind = way == 2;
    }
    true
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
