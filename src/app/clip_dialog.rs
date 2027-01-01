//! Clips that go through the Import dialog (CLIP-009, CLIP-071, CLIP-073): a clip made with **Save to Shale with
//! Import dialog**, or with **Save to vault** while the vault shows the dialog, waits in the spool until the person
//! confirmed the dialog; one dialog at a time, one clip each. The first clip for a vault that was not asked yet opens
//! a question that names the vault and stores the answer in the vault's own settings.
//!
//! The Import dialog writes into the open vault, so a clip for another vault waits until that vault is open.

use super::{Modal, ShaleApp};
use crate::clip::import::Pending;
use crate::known_vaults::canonical;
use eframe::egui;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};

/// What the person is told when the dialog of a clip is cancelled (CLIP-073).
pub const DISCARDED: &str = "Clip discarded – clip it again in the browser to bring it back";

/// The first-clip question of a vault (CLIP-071).
pub struct Question {
    /// The vault the clips are for: the open vault.
    pub root: PathBuf,
    /// How the vault is called in the window.
    pub name: String,
}

/// The vault that clips wait for.
pub struct Waiting {
    pub root: PathBuf,
    pub name: String,
    pub clips: usize,
}

#[derive(Default)]
pub struct ClipDialog {
    /// Clips that wait for a vault that is not open (CLIP-071, CLIP-073): the notice has a button that opens it.
    pub waiting: Option<Waiting>,
    /// The clips that wait for their dialog, in the order they came.
    pub queue: VecDeque<Pending>,
    /// The spool file of the clip whose dialog is open.
    pub asking: Option<PathBuf>,
    pub question: Option<Question>,
}

impl ClipDialog {
    fn knows(&self, file: &Path) -> bool {
        self.asking.as_deref() == Some(file) || self.queue.iter().any(|p| p.file == file)
    }
}

impl ShaleApp {
    /// What a pass of the importer left for the person: clips for the dialog (queued) and clips that wait for the
    /// first answer of their vault (the question opens). Clips of a vault that is not open wait, and the notice
    /// offers to open it: the dialog writes into the open vault.
    pub(super) fn clip_dialog_collect(&mut self, for_dialog: Vec<Pending>, undecided: Vec<Pending>) {
        let open = self.vault.as_ref().map(|v| canonical(&v.root));
        let is_open = |p: &Pending| Some(canonical(&p.target.root)) == open;
        let mut elsewhere: Option<Waiting> = None;
        for pending in for_dialog.iter().chain(&undecided).filter(|p| !is_open(p)) {
            let root = canonical(&pending.target.root);
            match &mut elsewhere {
                // one vault at a time: the first one that waits, in the order the clips came
                Some(w) if w.root == root => w.clips += 1,
                Some(_) => {}
                None => elsewhere = Some(Waiting { name: self.cfg.vaults.label_of(&root), root, clips: 1 }),
            }
        }
        self.clip_import.dialog.waiting = elsewhere;
        if let Some(first) = undecided.iter().find(|p| is_open(p)) {
            if self.clip_import.dialog.question.is_none() {
                let root = canonical(&first.target.root);
                let name = self.cfg.vaults.label_of(&root);
                self.clip_import.dialog.question = Some(Question { root, name });
            }
        }
        for pending in for_dialog.into_iter().filter(|p| is_open(p)) {
            if !self.clip_import.dialog.knows(&pending.file) {
                self.clip_import.dialog.queue.push_back(pending);
            }
        }
    }

    /// The notice of clips that wait for a vault that is not open, with the button that opens it (CLIP-071). The
    /// clips stay in the spool; once the vault is open the next look hands them to the dialog or the question.
    fn clip_waiting_ui(&mut self, ctx: &egui::Context) {
        let Some(w) = &self.clip_import.dialog.waiting else { return };
        let (root, name, clips) = (w.root.clone(), w.name.clone(), w.clips);
        if self.vault.as_ref().is_some_and(|v| canonical(&v.root) == root) {
            self.clip_import.dialog.waiting = None;
            self.clip_import.look_now();
            return;
        }
        let mut open = false;
        egui::Window::new("Saved web pages").collapsible(false).resizable(false).anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-12.0, -40.0)).show(ctx, |ui| {
            ui.set_max_width(360.0);
            let pages = if clips == 1 { "1 saved web page waits".to_string() } else { format!("{clips} saved web pages wait") };
            ui.label(format!("{pages} for the vault “{name}”. The Import dialog writes into the open vault."));
            open = ui.button("Open vault").clicked();
        });
        if open {
            self.clip_open_waiting_vault();
        }
    }

    /// What the **Open vault** button does: switch to the vault the clips wait for. The next look at the spool then
    /// hands them to the dialog or the question.
    pub(crate) fn clip_open_waiting_vault(&mut self) {
        let Some(root) = self.clip_import.dialog.waiting.as_ref().map(|w| w.root.clone()) else { return };
        self.open_vault_in_background(&root, super::vault_load::After::Nothing);
    }

    /// Every frame: the question, the dialog that was cancelled, the next clip's dialog (CLIP-071, CLIP-073).
    pub(super) fn clip_dialog_tick(&mut self, ctx: &egui::Context) {
        self.clip_question_ui(ctx);
        self.clip_waiting_ui(ctx);
        if let Some(file) = self.clip_import.dialog.asking.clone() {
            if !matches!(self.modal, Some(Modal::Import(_))) {
                // closed without Import: the clip is discarded, it does not come back at the next start
                self.clip_import.dialog.asking = None;
                let _ = std::fs::remove_file(&file);
                self.toast(DISCARDED);
            }
            return;
        }
        if self.modal.is_some() {
            return;
        }
        let open = self.vault.as_ref().map(|v| canonical(&v.root));
        while let Some(pending) = self.clip_import.dialog.queue.pop_front() {
            if !pending.file.is_file() || Some(canonical(&pending.target.root)) != open {
                continue;
            }
            // the proposed place is the clip folder's month below the addons folder (ADDON-017), checked now (ADDON-006)
            let folder = match pending.place.notes_rel(&pending.target.root) {
                Ok(folder) => folder,
                Err(why) => {
                    self.toast(format!("A saved web page can't be imported: {why}"));
                    continue;
                }
            };
            let item = crate::import::clip_item(pending.file.clone(), pending.clip, pending.place);
            self.open_import(vec![item], vec![], Some((folder, None)));
            if matches!(self.modal, Some(Modal::Import(_))) {
                self.clip_import.dialog.asking = Some(pending.file);
            }
            return;
        }
    }

    /// The Import dialog wrote the notes: the spool files of its clips are done, ticked or not (an unticked clip is
    /// the person's no, like Cancel). A clip in `waiting` was ticked and became no note: its file is the only copy of the page, so it
    /// stays, and the next look at the spool asks for it again in a dialog of its own (#1879).
    pub(crate) fn clip_dialog_done(&mut self, items: &[crate::import::Item], waiting: &[PathBuf]) {
        let mut any = false;
        for item in items {
            if let crate::import::Source::Clip { file, .. } = &item.source {
                if !waiting.contains(file) {
                    let _ = std::fs::remove_file(file);
                }
                any = true;
            }
        }
        if any {
            self.clip_import.dialog.asking = None;
            self.clip_import.look_now();
        }
    }

    /// The question of a vault that was not asked yet (CLIP-071); the answer is the vault's own setting.
    fn clip_question_ui(&mut self, ctx: &egui::Context) {
        let Some(q) = &self.clip_import.dialog.question else { return };
        let still_open = self.vault.as_ref().is_some_and(|v| canonical(&v.root) == q.root);
        if !still_open {
            self.clip_import.dialog.question = None;
            return;
        }
        let name = q.name.clone();
        let mut answer = None;
        egui::Window::new("Web clipper").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO).show(ctx, |ui| {
            ui.set_max_width(420.0);
            ui.label(format!("A web page was saved for the vault “{name}”. Do you want to see the Import dialog for pages saved with “Save to vault”?"));
            ui.label("In the dialog you can change the folder, the tags and the file name before the note is written. You can change this answer in Settings → Web clipper.");
            ui.horizontal(|ui| {
                if ui.button("Show the Import dialog").clicked() {
                    answer = Some(true);
                }
                if ui.button("Save without it").clicked() {
                    answer = Some(false);
                }
            });
        });
        if let Some(show) = answer {
            self.vdata.settings.clipper.show_import_dialog = Some(show);
            self.clip_import.dialog.question = None;
            self.save_config();
            self.clip_import.look_now();
        }
    }
}
