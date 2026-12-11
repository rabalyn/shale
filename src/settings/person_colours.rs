//! Settings → Vault → Person colours (PPL-011, ADR-0070): whether people have colours: all of them, only the ones that are set, or none.
//! The frame sets the snapshot of the colours from the setting (`contacts::colour::State::frame`), so a change shows at once.

use super::anchor::anchor;
use crate::app::ShaleApp;
use crate::contacts::colour::Mode;
use eframe::egui::Ui;

/// The label of a choice.
fn label(mode: Mode) -> &'static str {
    match mode {
        Mode::Auto => "Own, group and automatic colours",
        Mode::Set => "Only own and group colours",
        Mode::Off => "No colours",
    }
}

impl ShaleApp {
    /// The three choices; true when the choice changed.
    pub(super) fn person_colours_ui(&mut self, ui: &mut Ui) -> bool {
        crate::theme::section(ui, "Person colours");
        let mut changed = false;
        anchor(ui, "vault.person_colours", |ui| {
            for mode in Mode::ALL {
                changed |= ui.radio_value(&mut self.vdata.settings.person_colours, mode, label(mode)).changed();
            }
        });
        crate::theme::hint(
            ui,
            "A person has the same colour everywhere: a link, a mail, a chat message, the graph. Own colours are set in the contact card (the property colour); automatic colours go to the 12 people linked from the most notes of the last 90 days. Stored in the vault's .shale/settings.json as person_colours.",
        );
        changed
    }
}
