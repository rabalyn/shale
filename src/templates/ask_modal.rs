//! TEMPORARY, replaced by the palette's steps (`palette::ask`: Text and Choice, PAL-010 to PAL-015) when
//! the branch of the palette is merged: one small dialog of Shale's own that asks the questions of a
//! [`Flow`] one after the other (TPL-004). It is the only `Asker` the program has until then.

use super::ask::Flow;
use super::expand::Prompt;
use crate::dialog::Dialog;
use crate::link_assist::LinkAssist;
use crate::vault::Vault;
use eframe::egui::{self, Key};

/// The dialog and what is typed in it.
pub struct AskModal {
    pub flow: Flow,
    draft: String,
    /// the note editor's completion for the text field (TPL-004): `[[` links and `#tags` as in a note
    assist: LinkAssist,
}

/// What the dialog did in a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Open,
    /// Esc, the cross or Cancel: nothing is made
    Cancel,
    /// the last question is answered: the flow can be finished
    Done,
}

/// The id of the text field, which the completion works on.
fn text_id() -> egui::Id {
    egui::Id::unique("template-ask-text")
}

impl AskModal {
    pub fn new(flow: Flow) -> AskModal {
        let draft = flow.current().map(Prompt::default_answer).unwrap_or_default();
        AskModal { flow, draft, assist: LinkAssist::new(text_id()) }
    }

    /// One frame of the dialog. With a `vault` the text field completes `[[` as a note does and the answer is the text as typed
    /// (TPL-004, TPL-007); the list takes Esc first, so the first Esc with a list open closes only the list.
    pub fn show(&mut self, ctx: &egui::Context, vault: Option<&Vault>) -> Step {
        let Some(prompt) = self.flow.current().cloned() else { return Step::Done };
        let (mut next, mut cancel) = (false, false);
        let (draft, assist) = (&mut self.draft, &mut self.assist);
        let resp = Dialog::new("template-ask", &self.flow.template.name).width(420.0).show(ctx, |ui| {
            ui.label(&prompt.label);
            if prompt.is_choice() {
                for c in &prompt.choices {
                    if ui.selectable_label(draft == c, c).clicked() {
                        *draft = c.clone();
                    }
                }
            } else {
                let handled = vault.is_some_and(|v| assist.take_keys(ui, draft, v).handled);
                assist.arm(draft, handled);
                let out = egui::TextEdit::singleline(draft).id(text_id()).desired_width(f32::INFINITY).show(ui);
                out.response.request_focus();
                if let Some(v) = vault {
                    // (what a pick writes is only text: no note is made for a link, TPL-004)
                    assist.after(ui, draft, v, &out, true, handled);
                }
            }
            next = ui.input(|i| i.key_pressed(Key::Enter));
            ui.horizontal(|ui| {
                next |= ui.button("OK").clicked();
                cancel = ui.button("Cancel").clicked();
            });
        });
        if resp.should_close() || cancel {
            return Step::Cancel;
        }
        if next {
            self.flow.answer(std::mem::take(&mut self.draft));
            self.draft = self.flow.current().map(Prompt::default_answer).unwrap_or_default();
        }
        if self.flow.done() {
            Step::Done
        } else {
            Step::Open
        }
    }
}
