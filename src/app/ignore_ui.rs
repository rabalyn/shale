//! Settings → Add-ons → Sync → "What is not synced": the editor of the vault's `.gitignore`, Shale's default rules, the list of
//! files that wait for the person's check before a push, and the files that are tracked and ignored at once
//! (#836, SYNC-088…SYNC-096, ZAM-011, ZAM-082).

use super::ShaleApp;
use crate::busy::{self, Key};
use crate::clickable::ComboBoxPointer;
use crate::git::ignore::{self, Doc, Exposure, Preview, Sources};
use crate::git::{self, guard};
use crate::theme;
use crate::vault::rel_to_string;
use eframe::egui::{self, Ui};
use std::path::{Path, PathBuf};

/// Looking at files with git (a preview, the tracked and ignored files, `git rm --cached`) as a task (JOB-003).
pub(crate) const GIT_IGNORE: Key = Key::new("git-ignore");

/// What a finished job brings.
pub(crate) enum Done {
    Preview(Result<Preview, String>),
    Tracked(Result<Vec<PathBuf>, String>),
    Untracked(Result<usize, String>),
}

/// The editor's state in the app.
#[derive(Default)]
pub struct IgnoreState {
    /// The `.gitignore` as it was read; None: read it at the next frame.
    doc: Option<Doc>,
    /// The raw text while the expert's editor is open.
    raw: Option<String>,
    /// The text of the file when the editor was opened: a save replaces the file only if it still holds this (#1433).
    raw_opened: String,
    new_rule: String,
    /// The last thing the editor did or refused, in words.
    message: Option<(String, bool)>,
    preview: Option<Result<Preview, String>>,
    /// The files that are tracked and ignored; None: not looked up yet.
    tracked: Option<Vec<PathBuf>>,
    confirm_untrack: bool,
    /// The switch "this server is mine" as read from disk; None: read it at the next frame.
    pub(crate) own_server: Option<bool>,
    /// The question of that switch is open: whether Shale's rules are to be turned off too.
    pub(crate) confirm_own: Option<bool>,
    job: Option<busy::Job<Done>>,
}

impl IgnoreState {
    /// Read everything again at the next frame (the vault, the rules or the files changed).
    pub(crate) fn forget(&mut self) {
        *self = IgnoreState::default();
    }

    pub(crate) fn running(&self) -> bool {
        self.job.is_some()
    }
}

/// What a click asked for; applied after the frame is drawn.
enum Act {
    Switch(String, bool),
    RemoveOwn(String),
    RemoveEntry(String),
    AddOwn(String),
    AddFolder(String),
    AddMissing,
    Preview(String),
    AskUntrack,
    Untrack,
    CancelUntrack,
    RawOpen,
    RawSave(String),
    RawCancel,
    Exclude,
    PushAnyway,
}

/// What the window says when another job has the lock on the vault's files and a change of `.gitignore` or of the approved files cannot be made now (SYNC-146).
const BUSY: &str = "The vault's files are in use by a sync or a save, so nothing was changed. Your entry is still here: try again in a moment.";

impl ShaleApp {
    /// Where the folders of Shale's default rules come from.
    pub(crate) fn ignore_sources(&self) -> Sources {
        Sources::of(&self.vdata, &self.cfg)
    }

    /// Git sync is being turned on: put Shale's rules into the vault's `.gitignore` when it has none of them yet (SYNC-089).
    /// A file that has Shale's block is left as it is; no other line is touched.
    pub(crate) fn apply_default_ignore_rules(&mut self) {
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) else { return };
        // waited for, unlike the other writes of the window: a sync that ran without these rules could push personal data (SYNC-089)
        let Some(tree) = self.hold_sync_tree() else {
            self.toast(crate::i18n::tr("templates-tree-busy"));
            return;
        };
        match ignore::apply_defaults(&tree, &root, &self.ignore_sources().rules()) {
            Ok(true) => {
                self.sync.ignore.forget();
                self.toast_setting("Shale added its rules for personal data to .gitignore (Settings → Add-ons → Sync shows them)", "sync.ignore");
            }
            Ok(false) => {}
            Err(e) => self.toast(e),
        }
    }

    /// Every frame: take a finished job of the editor.
    pub(crate) fn ignore_tick(&mut self, ctx: &egui::Context) {
        let Some(job) = &self.sync.ignore.job else { return };
        let r = match job.try_recv() {
            Ok(r) => r,
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
                return;
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Err("the job stopped unexpectedly".into()),
        };
        self.sync.ignore.job = None;
        match r {
            Ok(Done::Preview(p)) => self.sync.ignore.preview = Some(p),
            Ok(Done::Tracked(Ok(files))) => self.sync.ignore.tracked = Some(files),
            Ok(Done::Tracked(Err(e))) => {
                self.sync.ignore.tracked = Some(vec![]);
                self.sync.ignore.message = Some((e, false));
            }
            Ok(Done::Untracked(Ok(n))) => {
                self.sync.ignore.tracked = None;
                self.sync.ignore.message = Some((format!("{n} file(s) are not tracked any more; the next sync commits that. They stay in this vault, and in the history on the remote."), true));
            }
            // some files may have stopped being tracked before the others did not: the list is read again, so that it shows what git says now (#1484)
            Ok(Done::Untracked(Err(e))) => {
                self.sync.ignore.tracked = None;
                self.sync.ignore.message = Some((e, false));
            }
            Err(e) => self.sync.ignore.message = Some((e, false)),
        }
    }

    fn ignore_job(&mut self, label: &str, work: impl FnOnce(&git::Git, &Path) -> Done + Send + 'static) {
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) else { return };
        let git = self.sync.git.clone();
        let ctx = self.ctx.clone();
        self.sync.ignore.job = self.busy.spawn(
            GIT_IGNORE,
            label,
            move || work(&git, &root),
            move || {
                if let Some(c) = ctx {
                    c.request_repaint();
                }
            },
        );
    }

    /// Change the file: read it fresh (an edit by hand in between is kept), let `f` change it, replace it only if it still holds what was read (`f` runs
    /// again on a version that another program saved meanwhile, #1433). It is written under the lock on the vault's files, tried once (the window never waits
    /// for it, SYNC-146): false when another job has it, and then nothing was changed and the message says so.
    pub(crate) fn try_ignore_edit(&mut self, f: impl FnMut(&mut Doc) -> Result<Option<String>, String>) -> bool {
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) else { return true };
        let Some(tree) = self.try_hold_sync_tree() else {
            self.sync.ignore.message = Some((BUSY.to_string(), false));
            return false;
        };
        match ignore::edit(&tree, &root, f) {
            Ok(said) => self.sync.ignore.message = said.map(|s| (s, true)),
            Err(e) => self.sync.ignore.message = Some((e, false)),
        }
        self.sync.ignore.doc = None;
        self.sync.ignore.tracked = None;
        self.sync.ignore.preview = None;
        true
    }

    /// [`Self::try_ignore_edit`] for the changes that need nothing more when the lock is busy: the message says so.
    fn ignore_edit(&mut self, f: impl FnMut(&mut Doc) -> Result<Option<String>, String>) {
        self.try_ignore_edit(f);
    }

    /// The part of Settings → Add-ons → Sync that edits `.gitignore` and holds the push check (SYNC-088).
    pub(crate) fn ignore_settings_ui(&mut self, ui: &mut Ui) {
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) else { return };
        if self.sync.ignore.doc.is_none() {
            match ignore::read(&root) {
                Ok(d) => self.sync.ignore.doc = Some(d),
                Err(e) => {
                    self.sync.ignore.doc = Some(Doc::default());
                    self.sync.ignore.message = Some((e, false));
                }
            }
        }
        if self.sync.ignore.tracked.is_none() && self.sync.ignore.job.is_none() {
            self.ignore_job("Looking for files that are tracked and ignored…", |git, root| Done::Tracked(ignore::tracked_but_ignored(git, root)));
        }
        let doc = self.sync.ignore.doc.clone().unwrap_or_default();
        let sources = self.ignore_sources();
        let rules = sources.rules();
        let missing = ignore::missing(&doc, &rules);
        let writable = self.vdata.settings_writable();
        let mut acts: Vec<Act> = vec![];

        theme::section(ui, "What is not synced");
        theme::hint(ui, "These are the rules of this vault's .gitignore: git does not put the files they match into the history or onto the remote. A rule does not remove a file that git already tracks.");
        if let Some(Exposure::PublicService(h)) = self.sync.remote.as_deref().map(ignore::exposure) {
            theme::problem(ui, format!("The remote is on {h}, where repositories can be public. Shale cannot tell from the address whether this one is. Check that it is private before you sync personal data."));
        }
        if let Some((text, ok)) = &self.sync.ignore.message {
            if *ok {
                theme::hint(ui, text.clone());
            } else {
                theme::problem(ui, text.clone());
            }
        }

        self.blocked_ui(ui, &mut acts);

        // Shale's own rules
        theme::section(ui, "Shale's rules for personal data");
        theme::hint(ui, "On by default: the address books, the Zammad folders and the saved chats, with their attachments, stay on this computer. Untick a rule to sync that folder.");
        ui.add_enabled_ui(writable, |ui| {
            for r in &rules {
                let in_block = doc.block().and_then(|b| b.iter().find(|e| e.pattern == r.pattern));
                let Some(e) = in_block else { continue };
                let mut on = e.on;
                if crate::clickable::pointer(ui.checkbox(&mut on, format!("{}  ({})", r.pattern, r.what))).changed() {
                    acts.push(Act::Switch(r.pattern.clone(), on));
                }
            }
            // rules of the block that are no default rule now (a folder that is no address book any more)
            for e in doc.block().unwrap_or_default().iter().filter(|e| !rules.iter().any(|r| r.pattern == e.pattern)) {
                let mut on = e.on;
                ui.horizontal(|ui| {
                    if crate::clickable::pointer(ui.checkbox(&mut on, format!("{}  (a folder of an earlier setting)", e.pattern))).changed() {
                        acts.push(Act::Switch(e.pattern.clone(), on));
                    }
                    if ui.small_button("Remove").clicked() {
                        acts.push(Act::RemoveEntry(e.pattern.clone()));
                    }
                });
            }
            if !missing.is_empty() {
                let names = missing.iter().map(|r| r.pattern.as_str()).collect::<Vec<_>>().join(", ");
                theme::hint(ui, format!("Not in the .gitignore yet: {names}."));
                if ui.button(if doc.block().is_none() { "Add Shale's rules to .gitignore" } else { "Add the missing rules" }).clicked() {
                    acts.push(Act::AddMissing);
                }
            }
        });

        // the person's own rules
        theme::section(ui, "Your rules");
        let own = doc.own_patterns();
        if own.is_empty() {
            theme::hint(ui, "No rules of your own yet.");
        }
        ui.add_enabled_ui(writable, |ui| {
            for p in &own {
                ui.horizontal(|ui| {
                    ui.monospace(p);
                    if ui.small_button("Show files").clicked() {
                        acts.push(Act::Preview(p.clone()));
                    }
                    if ui.small_button("Remove").clicked() {
                        acts.push(Act::RemoveOwn(p.clone()));
                    }
                });
            }
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.sync.ignore.new_rule).hint_text("*.tmp or /Folder/").desired_width(200.0));
                let typed = self.sync.ignore.new_rule.trim().to_string();
                if ui.add_enabled(!typed.is_empty(), egui::Button::new("Add")).clicked() {
                    acts.push(Act::AddOwn(typed.clone()));
                }
                if ui.add_enabled(!typed.is_empty(), egui::Button::new("Show files")).clicked() {
                    acts.push(Act::Preview(typed));
                }
            });
            let folders: Vec<String> = self.vault.as_ref().map(|v| v.folders.iter().map(|f| rel_to_string(f)).filter(|f| !f.is_empty()).collect()).unwrap_or_default();
            egui::ComboBox::from_id_salt("ignore-folder").selected_text("Add a folder…").show_pointer(ui, |ui| {
                for f in &folders {
                    if ui.selectable_label(false, f).clicked() {
                        acts.push(Act::AddFolder(f.clone()));
                    }
                }
            });
        });
        if self.sync.ignore.running() {
            theme::hint(ui, "Looking at the files…");
        }
        match &self.sync.ignore.preview {
            Some(Ok(p)) => {
                let mut text = format!("{}: {} file(s) match", p.rule, p.total);
                if p.cut {
                    text.push_str(" (the list of files was cut; more may match)");
                }
                if p.tracked > 0 {
                    text.push_str(&format!("; {} of them are tracked by git already, and a rule does not stop that", p.tracked));
                }
                theme::hint(ui, text);
                egui::ScrollArea::vertical().id_salt("ignore-preview").max_height(140.0).show(ui, |ui| {
                    for f in &p.matched {
                        ui.label(egui::RichText::new(f));
                    }
                });
            }
            Some(Err(e)) => {
                theme::problem(ui, e.clone());
            }
            None => {}
        }

        self.tracked_ui(ui, &mut acts);

        // the expert's raw editor
        theme::section(ui, "The file itself");
        match &mut self.sync.ignore.raw {
            None => {
                if ui.add_enabled(writable, egui::Button::new("Edit .gitignore as text…")).clicked() {
                    acts.push(Act::RawOpen);
                }
            }
            Some(text) => {
                theme::hint(ui, "Everything in the file, including Shale's block. Lines between # shale-ignore-begin and # shale-ignore-end are Shale's: if you break that block, Shale treats the file as your own.");
                egui::ScrollArea::vertical().id_salt("ignore-raw").max_height(220.0).show(ui, |ui| {
                    ui.add(egui::TextEdit::multiline(text).code_editor().desired_width(f32::INFINITY).desired_rows(8));
                });
                ui.horizontal(|ui| {
                    if ui.button("Save").clicked() {
                        acts.push(Act::RawSave(text.clone()));
                    }
                    if ui.button("Cancel").clicked() {
                        acts.push(Act::RawCancel);
                    }
                });
            }
        }
        self.ignore_apply(acts, &root, &rules);
    }

    /// The files that wait for the person's check (SYNC-092, SYNC-095).
    fn blocked_ui(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let Some(report) = self.sync.last_report.as_ref().filter(|r| !r.blocked.is_empty()) else { return };
        let blocked = report.blocked.clone();
        theme::section(ui, "Waiting for your check before the push");
        let n = blocked.len();
        theme::problem(
            ui,
            if blocked.iter().any(|f| f.committed) {
                format!("The last sync did not push: {n} file(s) may hold personal data, and nothing has checked them yet.")
            } else {
                format!("{n} file(s) may hold personal data and stay on this computer until you check them. Everything else was sent.")
            },
        );
        if let Some(w) = self.sync.remote.as_deref().map(ignore::exposure).and_then(|e| e.warning()) {
            theme::problem(ui, w);
        }
        egui::ScrollArea::vertical().id_salt("ignore-blocked").max_height(160.0).show(ui, |ui| {
            for f in &blocked {
                let held = if f.committed { "already in a commit on this computer" } else { "held back, not committed" };
                ui.label(egui::RichText::new(format!("{}: {}; {held}", f.path, f.why.words())));
            }
        });
        let can_exclude = blocked.iter().any(|f| !f.committed);
        if blocked.iter().any(|f| f.committed) {
            theme::hint(ui, "A file that is in a commit already is sent with the push whatever the rules say: an ignore rule cannot keep it out. Only \"push anyway\" lets that push go on.");
        }
        ui.horizontal(|ui| {
            if ui.add_enabled(can_exclude, egui::Button::new("Exclude them")).on_hover_text("Adds an ignore rule for each held-back file; the files are not synced").clicked() {
                acts.push(Act::Exclude);
            }
            if ui.button("Push anyway (I checked)").on_hover_text("Remembered for this version of each file; a change asks again").clicked() {
                acts.push(Act::PushAnyway);
            }
        });
    }

    /// Files that are tracked and ignored (SYNC-093).
    fn tracked_ui(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let Some(files) = self.sync.ignore.tracked.as_ref().filter(|f| !f.is_empty()) else { return };
        theme::section(ui, "Tracked, and ignored now");
        theme::paragraph(ui, format!("{} file(s) match a rule but git tracks them, so the rule does nothing for them: they stay in the history and are synced.", files.len()));
        egui::ScrollArea::vertical().id_salt("ignore-tracked").max_height(120.0).show(ui, |ui| {
            for f in files.iter().take(200) {
                ui.label(egui::RichText::new(git::names::show_exact(f)));
            }
        });
        if self.sync.ignore.confirm_untrack {
            theme::problem(
                ui,
                "Git stops tracking these files (git rm --cached) and the next sync commits that. They stay in this vault. What was pushed before stays in the remote's history, and another device that syncs removes its copy of them.",
            );
            ui.horizontal(|ui| {
                if ui.button("Stop tracking them").clicked() {
                    acts.push(Act::Untrack);
                }
                if ui.button("Cancel").clicked() {
                    acts.push(Act::CancelUntrack);
                }
            });
        } else if ui.add_enabled(self.vdata.settings_writable(), egui::Button::new("Stop tracking these files…")).clicked() {
            acts.push(Act::AskUntrack);
        }
    }

    fn ignore_apply(&mut self, acts: Vec<Act>, root: &Path, rules: &[ignore::DefaultRule]) {
        for act in acts {
            match act {
                Act::Switch(p, on) => self.ignore_edit(|d| Ok(d.set_on(&p, on).then(|| if on { format!("{p} is not synced.") } else { format!("{p} is synced now.") }))),
                Act::RemoveEntry(p) => self.ignore_edit(|d| Ok(d.remove_entry(&p).then(|| format!("Removed {p}.")))),
                Act::RemoveOwn(p) => self.ignore_edit(|d| Ok(d.remove_own(&p).then(|| format!("Removed {p}.")))),
                Act::AddOwn(p) => {
                    // the typed rule stays in its field when nothing was written
                    if self.try_ignore_edit(|d| d.add_own(&p).map(|new| Some(if new { format!("Added {p}.") } else { format!("{p} is there already.") }))) {
                        self.sync.ignore.new_rule.clear();
                    }
                }
                Act::AddFolder(f) => match ignore::folder_pattern(&f) {
                    Some(p) => self.ignore_edit(|d| d.add_own(&p).map(|new| Some(if new { format!("Added {p}.") } else { format!("{p} is there already.") }))),
                    None => self.sync.ignore.message = Some((format!("{f} cannot be a rule."), false)),
                },
                Act::AddMissing => {
                    let rules = rules.to_vec();
                    self.ignore_edit(move |d| Ok(d.ensure_block(&rules).then(|| "Shale's rules are in the .gitignore.".to_string())));
                }
                Act::Preview(rule) => {
                    self.sync.ignore.preview = None;
                    self.ignore_job("Looking at the files a rule matches…", move |git, root| Done::Preview(ignore::preview(git, root, &rule)));
                }
                Act::AskUntrack => self.sync.ignore.confirm_untrack = true,
                Act::CancelUntrack => self.sync.ignore.confirm_untrack = false,
                Act::Untrack => {
                    self.sync.ignore.confirm_untrack = false;
                    let files = self.sync.ignore.tracked.clone().unwrap_or_default();
                    self.ignore_job("Stopping git tracking the files…", move |git, root| Done::Untracked(ignore::stop_tracking(git, root, &files)));
                }
                // a file that cannot be read is not opened as an empty one: it could then be saved over (#1433)
                Act::RawOpen => match ignore::read_raw(root) {
                    Ok(text) => {
                        self.sync.ignore.raw_opened = text.clone();
                        self.sync.ignore.raw = Some(text);
                    }
                    Err(e) => self.sync.ignore.message = Some((e, false)),
                },
                Act::RawCancel => self.sync.ignore.raw = None,
                // the text stays in its field when the lock is not free (SYNC-146)
                Act::RawSave(text) => match self.try_hold_sync_tree() {
                    None => self.sync.ignore.message = Some((BUSY.to_string(), false)),
                    Some(tree) => match ignore::write_raw(&tree, root, &self.sync.ignore.raw_opened, &text) {
                        Ok(()) => {
                            self.sync.ignore.raw = None;
                            self.sync.ignore.doc = None;
                            self.sync.ignore.tracked = None;
                            self.sync.ignore.preview = None;
                            self.sync.ignore.message = Some((".gitignore saved.".into(), true));
                        }
                        Err(e) => self.sync.ignore.message = Some((e, false)),
                    },
                },
                Act::Exclude => self.exclude_blocked(),
                Act::PushAnyway => self.push_anyway(root),
            }
        }
    }

    /// "Exclude them": an ignore rule for every file that was held back (SYNC-092).
    fn exclude_blocked(&mut self) {
        let Some(blocked) = self.sync.last_report.as_ref().map(|r| r.blocked.clone()) else { return };
        let (held, stuck): (Vec<_>, Vec<_>) = blocked.into_iter().filter(|f| !f.committed).partition(guard::excludable);
        let written = self.try_ignore_edit(|d| {
            for f in &held {
                match &f.why {
                    // a folder rule that is there but off comes back on; one that is not there is the person's own
                    guard::Why::Folder(folder) => {
                        let p = ignore::folder_pattern(folder).ok_or("a folder that cannot be a rule")?;
                        if !d.set_on(&p, true) {
                            d.add_own(&p)?;
                        }
                    }
                    guard::Why::Kind(_) | guard::Why::Found(..) | guard::Why::Linked | guard::Why::LinkedUnknown(_) | guard::Why::ContactUnread(_) => {
                        let p = ignore::file_pattern(&f.path).ok_or("a file that cannot be a rule")?;
                        d.add_own(&p)?;
                    }
                    // never excludable (SYNC-226)
                    guard::Why::NotATrail => {}
                }
            }
            Ok(Some(format!("{} file(s) are excluded: they are not synced.", held.len())))
        });
        // busy: nothing was excluded, the files stay held back and the buttons stay
        if !written {
            return;
        }
        // a file whose name is not text gets no rule (a rule is text and could match another note): it stays in the list; rename it, or push anyway
        if !stuck.is_empty() {
            let said = format!("{} file(s) have a name that is not text and cannot be excluded by a rule: rename them, or use “Push anyway (I checked)”.", stuck.len());
            let note = self.sync.ignore.message.take().filter(|(_, ok)| *ok).map(|(m, _)| format!("{m} ")).unwrap_or_default();
            self.sync.ignore.message = Some((format!("{note}{said}"), false));
        }
        if let Some(r) = self.sync.last_report.as_mut() {
            r.blocked.retain(|f| f.committed || !guard::excludable(f));
        }
        self.sync.last_start = None;
        self.start_sync();
    }

    /// "Push anyway (I checked)": remember these versions, then sync again (SYNC-095).
    fn push_anyway(&mut self, root: &Path) {
        let Some(blocked) = self.sync.last_report.as_ref().map(|r| r.blocked.clone()) else { return };
        // `push-checked.json` is a file of the vault: written under the lock, tried once, and let go before the sync starts (it saves what is open under the lock too)
        let Some(tree) = self.try_hold_sync_tree() else {
            self.sync.ignore.message = Some((BUSY.to_string(), false));
            return;
        };
        let approved = guard::approve(&tree, root, &blocked);
        drop(tree);
        match approved {
            Ok(()) => {
                self.sync.ignore.message = Some((format!("{} file(s) are marked as checked, at their present version.", blocked.len()), true));
                if let Some(r) = self.sync.last_report.as_mut() {
                    r.blocked.clear();
                }
                self.sync.last_start = None;
                self.start_sync();
            }
            Err(e) => self.sync.ignore.message = Some((e, false)),
        }
    }
}

#[cfg(test)]
#[path = "ignore_ui_tests.rs"]
mod tests;
