//! The form of an importer (EXT-243, EXT-144, EXT-145, EXT-147): the one form every importer of every add-on gets on its add-on's page, drawn by the host from the
//! manifest's text. The person picks the source with the host's file picker (or types its path), names the **new folder** (that choice is the
//! consent for this one run: nothing is stored and no grant dialog appears) and starts it; the run goes on in a task of the busy list with
//! Cancel, and the dialog says what was made and opens the report. It holds no name of any add-on: the importer is data.

use super::catalog::Importer;
use super::run::{Control, Stop};
use super::start::{start, Done, Request, System};
use crate::busy::{Busy, Job, Key};
use crate::i18n::tr;
use crate::theme;
use eframe::egui::{self, Ui};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// The task of a run of an importer in the busy list (JOB-001): one at a time.
pub const TASK: Key = Key::new("importer-run");

/// What the dialog asks the window to do.
#[derive(Debug, PartialEq, Eq)]
pub enum Act {
    /// open the file picker for a folder
    ChooseFolder,
    /// open the file picker for an archive
    ChooseFile,
    Start,
    /// stop the run
    Cancel,
    /// open the report note of a finished import (from the vault root)
    OpenReport(PathBuf),
    /// clear the form (Cancel of an idle form, or "Import another" after a run)
    Reset,
}

/// A run that goes on: where its result arrives, and the step it last told.
struct Running {
    job: Job<Result<Done, Stop>>,
    step: Arc<Mutex<String>>,
}

/// What the person sees of an importer's dialog.
pub struct ImportDialog {
    pub importer: Importer,
    /// the folder or file to read, as typed or picked
    pub source: String,
    /// the new folder of the vault
    pub folder: String,
    /// where the pictures and files go, as the vault's media setting says (VAULT-053)
    pub media: String,
    pub error: Option<String>,
    running: Option<Running>,
    pub done: Option<Done>,
}

/// The run's end of the cancel flag and the step: what a helper's progress and the person's Cancel meet.
struct JobControl {
    cancel: Arc<AtomicBool>,
    step: Arc<Mutex<String>>,
}

impl Control for JobControl {
    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    fn progress(&mut self, step: &str) {
        *self.step.lock().unwrap_or_else(|e| e.into_inner()) = step.to_string();
    }
}

impl ImportDialog {
    pub fn new(importer: Importer, media: String) -> ImportDialog {
        ImportDialog { importer, source: String::new(), folder: String::new(), media, error: None, running: None, done: None }
    }

    /// Clear what was typed and what the last run told, for the next import. A run that goes on is not touched.
    pub fn reset(&mut self) {
        if !self.is_running() {
            self.source.clear();
            self.folder.clear();
            self.error = None;
            self.done = None;
        }
    }

    pub fn is_running(&self) -> bool {
        self.running.is_some()
    }

    /// The step the helper told last ("converting 12 pages"), while a run goes on.
    pub fn step(&self) -> String {
        self.running.as_ref().map(|r| r.step.lock().unwrap_or_else(|e| e.into_inner()).clone()).unwrap_or_default()
    }

    /// Check what was typed and start the run in a task of the busy list. The checks of the folder and of the source are the host's too
    /// (EXT-145, EXT-147): a refusal comes back here as the text of `error`.
    pub fn start(&mut self, vault_root: PathBuf, busy: &Busy, system: impl FnOnce() -> System + Send + 'static, notify: impl FnOnce() + Send + 'static) -> Result<(), String> {
        let folder = crate::import::clean_folder(&self.folder).map_err(|e| format!("The new folder: {e}"))?;
        if folder.as_os_str().is_empty() {
            return Err("Name a new folder for the notes (not the vault itself).".into());
        }
        if vault_root.join(&folder).exists() {
            return Err(format!("“{}” is in the vault already: choose a folder that is not there, so that nothing is replaced.", crate::vault::rel_to_string(&folder)));
        }
        if self.source.trim().is_empty() {
            return Err("Choose the folder or file to import.".into());
        }
        let source = PathBuf::from(crate::layout::shellexpand(self.source.trim()));
        let importer = self.importer.clone();
        let step = Arc::new(Mutex::new(String::new()));
        let told = Arc::clone(&step);
        let label = format!("Importing with {}…", importer.decl.name);
        let job = busy
            .spawn_cancellable(
                TASK,
                label,
                move |cancel| {
                    let system = system();
                    let request = Request { importer: &importer, source: &source, vault_root: &vault_root, folder: &folder, dry_run: false };
                    start(&system.world(), &request, &mut JobControl { cancel: cancel.flag(), step: told })
                },
                notify,
            )
            .ok_or("Another import is still running; try again when it is done.")?;
        self.error = None;
        self.running = Some(Running { job, step });
        Ok(())
    }

    /// Ask the run to stop; its end arrives through [`ImportDialog::poll`].
    pub fn cancel(&self) {
        if let Some(r) = &self.running {
            r.job.cancel();
        }
    }

    /// The end of the run, when it has come: the dialog then shows what was made, or why not. True when the run ended just now.
    pub fn poll(&mut self) -> bool {
        let Some(running) = &self.running else { return false };
        let Ok(result) = running.job.try_recv() else { return false };
        self.running = None;
        match result {
            Ok(Ok(done)) => self.done = Some(done),
            Ok(Err(stop)) => self.error = Some(stop.to_string()),
            Err(panic) => self.error = Some(format!("The importer stopped unexpectedly ({panic}). Nothing was imported.")),
        }
        true
    }
}

impl Drop for ImportDialog {
    fn drop(&mut self) {
        // letting go of the dialog stops the run, which then writes nothing (JOB-010)
        self.cancel();
    }
}

/// The text of what an import made, one paragraph: what was imported, what to look at.
fn result_text(done: &Done) -> Vec<String> {
    let s = &done.summary;
    let mut lines = vec![format!("Imported {} into “{}”.", s.headline, done.folder)];
    lines.extend(s.lines.iter().take(12).cloned());
    if s.lines.len() > 12 {
        lines.push(format!("… and {} more lines in the report.", s.lines.len() - 12));
    }
    lines.push(if s.findings == 0 { "Nothing needed a report.".to_string() } else { format!("{} to look at, listed in the report.", if s.findings == 1 { "1 thing".to_string() } else { format!("{} things", s.findings) }) });
    lines
}

/// Draw the form's content and buttons (the section heading is the page's); what the person asked for.
pub fn show(ui: &mut Ui, d: &mut ImportDialog) -> Option<Act> {
    let mut act = None;
    let idle = !d.is_running() && d.done.is_none();
    if let Some(done) = &d.done {
        for line in result_text(done) {
            ui.add(egui::Label::new(line).wrap());
        }
        for note in &done.summary.notes {
            ui.add(egui::Label::new(egui::RichText::new(note).size(12.0).color(theme::palette().muted)).wrap());
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if let Some(report) = &done.summary.report {
                if ui.button("Open the report").clicked() {
                    act = Some(Act::OpenReport(PathBuf::from(format!("{}/{report}", done.folder))));
                }
            }
            if ui.button(tr("importer-page-another")).clicked() {
                act = Some(Act::Reset);
            }
        });
        return act;
    }
    ui.add_space(4.0);
    ui.add_enabled_ui(idle, |ui| {
        ui.label(tr("importer-page-read-from"));
        ui.horizontal(|ui| {
            crate::text_menu::edit(ui, &mut d.source, |t| t.hint_text("a folder or file, or choose one").desired_width(360.0));
            if d.importer.decl.input.takes_folder() && ui.button("Choose folder…").clicked() {
                act = Some(Act::ChooseFolder);
            }
            if d.importer.decl.input.takes_archive() && ui.button("Choose file…").clicked() {
                act = Some(Act::ChooseFile);
            }
        });
        ui.add_space(4.0);
        ui.label(tr("importer-page-into-folder"));
        crate::text_menu::edit(ui, &mut d.folder, |t| t.hint_text("a folder that does not exist yet").desired_width(360.0));
    });
    ui.add_space(4.0);
    ui.add(egui::Label::new(crate::app::muted(format!("The notes go into this new folder, and pictures and files into {}. Naming the folder is your permission for this one import: nothing is stored for the next one. What is already in the vault is never replaced, and nothing is written if anything fails.", if d.media.is_empty() { "the media folder" } else { &d.media }))).wrap());
    if let Some(e) = &d.error {
        ui.add_space(4.0);
        ui.add(egui::Label::new(egui::RichText::new(e).color(theme::palette().link_missing)).wrap());
    }
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        if d.is_running() {
            ui.add(crate::spinner::Spinner::new());
            let step = d.step();
            ui.label(if step.is_empty() { "Importing…".to_string() } else { step });
            if ui.button("Cancel").clicked() {
                act = Some(Act::Cancel);
            }
        } else {
            if ui.add_enabled(!d.folder.trim().is_empty() && !d.source.trim().is_empty(), egui::Button::new(egui::RichText::new(&d.importer.decl.menu_label).strong())).clicked() {
                act = Some(Act::Start);
            }
            if ui.button(tr("importer-page-cancel")).clicked() {
                act = Some(Act::Reset);
            }
        }
    });
    act
}
