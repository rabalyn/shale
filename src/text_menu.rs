//! The right-click menu of a one-line text field: Cut, Copy, Paste and Select all. The window system does
//! the clipboard (a request to it comes back as the Cut, Copy and Paste events that the focused field
//! handles), so each entry first gives the field the keyboard, then asks. Used by the dialogs that
//! have fields to paste a path or a folder name into.

use eframe::egui::{self, text_edit::TextEditState, Response, TextEdit, Ui, ViewportCommand};

/// A one-line text box (`style` sets its hint, width and the like) that opens the menu on a right-click.
pub(crate) fn edit(ui: &mut Ui, text: &mut String, style: impl FnOnce(TextEdit<'_>) -> TextEdit<'_>) -> Response {
    let response = ui.add(style(TextEdit::singleline(text)));
    let chars = text.chars().count();
    attach(&response, chars);
    response
}

/// The menu on the response of a text box whose text has `chars` characters.
fn attach(response: &Response, chars: usize) {
    let id = response.id;
    let selected = TextEditState::load(&response.ctx, id).and_then(|s| s.cursor.char_range()).is_some_and(|r| !r.is_empty());
    response.context_menu(|ui| {
        if ui.add_enabled(selected, egui::Button::new("Cut")).clicked() {
            ask(ui, id, ViewportCommand::RequestCut);
        }
        if ui.add_enabled(selected, egui::Button::new("Copy")).clicked() {
            ask(ui, id, ViewportCommand::RequestCopy);
        }
        if ui.button("Paste").clicked() {
            ask(ui, id, ViewportCommand::RequestPaste);
        }
        if ui.add_enabled(chars > 0, egui::Button::new("Select all")).clicked() {
            ui.memory_mut(|m| m.request_focus(id));
            crate::field_select::select_all(ui.ctx(), id, chars);
            ui.close();
        }
    });
}

/// Give the field the keyboard, ask the window system for the clipboard work and close the menu.
fn ask(ui: &mut Ui, id: egui::Id, command: ViewportCommand) {
    ui.memory_mut(|m| m.request_focus(id));
    ui.ctx().send_viewport_cmd(command);
    ui.close();
}
