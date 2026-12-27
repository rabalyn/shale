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

/// How soon after a look the spool is looked at again, when a frame comes (CLIP-009). The frames themselves come from
/// the ping of the native host (CLIP-067), from anything else that wakes the window, and at least once a minute from
/// the safety frame (PERF-024): the fallback when the ping did not arrive or no Shale was running when the clip was
/// stored. The window no longer wakes every few seconds for it.
const LOOK_EVERY: Duration = Duration::from_secs(3);

/// The state of the importer.
#[derive(Default)]
pub struct ClipImport {
    /// The spool folder; None where Shale has no data folder (and in a test window, which must never read the
    /// spool of the machine it runs on).
    pub spool: Option<PathBuf>,
    job: Option<(Receiver<Result<Report, String>>, Task)>,
    looked: Option<Instant>,
    /// The clips that go through the Import dialog and the first-clip question (CLIP-071, CLIP-073).
    pub(super) dialog: super::clip_dialog::ClipDialog,
    /// Set to stop the job's wait for the lock on the vault's files; the job ends with the program otherwise (SYNC-151).
    pub(super) stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// What the person was last told about clips that wait, so the same words are not said every few seconds.
    said: Option<String>,
}

impl ClipImport {
    pub fn new() -> Self {
        ClipImport { spool: crate::clip::spool_dir(), ..Default::default() }
    }

    /// The next frame looks at the spool, not after the pause (the ping of the native host, CLIP-067).
    pub fn look_now(&mut self) {
        self.looked = None;
    }

    /// A look has just been made and the next by time is an hour away: only the ping of the native host can start an import
    /// now (a test of CLIP-067 needs no wait for the real pause, DEV-130).
    #[cfg(test)]
    pub fn looked_just_now_and_the_next_is_far(&mut self) {
        self.looked = Some(Instant::now() + Duration::from_secs(3600));
    }

    /// For the list of running jobs that a test waits for (DEV-041).
    #[cfg(test)]
    pub fn running(&self) -> bool {
        self.job.is_some()
    }
}

impl ClipImport {
    /// Whether the spool is to be looked at now: at start and then every [`LOOK_EVERY`]; the ping of the native host
    /// makes it due at once ([`ClipImport::look_now`], CLIP-067).
    pub(super) fn due(&mut self, now: Instant) -> bool {
        let by_time = self.looked.is_none_or(|t| now.duration_since(t) >= LOOK_EVERY);
        if by_time {
            self.looked = Some(now);
        }
        by_time
    }
}

/// The spool holds a clip file to look at.
fn has_files(spool: &std::path::Path) -> bool {
    std::fs::read_dir(spool).is_ok_and(|d| d.flatten().any(|e| e.path().extension().is_some_and(|x| x == "json")))
}

impl ShaleApp {
    /// Every frame: collect a finished import, and start one when the spool holds files (CLIP-009).
    pub(crate) fn clip_import_tick(&mut self, ctx: &egui::Context) {
        self.clip_dialog_tick(ctx);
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
        // the clips stay in the spool while the clip folder is moved, or laid out by a newer Shale (ADDON-028)
        if self.sources_blocked().is_some() {
            return;
        }
        if !self.clip_import.due(Instant::now()) {
            return;
        }
        if !has_files(&spool) {
            return;
        }
        let Some(task) = self.busy.begin(CLIP_IMPORT, "Importing saved web pages…") else { return };
        let repaint = ctx.clone();
        let config = crate::config::config_path();
        let stop = std::sync::Arc::clone(&self.clip_import.stop);
        let rx = crate::jobs::spawn(move || crate::clip::import::import_spool(&spool, &|| crate::clip::import_target(config.as_deref()), crate::time::now(), &stop), move || repaint.request_repaint());
        self.clip_import.job = Some((rx, task));
    }

    /// The notes and pictures that clips made in the open vault are made known to it (CLIP-012): the index and the
    /// file list see them at once, not at the next look at the folder, and they are one history snapshot (IMP-072).
    /// A clip for another vault changes nothing here.
    pub(crate) fn clip_register(&mut self, written: &[crate::clip::import::Written]) {
        let Some(root) = self.vault.as_ref().map(|v| crate::known_vaults::canonical(&v.root)) else { return };
        let mine: Vec<&crate::clip::import::Written> = written.iter().filter(|w| crate::known_vaults::canonical(&w.root) == root).collect();
        if mine.is_empty() {
            return;
        }
        self.rescan();
        // the history keeps notes and drawings, not pictures
        let paths: Vec<std::path::PathBuf> = mine.iter().map(|w| w.note.clone()).collect();
        self.history_imported(&paths, &[]);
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
        self.clip_register(&report.imported);
        match report.imported.as_slice() {
            [] => {}
            [one] => self.say(crate::messages::Message::new(format!("Saved web page: {}", crate::vault::rel_to_string(&one.note))).open(crate::messages::Target::Note(one.note.clone()))),
            many => {
                let text = format!("Saved {} web pages", many.len());
                // their folder, when they are all in one
                let folder = many.first().and_then(|n| n.note.parent()).filter(|f| many.iter().all(|n| n.note.parent() == Some(*f)));
                match folder {
                    Some(folder) => self.toast_note(text, folder.to_path_buf()),
                    None => self.toast(text),
                }
            }
        }
        for (file, request) in &report.requests {
            self.clip_apply_request(file, request);
        }
        for (file, why) in &report.quarantined {
            let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            self.toast(format!("A saved web page was refused and set aside ({name}): {why}"));
        }
        self.clip_dialog_collect(report.for_dialog, report.undecided);
        let waiting = report.waiting.map(|why| format!("Saved web pages wait in the spool: {why}"));
        if waiting != self.clip_import.said {
            if let Some(w) = &waiting {
                self.toast(w.clone());
            }
            self.clip_import.said = waiting;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: CLIP-009
    #[test]
    fn clip_009_the_importer_of_a_run_looks_at_the_spool_of_the_data_folder() {
        // only the path is compared: the spool is not read
        assert_eq!(ClipImport::new().spool, crate::clip::spool_dir());
        // a test window has none, so that no test imports what waits in the spool of the machine it runs on
        assert_eq!(ClipImport::default().spool, None);
    }
}
