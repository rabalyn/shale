//! What the right-click menu on a formula does (EDIT-151): Copy as text, Copy as image and Edit formula….

use super::{ShaleApp, View};
use crate::formula_builder::{Place, Target};
use crate::formula_menu::{self, Choice, Pick};
use crate::theme;

impl ShaleApp {
    /// Draw the menu of a formula if it is open (once a frame, over the window) and do what it was asked.
    pub(crate) fn formula_menu_tick(&mut self, ctx: &eframe::egui::Context) {
        if let Some(pick) = formula_menu::show(ctx) {
            self.formula_pick(ctx, pick);
        }
    }

    /// Do `pick`: the text goes to the clipboard through egui, the picture through the clipboard of the app (the system's,
    /// a recorder in tests), Edit opens the formula builder on the formula in its note.
    pub(crate) fn formula_pick(&mut self, ctx: &eframe::egui::Context, pick: Pick) {
        let Pick { choice, hit, rel } = pick;
        match choice {
            Choice::CopyText => {
                ctx.copy_text(hit.text);
                self.toast("Copied the formula as text");
            }
            Choice::CopyImage => {
                let done = formula_menu::image(&hit.tex, hit.display, theme::palette().dark).and_then(|img| self.formula_clipboard.set_image(&img));
                match done {
                    Ok(()) => self.toast("Copied the formula as an image"),
                    Err(why) => self.toast(format!("Could not copy the formula as an image: {why}")),
                }
            }
            Choice::Edit => {
                // a formula in a cell being edited is found in the cell's text and written into the cell (EDIT-149)
                let in_cell = hit.cell.map(|c| (c, self.tabbar.tabs.iter().find(|t| matches!(&t.view, View::Note(r) if *r == rel)).and_then(|t| t.editor.cell_text(c))));
                if let Some((cell, text)) = in_cell {
                    let range = text.as_ref().and_then(|t| formula_menu::locate(t, &hit.region, &hit.source, hit.nth));
                    let (Some(text), Some(range)) = (text, range) else {
                        self.toast("The formula is not in the cell any more.");
                        return;
                    };
                    let note = self.notes.get(&rel).map(|d| d.text.to_string()).unwrap_or_default();
                    self.open_formula_builder(&rel, Place::at(Target::Cell { table: cell.0, row: cell.1, col: cell.2 }, &text, range).in_note(&note));
                    return;
                }
                let Some(text) = self.notes.get(&rel).map(|d| d.text.clone()) else { return };
                let Some(range) = formula_menu::locate(&text, &hit.region, &hit.source, hit.nth) else {
                    self.toast("The formula is not in the note any more.");
                    return;
                };
                // the change is made in the note's editor: from the reading view the note goes to its editor, where it shows
                if let Some(tab) = self.tabbar.tabs.iter_mut().find(|t| matches!(&t.view, View::Note(r) if *r == rel) && t.reading) {
                    tab.reading = false;
                }
                self.open_formula_builder(&rel, Place::at(Target::Note, &text, range));
            }
        }
    }
}
