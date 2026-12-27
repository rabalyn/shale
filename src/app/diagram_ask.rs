//! The question of a diagram with edits that could not be saved (EXT-367): asked when its last tab is closed and when Shale is to end. "Stay" shows the diagram again;
//! "Close and keep" goes on, and the edits are in the recovery folder, where opening the diagram finds them.

use super::diagram_tab::Question;
use super::ShaleApp;
use crate::dialog::Dialog;
use crate::i18n::{tr, tr_args};
use crate::vault::rel_to_string;
use eframe::egui::{self, ViewportCommand};
use std::path::PathBuf;

impl ShaleApp {
    /// The diagrams with edits that a save could not write, and how many changes each holds.
    fn diagrams_failed(&self) -> Vec<(PathBuf, usize)> {
        self.diagram_tabs.dirty().filter_map(|(r, t)| t.doc.as_ref().filter(|d| d.error.is_some() || d.refusal().is_some()).map(|d| (r.clone(), d.unsaved()))).collect()
    }

    /// A closed tab whose save did not work is asked about.
    pub(crate) fn ask_about_closed_diagrams(&mut self) {
        if self.diagram_tabs.question.is_some() {
            return;
        }
        let closed = self.diagrams_failed().into_iter().find(|(r, _)| !self.all_tabs().any(|t| matches!(&t.view, super::View::Diagram(p) if p == r)));
        if let Some((rel, _)) = closed {
            self.diagram_tabs.question = Some(Question { rels: vec![rel], quit: false });
        }
    }

    /// The vault is not left while a diagram holds what could not be saved: the question says so (EXT-367).
    pub(crate) fn ask_about_unsaved_diagrams(&mut self) {
        let rels: Vec<PathBuf> = self.diagrams_failed().into_iter().map(|(r, _)| r).collect();
        if !rels.is_empty() && self.diagram_tabs.question.is_none() {
            self.diagram_tabs.question = Some(Question { rels, quit: false });
        }
    }

    /// The window is asked to close: true (and the close is taken back) while the question of unsaved diagrams is not answered.
    pub(crate) fn diagrams_hold_the_close(&mut self, ctx: &egui::Context) -> bool {
        let rels: Vec<PathBuf> = self.diagrams_failed().into_iter().map(|(r, _)| r).collect();
        if rels.is_empty() || self.diagram_tabs.quit_answered {
            return false;
        }
        self.diagram_tabs.question = Some(Question { rels, quit: true });
        ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(ViewportCommand::Focus);
        ctx.request_repaint();
        true
    }

    /// The person did not end Shale after all: a restart that asked for the end is off, and the next end asks about unsaved diagrams again.
    pub(crate) fn quit_called_off(&mut self) {
        self.update.cancel_restart();
        self.diagram_tabs.quit_answered = false;
    }

    pub(crate) fn diagram_question_ui(&mut self, ctx: &egui::Context) {
        let Some(question) = self.diagram_tabs.question.clone() else { return };
        let failed = self.diagrams_failed();
        let lines: Vec<String> = question.rels.iter().filter_map(|r| failed.iter().find(|(f, _)| f == r)).map(|(r, n)| tr_args("diagram-ask-line", &[("name", rel_to_string(r).as_str()), ("count", n.to_string().as_str())])).collect();
        // (saved meanwhile: there is nothing to ask)
        if lines.is_empty() {
            self.diagram_tabs.question = None;
            return;
        }
        let mut keep = None;
        let shown = Dialog::new("diagram-unsaved", tr("diagram-ask-title")).width(440.0).show_with_footer(
            ctx,
            &mut keep,
            |ui, _| {
                for line in &lines {
                    ui.label(line);
                }
                ui.add_space(6.0);
                ui.label(tr("diagram-ask-body"));
            },
            |ui, keep| {
                ui.horizontal_wrapped(|ui| {
                    if ui.button(tr("diagram-ask-stay")).clicked() {
                        *keep = Some(false);
                    }
                    if ui.button(tr("diagram-ask-close")).clicked() {
                        *keep = Some(true);
                    }
                });
            },
        );
        match keep.or(shown.should_close().then_some(false)) {
            Some(true) => self.close_keeping_diagrams(ctx, question),
            Some(false) => self.stay_with_diagrams(question),
            None => {}
        }
    }

    fn stay_with_diagrams(&mut self, question: Question) {
        self.diagram_tabs.question = None;
        if question.quit {
            self.quit_called_off();
        }
        if let Some(rel) = question.rels.first() {
            self.open(rel, false);
        }
    }

    fn close_keeping_diagrams(&mut self, ctx: &egui::Context, question: Question) {
        self.diagram_tabs.question = None;
        let (_, unkept) = self.rescue_unsaved();
        // (a text that is kept nowhere stays where it is: the person is told, and nothing is closed)
        if let Some(lost) = unkept.first() {
            let told = tr_args("diagram-save-failed", &[("name", lost.name.as_str()), ("why", lost.why.as_str())]);
            match lost.id.strip_prefix("file:") {
                Some(rel) => self.toast_note(told, std::path::PathBuf::from(rel)),
                None => self.toast(told),
            }
            return;
        }
        if question.quit {
            self.diagram_tabs.quit_answered = true;
            ctx.send_viewport_cmd(ViewportCommand::Close);
        } else {
            for rel in &question.rels {
                self.diagram_tabs.forget(rel);
                self.toast_note(tr_args("diagram-closed-kept", &[("name", rel_to_string(rel).as_str())]), rel.to_path_buf());
            }
        }
    }
}
