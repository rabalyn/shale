//! What the window tells of a job in the background that failed because of an error in Shale (CRASH-012, #1451): one notice for each kind of job, naming it, with the place of
//! its report. A worker that fails again and again does not stack notices: the notice says how often, and it comes back after it was closed only for a place of the source
//! that failed for the first time. A job whose feature shows an error of its own gets no notice (`Job::tells_itself`).

use super::ShaleApp;
use crate::i18n::{tr, tr_args};
use crate::job_failure::{self, Job, Note};
use crate::notice_stack::{self, Look};
use crate::theme;
use eframe::egui;
use std::collections::HashMap;

/// The notes of the failed jobs the window has, and what the person closed.
#[derive(Default)]
pub(crate) struct JobNotes {
    /// the number of the last change the window took (`job_failure::changes`)
    seen: u64,
    notes: Vec<Note>,
    /// for each job the number of places it had when its notice was closed: a notice is shown again only when a new place failed
    closed: HashMap<Job, u32>,
}

impl JobNotes {
    /// Take in the notes of the run when they changed.
    fn refresh(&mut self) {
        if let Some(notes) = job_failure::changes(&mut self.seen) {
            self.notes = notes;
        }
    }

    /// Put `notes` in place of the run's (tests).
    #[cfg(test)]
    pub(crate) fn set(&mut self, notes: Vec<Note>) {
        self.notes = notes;
    }

    /// The notes whose notice is to be drawn: not the ones of a job that says its failure itself, and not the ones that were closed with no new place since.
    fn shown(&self) -> Vec<Note> {
        self.notes.iter().filter(|n| !n.job.tells_itself() && self.closed.get(&n.job).is_none_or(|places| n.places > *places)).cloned().collect()
    }

    /// The person closed the notice of `note`.
    fn close(&mut self, note: &Note) {
        self.closed.insert(note.job, note.places);
    }
}

impl ShaleApp {
    /// Tell the person of the notes that Shale could not read because of an error in Shale since the last look (DATA-034, #1506): a toast that names the note, once for each
    /// note of a run; several at once are one toast with how many and the first names. Their files are unchanged. The vault only keeps the list; the window draws the toasts.
    pub(crate) fn tell_unread_notes(&mut self) {
        if !self.vault.as_ref().is_some_and(|v| v.has_read_failures()) {
            return;
        }
        let Some(failed) = self.vault.as_mut().map(|v| v.take_read_failures()) else { return };
        let names: Vec<String> = failed.iter().map(|r| crate::vault::rel_to_string(r)).collect();
        let told = match names.as_slice() {
            [one] => tr_args("note-read-failed-one", &[("name", one)]),
            many => tr_args("note-read-failed-many", &[("count", &many.len().to_string()), ("names", &many.iter().take(3).map(|n| format!("“{n}”")).collect::<Vec<_>>().join(", "))]),
        };
        match failed.first().filter(|_| names.len() == 1) {
            Some(rel) => self.toast_note(told, rel.clone()),
            None => self.toast(told),
        }
    }

    /// Draw the notice of each failed job (stacked with the other notices of the window, `notice_stack`): its sentence, how often it happened when that was more than
    /// once, where the report is, and "Open the folder" and "Dismiss".
    pub(crate) fn paint_job_notices(&mut self, ui: &mut egui::Ui) {
        self.job_notes.refresh();
        let ctx = ui.ctx().clone();
        let (mut open, mut closed) = (false, vec![]);
        for note in self.job_notes.shown() {
            notice_stack::notice(&ctx, &format!("job-{}", note.job.code()), Look::Error, |ui| {
                ui.label(egui::RichText::new(note.job.sentence()).color(theme::palette().text));
                if note.times > 1 {
                    ui.label(egui::RichText::new(Job::times_line(note.times)).size(11.5).color(theme::palette().muted));
                }
                if let Some(report) = &note.report {
                    ui.label(egui::RichText::new(tr_args("crash-report-at", &[("path", &report.display().to_string())])).size(11.5).color(theme::palette().muted));
                }
                ui.horizontal(|ui| {
                    open |= ui.link(tr("crash-notice-open")).clicked();
                    if ui.link(tr("crash-notice-dismiss")).clicked() {
                        closed.push(note.clone());
                    }
                });
            });
        }
        if open {
            let folder = crate::crash_report::default_dir();
            if let Err(e) = crate::opener::open_crash_folder(&folder, &folder) {
                self.toast(e);
            }
        }
        for note in closed {
            self.job_notes.close(&note);
        }
    }
}
