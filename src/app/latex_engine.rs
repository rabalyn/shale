//! The window's side of the LaTeX add-on (EXT-267, EXT-275, ADR-0078): what the add-ons offer is looked at every frame, where they are, and what the jobs of the LaTeX export and of
//! Settings → Add-ons → LaTeX use is kept in the LaTeX state (`TexState::latex`): the add-on, or the note that says it is not installed or is switched off, whose button opens its page. The add-on
//! itself is `latex_engine`.

use super::ShaleApp;

impl ShaleApp {
    /// The tick of the LaTeX export: its tasks, and the state of the add-on.
    pub(crate) fn tex_tick(&mut self, ctx: &eframe::egui::Context) {
        self.tex.poll(ctx);
        self.latex_engine_tick();
    }

    /// Keep the state of the LaTeX add-on up to date and open its page when the button of a note was pressed. Made from what the add-ons keep, so it reads no file and runs no program.
    pub(crate) fn latex_engine_tick(&mut self) {
        if let Some(id) = self.tex.open_addon_asked.take() {
            self.open_addon_page(&id, None);
        }
        #[cfg(test)]
        if self.tex.latex_fixed {
            return;
        }
        self.tex.latex = crate::latex_engine::addon(&self.addons_app, &self.cfg.enabled_addons);
    }
}

/// What the person is told when a LaTeX export is asked for and the add-on is not there (EXT-275).
pub(crate) fn missing_text(note: &crate::pdf::export_dialog::EngineNote) -> String {
    if note.off {
        format!("The LaTeX export needs the {} add-on, which is switched off: turn it on in Settings → Add-ons.", note.name)
    } else {
        format!("The LaTeX export needs the {} add-on, which is not installed: install it in Settings → Add-ons.", note.name)
    }
}
