//! The "Import" dialog shown when e-mails, events or files are dropped on the window (or
//! chosen with the Import button): what to import, the folder, tags and a few options.

use crate::busy::{self, Busy, Key};
use crate::clickable::ComboBoxPointer;
use crate::i18n::tr;
use crate::import::{self, docx, Item, Source};
use crate::media::dedup::{Held, Reuse};
use crate::media::intake::Choice;
use crate::source_folders::Source as Addon;
use crate::theme;
use eframe::egui::{self, Rect, Ui};
use std::path::PathBuf;
use std::sync::Arc;

/// The conversion of the Word files with pandoc, as a task of the busy registry (JOB-020).
pub const IMPORT_CONVERT: Key = Key::new("import-convert");

/// The look for the files in the vault that this import may link, as a task of the busy registry (JOB-020, IMP-101).
pub const IMPORT_PROVE: Key = Key::new("import-prove");

/// The result of pandoc for the item at this place of the list.
pub type Converted = (usize, Result<Arc<docx::Prepared>, String>);

pub struct ImportDialog {
    pub items: Vec<Item>,
    /// vault folder for the person's own notes; when every ticked item is a mail, an event or a post
    /// (`mode`), the free subfolder below its source folder instead (IMP-006, ADDON-013)
    pub folder: String,
    /// the addon every ticked item goes to, when it is the same one: then `folder` is a free subfolder
    /// of its source folder, not a vault folder. Kept to tell when the ticks change it.
    pub mode: Option<Addon>,
    /// the vault-relative source folders of the mail and event import and of the social import, the
    /// base of the free subfolder (`addons/Mail`); empty when a setting is refused (ADDON-006)
    pub mail_dir: String,
    pub social_dir: String,
    pub tags: String,
    pub keep_original: bool,
    /// keep the original .docx of a Word file in its import folder (IMP-038)
    pub keep_docx: bool,
    /// also write the header of an e-mail / event / post as a list in the note (IMP-052)
    pub header_list: bool,
    /// leave out the crypto signature parts and the signature pictures of e-mails (IMP-061)
    pub skip_signatures: bool,
    /// leave the quoted mails out of the text of e-mails (IMP-066)
    pub leave_out_quoted: bool,
    /// pandoc runs for the Word files that are going on in a job, a task of the registry (IMP-035,
    /// JOB-020); letting go of the dialog stops it (JOB-010)
    pub converting: Option<busy::Job<Vec<Converted>>>,
    /// the job that reads the files of the vault this import may link (IMP-101, #1531): the import on the window's thread
    /// reads no file of the vault, it links what this job proved; letting go of the dialog stops it (JOB-010)
    pub proving: Option<busy::Job<Option<Held>>>,
    /// what the job came to, until the import is done: what it proved, or no reuse at all when it failed or had nothing to look for
    pub proved: Option<Reuse>,
    busy: Busy,
    /// a note to add links to the new notes to (where it was dropped / the open note)
    pub link_into: Option<PathBuf>,
    pub link_on: bool,
    /// the importer of an add-on whose button was pressed (`<add-on>/<importer>`, EXT-144): the window opens its dialog
    pub importer: Option<String>,
    /// typed file path to add
    pub add_path: String,
    /// things that could not be taken (shown in the dialog)
    pub notes: Vec<String>,
    pub error: Option<String>,
    pub rects: Vec<(String, Rect)>,
    /// tags found written in the items (put into `tags` automatically)
    pub auto_tags: Vec<String>,
    /// learned suggestions: (tag, the words that point to it)
    pub suggested: Vec<(String, Vec<String>)>,
    /// the people folder (shown in the people list)
    pub people_dir: String,
    /// the folder was preset by a continued mail and the person has not chosen one (IMP-069)
    pub folder_follows: bool,
    /// the vault's folder: files from outside it can be copied or linked (MEDIA-019)
    pub root: PathBuf,
}

#[derive(Debug, PartialEq)]
pub enum ImportAction {
    Import,
    Cancel,
    /// the button "Add files…": choose files with the file picker (IMP-075)
    Browse,
    /// add the file typed in `add_path`
    AddPath,
    /// a link of an add-on in the row "More ways to import" (EXT-244): the window opens the add-on's page
    AddonLink(crate::link_row::Click),
}

impl ImportDialog {
    pub fn new(items: Vec<Item>, notes: Vec<String>, folder: String, tags: String, link_into: Option<PathBuf>, link_on: bool) -> Self {
        ImportDialog {
            mode: crate::import::addon::of_items(&items),
            items,
            folder,
            mail_dir: String::new(),
            social_dir: String::new(),
            tags,
            keep_original: true,
            keep_docx: true,
            header_list: false,
            skip_signatures: true,
            leave_out_quoted: false,
            converting: None,
            proving: None,
            proved: None,
            busy: Busy::default(),
            link_into,
            link_on,
            importer: None,
            add_path: String::new(),
            notes,
            error: None,
            rects: vec![],
            auto_tags: vec![],
            suggested: vec![],
            people_dir: crate::import::people::DEFAULT_DIR.into(),
            folder_follows: false,
            root: PathBuf::new(),
        }
    }

    /// The source folder of the addon the folder box is about, `addons/Mail` (empty: none).
    pub fn source_dir(&self) -> &str {
        match self.mode {
            Some(Addon::SocialImport) => &self.social_dir,
            Some(_) => &self.mail_dir,
            None => "",
        }
    }

    /// Follow a change of the ticks: the box holds the free subfolder of the one addon all ticked
    /// items go to, or a vault folder; when that changes, the old text means something else and goes.
    pub fn follow_mode(&mut self) {
        let mode = crate::import::addon::of_items(&self.items);
        if mode != self.mode {
            self.mode = mode;
            self.folder.clear();
        }
    }

    /// The registry the conversion is a task of (the window's; a dialog made without one has its own).
    pub fn with_busy(mut self, busy: &Busy) -> Self {
        self.busy = busy.clone();
        self
    }

    /// Start pandoc, in a task of the registry (JOB-020), on the Word files that have not been
    /// converted yet (IMP-035). `Ok(false)` when there is nothing to do; an error when a conversion
    /// of another dialog still runs (JOB-005) and nothing starts.
    pub fn start_conversion(&mut self, root: PathBuf) -> Result<bool, String> {
        let todo: Vec<(usize, PathBuf, PathBuf)> = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, i)| i.include)
            .filter_map(|(k, i)| match &i.source {
                Source::Docx { path, pandoc: Some(p), ready: None, .. } => Some((k, p.clone(), path.clone())),
                _ => None,
            })
            .collect();
        if todo.is_empty() {
            return Ok(false);
        }
        let Some(mut task) = self.busy.begin(IMPORT_CONVERT, "Converting the Word files with pandoc…") else { return Err("Word files are still being converted for another import; try again in a moment.".into()) };
        let (keep, cancel, date) = (self.keep_docx, task.cancellable().flag(), crate::media::local_date());
        self.converting = Some(task.run(
            move || {
                let mut reserved = std::collections::HashSet::new();
                todo.into_iter()
                    .map(|(k, pandoc, path)| {
                        let c = docx::Convert { pandoc: &pandoc, docx: &path, root: &root, date, keep_original: keep, timeout: docx::TIMEOUT, cancel: &cancel };
                        (k, docx::prepare(&c, &mut reserved).map(Arc::new))
                    })
                    .collect()
            },
            || {},
        ));
        Ok(true)
    }

    /// Take the result of the job when it has ended. True when it has: the import can go on.
    pub fn poll_conversion(&mut self) -> bool {
        let Some(job) = &self.converting else { return false };
        // the result always arrives, also after a panic (JOB-002): an empty channel is a job that runs
        let Ok(done) = job.try_recv() else { return false };
        self.converting = None;
        match done {
            Ok(results) => {
                for (k, r) in results {
                    if let Some(Source::Docx { ready, .. }) = self.items.get_mut(k).map(|i| &mut i.source) {
                        *ready = Some(r);
                    }
                }
            }
            Err(e) => {
                // a crash: every file waiting for it fails with its words
                for it in &mut self.items {
                    if let Source::Docx { ready: ready @ None, pandoc: Some(_), .. } = &mut it.source {
                        *ready = Some(Err(e.clone()));
                    }
                }
            }
        }
        true
    }

    /// Start what the import waits for before it writes anything: pandoc for the Word files (IMP-035), then the look for the files of the vault the items
    /// may link (IMP-101). `Ok(true)`: a job runs, and the dialog calls the import again when it is done; `Ok(false)`: nothing to wait for. An error
    /// when a conversion of another dialog still runs (JOB-005) and nothing starts.
    pub fn start_jobs(&mut self, root: PathBuf) -> Result<bool, String> {
        if self.converting.is_some() || self.start_conversion(root.clone())? {
            return Ok(true);
        }
        Ok(self.start_proof(root))
    }

    /// Start the look for the files of the vault that the ticked items may link, in a task of the registry with Cancel (IMP-101, JOB-020). The
    /// import links a file only after it was read, and reading takes time (a slow mount), so it is done here and never on the window's thread. True:
    /// the job runs and the import waits for it. False: nothing to wait for, `proved` says what the import may link (nothing, when the index lists
    /// no candidate of a size it would write, or when the task could not start: the import then writes its own files).
    pub fn start_proof(&mut self, root: PathBuf) -> bool {
        if self.proved.is_some() || self.proving.is_some() {
            return self.proving.is_some();
        }
        let wanted = import::reuse::wanted(&self.items, &root);
        let Some(mut task) = (!wanted.is_empty()).then(|| self.busy.begin(IMPORT_PROVE, tr("import-prove-task"))).flatten() else {
            self.proved = Some(Reuse::Never);
            return false;
        };
        let (cancel, labels, total) = (task.cancellable(), task.labeller(), wanted.len());
        self.proving = Some(task.run(move || crate::media::dedup::check_held(&root, wanted, &cancel, &|n| labels.step(&format!("{n} of {total}"))), || {}));
        true
    }

    /// Take the result of the look when the job has ended. True: the import goes on, with what was proved, or without any reuse when the job
    /// failed (it never makes the import fail). A job that was cancelled in the list of tasks ends the import: the dialog says so, nothing is imported.
    pub fn poll_proof(&mut self) -> bool {
        let Some(job) = &self.proving else { return false };
        let Ok(done) = job.try_recv() else { return false };
        self.proving = None;
        match done {
            Ok(Some(held)) => self.proved = Some(Reuse::Held(held)),
            Ok(None) => {
                self.error = Some(tr("import-prove-cancelled"));
                return false;
            }
            Err(_) => self.proved = Some(Reuse::Never),
        }
        true
    }

    /// Take the result of a job that has ended: true when the import goes on (the Word files are converted, or the look in the vault is done).
    pub fn poll_jobs(&mut self) -> bool {
        let converted = self.poll_conversion();
        let proved = self.poll_proof();
        converted || proved
    }

    /// Forget the results of pandoc, so that the next Import runs it again (after a failure).
    pub fn forget_conversions(&mut self) {
        for it in &mut self.items {
            if let Source::Docx { ready, .. } = &mut it.source {
                *ready = None;
            }
        }
    }

    /// Preset the folder to that of the note the first ticked mail continues (IMP-069); nothing
    /// changes when no mail does.
    pub fn follow_continued_folder(&mut self) {
        if let Some(f) = import::continued_folder(&self.items) {
            // a mail, event or post goes below its source folder: only what lies below it counts (ADDON-013)
            self.folder = if self.mode.is_some() { import::addon::free_of(self.source_dir(), &f) } else { f };
        }
    }

    pub fn count(&self) -> usize {
        self.items.iter().filter(|i| i.include).count()
    }

    /// Put a tag in the tag field, or take it out if it is there.
    pub fn toggle_tag(&mut self, tag: &str) {
        let mut tags = import::parse_tags(&self.tags);
        match tags.iter().position(|t| t.eq_ignore_ascii_case(tag)) {
            Some(i) => {
                tags.remove(i);
            }
            None => tags.push(tag.to_string()),
        }
        self.tags = tags.join(", ");
    }
}

impl Drop for ImportDialog {
    fn drop(&mut self) {
        if let Some(job) = &self.converting {
            job.cancel();
        }
        if let Some(job) = &self.proving {
            job.cancel();
        }
    }
}

pub(crate) fn size_text(n: usize) -> String {
    if n >= 1 << 20 {
        format!("{:.1} MB", n as f64 / (1 << 20) as f64)
    } else {
        format!("{} KB", n.div_ceil(1024))
    }
}

/// The Copy / Link choice of a file from outside the vault: key, label, value, tooltip.
const OUTSIDE_CHOICES: [(&str, &str, Choice, &str); 2] =
    [("copy", "Copy into the vault", Choice::Copy, "A copy goes to the media folder of the vault (Settings → Vault)"), ("link", "Link where it is", Choice::Link, "The note links the file where it is; nothing is copied")];

/// "Continues [[note]]" of a mail or post that answers a note of the vault (IMP-068, SOC-071): the tick box, the
/// choice when several notes qualify and, when the mail is older than a note of its thread, the
/// question "Keep the thread in date order?" (IMP-071), asked on one item per thread of the batch
/// (`ask`: how many notes it changes, IMP-074). An earlier item of the same import (`in_import`: the
/// title of the nearest one that is ticked) is named by its title and "(in this import)", as text
/// and no choice; the line is hidden when there is nothing left to continue. True when the choice
/// that decides the folder changed (IMP-069).
fn continues_line(ui: &mut Ui, i: usize, c: &mut import::Continues, in_import: Option<String>, ask: Option<usize>, rec: &mut impl FnMut(String, egui::Response) -> egui::Response) -> bool {
    if c.candidates.is_empty() && in_import.is_none() {
        return false;
    }
    let name = |p: &std::path::Path| p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let label = |p: &std::path::Path| format!("[[{}]]", name(p));
    let (was_on, was) = (c.on, c.chosen);
    ui.horizontal_wrapped(|ui| {
        rec(format!("continues:{i}"), crate::clickable::pointer(ui.checkbox(&mut c.on, egui::RichText::new("Continues").size(12.5))))
            .on_hover_text("Found by the reply headers of the mail or the reply ids of the post (never the subject or the text). Ticked: the new note is linked into the thread (previous and next) and goes in the folder of that note. Unticked: it gets its ids only and no other note is touched");
        if c.candidates.len() > 1 {
            let shown = c.anchor().map(label).unwrap_or_default();
            egui::ComboBox::from_id_salt(format!("continues-pick:{i}")).selected_text(shown).show_pointer(ui, |ui| {
                for (k, cand) in c.candidates.iter().enumerate() {
                    rec(format!("continues-pick:{i}:{k}"), crate::clickable::pointer(ui.selectable_value(&mut c.chosen, k, format!("{}  {}", label(&cand.rel), cand.date_key)))).on_hover_text(cand.rel.to_string_lossy());
                }
            });
        } else if let Some(a) = c.anchor() {
            ui.label(egui::RichText::new(label(a)).size(12.5).color(theme::palette().link)).on_hover_text(a.to_string_lossy());
        }
        if let Some(t) = &in_import {
            ui.label(egui::RichText::new(format!("{t} (in this import)")).size(12.5));
        }
    });
    if let (true, Some(n)) = (c.on, ask) {
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new(format!("Keep the thread in date order? This changes the previous and next of {n} note{}.", if n == 1 { "" } else { "s" })).size(12.0).color(theme::palette().muted));
            if rec(format!("continues-update:{i}"), ui.selectable_label(c.update, "Update")).on_hover_text("Insert it at its place: it gets both links and its neighbours get a new next / previous line").clicked() {
                c.update = true;
            }
            if rec(format!("continues-leave:{i}"), ui.selectable_label(!c.update, "Leave the chain")).on_hover_text("Write it without previous and next; no other note is touched").clicked() {
                c.update = false;
            }
        });
    }
    c.on != was_on || c.chosen != was
}

/// `folders`: the vault's folders; `tag_choices`: recently used and common tags.
pub fn show(ui: &mut Ui, d: &mut ImportDialog, folders: &[String], tag_choices: &[String]) -> Option<ImportAction> {
    let mut rects: Vec<(String, Rect)> = Vec::new();
    let mut rec = |k: String, r: egui::Response| -> egui::Response {
        rects.push((k, r.rect));
        r
    };
    let mut action = None;
    d.follow_mode();
    let muted = |t: &str| egui::RichText::new(t).size(12.0).color(theme::palette().muted);
    // ---- what
    if d.items.is_empty() {
        crate::theme::prose(ui, muted("Nothing to import yet. Drop e-mails, calendar events, pictures or other files on the window, or add a file below."));
    }
    let outside: Vec<bool> = d.items.iter().map(|it| it.outside_media(&d.root)).collect();
    let titles: Vec<Option<String>> = d.items.iter().map(|it| it.include.then(|| it.title.clone())).collect();
    let questions = import::older_questions(&d.items);
    let mut refollow = false;
    for (i, it) in d.items.iter_mut().enumerate() {
        let outside_media = outside[i];
        egui::Frame::new().fill(theme::palette().bg_secondary).corner_radius(6).inner_margin(8).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                rec(format!("include:{i}"), crate::clickable::pointer(ui.checkbox(&mut it.include, ""))).on_hover_text("Import this one");
                ui.label(egui::RichText::new(it.kind()).size(11.0).color(theme::palette().accent));
                let linked = outside_media && matches!(it.source, Source::Media { how: Choice::Link, .. });
                let tip = if linked {
                    "A file that is linked where it is keeps its name"
                } else if matches!(it.source, Source::Media { .. }) {
                    "File name in the media folder"
                } else {
                    "Name of the new note"
                };
                rec(format!("title:{i}"), ui.add_enabled(!linked, egui::TextEdit::singleline(&mut it.title).desired_width(470.0))).on_hover_text(tip);
            });
            ui.label(muted(&it.detail()));
            if let Source::Media { how, .. } = &mut it.source {
                if outside_media {
                    ui.horizontal(|ui| {
                        ui.label(muted("Outside the vault"));
                        for (key, label, want, tip) in OUTSIDE_CHOICES {
                            if rec(format!("how:{i}:{key}"), ui.selectable_label(*how == want, label)).on_hover_text(tip).clicked() {
                                *how = want;
                            }
                        }
                    });
                }
            }
            if let Some(p) = &it.already {
                ui.label(
                    egui::RichText::new(format!("Imported before as “{}”. Tick it to import it again: that note is replaced.", crate::markdown::strip_md_ext(&p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())))
                        .size(12.0)
                        .color(theme::palette().link_missing),
                );
            }
            if let Some(w) = it.warning() {
                ui.add(egui::Label::new(egui::RichText::new(w).size(12.0).color(theme::palette().link_missing)).wrap());
            }
            if !it.people.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(6.0, 2.0);
                    ui.label(egui::RichText::new("People").size(12.0).color(theme::palette().muted)).on_hover_text("Ticked people are linked from the note; those without a contact note get one in the people folder");
                    for (k, p) in it.people.iter_mut().enumerate() {
                        let what = if p.existing.is_some() { "" } else { " (new)" };
                        let label = egui::RichText::new(format!("{}{what}", p.name)).size(12.5).color(if p.existing.is_some() { theme::palette().link } else { theme::palette().text });
                        let tip = format!("{} · {}{}", p.role.label(), if p.email.is_empty() { "no address" } else { p.email.as_str() }, if p.existing.is_some() { " · has a contact note" } else { " · a contact note will be made" });
                        rec(format!("person:{i}:{k}"), crate::clickable::pointer(ui.checkbox(&mut p.on, label))).on_hover_text(tip);
                    }
                });
            }
            if let Source::Markdown { text, lift, .. } = &mut it.source {
                if crate::markdown::lift_headings(text).is_some() {
                    rec(format!("lift:{i}"), crate::clickable::pointer(ui.checkbox(lift, egui::RichText::new("Lift headings (## → #, ### → ##, …)").size(12.5))))
                        .on_hover_text("The text has no # heading: every heading moves up by the same number of levels so that the highest becomes #");
                }
            }
            if let Source::Docx { lift, pandoc: Some(_), .. } = &mut it.source {
                rec(format!("lift:{i}"), crate::clickable::pointer(ui.checkbox(lift, egui::RichText::new("Lift headings (## → #, ### → ##, …)").size(12.5))))
                    .on_hover_text("When the document has no # heading: every heading moves up by the same number of levels so that the highest becomes #");
            }
            let mut follow = false;
            if let Some(c) = &mut it.continues {
                let nearest = c.batch.iter().find_map(|k| titles[*k].clone());
                follow = continues_line(ui, i, c, nearest, questions.get(&c.group).filter(|(first, _)| *first == i).map(|(_, n)| *n), &mut rec);
            }
            if follow {
                refollow = true;
            }
            if let Source::Email { mail, .. } = &it.source {
                for (k, (a, on)) in mail.attachments.iter().zip(it.att_on.iter_mut()).enumerate() {
                    let label = format!("{}  ({}, {}{}{})", a.name, a.mime, size_text(a.data.len()), if a.inline { ", in the text" } else { "" }, crate::mail::signature::reason(a).map(|r| format!(", {r}")).unwrap_or_default());
                    rec(format!("att:{i}:{k}"), crate::clickable::pointer(ui.checkbox(on, egui::RichText::new(label).size(12.5))));
                }
            }
            if let Source::Social { saved, replies, .. } = &mut it.source {
                if !saved.replies.is_empty() {
                    rec(format!("replies:{i}"), crate::clickable::pointer(ui.checkbox(replies, egui::RichText::new(format!("Include replies from others ({})", saved.replies.len())).size(12.5))))
                        .on_hover_text("Adds a Replies section with other people's answers to the thread, nested; their pictures are only linked");
                }
                for (k, (m, on)) in saved.media.iter().zip(it.att_on.iter_mut()).enumerate() {
                    let label = format!("{}  ({})", m.file_name, size_text(m.data.len()));
                    rec(format!("att:{i}:{k}"), crate::clickable::pointer(ui.checkbox(on, egui::RichText::new(label).size(12.5)))).on_hover_text("Untick to leave this file out; the note then links to its web address");
                }
            }
        });
        ui.add_space(4.0);
    }
    if refollow && d.folder_follows {
        d.follow_continued_folder();
    }
    for n in &d.notes {
        ui.add(egui::Label::new(egui::RichText::new(n).size(12.0).color(theme::palette().link_missing)).wrap());
    }
    ui.horizontal(|ui| {
        if rec("browse".into(), ui.button("Add files…")).on_hover_text("Choose one or more files: mails, events, notes, pictures, PDFs, sounds, videos, Word files or any other file").clicked() {
            action = Some(ImportAction::Browse);
        }
        rec("add-path".into(), crate::text_menu::edit(ui, &mut d.add_path, |t| t.hint_text("or type a path: ~/Downloads/message.eml").desired_width(320.0)));
        if rec("add".into(), ui.add_enabled(!d.add_path.trim().is_empty(), egui::Button::new("Add file"))).on_hover_text("Add an .eml, .ics or any other file").clicked() {
            action = Some(ImportAction::AddPath);
        }
    });
    // ---- files from outside the vault: one choice for all of them (MEDIA-019)
    let chosen: Vec<usize> = (0..d.items.len()).filter(|i| outside[*i] && d.items[*i].include).collect();
    if chosen.len() >= 2 {
        let all = |d: &ImportDialog, want: Choice| chosen.iter().all(|i| matches!(d.items[*i].source, Source::Media { how, .. } if how == want));
        ui.horizontal(|ui| {
            ui.label(muted(&format!("All {} files from outside the vault", chosen.len())));
            for (key, label, want, tip) in OUTSIDE_CHOICES {
                if rec(format!("how-all:{key}"), ui.selectable_label(all(d, want), label)).on_hover_text(tip).clicked() {
                    for i in &chosen {
                        if let Source::Media { how, .. } = &mut d.items[*i].source {
                            *how = want;
                        }
                    }
                }
            }
        });
    }
    ui.separator();
    // ---- where and how
    egui::Grid::new("import-opts").num_columns(2).spacing([10.0, 8.0]).show(ui, |ui| {
        ui.label(muted("Folder"));
        ui.horizontal(|ui| {
            // a mail, an event or a post goes below its source folder, in the folders of its year and month
            // (ADDON-009): the box is the free subfolder there, optional (IMP-006, ADDON-013)
            let base = d.source_dir().to_string();
            let addon = d.mode.is_some();
            if addon {
                ui.label(muted(&format!("{}/", if base.is_empty() { "addons" } else { &base })));
            }
            let hint = if addon { "optional subfolder" } else { "Projects/New lecture hall" };
            let tip = if addon { "A subfolder of the source folder, made if needed; the folders of the year and the month always follow it" } else { "A new folder is made if needed" };
            if rec("folder".into(), crate::text_menu::edit(ui, &mut d.folder, |t| t.hint_text(hint).desired_width(if addon { 280.0 } else { 380.0 }))).on_hover_text(tip).changed() {
                d.folder_follows = false;
            }
            let choices: Vec<String> = if addon {
                let mut free: Vec<String> = folders.iter().map(|f| import::addon::free_of(&base, f)).filter(|f| !f.is_empty()).collect();
                free.sort();
                free.dedup();
                free
            } else {
                folders.to_vec()
            };
            let combo = egui::ComboBox::from_id_salt("import-folder").selected_text("Pick…").width(90.0).show_pointer(ui, |ui| {
                if rec("folder-pick:/".into(), ui.selectable_label(d.folder.is_empty(), if addon { "(none)" } else { "(vault root)" })).clicked() {
                    d.folder.clear();
                    d.folder_follows = false;
                }
                for f in &choices {
                    if rec(format!("folder-pick:{f}"), ui.selectable_label(d.folder == *f, f)).clicked() {
                        d.folder = f.clone();
                        d.folder_follows = false;
                    }
                }
            });
            rec("folder-combo".into(), combo.response);
        });
        ui.end_row();
        ui.label(muted("Tags"));
        ui.vertical(|ui| {
            rec("tags".into(), crate::text_menu::edit(ui, &mut d.tags, |t| t.hint_text("e.g. lecture-hall-b, projector, status").desired_width(480.0)));
            if !tag_choices.is_empty() {
                let current = import::parse_tags(&d.tags);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
                    for t in tag_choices.iter().take(24) {
                        let on = current.iter().any(|c| c.eq_ignore_ascii_case(t));
                        if rec(format!("tag:{t}"), ui.selectable_label(on, egui::RichText::new(format!("#{t}")).size(12.0))).clicked() {
                            d.toggle_tag(t);
                        }
                    }
                });
            }
        });
        ui.end_row();
        if !d.suggested.is_empty() || !d.auto_tags.is_empty() {
            ui.label(muted("Suggested"));
            ui.vertical(|ui| {
                if !d.auto_tags.is_empty() {
                    ui.label(egui::RichText::new(format!("Added because they appear in the text: {}", d.auto_tags.iter().map(|t| format!("#{t}")).collect::<Vec<_>>().join(" "))).size(11.5).color(theme::palette().faint));
                }
                let current = import::parse_tags(&d.tags);
                let mut add = None;
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
                    for (t, why) in &d.suggested {
                        let on = current.iter().any(|c| c.eq_ignore_ascii_case(t));
                        if rec(format!("suggest:{t}"), ui.selectable_label(on, egui::RichText::new(format!("#{t}")).size(12.0))).on_hover_text(format!("Notes with this tag often mention: {}", why.join(", "))).clicked() {
                            add = Some(t.clone());
                        }
                    }
                });
                if let Some(t) = add {
                    d.toggle_tag(&t);
                }
            });
            ui.end_row();
        }
    });
    if d.items.iter().any(|i| matches!(i.source, Source::Email { .. } | Source::Event { .. })) {
        rec("keep".into(), crate::clickable::pointer(ui.checkbox(&mut d.keep_original, "Keep the original message / calendar file with the attachments")));
    }
    if d.items.iter().any(|i| matches!(i.source, Source::Email { .. }))
        && rec("skip-signatures".into(), crate::clickable::pointer(ui.checkbox(&mut d.skip_signatures, "Skip signatures")))
            .on_hover_text("Leave out the signature text of the message and of the mails it quotes (the quoted text stays), the signature parts of signed mail (smime.p7s, signature.asc) and the pictures of signature blocks (logos, social icons); you can still tick each attachment below. Only what is clearly a signature goes. Settings → Import sets the start value")
            .changed()
    {
        import::apply_skip_signatures(&mut d.items, d.skip_signatures);
    }
    if d.items.iter().any(|i| matches!(i.source, Source::Email { .. })) {
        rec("leave-out-quoted".into(), crate::clickable::pointer(ui.checkbox(&mut d.leave_out_quoted, "Leave out quoted mails")))
            .on_hover_text("Keep only what the sender wrote in each message and drop the earlier mails it quotes (the reply header lines too). A thread is often imported mail by mail. Settings → Import sets the start value");
    }
    if d.items.iter().any(|i| matches!(i.source, Source::Email { .. } | Source::Event { .. } | Source::Social { .. })) {
        rec("header-list".into(), crate::clickable::pointer(ui.checkbox(&mut d.header_list, "Header list in the note body")))
            .on_hover_text("From, To, Date, When, Where, Author, Source … are always in the note's properties; this also writes them as a list below the title, for programs that do not show properties");
    }
    if d.items.iter().any(|i| matches!(i.source, Source::Docx { pandoc: Some(_), .. })) {
        rec("keep-docx".into(), crate::clickable::pointer(ui.checkbox(&mut d.keep_docx, "Keep the original .docx"))).on_hover_text("Copies each Word file into its import folder and names it in the note's properties");
    }
    working_notice(ui, d);
    let included = || d.items.iter().filter(|i| i.include);
    let media = included().filter(|i| matches!(i.source, Source::Media { .. })).count();
    if included().any(|i| i.outside_media(&d.root)) {
        ui.label(muted("Copy puts a copy of a file from outside the vault in the media folder. Link keeps it where it is: nothing is copied, and the file is not synced with the vault."));
    }
    if media > 0 {
        let what = if media == included().count() {
            "Pictures, PDFs and audio files are saved as files in the media folder (no note, no folder or tags)."
        } else {
            "Pictures, PDFs and audio files are saved as files in the media folder; folder and tags are for the notes."
        };
        ui.label(muted(what));
    }
    if let Some(n) = &d.link_into {
        let name = crate::markdown::strip_md_ext(&n.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()).to_string();
        let new = if media == 0 {
            "notes"
        } else if media == included().count() {
            "files"
        } else {
            "notes and files"
        };
        rec("link".into(), crate::clickable::pointer(ui.checkbox(&mut d.link_on, format!("Add links to the new {new} in “{name}”"))));
    }
    crate::theme::prose(ui, muted("Drag messages from your mail program, events from a calendar (also Shale's own), or any files onto the window to add more."));
    d.rects = rects;
    action
}

/// What the dialog says while a job runs before the import: the Word files are converted (IMP-035), or the files of the vault the import may link are
/// read (IMP-101); Import is off meanwhile and Cancel stops the job.
fn working_notice(ui: &mut Ui, d: &ImportDialog) {
    let words = if d.converting.is_some() {
        "Converting the Word files with pandoc… Cancel stops it.".to_string()
    } else if d.proving.is_some() {
        tr("import-prove-running")
    } else {
        return;
    };
    ui.horizontal(|ui| {
        ui.add(egui::Spinner::new().size(14.0));
        ui.label(egui::RichText::new(words).size(12.0).color(theme::palette().muted));
    });
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
}

/// The dialog's footer (NAV-028): the error of the last try and the buttons, below the
/// scrolling content. Call it after [`show`] in the same frame.
pub fn footer(ui: &mut Ui, d: &mut ImportDialog, importers: &[(String, String, Option<String>)], links: &crate::link_row::Links) -> Option<ImportAction> {
    let mut action = None;
    if let Some(e) = &d.error {
        ui.add(egui::Label::new(egui::RichText::new(e).color(theme::palette().link_missing)).wrap());
    }
    let n = d.count();
    let mut rec = |k: &str, r: egui::Response| -> egui::Response {
        d.rects.push((k.to_string(), r.rect));
        r
    };
    ui.horizontal(|ui| {
        let label = if n == 1 { "Import 1 item".to_string() } else { format!("Import {n} items") };
        if rec("import", ui.add_enabled(n > 0 && d.converting.is_none() && d.proving.is_none(), egui::Button::new(egui::RichText::new(label).strong()))).clicked() {
            action = Some(ImportAction::Import);
        }
        if rec("cancel", ui.button("Cancel")).clicked() {
            action = Some(ImportAction::Cancel);
        }
    });
    // the row "More ways to import" (EXT-239, EXT-244): the links of the add-ons, then the importers whose add-on has no link here (EXT-144)
    if !importers.is_empty() || !links.is_empty() {
        ui.label(egui::RichText::new(tr("import-more-ways")).size(12.0).color(theme::palette().muted));
        if let Some(click) = crate::link_row::show(ui, links) {
            action = Some(ImportAction::AddonLink(click));
        }
        if !importers.is_empty() {
            ui.horizontal_wrapped(|ui| {
                for (key, label, off) in importers {
                    // an importer of an add-on that is switched off says so plainly and does not open (EXT-144)
                    let button = ui.add_enabled(off.is_none(), egui::Button::new(label));
                    let button = match off {
                        Some(why) => button.on_disabled_hover_text(why),
                        None => button,
                    };
                    if rec(&format!("importer-{key}"), button).clicked() {
                        d.importer = Some(key.clone());
                    }
                }
            });
        }
    }
    action
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Event as Ev, Modifiers, PointerButton, Pos2, RawInput, Vec2};

    struct H {
        ctx: egui::Context,
        t: f64,
    }
    impl H {
        fn frame(&mut self, events: Vec<Ev>, d: &mut ImportDialog, folders: &[String], tags: &[String]) -> Option<ImportAction> {
            self.t += 0.05;
            let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 1000.0))), time: Some(self.t), events, ..Default::default() };
            let mut res = None;
            let mut out = self.ctx.run_ui(raw, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let body = show(ui, d, folders, tags);
                    res = footer(ui, d, &[], &Default::default()).or(body);
                });
            });
            out.textures_delta.clear();
            res
        }
        fn click(&mut self, key: &str, d: &mut ImportDialog, folders: &[String], tags: &[String]) -> Option<ImportAction> {
            let p = d.rects.iter().find(|r| r.0 == key).unwrap_or_else(|| panic!("no {key}: {:?}", d.rects.iter().map(|r| &r.0).collect::<Vec<_>>())).1.center();
            let b = |pressed| Ev::PointerButton { pos: p, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
            let mut r = self.frame(vec![Ev::PointerMoved(p)], d, folders, tags);
            r = self.frame(vec![b(true)], d, folders, tags).or(r);
            r = self.frame(vec![b(false)], d, folders, tags).or(r);
            self.frame(vec![], d, folders, tags).or(r)
        }
        fn typ(&mut self, key: &str, text: &str, d: &mut ImportDialog, folders: &[String], tags: &[String]) {
            self.click(key, d, folders, tags);
            let end = Ev::Key { key: egui::Key::End, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
            self.frame(vec![end], d, folders, tags);
            self.frame(vec![Ev::Text(text.into())], d, folders, tags);
        }
    }

    // spec: MEDIA-019
    #[test]
    fn a_file_from_outside_has_a_copy_or_link_choice_and_two_or_more_have_one_for_all() {
        use crate::import::MediaData;
        use crate::media::dedup::{Held, Reuse};
use crate::media::intake::Choice;
        use crate::media::Kind;
        let base = test_dir::TestDir::new("dialog-outside");
        let (vault, out) = (base.join("vault"), base.join("outside"));
        std::fs::create_dir_all(&vault).unwrap();
        std::fs::create_dir_all(&out).unwrap();
        for f in ["outside/a.png", "outside/b.mp4", "vault/in.pdf"] {
            std::fs::write(base.join(f), b"x").unwrap();
        }
        let items = vec![
            import::media_item(Kind::Image, "a.png".into(), MediaData::Path(out.join("a.png"))),
            import::media_item(Kind::Video, "b.mp4".into(), MediaData::Path(out.join("b.mp4"))),
            import::media_item(Kind::Pdf, "in.pdf".into(), MediaData::Path(vault.join("in.pdf"))),
            import::media_item(Kind::Image, "web.png".into(), MediaData::Bytes(b"png".to_vec())),
        ];
        let mut d = ImportDialog::new(items, vec![], String::new(), String::new(), None, false);
        d.root = vault.clone();
        let (folders, tags): (Vec<String>, Vec<String>) = (vec![], vec![]);
        let mut h = H { ctx: egui::Context::default(), t: 0.0 };
        h.frame(vec![], &mut d, &folders, &tags);
        h.frame(vec![], &mut d, &folders, &tags);
        let keys = |d: &ImportDialog, prefix: &str| d.rects.iter().map(|r| r.0.clone()).filter(|k| k.starts_with(prefix)).collect::<Vec<_>>();
        assert_eq!(keys(&d, "how:"), ["how:0:copy", "how:0:link", "how:1:copy", "how:1:link"], "only the two files from outside have the choice, not one of the vault or one that was downloaded");
        assert_eq!(keys(&d, "how-all:"), ["how-all:copy", "how-all:link"]);
        let how = |d: &ImportDialog| d.items.iter().map(|i| if let Source::Media { how, .. } = &i.source { *how } else { panic!() }).collect::<Vec<_>>();
        assert_eq!(how(&d), [Choice::Copy; 4], "Copy first");
        // one file
        h.click("how:0:link", &mut d, &folders, &tags);
        assert_eq!(how(&d), [Choice::Link, Choice::Copy, Choice::Copy, Choice::Copy]);
        // a linked file keeps its name: the title is not to be edited; a copy's is
        h.typ("title:0", "x", &mut d, &folders, &tags);
        h.typ("title:1", "x", &mut d, &folders, &tags);
        assert_eq!((d.items[0].title.as_str(), d.items[1].title.as_str()), ("a.png", "b.mp4x"));
        // all of them
        h.click("how-all:link", &mut d, &folders, &tags);
        assert_eq!(how(&d), [Choice::Link, Choice::Link, Choice::Copy, Choice::Copy], "the file of the vault is not touched");
        h.click("how-all:copy", &mut d, &folders, &tags);
        assert_eq!(how(&d)[..2], [Choice::Copy, Choice::Copy]);
        // with one file left there is no choice for all
        h.click("include:1", &mut d, &folders, &tags);
        h.frame(vec![], &mut d, &folders, &tags);
        assert!(keys(&d, "how-all:").is_empty() && keys(&d, "how:1:").len() == 2, "the file is still ticked off, its own choice stays");
    }

    // spec: IMP-001
    #[test]
    fn every_control_of_the_import_dialog() {
        // a second item: dropped text where a program can drop it (Wayland), else a second message
        let mut all = vec![import::eml_item(crate::mail::tests::sample_eml(), None)];
        #[cfg(target_os = "linux")]
        all.extend(import::items_from_drop("text/plain", b"Notiz").0);
        #[cfg(not(target_os = "linux"))]
        all.push(import::eml_item(crate::mail::tests::sample_eml(), None));
        let mut d = ImportDialog::new(all, vec!["“x” is a folder; drop the files inside it instead.".into()], String::new(), String::new(), Some(PathBuf::from("Projekte/Übersicht.md")), false);
        // the folders of the vault: only those below the mail folder are offered once the box is a subfolder of it (IMP-006)
        let folders = vec!["Elsewhere".to_string(), "addons/Mail/Projekte".to_string(), "addons/Mail/Projekte/Neubau B".to_string(), "addons/Mail/Projekte/Neubau B/2026/11".to_string()];
        d.mail_dir = "addons/Mail".into();
        let tags = vec!["neubau-b".to_string(), "status".to_string()];
        let mut h = H { ctx: egui::Context::default(), t: 0.0 };
        h.frame(vec![], &mut d, &folders, &tags);
        assert_eq!(d.count(), 2);
        h.click("include:1", &mut d, &folders, &tags);
        assert_eq!(d.count(), 1, "untick an item");
        assert!(!d.items[0].att_on[0]);
        h.click("att:0:0", &mut d, &folders, &tags);
        assert!(d.items[0].att_on[0], "attachment checkbox");
        h.click("att:0:1", &mut d, &folders, &tags);
        assert!(!d.items[0].att_on[1]);
        h.typ("title:0", " (Kopie)", &mut d, &folders, &tags);
        assert!(d.items[0].title.ends_with("(Kopie)"), "{}", d.items[0].title);
        h.click("folder-combo", &mut d, &folders, &tags);
        assert!(d.mode.is_some(), "only a mail is ticked: the box is a subfolder of the mail folder");
        assert!(!d.rects.iter().any(|r| r.0 == "folder-pick:Elsewhere" || r.0.contains("2026")), "a folder outside the mail folder and the date levels are not offered");
        h.click("folder-pick:Projekte/Neubau B", &mut d, &folders, &tags);
        assert_eq!(d.folder, "Projekte/Neubau B");
        h.typ("tags", "beamer", &mut d, &folders, &tags);
        h.click("tag:status", &mut d, &folders, &tags);
        assert_eq!(import::parse_tags(&d.tags), vec!["beamer", "status"]);
        h.click("tag:status", &mut d, &folders, &tags);
        assert_eq!(import::parse_tags(&d.tags), vec!["beamer"], "clicking a tag again takes it out");
        // people and suggested tags
        d.items[0].people = vec![crate::import::people::Person { name: "Hans Müller".into(), email: "h@x.de".into(), role: crate::import::people::Role::From, existing: None, on: true }];
        d.suggested = vec![("av-technik".into(), vec!["leinwand".into(), "projektor".into()])];
        h.frame(vec![], &mut d, &folders, &tags);
        h.click("person:0:0", &mut d, &folders, &tags);
        assert!(!d.items[0].people[0].on, "a person can be left out");
        h.click("suggest:av-technik", &mut d, &folders, &tags);
        assert_eq!(import::parse_tags(&d.tags), vec!["beamer", "av-technik"], "a suggestion is added with a click");
        h.click("keep", &mut d, &folders, &tags);
        assert!(!d.keep_original);
        h.click("link", &mut d, &folders, &tags);
        assert!(d.link_on);
        h.typ("add-path", "~/x.eml", &mut d, &folders, &tags);
        assert_eq!(h.click("add", &mut d, &folders, &tags), Some(ImportAction::AddPath));
        assert_eq!(h.click("import", &mut d, &folders, &tags), Some(ImportAction::Import));
        assert_eq!(h.click("cancel", &mut d, &folders, &tags), Some(ImportAction::Cancel));
    }

    // spec: IMP-052, IMP-058
    #[test]
    fn the_header_list_box_is_off_and_only_there_for_messages_events_and_posts() {
        let mut d = ImportDialog::new(vec![import::eml_item(crate::mail::tests::sample_eml(), None)], vec![], String::new(), String::new(), None, false);
        let mut h = H { ctx: egui::Context::default(), t: 0.0 };
        h.frame(vec![], &mut d, &[], &[]);
        assert!(!d.header_list, "off at first");
        h.click("header-list", &mut d, &[], &[]);
        assert!(d.header_list);
        h.click("header-list", &mut d, &[], &[]);
        assert!(!d.header_list);
        let mut d = ImportDialog::new(vec![import::markdown_item("Top.md".into(), "# A\n".into())], vec![], String::new(), String::new(), None, false);
        h.frame(vec![], &mut d, &[], &[]);
        assert!(!d.rects.iter().any(|r| r.0 == "header-list"), "nothing to list for a Markdown note");
        let post = crate::social::demo::saved(&crate::social::demo::posts()[0]);
        let mut d = ImportDialog::new(vec![import::social_item(post, "Mastodon", false)], vec![], String::new(), String::new(), None, false);
        h.frame(vec![], &mut d, &[], &[]);
        assert!(d.rects.iter().any(|r| r.0 == "header-list"), "a post has a header list too");
        assert!(!d.rects.iter().any(|r| r.0 == "keep"), "but no original file to keep");
    }

    // spec: IMP-061
    #[test]
    fn the_skip_signatures_box_is_there_for_messages_and_flips_the_signature_attachments() {
        let mut mail = crate::mail::parse(&crate::mail::tests::sample_eml());
        mail.attachments.push(crate::mail::Attachment { name: "smime.p7s".into(), mime: "application/pkcs7-signature".into(), data: vec![1, 2, 3], inline: false, cid: String::new(), kind: crate::mail::AttKind::CryptoSignature });
        let last = mail.attachments.len() - 1;
        let mut d = ImportDialog::new(vec![import::email_item(mail, ("m.eml".into(), vec![]))], vec![], String::new(), String::new(), None, false);
        let mut h = H { ctx: egui::Context::default(), t: 0.0 };
        h.frame(vec![], &mut d, &[], &[]);
        assert!(d.skip_signatures, "on at first");
        assert!(!d.items[0].att_on[last], "the signature starts unticked");
        h.click("skip-signatures", &mut d, &[], &[]);
        assert!(!d.skip_signatures);
        assert!(d.items[0].att_on[last], "off: it is ticked like the others");
        h.click("skip-signatures", &mut d, &[], &[]);
        assert!(!d.items[0].att_on[last]);
        let mut d = ImportDialog::new(vec![import::markdown_item("Top.md".into(), "# A\n".into())], vec![], String::new(), String::new(), None, false);
        h.frame(vec![], &mut d, &[], &[]);
        assert!(!d.rects.iter().any(|r| r.0 == "skip-signatures"), "no signatures in a Markdown note");
    }

    // spec: IMP-066
    #[test]
    fn the_leave_out_quoted_box_is_off_and_only_there_for_messages() {
        let mail = crate::mail::parse(&crate::mail::tests::sample_eml());
        let mut d = ImportDialog::new(vec![import::email_item(mail, ("m.eml".into(), vec![]))], vec![], String::new(), String::new(), None, false);
        let mut h = H { ctx: egui::Context::default(), t: 0.0 };
        h.frame(vec![], &mut d, &[], &[]);
        assert!(!d.leave_out_quoted, "off at first");
        h.click("leave-out-quoted", &mut d, &[], &[]);
        assert!(d.leave_out_quoted);
        let mut d = ImportDialog::new(vec![import::markdown_item("Top.md".into(), "# A\n".into())], vec![], String::new(), String::new(), None, false);
        h.frame(vec![], &mut d, &[], &[]);
        assert!(!d.rects.iter().any(|r| r.0 == "leave-out-quoted"), "no quotes in a Markdown note");
    }

    // spec: IMP-034
    #[test]
    fn the_lift_box_is_there_for_a_markdown_note_without_h1_and_ticked() {
        let items = vec![import::markdown_item("Deep.md".into(), "## A\n### B\n".into()), import::markdown_item("Top.md".into(), "# A\n".into()), import::markdown_item("Plain.md".into(), "text".into())];
        let mut d = ImportDialog::new(items, vec![], String::new(), String::new(), None, false);
        let mut h = H { ctx: egui::Context::default(), t: 0.0 };
        h.frame(vec![], &mut d, &[], &[]);
        assert!(d.rects.iter().any(|r| r.0 == "lift:0"));
        assert!(!d.rects.iter().any(|r| r.0 == "lift:1" || r.0 == "lift:2"), "no box without headings or with a #");
        assert!(matches!(d.items[0].source, Source::Markdown { lift: true, .. }), "ticked");
        h.click("lift:0", &mut d, &[], &[]);
        assert!(matches!(d.items[0].source, Source::Markdown { lift: false, .. }), "a click unticks it");
        h.click("lift:0", &mut d, &[], &[]);
        assert!(matches!(d.items[0].source, Source::Markdown { lift: true, .. }));
    }

    // spec: IMP-035, IMP-038
    #[test]
    fn a_word_item_has_the_lift_and_keep_boxes_and_one_without_pandoc_has_none() {
        let with = import::docx::docx_item(PathBuf::from("/in/Report.docx"), Some(PathBuf::from("/usr/bin/pandoc")));
        let without = import::docx::docx_item(PathBuf::from("/in/Other.docx"), None);
        assert_eq!((with.kind().as_ref(), without.kind().as_ref()), ("Word document", "Files"));
        let mut d = ImportDialog::new(vec![with, without], vec![], String::new(), String::new(), None, false);
        let mut h = H { ctx: egui::Context::default(), t: 0.0 };
        h.frame(vec![], &mut d, &[], &[]);
        assert!(d.rects.iter().any(|r| r.0 == "lift:0") && d.rects.iter().any(|r| r.0 == "keep-docx"));
        assert!(!d.rects.iter().any(|r| r.0 == "lift:1"), "an item without pandoc is only an attachment");
        assert!(d.keep_docx && matches!(d.items[0].source, Source::Docx { lift: true, .. }), "both ticked at first");
        h.click("keep-docx", &mut d, &[], &[]);
        assert!(!d.keep_docx);
        h.click("lift:0", &mut d, &[], &[]);
        assert!(matches!(d.items[0].source, Source::Docx { lift: false, .. }));
        // no Word file with pandoc, no box
        let mut d = ImportDialog::new(vec![import::docx::docx_item(PathBuf::from("/in/Other.docx"), None)], vec![], String::new(), String::new(), None, false);
        h.frame(vec![], &mut d, &[], &[]);
        assert!(!d.rects.iter().any(|r| r.0 == "keep-docx"));
    }

    // spec: IMP-035, JOB-020
    #[test]
    fn the_result_of_the_conversion_job_is_taken_and_a_crash_fails_the_files_waiting_for_it() {
        let ready = |d: &ImportDialog| -> Vec<Option<bool>> { d.items.iter().map(|i| if let Source::Docx { ready, .. } = &i.source { ready.as_ref().map(|r| r.is_ok()) } else { None }).collect() };
        let item = || import::docx::docx_item(PathBuf::from("/in/a.docx"), Some(PathBuf::from("/no/such/pandoc")));
        let mut d = ImportDialog::new(vec![item(), import::markdown_item("n.md".into(), "x".into())], vec![], String::new(), String::new(), None, false);
        assert!(!d.poll_conversion(), "nothing is running");
        // the job runs pandoc, which is not there: the file fails with the words for it
        let work = test_dir::TestDir::new("dialog-conv-never-used");
        assert_eq!(d.start_conversion(work.to_path_buf()), Ok(true));
        let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while !d.poll_conversion() {
            assert!(std::time::Instant::now() < end);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(ready(&d), vec![Some(false), None]);
        assert_eq!(d.start_conversion(std::env::temp_dir()), Ok(false), "what has a result is not run again");
        d.forget_conversions();
        assert_eq!(ready(&d), vec![None, None]);
        // a job that crashed
        d.forget_conversions();
        d.converting = Some(Busy::default().spawn(IMPORT_CONVERT, "x", || -> Vec<Converted> { panic!("boom") }, || {}).unwrap());
        let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while !d.poll_conversion() {
            assert!(std::time::Instant::now() < end);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(matches!(&d.items[0].source, Source::Docx { ready: Some(Err(e)), .. } if e.contains("boom")), "{:?}", d.items[0].source);
    }

    // spec: JOB-010, JOB-020
    #[cfg(unix)]
    #[test]
    fn the_conversion_is_a_task_with_its_text_and_closing_the_dialog_stops_it_and_takes_it_off_the_list() {
        let dir = test_dir::TestDir::new("dialog-conv-task");
        let pandoc = dir.join("pandoc");
        crate::test_exec::write_script(&pandoc, "#!/bin/sh\nsleep 30\n");
        let item = || import::docx::docx_item(PathBuf::from("/in/a.docx"), Some(pandoc.clone()));
        let wait_idle = |busy: &Busy| {
            let end = std::time::Instant::now() + std::time::Duration::from_secs(30);
            while busy.is_running(&IMPORT_CONVERT) {
                assert!(std::time::Instant::now() < end, "the task ends with its job");
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        };
        let busy = Busy::default();
        let mut d = ImportDialog::new(vec![item()], vec![], String::new(), String::new(), None, false).with_busy(&busy);
        assert_eq!(d.start_conversion(dir.join("vault")), Ok(true));
        let listed = busy.info(&IMPORT_CONVERT);
        assert!(listed.as_ref().is_some_and(|t| t.cancellable && t.label == "Converting the Word files with pandoc…"), "{listed:?}");
        // a second dialog waits: the registry refuses a second conversion (JOB-005)
        let mut other = ImportDialog::new(vec![item()], vec![], String::new(), String::new(), None, false).with_busy(&busy);
        assert!(other.start_conversion(dir.join("vault")).unwrap_err().contains("still being converted"));
        assert!(other.converting.is_none());
        // the dialog shows that it works, and Import waits
        let mut h = H { ctx: egui::Context::default(), t: 0.0 };
        h.frame(vec![], &mut d, &[], &[]);
        assert_eq!(h.click("import", &mut d, &[], &[]), None, "Import is off while pandoc works");
        // the list's own Cancel stops the work, and the dialog goes on with the files failed
        assert!(busy.cancel(busy.list()[0].id));
        wait_idle(&busy);
        // the task is off the list a moment before the result is sent (JOB-002): the result is waited for
        let end = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while !d.poll_conversion() {
            assert!(std::time::Instant::now() < end, "the result of the job arrives");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(matches!(&d.items[0].source, Source::Docx { ready: Some(Err(_)), .. }));
        // Cancel or closing the dialog (the same, JOB-010) stops pandoc and the task goes
        d.forget_conversions();
        assert_eq!(d.start_conversion(dir.join("vault")), Ok(true));
        drop(d);
        wait_idle(&busy);
        assert!(busy.list().is_empty());
    }

    // spec: SOC-020
    #[test]
    fn the_replies_option_is_off_by_default_and_only_there_when_there_are_replies() {
        use crate::social::demo;
        let posts = demo::posts();
        let items = vec![import::social_item(demo::saved(&posts[4]), "Mastodon", false), import::social_item(demo::saved(&posts[3]), "Mastodon", false)];
        let mut d = ImportDialog::new(items, vec![], "Social".into(), String::new(), None, false);
        let mut h = H { ctx: egui::Context::default(), t: 0.0 };
        h.frame(vec![], &mut d, &[], &[]);
        assert!(d.rects.iter().any(|r| r.0 == "replies:0"));
        assert!(!d.rects.iter().any(|r| r.0 == "replies:1"), "no replies, no option");
        assert!(matches!(d.items[0].source, Source::Social { replies: false, .. }));
        h.click("replies:0", &mut d, &[], &[]);
        assert!(matches!(d.items[0].source, Source::Social { replies: true, .. }));
        // a remembered "on" applies only to posts that have replies
        assert!(matches!(import::social_item(demo::saved(&posts[3]), "Mastodon", true).source, Source::Social { replies: false, .. }));
    }
}
