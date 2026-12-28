//! The keys of the drawing editor, taken while the canvas has the pointer or the keyboard.

use super::*;

impl DrawingDoc {
    /// The keys, when they are the canvas's: nothing types, and the pointer is over it, or it has the keyboard, or the drawing was
    /// just made and no press, dialog or menu came since (DRAW-036).
    pub(super) fn keyboard_of_canvas(&mut self, ui: &mut Ui, resp: &egui::Response, typing: bool) {
        self.take_keys &= !ui.input(|i| i.pointer.any_pressed());
        let new_here = self.take_keys && !crate::overlay::any_open(ui.ctx()) && !egui::Popup::is_any_open(ui.ctx());
        if !typing && (resp.contains_pointer() || resp.has_focus() || new_here) {
            self.keyboard(ui);
        }
    }

    pub(super) fn keyboard(&mut self, ui: &mut Ui) {
        let mut undo = false;
        let mut redo = false;
        let mut dup = false;
        let mut group = None;
        let mut all = false;
        let mut tool = None;
        ui.input_mut(|i| {
            if i.consume_key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, Key::G) {
                group = Some(false);
            } else if i.consume_key(egui::Modifiers::COMMAND, Key::G) {
                group = Some(true);
            } else if i.consume_key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, Key::Z) || i.consume_key(egui::Modifiers::COMMAND, Key::Y) {
                redo = true;
            } else if i.consume_key(egui::Modifiers::COMMAND, Key::Z) {
                undo = true;
            } else if i.consume_key(egui::Modifiers::COMMAND, Key::D) {
                dup = true;
            } else if i.consume_key(egui::Modifiers::COMMAND, Key::A) {
                all = true;
            } else if !i.modifiers.command && !i.modifiers.alt {
                let keys = [
                    (Key::Num1, Tool::Hand),
                    (Key::H, Tool::Hand),
                    (Key::Num2, Tool::Select),
                    (Key::V, Tool::Select),
                    (Key::Num3, Tool::Rectangle),
                    (Key::R, Tool::Rectangle),
                    (Key::Num4, Tool::Diamond),
                    (Key::D, Tool::Diamond),
                    (Key::Num5, Tool::Ellipse),
                    (Key::O, Tool::Ellipse),
                    (Key::Num6, Tool::Arrow),
                    (Key::A, Tool::Arrow),
                    (Key::Num7, Tool::Line),
                    (Key::L, Tool::Line),
                    (Key::Num8, Tool::Draw),
                    (Key::P, Tool::Draw),
                    (Key::Num9, Tool::Text),
                    (Key::T, Tool::Text),
                    (Key::Num0, Tool::Eraser),
                    (Key::E, Tool::Eraser),
                ];
                for (k, t) in keys {
                    if i.key_pressed(k) {
                        tool = Some(t);
                    }
                }
            }
        });
        if undo {
            self.undo();
        }
        if redo {
            self.redo();
        }
        if dup {
            self.duplicate_selection();
        }
        match group {
            Some(true) => self.group_selection(),
            Some(false) => self.ungroup_selection(),
            None => {}
        }
        if all {
            self.selection = self.scene.shown().map(|e| e.id.clone()).collect();
        }
        if let Some(t) = tool {
            self.tool = t;
        }
        if ui.input(|i| i.key_pressed(Key::Delete) || i.key_pressed(Key::Backspace)) {
            self.delete_selection();
        }
        if self.selection.len() == 1 && ui.input(|i| i.key_pressed(Key::Enter)) {
            let id = self.selection[0].clone();
            if self.scene.live().any(|e| e.id == id && is_labelable(e)) {
                self.edit_label(&id);
            }
        }
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            self.selection.clear();
            self.entered = None;
            self.tool = Tool::Select;
        }
    }
}
