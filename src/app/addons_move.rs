//! The one-time move of the source folders into the addons folder, in the window (ADDON-020 to
//! ADDON-023, ADDON-027 to ADDON-030, ADR-0058 §5): when a vault is opened, and with **Move now**, the
//! window looks at what lies outside the addons folder and runs [`crate::addons::migrate::run`] as a
//! background job with progress and Cancel (JOB-001). The job holds the tree lock of the vault, so the
//! window writes no note and no sync runs while it works; an interrupted run is taken up again before
//! any sync (the journal is in the device-local state). When it has ended the window follows the moves
//! (open tabs, the index), converts the settings that named an old folder, writes the marker into the
//! vault's settings and keeps one history snapshot of the move.

use super::ShaleApp;
use crate::addons::migrate::{self, journal, Inputs, Report};
use crate::busy::{self, Key};
use crate::gitsync;
use crate::gitsync::history::{self, Outcome, Reason, Request};
use eframe::egui;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::TryRecvError;

/// The move as a task (JOB-003): it can be stopped between two notes; what is not moved is moved at the next start.
pub(crate) const ADDONS_MOVE: Key = Key::new("addons-move");

/// What the job brings back: what it moved and the snapshot it made of it.
pub(crate) struct Done {
    report: Report,
    /// The history snapshot of the move: its id, None when there was no history or nothing for it, or why it was not made.
    snapshot: Result<Option<String>, String>,
}

/// What the window keeps of the move.
#[derive(Default)]
pub struct MoveState {
    job: Option<(PathBuf, busy::Job<Result<Done, String>>)>,
    /// The vault (its `uid`) that was looked at when it was opened.
    looked_at: Option<u64>,
    /// "Move now" was clicked.
    pub now: bool,
    /// What the last run said, for Settings → Vault.
    pub last: Option<String>,
    /// The last run, or the one before it, left files that could not be moved (the list is kept in the device-local state).
    pub left_over: bool,
    /// The warning "update Shale" was shown for this vault.
    warned: bool,
}

impl MoveState {
    /// Settings → Vault shows Move now while something is going on or there is something to say or to try again (ADDON-030).
    pub fn shows_button(&self) -> bool {
        self.running() || self.last.is_some() || self.left_over
    }

    pub fn running(&self) -> bool {
        self.job.is_some()
    }
}

/// Every path a run touched, for its history snapshot: where things were, where they are, and the notes whose links changed.
fn paths_of(report: &Report) -> Vec<PathBuf> {
    report.moves.iter().flat_map(|(from, to)| [from.clone(), to.clone()]).chain(report.rewritten.iter().cloned()).collect()
}

impl ShaleApp {
    /// What the sources must not do now (ADDON-028): the vault was moved by a newer Shale than this one, or the move is running. None: the
    /// sources may write.
    pub(crate) fn sources_blocked(&self) -> Option<String> {
        if migrate::needs_update(&self.vdata.settings) {
            return Some("This vault's source folders were moved by a newer Shale. Update Shale; until then nothing is written into the sources.".into());
        }
        self.addons_move.running().then(|| "The source folders are being moved into the addons folder; try again when that is done.".to_string())
    }

    /// What the move needs of the settings of the open vault.
    pub(crate) fn addons_inputs(&self) -> Option<Inputs> {
        let root = &self.vault.as_ref()?.root;
        let clip_here = self.cfg.clipper.vault_path(&self.cfg.vaults).is_some_and(|v| &v == root || crate::known_vaults::canonical(&v) == crate::known_vaults::canonical(root));
        Some(Inputs { settings: self.vdata.settings.clone(), chat: self.cfg.chat_archive_folder.clone(), clips: clip_here.then(|| self.cfg.clipper.folder().to_string()), social: self.vdata.state.last_social_folder.clone() })
    }

    /// Every frame: collect a finished move, and when a vault has just been opened, look whether anything is to be moved (ADDON-029: at
    /// every start), take up an interrupted run first (ADDON-023), or warn that a newer Shale moved the vault (ADDON-028).
    pub(crate) fn addons_move_tick(&mut self, ctx: &egui::Context) {
        if self.addons_move_collect(ctx) {
            return;
        }
        let Some((root, uid)) = self.vault.as_ref().map(|v| (v.root.clone(), v.uid)) else { return };
        let asked = std::mem::take(&mut self.addons_move.now);
        if self.addons_move.looked_at == Some(uid) && !asked {
            return;
        }
        if !self.persist_config && !asked {
            return;
        }
        self.addons_move.looked_at = Some(uid);
        self.addons_move.left_over = !migrate::retry::read(&root).is_empty();
        if migrate::needs_update(&self.vdata.settings) {
            if !self.addons_move.warned {
                self.addons_move.warned = true;
                self.toast("This vault's source folders were moved by a newer Shale. Update Shale: until then it writes nothing into the sources.");
            }
            return;
        }
        let Some(inputs) = self.addons_inputs() else { return };
        let todo = self.vault.as_ref().is_some_and(|v| !migrate::plan::make(v, &inputs).is_empty());
        if asked || todo || journal::interrupted(&root) {
            self.addons_move_start(asked);
        }
    }

    /// Start the move in the background. `asked`: the person clicked Move now, so an empty result is told. False: nothing started.
    pub(crate) fn addons_move_start(&mut self, asked: bool) -> bool {
        if self.addons_move.running() || self.vault.is_none() || self.remote_changes_vault() {
            return false;
        }
        let Some(inputs) = self.addons_inputs() else { return false };
        // what is typed is saved first, and what could not be saved stays where it is
        self.flush_all();
        self.remember_open_files();
        let skip: HashSet<PathBuf> = self.notes.iter().filter(|(_, d)| d.dirty).map(|(r, _)| r.clone()).collect();
        let root = self.vault.as_ref().map(|v| v.root.clone()).unwrap_or_default();
        let hist = if self.history_active() { self.history_job_data() } else { None };
        let tree = self.sync.tree.clone();
        let ctx = self.ctx.clone();
        let Some(mut task) = self.busy.begin(ADDONS_MOVE, "Moving the source folders into the addons folder…") else { return false };
        let cancel = task.cancellable();
        let labeller = task.labeller();
        let job_root = root.clone();
        let job = task.run(
            move || {
                let _tree = tree.hold();
                // a history that does not exist yet starts with the vault as it is *before* the move, so that the move is one entry of it (ADDON-023)
                let repo = hist.as_ref().and_then(|(git, vault, history_root, _)| history::locate(git, vault, history_root).ok());
                if let (Some(repo), Some((.., opts))) = (&repo, &hist) {
                    let _ = history::snapshot_held(repo, opts, &Request::new(Reason::Initial, vec![]));
                }
                let report = migrate::run(&job_root, &inputs, &skip, &cancel, &|done, total| labeller.step(&format!("{done} of {total}")))?;
                let paths = paths_of(&report);
                let snapshot = match (&repo, &hist) {
                    // a vault with its own git: one commit that holds the old and the new places of everything that moved, the data files
                    // included, made before the next sync (ADDON-023)
                    (Some(repo), Some((git, vault, _, opts))) if !paths.is_empty() && repo.git_dir.is_none() => gitsync::commit_move(git, vault, opts, &paths),
                    // without git: one snapshot of the notes in the history of its own
                    (Some(repo), Some((.., opts))) if !paths.is_empty() => history::snapshot_held(repo, opts, &Request::new(Reason::Move, paths)).map(|o| match o {
                        Outcome::Committed(id) => Some(id),
                        Outcome::Unchanged | Outcome::Busy(_) => None,
                    }),
                    _ => Ok(None),
                };
                Ok(Done { report, snapshot })
            },
            move || {
                if let Some(c) = ctx {
                    c.request_repaint();
                }
            },
        );
        self.addons_move.job = Some((root, job));
        if asked {
            self.addons_move.last = Some("Moving…".into());
        }
        true
    }

    /// A finished run: follow it. True while a run goes on.
    fn addons_move_collect(&mut self, ctx: &egui::Context) -> bool {
        let Some((root, job)) = &self.addons_move.job else { return false };
        let result = match job.try_recv() {
            Ok(r) => r.unwrap_or_else(|e| Err(format!("the move stopped with an internal error: {e}"))),
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(200));
                return true;
            }
            Err(TryRecvError::Disconnected) => Err("the move stopped unexpectedly".into()),
        };
        let root = root.clone();
        self.addons_move.job = None;
        match result {
            Ok(done) if self.vault.as_ref().map(|v| v.root.as_path()) == Some(root.as_path()) => self.addons_move_done(done),
            Ok(_) => {}
            Err(e) => {
                self.addons_move.last = Some(format!("The move failed: {e}"));
                self.toast(format!("Moving the source folders failed: {e}"));
            }
        }
        false
    }

    /// Bring the window in line with a finished run: the index, the open tabs and buffers, the settings that named an old folder, the
    /// marker (ADDON-027), the line for the person.
    fn addons_move_done(&mut self, done: Done) {
        let Done { report, snapshot } = done;
        if let Some(v) = self.vault.as_mut() {
            v.rescan();
        }
        let notes: Vec<&(PathBuf, PathBuf)> = report.moves.iter().filter(|(from, _)| crate::vault::kind_of(from) == crate::vault::FileKind::Note).collect();
        for (from, to) in notes {
            self.after_move(from, to, false, &[]);
        }
        let reloaded: Vec<PathBuf> = report.rewritten.clone();
        if let Some(v) = self.vault.as_ref() {
            for c in &reloaded {
                if let (Some(doc), Some(n)) = (self.notes.get_mut(c), v.notes.get(c)) {
                    doc.reload(n.text.clone(), n.unreadable.clone());
                }
            }
        }
        if let Some(chat) = &report.settings.chat {
            self.cfg.chat_archive_folder = chat.clone();
        }
        if let (Some(clips), Some(vault)) = (&report.settings.clips, self.cfg.clipper.vault_path(&self.cfg.vaults)) {
            self.cfg.clipper.change(vault, clips.clone());
        }
        if report.settings.forget_import_folders {
            self.vdata.state.last_social_folder.clear();
            self.vdata.state.last_import_folder.clear();
        }
        if report.complete && (report.notes > 0 || report.files > 0) {
            self.vdata.settings.addons_moved = migrate::MOVE_VERSION;
        }
        if let Err(e) = self.vdata.save() {
            self.toast(e);
        }
        self.save_config();
        self.addons_move.left_over = !report.retry.is_empty();
        if report.is_idle() {
            self.addons_move.last = Some("Nothing is outside the addons folder: there is nothing to move.".into());
        } else {
            let line = report.line();
            self.addons_move.last = Some(line.clone());
            self.toast(line);
        }
        if let Err(e) = snapshot {
            self.toast(format!("The move is not in the history: {e}"));
        }
    }

    /// The person agreed to move the addons folder `from` to `to` (ADDON-008): the folder is renamed with every link to what is in it, and the
    /// setting is the new name. A refusal keeps the setting.
    pub(crate) fn addons_folder_move(&mut self, from: &str, to: &str) {
        match self.rename_path(Path::new(from), Path::new(to)) {
            Ok((changed, _)) => {
                self.history_renamed(Path::new(from), Path::new(to), &changed.changed);
                self.addons_field.moved(&mut self.vdata.settings);
                if let Err(e) = self.vdata.save() {
                    self.toast(e);
                }
                self.toast(format!("Moved the addons folder to “{to}”"));
            }
            Err(e) => self.addons_field.declined(Some(format!("The addons folder could not be moved: {e}. “{from}” stays."))),
        }
    }
}
