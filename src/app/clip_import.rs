//! The import of saved web pages in the window (CLIP-009, CLIP-067): while Shale runs, the spool of the web
//! clipper is looked at every few seconds, and what waits in it is imported on a worker thread as the one task
//! `clip-import`. The vault is global to the task (the clip target is read per file), so it belongs to no vault's
//! state and survives a vault switch.

use super::ShaleApp;
use crate::busy::{Key, Task};
use crate::clip::import::Report;
use eframe::egui;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

/// The task of the import of clips (CLIP-067): it cannot be cancelled, what it has not reached waits in the spool.
pub const CLIP_IMPORT: Key = Key::new("clip-import");

/// How often the spool is looked at while no import runs (CLIP-009).
const LOOK_EVERY: Duration = Duration::from_secs(3);

/// The state of the importer.
#[derive(Default)]
pub struct ClipImport {
    /// The spool folder; None in tests and where Shale has no data folder.
    pub spool: Option<PathBuf>,
    job: Option<(Receiver<Result<Report, String>>, Task)>,
    looked: Option<Instant>,
    /// What the person was last told about clips that wait, so the same words are not said every few seconds.
    said: Option<String>,
}

impl ClipImport {
    pub fn new() -> Self {
        // a test must never read the spool of the machine it runs on
        ClipImport { spool: if cfg!(test) { None } else { crate::clip::spool_dir() }, ..Default::default() }
    }

    /// The next frame looks at the spool, not after the pause (tests).
    #[cfg(test)]
    pub fn look_now(&mut self) {
        self.looked = None;
    }

    /// For the list of running jobs that a test waits for (DEV-041).
    #[cfg(test)]
    pub fn running(&self) -> bool {
        self.job.is_some()
    }
}

/// The spool holds a clip file to look at.
fn has_files(spool: &std::path::Path) -> bool {
    std::fs::read_dir(spool).is_ok_and(|d| d.flatten().any(|e| e.path().extension().is_some_and(|x| x == "json")))
}

impl ShaleApp {
    /// Every frame: collect a finished import, and start one when the spool holds files (CLIP-009).
    pub(crate) fn clip_import_tick(&mut self, ctx: &egui::Context) {
        if let Some((rx, _)) = &self.clip_import.job {
            let result = match rx.try_recv() {
                Ok(r) => r,
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => Err("the import stopped unexpectedly".into()),
            };
            self.clip_import.job = None;
            self.clip_import_done(result);
            return;
        }
        let Some(spool) = self.clip_import.spool.clone() else { return };
        if self.clip_import.looked.is_some_and(|t| t.elapsed() < LOOK_EVERY) {
            ctx.request_repaint_after(LOOK_EVERY);
            return;
        }
        self.clip_import.looked = Some(Instant::now());
        ctx.request_repaint_after(LOOK_EVERY);
        if !has_files(&spool) {
            return;
        }
        let Some(task) = self.busy.begin(CLIP_IMPORT, "Importing saved web pages…") else { return };
        let repaint = ctx.clone();
        let config = crate::config::config_path();
        let rx = crate::jobs::spawn(move || crate::clip::import::import_spool(&spool, &|| crate::clip::import_target(config.as_deref()), crate::calendar::time::now()), move || repaint.request_repaint());
        self.clip_import.job = Some((rx, task));
    }

    /// A request of the browser to change the clip target (CLIP-062, CLIP-063): Shale is the one writer of the
    /// settings, so it applies the request here, once, and deletes the file whatever came of it (a dropped request
    /// is not retried).
    fn clip_apply_request(&mut self, file: &std::path::Path, request: &crate::clip::SetTarget) {
        let result = if self.cfg.read_only { Err("the settings file is from a newer Shale and is not changed".to_string()) } else { self.cfg.clipper.apply(&self.cfg.vaults, request).map_err(|why| why.to_string()) };
        let _ = std::fs::remove_file(file);
        match result {
            Ok(()) => {
                self.save_config();
                let vault = self.cfg.clipper.vault_path(&self.cfg.vaults).map(|v| self.cfg.vaults.label_of(&v)).unwrap_or_default();
                self.toast(format!("The browser changed the clip target to {vault}, folder {}", self.cfg.clipper.folder()));
            }
            Err(why) => self.toast(format!("A change of the clip target from the browser was dropped: {why}")),
        }
    }

    fn clip_import_done(&mut self, result: Result<Report, String>) {
        let report = match result {
            Ok(r) => r,
            Err(e) => {
                self.toast(format!("Saved web pages could not be imported: {e}"));
                return;
            }
        };
        match report.imported.as_slice() {
            [] => {}
            [one] => self.toast(format!("Saved web page: {}", crate::vault::rel_to_string(&one.note))),
            many => self.toast(format!("Saved {} web pages", many.len())),
        }
        for (file, request) in &report.requests {
            self.clip_apply_request(file, request);
        }
        for (file, why) in &report.quarantined {
            let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            self.toast(format!("A saved web page was refused and set aside ({name}): {why}"));
        }
        let waiting = report.waiting.map(|why| format!("Saved web pages wait in the spool: {why}")).or_else(|| (!report.for_dialog.is_empty()).then(|| format!("{} saved web page(s) wait for the Import dialog", report.for_dialog.len())));
        if waiting != self.clip_import.said {
            if let Some(w) = &waiting {
                self.toast(w.clone());
            }
            self.clip_import.said = waiting;
        }
    }
}
