//! The question of a pasted text that names files (EDIT-019): copy them into the vault, link them where they are, or paste the text. Nothing is
//! read, copied or written before the answer; Esc pastes nothing.

use super::{Modal, ShaleApp};
use crate::i18n::{tr, tr_args};
use crate::media::intake::Choice;
use crate::media::paste_in::{Item, Question, Request, To};
use eframe::egui::{self, Key, Modifiers};
use std::path::PathBuf;

/// The paths the dialog names before it says how many more there are.
const NAMED: usize = 5;

/// What is asked about, and the vault it was pasted in.
pub(crate) struct PathPaste {
    pub(crate) question: Question,
    pub(crate) root: PathBuf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Answer {
    Copy,
    Link,
    Text,
}

impl PathPaste {
    /// Only pictures, PDFs, sound and video can be links to a place outside (MEDIA-019); a file of the vault is linked as any other.
    fn can_link(&self) -> bool {
        self.question.files.iter().all(|p| crate::media::media_kind(p).is_some() || p.starts_with(&self.root))
    }

    /// The text the dialog holds: the paste, as it is kept when the app ends first.
    pub(crate) fn pasted(&self) -> String {
        self.question.text.links.join("")
    }
}

impl ShaleApp {
    /// A pasted text that names files was handed over: ask about it.
    pub(crate) fn ask_about_paths(&mut self, question: Question) {
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) else {
            return;
        };
        self.open_paste_modal(Modal::PathPaste(Box::new(PathPaste { question, root })));
    }

    /// The dialog; false when it is answered or closed.
    pub(crate) fn path_paste_dialog(&mut self, ctx: &egui::Context, ask: &PathPaste) -> bool {
        let files = &ask.question.files;
        let can_link = ask.can_link();
        let mut answer = None;
        let resp = crate::dialog::Dialog::new("path-paste", tr("paste-path-title")).width(520.0).show(ctx, |ui| {
            crate::theme::paragraph(ui, tr_args("paste-path-question", &[("count", &files.len().to_string())]));
            for p in files.iter().take(NAMED) {
                ui.label(p.display().to_string());
            }
            if files.len() > NAMED {
                crate::theme::hint(ui, tr_args("paste-path-more", &[("count", &(files.len() - NAMED).to_string())]));
            }
            ui.horizontal(|ui| {
                let mut choice = |ui: &mut egui::Ui, key: Key, label: String, to: Answer| {
                    let pressed = ui.input_mut(|i| i.consume_key(Modifiers::NONE, key));
                    if ui.button(label).clicked() || pressed {
                        answer = Some(to);
                    }
                };
                choice(ui, Key::C, tr("paste-path-copy"), Answer::Copy);
                if can_link {
                    choice(ui, Key::L, tr("paste-path-link"), Answer::Link);
                }
                choice(ui, Key::T, tr("paste-path-text"), Answer::Text);
            });
            crate::theme::hint(ui, tr("paste-path-hint"));
        });
        match answer {
            Some(answer) => self.answer_path_paste(ask, answer),
            None if resp.should_close() => {}
            None => return true,
        }
        self.focus_editor();
        false
    }

    fn answer_path_paste(&mut self, ask: &PathPaste, answer: Answer) {
        if self.vault.as_ref().is_none_or(|v| v.root != ask.root) {
            self.toast(tr("paste-path-other-vault"));
            return;
        }
        let Question { files, to, text } = ask.question.clone();
        match answer {
            Answer::Copy => self.start_copy(Request { item: Item::Files(files), to }, Choice::Copy),
            Answer::Link => self.start_copy(Request { item: Item::Files(files), to }, Choice::Link),
            Answer::Text => {
                let To::Note { rel, .. } = to else { return };
                match self.paste_into_note(&rel, text) {
                    Ok(true) => self.toast(tr("paste-path-moved")),
                    Ok(false) => {}
                    Err(why) => self.toast(tr_args("paste-path-gone", &[("why", &why)])),
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "path_paste_tests.rs"]
mod tests;
