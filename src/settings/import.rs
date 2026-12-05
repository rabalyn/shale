//! The Import tab: the Word import through pandoc (IMP-036). Which pandoc is used is looked up in
//! a background job (`pandoc --version` is a program run), once when the page is first shown and
//! again on **Check again**.

use super::anchor::anchor;
use crate::app::{muted, ShaleApp};
use crate::busy::{Busy, Key, Task};
use crate::clickable::ComboBoxPointer;
use crate::file_picker::Request;
use crate::import::docx;
use crate::theme;
use eframe::egui::{self, Ui};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::Duration;

/// The key under which the row of a new library asks the file picker for its folder (MEDIA-014).
const NEW_LIBRARY_PICK: &str = "library-new";

/// What the look for pandoc found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Probe {
    /// pandoc is there and says its version
    Found {
        path: PathBuf,
        version: String,
    },
    /// a program is there but `--version` did not work
    Broken {
        path: PathBuf,
        error: String,
    },
    Missing,
}

/// The task of the look for pandoc (IMP-036, JOB-023). It cannot be stopped: it runs
/// `pandoc --version`.
pub const PANDOC_PROBE: Key = Key::new("pandoc-probe");

/// The state of the page: the last result and the look that is running.
#[derive(Default)]
pub struct WordProbe {
    pub result: Option<Probe>,
    job: Option<(Receiver<Result<Probe, String>>, Task)>,
    /// the registry that lists the look (the window's, set by `ShaleApp`)
    pub busy: Busy,
}

impl WordProbe {
    /// Look for pandoc (the program `chosen` in the settings, empty: the search) in a job.
    pub fn start(&mut self, chosen: String) {
        self.job = None;
        let Some(task) = self.busy.begin(PANDOC_PROBE, "Looking for pandoc…") else { return };
        let rx = crate::jobs::spawn(
            move || match docx::locate(&chosen) {
                None => Probe::Missing,
                Some(path) => match docx::version(&path) {
                    Ok(version) => Probe::Found { path, version },
                    Err(error) => Probe::Broken { path, error },
                },
            },
            || {},
        );
        self.job = Some((rx, task));
    }

    /// Take the result of the job when it has ended.
    pub fn poll(&mut self) {
        let Some((rx, _)) = &self.job else { return };
        match rx.try_recv() {
            Ok(r) => {
                self.result = Some(r.unwrap_or_else(|e| Probe::Broken { path: PathBuf::new(), error: e }));
                self.job = None;
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => self.job = None,
        }
    }

    pub fn running(&self) -> bool {
        self.job.is_some()
    }
}

impl ShaleApp {
    /// "Files from outside the vault" (MEDIA-019): what a pick, paste or import does with a picture,
    /// PDF, sound or video from outside the vault, and the library folders (CFG-069, CFG-070).
    fn outside_files_ui(&mut self, ui: &mut Ui) -> bool {
        use crate::media::intake::OutsideFiles;
        let mut changed = false;
        crate::theme::section(ui, "Files from outside the vault");
        crate::theme::hint(ui, "For a picture, PDF, sound or video that is not in the vault when you pick it with [!, paste it or import it. Other files are always copied.");
        changed |= anchor(ui, "import.outside_files", |ui| {
            let mut changed = false;
            for value in OutsideFiles::ALL {
                changed |= crate::clickable::pointer(ui.radio_value(&mut self.cfg.outside_files, value, value.label())).on_hover_text(value.tip()).changed();
            }
            changed
        });
        crate::theme::section(ui, "Library folders");
        crate::theme::hint(ui, "A library folder gives a folder of this computer a name. A link like ![[@Videos/2024/a.mp4]] means that file on every computer where Videos is set up, so a big collection can stay out of the vault. Each computer has its own list, here.");
        changed |= anchor(ui, "import.libraries", |ui| self.library_folders_ui(ui));
        changed
    }

    /// The list of the library folders with a row to add one (CFG-069).
    fn library_folders_ui(&mut self, ui: &mut Ui) -> bool {
        let mut changed = false;
        let names: Vec<String> = self.cfg.media_libraries.iter().map(|l| l.name.clone()).collect();
        let mut remove = None;
        for (i, lib) in self.cfg.media_libraries.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                changed |= ui.add(egui::TextEdit::singleline(&mut lib.name).hint_text("Name").desired_width(120.0)).on_hover_text("The name links use after the @").changed();
                let mut path = lib.path.to_string_lossy().into_owned();
                let r = ui.add(egui::TextEdit::singleline(&mut path).hint_text("Folder on this computer").desired_width(300.0));
                if r.lost_focus() {
                    path = crate::layout::shellexpand(&path);
                }
                if r.changed() || r.lost_focus() {
                    changed |= lib.path.to_string_lossy() != path.as_str();
                    lib.path = PathBuf::from(path);
                }
                // the row is known by its name and folder, not its place: a row that is removed or moved while the dialog is open does not get the answer of another (PICK-007)
                let key = format!("library:{}\u{1}{}", lib.name, lib.path.display());
                if ui.button("Browse…").on_hover_text("Choose the folder").clicked() {
                    let mut req = Request::folder("Choose the folder of the library").button("Choose");
                    if lib.path.is_dir() {
                        req = req.start(lib.path.clone());
                    }
                    self.pick.ask(&key, req);
                }
                if let Some(p) = self.pick.take(&key).and_then(|p| p.paths.into_iter().next()) {
                    changed |= lib.path != p;
                    lib.path = p;
                }
                if ui.button("Remove").on_hover_text("Forget this library on this computer; notes that link into it show “not set up”").clicked() {
                    remove = Some(i);
                }
            });
            let others = names.iter().enumerate().filter(|(k, _)| *k != i).map(|(_, n)| n.as_str());
            if let Some(p) = crate::media::outside::Library::name_problem(&lib.name, others) {
                crate::theme::problem(ui, p);
            } else if lib.path.as_os_str().is_empty() {
                crate::theme::problem(ui, "Give the folder");
            } else if !lib.path.is_dir() {
                crate::theme::problem(ui, "This folder is not there");
            }
        }
        if let Some(i) = remove {
            self.cfg.media_libraries.remove(i);
            changed = true;
        }
        // a new library: made when the name works and there is a folder
        let id = ui.make_persistent_id("new-library");
        let (mut name, mut folder): (String, String) = ui.data_mut(|d| d.get_temp(id)).unwrap_or_default();
        let problem = crate::media::outside::Library::name_problem(&name, names.iter().map(String::as_str));
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut name).hint_text("New name").desired_width(120.0));
            let r = ui.add(egui::TextEdit::singleline(&mut folder).hint_text("Folder, for example ~/Videos").desired_width(300.0));
            if r.lost_focus() {
                folder = crate::layout::shellexpand(&folder);
            }
            if ui.button("Browse…").on_hover_text("Choose the folder").clicked() {
                self.pick.ask(NEW_LIBRARY_PICK, Request::folder("Choose the folder of the library").button("Choose"));
            }
            if let Some(p) = self.pick.take(NEW_LIBRARY_PICK).and_then(|p| p.paths.into_iter().next()) {
                folder = p.to_string_lossy().into_owned();
            }
            if ui.add_enabled(problem.is_none() && !folder.trim().is_empty(), egui::Button::new("Add library")).clicked() {
                self.cfg.media_libraries.push(crate::media::outside::Library { name: std::mem::take(&mut name), path: PathBuf::from(crate::layout::shellexpand(&std::mem::take(&mut folder))) });
                changed = true;
            }
        });
        if let Some(p) = problem.filter(|_| !name.is_empty()) {
            crate::theme::problem(ui, p);
        }
        ui.data_mut(|d| d.insert_temp(id, (name, folder)));
        changed
    }

    /// "Web clipper" (CLIP-057): the vault and the folder in it where the clips of the browser extension go. The
    /// vault is picked from the known vaults; the folder is taken when its field is left, and only when the vault
    /// path rules (VAULT-018) take it.
    fn clip_target_ui(&mut self, ui: &mut Ui) -> bool {
        let mut changed = false;
        crate::theme::section(ui, "Web clipper");
        crate::theme::hint(ui, "Web pages saved with the browser extension become notes in this vault and folder. The choice is for this computer and is not kept in any vault.");
        anchor(ui, "import.clip_target", |ui| {
            let known = self.cfg.vaults.clone();
            let current = self.cfg.clipper.vault_path(&known);
            let shown = match &current {
                Some(v) if self.cfg.clipper.missing(&known) => format!("{} (missing)", crate::known_vaults::folder_name(v)),
                Some(v) => known.label_of(v),
                None => "no vault is known".into(),
            };
            let mut picked = None;
            ui.horizontal(|ui| {
                ui.label("Clip vault");
                egui::ComboBox::from_id_salt("clip-vault").selected_text(shown).show_pointer(ui, |ui| {
                    for entry in known.entries() {
                        let on = current.as_deref().is_some_and(|c| crate::known_vaults::canonical(c) == entry.path);
                        if crate::clickable::pointer(ui.selectable_label(on, known.label(entry))).clicked() {
                            picked = Some(entry.path.clone());
                        }
                    }
                });
            });
            let id = ui.make_persistent_id("clip-folder");
            let mut typed: String = ui.data_mut(|d| d.get_temp(id)).unwrap_or_else(|| self.cfg.clipper.folder().to_string());
            let (mut left, mut focused) = (false, false);
            ui.horizontal(|ui| {
                ui.label("Clip folder");
                let r = ui.add(egui::TextEdit::singleline(&mut typed).hint_text(crate::clip::DEFAULT_FOLDER).desired_width(240.0));
                (left, focused) = (r.lost_focus(), r.has_focus());
            });
            crate::theme::hint(ui, "The clip folder is relative to the addons folder of the clip vault (Settings → Vault); notes go to <clip folder>/<year>/<month>/ and their pictures to <clip folder>/data/.");
            let problem = crate::clip::check_folder(&typed).err();
            if let Some(p) = &problem {
                crate::theme::problem(ui, p.clone());
            }
            if let Some(vault) = picked.or_else(|| current.clone().filter(|_| left && problem.is_none())) {
                // a bad folder keeps the typed text in the field and the target as it was
                let folder = if problem.is_none() { typed.clone() } else { self.cfg.clipper.folder().to_string() };
                changed |= self.cfg.clipper.choose(&known, vault, &folder).unwrap_or(false);
            }
            if problem.is_none() && !focused {
                typed = self.cfg.clipper.folder().to_string();
            }
            ui.data_mut(|d| d.insert_temp(id, typed));
        });
        // the vault's own preference (CLIP-071): it can be changed while the clip vault is the open vault
        let known = self.cfg.vaults.clone();
        let is_open = self.vault.as_ref().is_some_and(|v| self.cfg.clipper.vault_path(&known).is_some_and(|c| crate::known_vaults::canonical(&c) == crate::known_vaults::canonical(&v.root)));
        anchor(ui, "import.clip_dialog", |ui| {
            let mut show = self.vdata.settings.clipper.show();
            let r = crate::clickable::pointer(ui.add_enabled(is_open, egui::Checkbox::new(&mut show, "Show the Import dialog"))).on_hover_text("On: a page saved with “Save to vault” opens the Import dialog, where you can change the folder, the tags and the file name. Off: it is written at once. “Save to Shale with Import dialog” always opens it. This is kept in the clip vault, so each vault has its own answer");
            if r.changed() {
                self.vdata.settings.clipper.show_import_dialog = Some(show);
                changed = true;
            }
            if !is_open {
                crate::theme::hint(ui, "Open the clip vault to change this.");
            }
        });
        changed
    }

    /// "Browsers" (CLIP-013, CLIP-014, CLIP-015): the browsers whose host manifest is installed; ticking one installs
    /// it, unticking removes what Shale wrote. What is there is looked at every two seconds, not every frame.
    fn clip_browsers_ui(&mut self, ui: &mut Ui) {
        use crate::clip::manifest as m;
        crate::theme::section(ui, "Browsers for the web clipper");
        crate::theme::hint(ui, "Tick a browser to let the Shale extension in it hand saved pages to Shale. Shale writes a small file for that browser (and on Windows a registry entry), naming this program; unticking removes it. After moving or updating Shale, press Update.");
        let Some(env) = m::Env::current() else {
            crate::theme::problem(ui, "This computer has no home folder to put the files in.");
            return;
        };
        let cache = ui.make_persistent_id("clip-browser-status");
        let known: Option<(std::time::Instant, Vec<m::Status>)> = ui.data_mut(|d| d.get_temp(cache));
        let mut registry = m::system_registry();
        let mut statuses = match known {
            Some((at, s)) if at.elapsed() < Duration::from_secs(2) => s,
            _ => m::BROWSERS.iter().map(|b| m::status(&env, &*registry, b)).collect(),
        };
        let mut done = false;
        anchor(ui, "import.clip_browsers", |ui| {
            for (b, st) in m::BROWSERS.iter().zip(statuses.iter_mut()) {
                if !m::supported(env.os, b) {
                    crate::theme::hint(ui, format!("{}: on Windows it reads the entry of Chrome; tick Chrome.", b.name));
                    continue;
                }
                let mut on = matches!(st, m::Status::Current | m::Status::Outdated);
                ui.horizontal(|ui| {
                    let r = crate::clickable::pointer(ui.add_enabled(*st != m::Status::Foreign, egui::Checkbox::new(&mut on, b.name)));
                    if r.changed() {
                        let result = if on { m::install(&env, &mut *registry, b) } else { m::remove(&env, &mut *registry, b) };
                        if let Err(e) = result {
                            self.toast(format!("{}: {e}", b.name));
                        }
                        done = true;
                    }
                    match st {
                        m::Status::Current => ui.label(muted("installed")),
                        m::Status::Outdated => {
                            if crate::clickable::pointer(ui.button("Update")).on_hover_text("The manifest names another Shale or an older extension: write it again").clicked() {
                                if let Err(e) = m::install(&env, &mut *registry, b) {
                                    self.toast(format!("{}: {e}", b.name));
                                }
                                done = true;
                            }
                            ui.label(muted("installed, but out of date"))
                        }
                        m::Status::Foreign => ui.label(muted("a file of another program is in the way; it is left alone")),
                        m::Status::NotInstalled => ui.label(""),
                    };
                });
                if let Some(s) = m::sandbox(&env, b) {
                    crate::theme::hint(ui, s.words());
                }
            }
        });
        if done {
            statuses = m::BROWSERS.iter().map(|b| m::status(&env, &*registry, b)).collect();
        }
        ui.data_mut(|d| d.insert_temp(cache, (std::time::Instant::now(), statuses)));
        ui.ctx().request_repaint_after(Duration::from_secs(2));
    }

    pub(super) fn import_tab(&mut self, ui: &mut Ui) -> bool {
        let mut changed = self.outside_files_ui(ui);
        changed |= self.clip_target_ui(ui);
        self.clip_browsers_ui(ui);
        crate::theme::section(ui, "E-mails, events and posts");
        changed |= anchor(ui, "import.header_list", |ui| {
            crate::clickable::pointer(ui.checkbox(&mut self.cfg.import_header_list, "Header list in the note body"))
                .on_hover_text("An imported e-mail or event always has its From, To, Date, When, Where … in the note's properties. Ticked: they are also written as a list below the title, for programs that do not show properties. The Import dialog starts with this choice")
                .changed()
        });
        changed |= anchor(ui, "import.skip_signatures", |ui| {
            crate::clickable::pointer(ui.checkbox(&mut self.cfg.import_skip_signatures, "Skip signatures"))
                .on_hover_text("A signed e-mail has a signature file (smime.p7s, signature.asc), and a signature block has logos and social icons. Ticked: the Import dialog starts with them unticked, and you can tick each one. The Import dialog starts with this choice")
                .changed()
        });
        changed |= anchor(ui, "import.leave_out_quoted", |ui| {
            crate::clickable::pointer(ui.checkbox(&mut self.cfg.import_leave_out_quoted, "Leave out quoted mails"))
                .on_hover_text("Ticked: an imported e-mail keeps only what its sender wrote, not the earlier mails it quotes (the lines starting with >, the reply header such as \"On … wrote:\" and the mails quoted below Outlook's \"Original Message\" line). The Import dialog starts with this choice")
                .changed()
        });
        self.word.poll();
        if self.word.result.is_none() && !self.word.running() {
            self.word.start(self.cfg.pandoc_path.clone());
        }
        crate::theme::section(ui, "Word files (.docx)");
        changed |= anchor(ui, "import.docx", |ui| {
            crate::clickable::pointer(ui.checkbox(&mut self.cfg.docx_import, "Import Word files as notes (needs pandoc)"))
                .on_hover_text("A .docx file dropped on the window or added in the Import dialog becomes a note; pictures are saved next to it. Off: it is saved as an attachment")
                .changed()
        });
        match (&self.word.result, self.word.running()) {
            (_, true) => {
                crate::busy::ui::status(ui, &self.word.busy, &PANDOC_PROBE);
                ui.ctx().request_repaint_after(Duration::from_millis(100));
            }
            (Some(Probe::Found { path, version }), false) => {
                crate::theme::prose(ui, muted(format!("{version}, found at {}", path.display())));
            }
            (Some(Probe::Broken { path, error }), false) => {
                ui.add(egui::Label::new(egui::RichText::new(format!("{} does not work: {error}", path.display())).color(theme::palette().link_missing)).wrap());
            }
            _ => {
                ui.add(egui::Label::new(egui::RichText::new("pandoc was not found. Install it, then press Check again:").color(theme::palette().link_missing)).wrap());
            }
        }
        if !matches!(self.word.result, Some(Probe::Found { .. })) && !self.word.running() {
            for (system, how) in docx::INSTALL_HELP {
                crate::theme::hint(ui, format!("{system}: {how}"));
            }
            crate::theme::hint(ui, "or see https://pandoc.org/installing.html");
        }
        anchor(ui, "import.pandoc", |ui| {
            ui.horizontal(|ui| {
                ui.label("pandoc program");
                let r = ui.add(egui::TextEdit::singleline(&mut self.cfg.pandoc_path).hint_text("empty: search PATH and the usual places").desired_width(320.0));
                if r.changed() {
                    changed = true;
                }
                if r.lost_focus() && r.changed() {
                    self.word.start(self.cfg.pandoc_path.clone());
                }
            });
        });
        if crate::busy::ui::button(ui, &self.word.busy, &[&PANDOC_PROBE], egui::Button::new("Check again")).on_hover_text("Look for pandoc again, for example after installing it").clicked() {
            self.word.start(self.cfg.pandoc_path.clone());
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: IMP-036, JOB-023
    #[test]
    fn the_look_for_pandoc_is_a_task_that_ends_when_its_result_is_in_and_never_runs_twice() {
        let busy = Busy::default();
        let mut probe = WordProbe { busy: busy.clone(), ..WordProbe::default() };
        probe.start("/nonexistent/folder/pandoc".to_string());
        let info = busy.info(&PANDOC_PROBE).expect("the look is a task");
        assert_eq!((info.label.as_str(), info.cancellable), ("Looking for pandoc…", false));
        assert!(probe.running() && busy.begin(PANDOC_PROBE, "again").is_none(), "one look at a time");
        let start = std::time::Instant::now();
        while probe.running() {
            assert!(start.elapsed() < Duration::from_secs(20), "the look ends");
            probe.poll();
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(probe.result.is_some() && !busy.is_running(&PANDOC_PROBE), "the task is gone when the result is in");
    }
}
