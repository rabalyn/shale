//! The dialog of the vault folder picker (PICK-013, PICK-014): the path of the shown folder as a row of parts, a filter field that has the keyboard,
//! the folders of the shown folder as a list, and the buttons. The keyboard moves the selection and goes in and out; the mouse selects, goes in
//! (double-click) and jumps along the path.

use super::vault::{Move, Step, VaultPicker, PAGE};
use crate::clickable::{clickable, pointer};
use crate::dialog::Dialog;
use eframe::egui::{self, Context, Key, Label, Modifiers, Ui};

/// What the person asked for in a frame; it is carried out after the dialog was drawn.
enum Act {
    Choose,
    Whole,
    System,
    Cancel,
    /// go into the folder
    In(String),
    /// go out of the shown folder
    Up,
    /// go to the folder of the first n parts of the path
    Crumb(usize),
    /// select the folder
    Pick(String),
}

/// The text of the first part of the path: the vault itself.
const ROOT_LABEL: &str = "Vault";

impl VaultPicker {
    /// Draw the dialog and carry out what was asked in it. `system`: the button for the system's dialog is shown.
    pub fn show(&mut self, ctx: &Context, system: bool) -> Step {
        let mut st = (self, None::<Act>);
        let resp = Dialog::new("vault-folder-picker", "Choose a folder of the vault").width(520.0).show_with_footer(ctx, &mut st, |ui, (p, act)| p.body(ui, act), |ui, (p, act)| p.footer(ui, act, system));
        let (p, act) = st;
        if resp.should_close() || matches!(act, Some(Act::Cancel)) {
            return Step::Cancel;
        }
        act.map_or(Step::Keep, |a| p.apply(a))
    }

    fn apply(&mut self, act: Act) -> Step {
        match act {
            Act::Choose => self.choose().map_or(Step::Keep, Step::Done),
            Act::Whole => Step::Done(String::new()),
            Act::System => Step::System,
            Act::Cancel => Step::Cancel,
            Act::In(name) => self.keep(|p| p.enter(&name)),
            Act::Up => self.keep(VaultPicker::up),
            Act::Crumb(depth) => self.keep(|p| p.crumb(depth)),
            Act::Pick(name) => self.keep(|p| {
                p.selected = Some(name);
                p.error = None;
                p.focus = true;
            }),
        }
    }

    fn keep(&mut self, f: impl FnOnce(&mut VaultPicker)) -> Step {
        f(self);
        Step::Keep
    }

    fn body(&mut self, ui: &mut Ui, act: &mut Option<Act>) {
        if let Some(a) = self.read_keys(ui) {
            *act = Some(a);
        }
        self.path_row(ui, act);
        self.filter_field(ui);
        self.list(ui, act);
        self.status(ui);
    }

    /// The keys of the dialog (PICK-013), taken before the filter field sees them: Ctrl+Enter chooses, Enter or → goes into the selected folder,
    /// Backspace or ← goes up, the arrows, PageUp and PageDown move the selection, Home and End go to the first and the last. A key that edits the
    /// filter (the arrows, Backspace, Home and End) is the dialog's only while the filter is empty.
    fn read_keys(&mut self, ui: &Ui) -> Option<Act> {
        let ctx = ui.ctx().clone();
        let take = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
        if take(Modifiers::COMMAND, Key::Enter) {
            return Some(Act::Choose);
        }
        let empty = self.filter.is_empty();
        if take(Modifiers::NONE, Key::Enter) || (empty && take(Modifiers::NONE, Key::ArrowRight)) {
            return self.selected.clone().map(Act::In);
        }
        if empty && (take(Modifiers::NONE, Key::Backspace) || take(Modifiers::NONE, Key::ArrowLeft)) {
            return Some(Act::Up);
        }
        let mut moves = vec![(Key::ArrowDown, Move::By(1)), (Key::ArrowUp, Move::By(-1)), (Key::PageDown, Move::By(PAGE)), (Key::PageUp, Move::By(-PAGE))];
        if empty {
            moves.extend([(Key::Home, Move::First), (Key::End, Move::Last)]);
        }
        if let Some((_, by)) = moves.into_iter().find(|(k, _)| take(Modifiers::NONE, *k)) {
            self.step(by);
        }
        None
    }

    /// The shown folder as a path: every part but the last jumps there.
    fn path_row(&self, ui: &mut Ui, act: &mut Option<Act>) {
        let parts: Vec<String> = self.rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
        ui.horizontal_wrapped(|ui| {
            for depth in 0..=parts.len() {
                if depth > 0 {
                    ui.label("›");
                }
                let name = if depth == 0 { ROOT_LABEL.to_string() } else { parts[depth - 1].clone() };
                if depth == parts.len() {
                    ui.label(egui::RichText::new(name).strong());
                } else if clickable(ui, Label::new(name)).on_hover_text("Go to this folder").clicked() {
                    *act = Some(Act::Crumb(depth));
                }
            }
        });
    }

    fn filter_field(&mut self, ui: &mut Ui) {
        let before = self.filter.clone();
        let r = ui.add(egui::TextEdit::singleline(&mut self.filter).hint_text("Type to narrow the folders").desired_width(f32::INFINITY));
        if self.focus {
            r.request_focus();
            // asked again until it has it: the first frame of a new dialog only measures its size
            self.focus = !r.has_focus();
        }
        if self.filter != before {
            self.filter_changed();
        }
    }

    fn list(&mut self, ui: &mut Ui, act: &mut Option<Act>) {
        let shown = self.shown();
        egui::ScrollArea::vertical().id_salt("vault-folders").max_height(260.0).auto_shrink([false, true]).show(ui, |ui| {
            if shown.is_empty() {
                crate::theme::hint(ui, if self.filter.is_empty() { "No folders in here." } else { "No folder matches." });
            }
            for name in &shown {
                let on = self.selected.as_deref() == Some(name.as_str());
                let r = pointer(ui.selectable_label(on, format!("📁  {name}")));
                if on && std::mem::take(&mut self.reveal) {
                    r.scroll_to_me(None);
                }
                if r.double_clicked() {
                    *act = Some(Act::In(name.clone()));
                } else if r.clicked() {
                    *act = Some(Act::Pick(name.clone()));
                }
            }
        });
    }

    /// What the button would choose, and why a choice was refused.
    fn status(&self, ui: &mut Ui) {
        let target = self.target();
        let text = if target.as_os_str().is_empty() { "the whole vault".to_string() } else { crate::vault::rel_to_string(&target) };
        crate::theme::hint(ui, format!("Choose: {text}"));
        if let Some(e) = &self.error {
            crate::theme::problem(ui, e.as_str());
        }
    }

    fn footer(&mut self, ui: &mut Ui, act: &mut Option<Act>, system: bool) {
        ui.horizontal(|ui| {
            if pointer(ui.button(egui::RichText::new("Choose").strong())).on_hover_text("Choose the selected folder, or the shown one (Ctrl+Enter)").clicked() {
                *act = Some(Act::Choose);
            }
            if self.whole && pointer(ui.button("Whole vault")).clicked() {
                *act = Some(Act::Whole);
            }
            if system && pointer(ui.button("System dialog…")).on_hover_text("Open the folder dialog of the system; a folder outside the vault is refused").clicked() {
                *act = Some(Act::System);
            }
            if pointer(ui.button("Cancel")).clicked() {
                *act = Some(Act::Cancel);
            }
        });
    }
}
