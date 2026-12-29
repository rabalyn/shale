//! The window's side of the engine of the Typst export (EXT-221, EXT-227, ADR-0073): the state of the engine in the note of the export dialog, the engine for one export made
//! here (where the add-ons are) and handed to the worker, and the button of that note. The engine itself is `typst_engine`.

use super::ShaleApp;
use crate::extension::engine::run::EngineError;
use crate::pdf::export_dialog::ExportDialog;
use crate::pdf::typst::compile::Slot;
use shale_source_protocol::EngineAccepts;

impl ShaleApp {
    /// Keep the note of the export dialog up to date: whether an engine add-on can compile a Typst export now, or why not (EXT-227); made from what the add-ons keep, so it reads
    /// no file. The button of the note opens the page of the add-on (EXT-235).
    pub(crate) fn typst_engine_tick(&mut self, d: &mut ExportDialog) {
        if let Some(id) = d.open_addon_asked.take() {
            // the button of the note was pressed: Settings opens at the page of the add-on (EXT-235)
            self.open_addon_page(&id, None);
        }
        if let Some(id) = d.open_setting_asked.take() {
            // the link of the line about unnumbered headings (BOOK-033)
            self.open_setting(id);
        }
        d.typst_missing = self.addons_app.engine_for(&EngineAccepts::Typst, &self.cfg.enabled_addons).err().map(|m| crate::typst_engine::note_of(&m));
    }

    /// The engine of one Typst export: its ticket, folder and launcher. Without an add-on to use the dialog shows the note and the text says why, and nothing was made (EXT-227).
    pub(crate) fn typst_ticket(&mut self, d: &mut ExportDialog) -> Result<Slot, String> {
        match crate::typst_engine::slot(&self.addons_app, &self.cfg.enabled_addons) {
            Ok(slot) => Ok(slot),
            Err(EngineError::Missing(missing)) => {
                d.typst_missing = Some(crate::typst_engine::note_of(&missing));
                Err(missing.to_string())
            }
            Err(e) => Err(e.to_string()),
        }
    }
}
