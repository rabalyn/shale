//! The "Export to PDF" dialog: for a note or a folder the engine (built-in, or a LaTeX template:
//! TEX-016, BOOK-013), paper
//! size, orientation, margins, text size, what to include, background and scale for drawings,
//! where to save, and whether to open the PDF afterwards.

use crate::busy::Busy;
use crate::clickable::ComboBoxPointer;
use crate::fonts::field::{font_field, FamilyList};
use crate::fonts::resolve::{Role, Values};
use crate::paper::{MAX_PERCENT, MIN_PERCENT};
use crate::pdf::book_dialog::{BookExport, PDF_EXPORT};
use crate::pdf::export::{pages, Background, DrawingFacts, ExportOptions, Paper, Tiles};
use crate::pdf::note_export::NoteExport;
use crate::pdf::tex::dialog::TexExport;
use crate::theme;
use eframe::egui::{self, Rect, Ui};
use std::path::PathBuf;

/// What makes the PDF of a note: the built-in export or a template of a set through LaTeX (TEX-016).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ExportEngine {
    #[default]
    Builtin,
    Latex,
    /// the Typst compiler of the Typst add-on (TYP-004, ADR-0053, ADR-0073); for a note
    Typst,
}

/// Why the engine Typst cannot be used now (EXT-227): the add-on that has it, with the name the note shows, is not installed or is switched off. The window makes it, because the
/// add-ons are its business; the dialog only draws the note and its button.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EngineNote {
    /// the id of the add-on, which the button opens the page of (EXT-235)
    pub addon: String,
    pub name: String,
    /// installed and switched off; else not installed
    pub off: bool,
}

/// The Typst templates of the dialog: the id (`ExportOptions::typst`) and the label (TYP-004).
pub const TYPST_TEMPLATES: [(&str, &str); 3] = [("thesis", "Thesis"), ("pub", "Article"), ("beamer", "Slides")];

/// The dialog of the note of a book (BOOK-030): which book, and whether it exports only the note.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteBook {
    pub book: crate::pdf::book::BookNote,
    /// The box "Only this note" is ticked: the dialog is a note's dialog, else the folder's.
    pub only_note: bool,
}

impl NoteBook {
    /// What the dialog says the export is (BOOK-030): the book with its chapters, or the note alone.
    pub fn says(&self) -> String {
        let (title, n) = (&self.book.title, self.book.chapters);
        let chapters = if n == 1 { "1 chapter".to_string() } else { format!("{n} chapters") };
        if self.only_note {
            format!("This note is the note of the book “{title}”, which has {chapters}. Only this note is exported: clear the box to export the book.")
        } else {
            format!("This note makes its folder a book: the export is the book “{title}” with {chapters}, in the reading order below. Tick the box to export only this note.")
        }
    }
}

pub struct ExportDialog {
    pub rel: PathBuf,
    pub drawing: bool,
    pub name: String,
    pub opts: ExportOptions,
    /// what the pages of a drawing are counted from; none for a note or folder
    pub facts: Option<DrawingFacts>,
    pub path: String,
    pub open_after: bool,
    pub error: Option<String>,
    /// The engine of a note's or a folder's export (a drawing has the built-in one only).
    pub engine: ExportEngine,
    /// The id of the Typst template the engine Typst uses (one of [`TYPST_TEMPLATES`]).
    pub typst_template: &'static str,
    /// The LaTeX choices of a note or a folder; none for a drawing.
    pub tex: Option<Box<TexExport>>,
    /// A folder as one PDF (BOOK-010): its reading order and the job; none for a note or drawing.
    pub book: Option<Box<BookExport>>,
    /// The export of a note or drawing with the built-in writer, while it runs (JOB-017).
    pub note: Option<NoteExport>,
    /// The fonts the export will use for this note and what could not be used (PDF-034, PDF-037);
    /// filled by the window once the font scan is in (JOB-040).
    pub fonts: Option<FontsNote>,
    /// The three font fields (PDF-039): they start with what the note (or a book's top note) says.
    pub font_fields: FontFields,
    /// Since when the export waits for the font scan to finish (PDF-037, ADR-0040 §8); none when it does not.
    pub fonts_wait: Option<std::time::Instant>,
    busy: Busy,
    /// the dialog of a note that makes its folder a book (BOOK-030): it exports the book unless the box "Only this note" is ticked
    pub note_book: Option<NoteBook>,
    /// the box "Only this note" was clicked: the new state, for the window to make the dialog again as the other kind (BOOK-030)
    pub only_note_asked: Option<bool>,
    /// the box "Include the books of their own as parts" was clicked: the new state, for the window to write into the top folder note (BOOK-026, #781)
    pub include_books_asked: Option<bool>,
    /// the install of a template of the catalogue that runs, and what the last one said (TYP-012)
    pub typst_install: Option<TypstInstall>,
    pub typst_install_note: Option<String>,
    /// why the engine Typst cannot be used now: the Typst add-on is not installed or is switched off (EXT-227); the window keeps it up to date
    pub typst_missing: Option<EngineNote>,
    /// the button of the note of a missing add-on was pressed: the window opens the page of this add-on (EXT-187, EXT-235)
    pub open_addon_asked: Option<String>,
    /// the link "Number headings…" of the line about unnumbered headings was clicked: the id of the setting (`settings::registry`) for the window to open Settings at (BOOK-033)
    pub open_setting_asked: Option<&'static str>,
    /// What the note's own `numbered-headings:` says, for the dialog of a single note: it decides the numbering of the note, whatever the setting says
    /// (a book's is not read, BOOK-006); none for a folder, a board and a note that has no such property (BOOK-033)
    pub numbering_property: Option<bool>,
    /// what the dialog says before the export about the book properties of the note or the folder (BOOK-034, BOOK-035); the window fills it
    pub book_warnings: Vec<crate::pdf::book::Warning>,
    /// the button "Make it the folder's note" of a warning was pressed: the note to mark with `folder-note: true` (BOOK-034), for the window to write
    pub folder_note_asked: Option<PathBuf>,
    /// screen rect of every control (used by the UI tests)
    pub rects: Vec<(String, Rect)>,
}

/// The download of the packages of a template of the catalogue, while it runs (TYP-012): the job and the task of the busy registry.
pub struct TypstInstall {
    entry: &'static crate::pdf::typst::packages::Entry,
    rx: std::sync::mpsc::Receiver<Result<Result<(), String>, String>>,
    _task: crate::busy::Task,
}

/// The font fields of the dialog (PDF-039): text, headings and code, in the order of [`Role::ALL`].
#[derive(Clone, Debug, Default)]
pub struct FontFields {
    /// The fields hold what the note says; the window fills them once, when the dialog opens.
    pub loaded: bool,
    pub values: [String; 3],
    /// What an empty field comes to (the template set's or the vault's font, or the default).
    pub hints: [String; 3],
    /// The families the scan found.
    pub list: FamilyList,
    /// The generation of the scan that `list` was made from.
    pub generation: u64,
}

impl FontFields {
    /// The fields' values as the resolver's: an empty field is a missing value.
    pub fn values(&self) -> Values {
        Values::of_fields(&self.values[0], &self.values[1], &self.values[2])
    }

    /// Start the fields with the values of a note.
    pub fn fill(&mut self, note: &Values) {
        for (field, role) in self.values.iter_mut().zip(Role::ALL) {
            *field = note.get(role).unwrap_or_default().to_string();
        }
        self.loaded = true;
    }
}

/// The fonts of a note's export in words, for the dialog (PDF-019).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FontsNote {
    /// What the scan, the engine of the dialog and the fields were when this was made; it is made
    /// again when they change.
    pub stamp: (u64, bool, usize, Values),
    /// "text Garamond (system), code Hack": the roles that the note, the book or the vault set.
    pub line: String,
    pub warnings: Vec<String>,
    /// The system fonts are still being looked up.
    pub pending: bool,
}

impl FontsNote {
    /// What the fonts come to, and why one was not used.
    fn show(&self, ui: &mut Ui, muted: &dyn Fn(&str) -> egui::RichText) {
        if !self.line.is_empty() {
            ui.label(muted(&self.line));
        }
        if self.pending {
            ui.label(muted("Looking up fonts..."));
        }
        for w in &self.warnings {
            crate::theme::problem(ui, w);
        }
    }
}

/// The row *Fonts* (PDF-019, PDF-039): the three fields (text, headings, code) that start with
/// what the note says, and under them the fonts the export will use and the warnings.
fn fonts_row(ui: &mut Ui, fields: &mut FontFields, note: Option<&FontsNote>, muted: &dyn Fn(&str) -> egui::RichText, rec: &mut dyn FnMut(&str, egui::Response) -> egui::Response) {
    ui.label(muted("Fonts"));
    ui.vertical(|ui| {
        egui::Grid::new("export-font-fields").num_columns(2).spacing([8.0, 4.0]).show(ui, |ui| {
            for (n, (role, id)) in Role::ALL.into_iter().zip(["text", "headings", "code"]).enumerate() {
                ui.label(muted(match role {
                    Role::Text => "Text",
                    Role::Sans => "Headings",
                    Role::Mono => "Code",
                }));
                let list = fields.list.clone();
                font_field(ui, id, &mut fields.values[n], &fields.hints[n], &list, rec);
                ui.end_row();
            }
        });
        if let Some(note) = note {
            note.show(ui, muted);
        }
    });
    ui.end_row();
}

#[derive(PartialEq, Eq, Debug)]
pub enum DialogResult {
    Open,
    Export,
    Cancel,
}

impl ExportDialog {
    pub fn new(rel: PathBuf, drawing: bool, name: String, opts: ExportOptions, default_path: PathBuf) -> Self {
        ExportDialog {
            rel,
            drawing,
            name,
            opts,
            facts: None,
            path: default_path.to_string_lossy().into_owned(),
            open_after: false,
            error: None,
            engine: ExportEngine::Builtin,
            typst_template: TYPST_TEMPLATES[0].0,
            tex: None,
            book: None,
            note: None,
            fonts: None,
            font_fields: FontFields::default(),
            fonts_wait: None,
            busy: Busy::default(),
            note_book: None,
            only_note_asked: None,
            include_books_asked: None,
            typst_install: None,
            typst_install_note: None,
            typst_missing: None,
            open_addon_asked: None,
            open_setting_asked: None,
            numbering_property: None,
            book_warnings: Vec::new(),
            folder_note_asked: None,
            rects: vec![],
        }
    }

    /// The drawing cannot be split into the chosen pages, and the dialog says why.
    fn pages_refused(&self) -> bool {
        self.opts.tiled().is_some() && self.facts.as_ref().is_some_and(|facts| pages::said(facts, &self.opts).is_err())
    }

    /// The registry the exports of this dialog are tasks of (the window's; a dialog made without
    /// one has its own).
    pub fn with_busy(mut self, busy: &Busy) -> Self {
        self.busy = busy.clone();
        self
    }

    /// The registry the exports of this dialog are tasks of.
    pub fn busy(&self) -> &Busy {
        &self.busy
    }

    /// Whether the built-in export of a note or drawing runs.
    pub fn note_working(&self) -> bool {
        self.note.is_some()
    }

    /// Stop the export of a note or drawing that is running.
    pub fn cancel_note(&mut self) {
        self.note = None;
    }

    /// A note's dialog with the LaTeX choices, on this engine.
    pub fn with_latex(mut self, tex: TexExport, engine: ExportEngine) -> Self {
        self.tex = Some(Box::new(tex));
        self.engine = engine;
        self
    }

    /// A folder's dialog: the book it makes.
    pub fn with_book(mut self, book: BookExport) -> Self {
        self.book = Some(Box::new(book));
        self
    }

    /// The fonts the fields say (PDF-039); none until the window has filled them, and for a drawing.
    pub fn font_values(&self) -> Option<Values> {
        (self.font_fields.loaded && !self.drawing).then(|| self.font_fields.values())
    }

    /// Whether the engine Typst can be chosen: the export is a note's or a folder's (TYP-004, TYP-005); the book of a
    /// board is not a folder's.
    pub fn typst_offered(&self) -> bool {
        !self.drawing && self.book.as_ref().is_none_or(|b| !b.board)
    }

    /// The Typst templates of this export: a folder is a thesis or an article, slides take a single note (TYP-005); then the templates of the
    /// catalogue (TYP-012), of which a folder gets the ones that are no slides.
    pub fn typst_templates(&self) -> impl Iterator<Item = (&'static str, &'static str)> + '_ {
        let own = TYPST_TEMPLATES.into_iter().filter(|(id, _)| self.book.is_none() || *id != "beamer");
        own.chain(self.catalogue_templates())
    }

    fn catalogue_templates(&self) -> impl Iterator<Item = (&'static str, &'static str)> + '_ {
        crate::pdf::typst::packages::catalogue().iter().filter(|e| self.book.is_none() || e.kind != crate::pdf::typst::packages::EntryKind::Beamer).map(|e| (e.id.as_str(), e.title.as_str()))
    }

    /// The template that is chosen: a folder that had Slides chosen for a note is a thesis.
    fn typst_chosen(&self) -> &'static str {
        if self.book.is_some() && self.typst_template == "beamer" {
            TYPST_TEMPLATES[0].0
        } else {
            self.typst_template
        }
    }

    /// The Typst template to export with, when the engine is Typst (`ExportOptions::typst`).
    pub fn typst(&self) -> Option<&'static str> {
        (self.engine == ExportEngine::Typst && self.typst_offered()).then(|| self.typst_chosen())
    }

    /// The catalogue entry that is chosen, when the template is one (TYP-012).
    pub fn typst_entry(&self) -> Option<&'static crate::pdf::typst::packages::Entry> {
        crate::pdf::typst::packages::find(self.typst_chosen())
    }

    /// Start the download of what the chosen template of the catalogue needs into `store`, from `fetch`; false when it has nothing to
    /// install or one install runs already. `notify` is told when it is over (the window repaints).
    pub fn start_typst_install(&mut self, store: crate::pdf::typst::packages::Store, fetch: std::sync::Arc<dyn crate::pdf::typst::packages::Fetch>, notify: impl FnOnce() + Send + 'static) -> bool {
        let Some(entry) = self.typst_entry() else { return false };
        self.start_install_of(entry, store, fetch, notify)
    }

    /// [`ExportDialog::start_typst_install`] for an entry that is given (the tests have their own).
    pub fn start_install_of(
        &mut self,
        entry: &'static crate::pdf::typst::packages::Entry,
        store: crate::pdf::typst::packages::Store,
        fetch: std::sync::Arc<dyn crate::pdf::typst::packages::Fetch>,
        notify: impl FnOnce() + Send + 'static,
    ) -> bool {
        if self.typst_install.is_some() || store.installed(entry) {
            return false;
        }
        let key = crate::busy::Key::new("typst-template-install").with(&entry.id);
        let Some(mut task) = self.busy.begin(key, format!("Installing the Typst template “{}”…", entry.title)) else { return false };
        let cancel = task.cancellable().flag();
        self.typst_install_note = None;
        let rx = crate::jobs::spawn(move || store.install(entry, &*fetch, &cancel), notify);
        self.typst_install = Some(TypstInstall { entry, rx, _task: task });
        true
    }

    /// Take in the end of the install, once: what it said stays for the dialog to show. True when it ended now.
    pub fn typst_install_tick(&mut self) -> bool {
        let Some(job) = &self.typst_install else { return false };
        let Ok(result) = job.rx.try_recv() else { return false };
        let title = job.entry.title.as_str();
        self.typst_install_note = Some(match result.and_then(|r| r) {
            Ok(()) => format!("“{title}” is installed."),
            Err(e) if e.contains("cancelled") => format!("The install of “{title}” was stopped."),
            Err(e) => format!("“{title}” could not be installed: {e}"),
        });
        self.typst_install = None;
        true
    }

    /// Whether this export goes through LaTeX.
    pub fn latex(&self) -> bool {
        self.engine == ExportEngine::Latex && self.tex.is_some()
    }
}

/// The choices of the engine Typst (TYP-004): the template, the images from the web, where to save, and what Typst does not do.
/// What the dialog of the note of a book says about what it exports, and the box "Only this note" (BOOK-030).
/// What the dialog says before its choices: that the note makes its folder a book (BOOK-030) and that the headings are not numbered (BOOK-033).
fn top_notes(ui: &mut Ui, d: &mut ExportDialog, muted: &dyn Fn(&str) -> egui::RichText, rec: &mut impl FnMut(&str, egui::Response) -> egui::Response) {
    if let Some(nb) = d.note_book.clone() {
        note_book_choice(ui, d, &nb, muted, rec);
    }
    numbering_note(ui, d, muted, rec);
    book_warnings(ui, d, rec);
}

/// A line for every warning about the book properties of the note or the folder; the one about a note that is not its folder's note has the
/// button that marks it as the folder note (BOOK-034, BOOK-035).
fn book_warnings(ui: &mut Ui, d: &mut ExportDialog, rec: &mut impl FnMut(&str, egui::Response) -> egui::Response) {
    for (n, w) in d.book_warnings.clone().iter().enumerate() {
        rec(&format!("book-warning:{n}"), crate::theme::problem(ui, w.text()));
        if let crate::pdf::book::Warning::NotFolderNote { note, .. } = w {
            if rec(&format!("book-warning:{n}:folder-note"), crate::clickable::pointer(ui.button("Make it the folder's note"))).on_hover_text("Adds folder-note: true to the note").clicked() {
                d.folder_note_asked = Some(note.clone());
            }
        }
    }
}

/// The id of the setting "Number headings" in the table of the settings (CFG-042).
pub const NUMBER_HEADINGS_SETTING: &str = "editor.numbered_headings";

/// The line the export shows while its headings are not numbered, and what it comes to in the engine of the dialog (BOOK-033).
pub fn numbering_line(engine: ExportEngine, book: bool, own: bool) -> String {
    let what = match engine {
        ExportEngine::Latex | ExportEngine::Typst if book => " References name the chapter, figures are counted on.",
        ExportEngine::Latex | ExportEngine::Typst => " References name the heading.",
        _ => "",
    };
    if own {
        format!("Headings are not numbered: this note's property numbered-headings is false.{what}")
    } else {
        format!("Headings are not numbered.{what} This starts from the setting Number headings.")
    }
}

/// While the headings are not numbered (the setting of CFG-042 starts every export of a note or a folder), a line says so with a link to the setting (BOOK-033).
fn numbering_note(ui: &mut Ui, d: &mut ExportDialog, muted: &dyn Fn(&str) -> egui::RichText, rec: &mut impl FnMut(&str, egui::Response) -> egui::Response) {
    // a note's own property decides for the note, the setting for everything else
    let own = d.numbering_property.filter(|_| d.book.is_none());
    if d.drawing || own.unwrap_or(d.opts.numbered_headings) {
        return;
    }
    // the line and the link are rows of their own: a link that wraps out of the line's row lies under the line's text, which takes the click
    rec("numbering-note", ui.label(muted(&numbering_line(d.engine, d.book.is_some(), own.is_some()))));
    if own.is_none() && rec("numbering-setting", crate::clickable::pointer(ui.link("Number headings…"))).clicked() {
        d.open_setting_asked = Some(NUMBER_HEADINGS_SETTING);
    }
}

fn note_book_choice(ui: &mut Ui, d: &mut ExportDialog, nb: &NoteBook, muted: &dyn Fn(&str) -> egui::RichText, rec: &mut impl FnMut(&str, egui::Response) -> egui::Response) {
    rec("note-book", ui.label(muted(&nb.says())));
    let mut only = nb.only_note;
    let busy = d.tex.as_ref().is_some_and(|t| t.working()) || d.book.as_ref().is_some_and(|b| b.working()) || d.note_working();
    ui.add_enabled_ui(!busy, |ui| {
        if rec("only-note", crate::clickable::pointer(ui.checkbox(&mut only, "Only this note"))).changed() {
            d.only_note_asked = Some(only);
        }
    });
}

fn typst_choices(ui: &mut Ui, d: &mut ExportDialog, muted: &dyn Fn(&str) -> egui::RichText, rec: &mut impl FnMut(&str, egui::Response) -> egui::Response) {
    engine_note(ui, d, rec);
    egui::Grid::new("export-typst-grid").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
        ui.label(muted("Template"));
        ui.horizontal(|ui| {
            let chosen = d.typst_chosen();
            for (id, label) in d.typst_templates().collect::<Vec<_>>() {
                if rec(&format!("typst:{id}"), ui.selectable_label(chosen == id, label)).clicked() {
                    d.typst_template = id;
                }
            }
        });
        ui.end_row();
        ui.label(muted("Include"));
        rec("web-images", crate::clickable::pointer(ui.checkbox(&mut d.opts.web_images, "Include images from the web"))).on_hover_text("Downloads the images that the note links from the web and prints them. Off: they stay links.");
        ui.end_row();
        ui.label(muted("Save as"));
        path_field(ui, &mut d.path, rec);
        ui.end_row();
    });
    typst_install_row(ui, d, muted, rec);
    // a folder's reading order is the same through Typst (TYP-005), with the books of their own when the box says so (BOOK-026)
    if d.book.as_ref().is_some_and(|b| b.has_nested_books()) {
        let r = rec("include-books", crate::clickable::pointer(ui.checkbox(&mut d.opts.include_books, "Include the books of their own as parts")));
        if r.changed() {
            d.include_books_asked = Some(d.opts.include_books);
        }
    }
    let include_books = d.opts.include_books;
    if let Some(book) = d.book.as_deref_mut() {
        book.show(ui, include_books, rec);
    }
    ui.label(muted(TYPST_LIMITS));
    if d.book.is_some() {
        ui.label(muted(TYPST_BOOK_LIMITS));
    }
    rec("open-after", crate::clickable::pointer(ui.checkbox(&mut d.open_after, "Open the PDF after exporting")));
}

/// The note of the add-on that makes the PDF when it is not installed or is switched off, with the button that opens its page (EXT-227, EXT-187): nothing is installed or
/// switched on without the click, and the export stays off until the add-on is there.
fn engine_note(ui: &mut Ui, d: &mut ExportDialog, rec: &mut impl FnMut(&str, egui::Response) -> egui::Response) {
    let Some(missing) = d.typst_missing.clone() else { return };
    if engine_note_row(ui, &missing, "typst-addon", false, rec) {
        d.open_addon_asked = Some(missing.addon);
    }
}

/// The note of an engine add-on that is missing (`note`) and its button, whose control is recorded as `id`; whether the button was pressed. The words are the ones of EXT-187
/// with the add-on's name: `latex` says that it is the note of the LaTeX add-on, which Typst's words do not fit (EXT-275).
pub fn engine_note_row(ui: &mut Ui, note: &EngineNote, id: &str, latex: bool, rec: &mut dyn FnMut(&str, egui::Response) -> egui::Response) -> bool {
    let args = [("name", note.name.as_str())];
    // (the keys are written out where they are asked for: tests/i18n_keys.rs reads them there)
    let (text, button) = match (note.off, latex) {
        (true, false) => (crate::i18n::tr_args("engine-off-note", &args), crate::i18n::tr_args("engine-off-button", &args)),
        (false, false) => (crate::i18n::tr_args("engine-missing-note", &args), crate::i18n::tr_args("engine-missing-button", &args)),
        (true, true) => (crate::i18n::tr_args("latex-off-note", &args), crate::i18n::tr_args("engine-off-button", &args)),
        (false, true) => (crate::i18n::tr_args("latex-missing-note", &args), crate::i18n::tr_args("engine-missing-button", &args)),
    };
    ui.horizontal_wrapped(|ui| {
        crate::theme::problem(ui, text);
        rec(id, crate::clickable::pointer(ui.button(button))).clicked()
    })
    .inner
}

/// The lines under the template list for a template of the catalogue (TYP-012): what it is, what installing it downloads and the button;
/// nothing for the three templates of Shale, and so nothing while the catalogue has no entry.
fn typst_install_row(ui: &mut Ui, d: &mut ExportDialog, muted: &dyn Fn(&str) -> egui::RichText, rec: &mut impl FnMut(&str, egui::Response) -> egui::Response) {
    d.typst_install_tick();
    let Some(entry) = d.typst_entry() else { return };
    ui.label(muted(&entry.description));
    let store = crate::pdf::typst::packages::default_store();
    if d.typst_install.is_some() {
        ui.horizontal(|ui| {
            ui.add(crate::spinner::Spinner::new());
            ui.label(muted("Downloading from packages.typst.org…"));
        });
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
    } else if !store.installed(entry) {
        let what = format!("Downloads {} package(s) from packages.typst.org (pinned versions, checked by their SHA-256) into Shale's data folder. Licence: {}. Nothing else is fetched.", entry.packages().count(), entry.licence);
        if rec("typst-install", crate::clickable::pointer(ui.button("Install"))).on_hover_text(what).clicked() {
            let ctx = ui.ctx().clone();
            d.start_typst_install(store, std::sync::Arc::new(crate::pdf::typst::packages::Http), move || ctx.request_repaint());
        }
    }
    if let Some(note) = &d.typst_install_note {
        ui.label(muted(note));
    }
}

/// What the engine Typst does not do, shown in its choices (TYP-004).
pub const TYPST_LIMITS: &str = "Typst makes the PDF with the Typst add-on, without TeX. The three templates are Shale's own plain ones: the paper and look of the built-in export are not used. The fonts of the Fonts row are used; without one the text is Libertinus Serif. The lists of abbreviations and of the glossary are printed where a marker line puts them. A formula that Typst cannot read is a warning.";

/// Why Slides are not a template of a folder (TYP-005).
pub const TYPST_SLIDES_ONE_NOTE: &str = "A folder is printed as a thesis or an article: slides take a single note";

/// What Typst makes of a folder, shown in its choices (TYP-005).
pub const TYPST_BOOK_LIMITS: &str = "A folder is one thesis or article: the folder note's properties fill the template, a part and a chapter are headings, front matter has roman page numbers and an appendix letters. A book of its own is a part whose labels are its own, but all books share one bibliography at the end, and a link to another note prints its text.";

/// A size in millimetres without a needless `.0`.
fn trim_mm(v: f32) -> String {
    format!("{:.1}", v).trim_end_matches('0').trim_end_matches('.').to_string()
}

/// The box "Start each # heading on a new page" (PDF-021): on when the note or the dialog has a
/// level, which it then shows (`#` for 1, `##` for 2, …) as a small field to change; ticking it
/// on takes level 1. `enabled` false: shown off and greyed (a kind of document without them).
pub(crate) fn break_before_box(ui: &mut Ui, opts: &mut ExportOptions, enabled: bool, rec: &mut dyn FnMut(&str, egui::Response) -> egui::Response) {
    ui.horizontal(|ui| {
        ui.add_enabled_ui(enabled, |ui| {
            let mut on = enabled && opts.break_before > 0;
            if rec("break-before", crate::clickable::pointer(ui.checkbox(&mut on, "Start each # heading on a new page"))).on_disabled_hover_text("This kind of document has no pages for headings to start").changed() {
                opts.break_before = u8::from(on);
            }
            if on {
                let level = egui::DragValue::new(&mut opts.break_before).range(1..=6).speed(0.05).custom_formatter(|n, _| format!("to {}", "#".repeat(n as usize)));
                rec("break-before-level", ui.add(level)).on_hover_text("The deepest heading level that starts a page: # is 1, ## is 2, …");
            }
        });
    });
}

/// The box "Page break after the table of contents" (PDF-031), on by default: greyed while there is no
/// table of contents (`enabled` false: the box is off or the kind of document has none).
pub(crate) fn toc_break_box(ui: &mut Ui, opts: &mut ExportOptions, enabled: bool, rec: &mut dyn FnMut(&str, egui::Response) -> egui::Response) {
    ui.add_enabled_ui(enabled, |ui| {
        rec("toc-break", crate::clickable::pointer(ui.checkbox(&mut opts.toc_break, "Page break after the table of contents"))).on_disabled_hover_text("There is no table of contents");
    });
}

/// The boxes of the thesis syntax (PDF-032): the lists of figures and of tables after the contents
/// (a marker line in the note puts a list where it stands instead), and the citation style, which
/// takes the place of the note's `citation-style:`.
pub(crate) fn thesis_boxes(ui: &mut Ui, opts: &mut ExportOptions, rec: &mut dyn FnMut(&str, egui::Response) -> egui::Response) {
    rec("list-of-figures", crate::clickable::pointer(ui.checkbox(&mut opts.list_of_figures, "List of figures"))).on_hover_text("After the contents; a line <!-- shale: list-of-figures --> in the note puts it there instead");
    rec("list-of-tables", crate::clickable::pointer(ui.checkbox(&mut opts.list_of_tables, "List of tables"))).on_hover_text("After the contents; a line <!-- shale: list-of-tables --> in the note puts it there instead");
    ui.horizontal(|ui| {
        ui.label("Citation style");
        let shown = opts.citation_style.map_or("From the note", |s| s.name());
        let combo = egui::ComboBox::from_id_salt("citation-style").selected_text(shown).show_pointer(ui, |ui| {
            rec("citation-style:note", crate::clickable::pointer(ui.selectable_value(&mut opts.citation_style, None, "From the note")));
            for style in crate::bibliography::format::Style::ALL {
                rec(&format!("citation-style:{}", style.name()), crate::clickable::pointer(ui.selectable_value(&mut opts.citation_style, Some(style), style.name())));
            }
        });
        rec("citation-style", combo.response);
    });
}

/// The rows that only the export of a drawing has.
fn drawing_rows(ui: &mut Ui, d: &mut ExportDialog, fit: bool, muted: &dyn Fn(&str) -> egui::RichText, rec: &mut dyn FnMut(&str, egui::Response) -> egui::Response) {
    ui.label(muted("Background"));
    ui.horizontal(|ui| {
        for (b, t) in [(Background::White, "White"), (Background::Dark, "Dark"), (Background::None, "Transparent")] {
            if rec(&format!("bg:{t}"), ui.selectable_label(d.opts.background == b, t)).clicked() {
                d.opts.background = b;
            }
        }
    });
    ui.end_row();
    ui.label(muted("Size"));
    size_choices(ui, d, fit, rec);
    ui.end_row();
    page_rows(ui, d, rec);
    ui.label("");
    rec("notices", crate::clickable::pointer(ui.checkbox(&mut d.opts.notices, crate::i18n::tr("export-notices"))));
    ui.end_row();
}

/// How large a drawing is on the paper: on one page, or in pages at a print scale (DRAW-064).
fn size_choices(ui: &mut Ui, d: &mut ExportDialog, fit: bool, rec: &mut dyn FnMut(&str, egui::Response) -> egui::Response) {
    let (din, paged) = (d.opts.sheet().is_some(), d.opts.tiled().is_some());
    ui.horizontal(|ui| {
        ui.add_enabled_ui(!fit, |ui| {
            for (key, fill, label) in [("scale:fill", true, "Fill the page"), ("scale:actual", false, "Actual size")] {
                if rec(key, ui.selectable_label(d.opts.fill_page == fill && !paged, label)).clicked() {
                    d.opts.fill_page = fill;
                    d.opts.tiles = None;
                }
            }
        });
        ui.add_enabled_ui(din, |ui| {
            let choice = ui.selectable_label(paged, crate::i18n::tr("export-pages-at-scale"));
            if rec("scale:pages", choice).on_disabled_hover_text(crate::i18n::tr("export-pages-needs-din")).clicked() {
                d.opts.tiles.get_or_insert(Tiles { percent: 100.0, anchor: None, overlap: false });
            }
        });
    });
}

/// The print scale and the strip for gluing of a drawing in pages, and how many pages come out.
fn page_rows(ui: &mut Ui, d: &mut ExportDialog, rec: &mut dyn FnMut(&str, egui::Response) -> egui::Response) {
    let quiet = |t: String| egui::RichText::new(t).color(theme::palette().muted);
    let din = d.opts.sheet().is_some();
    if let Some(tiles) = d.opts.tiles.as_mut().filter(|_| din) {
        ui.label(quiet(crate::i18n::tr("export-scale")));
        rec("scale-percent", ui.add(egui::DragValue::new(&mut tiles.percent).range(MIN_PERCENT..=MAX_PERCENT).speed(1.0).max_decimals(0).suffix(" %")));
        ui.end_row();
        ui.label("");
        rec("overlap", crate::clickable::pointer(ui.checkbox(&mut tiles.overlap, crate::i18n::tr("export-overlap"))));
        ui.end_row();
    }
    let Some(facts) = &d.facts else { return };
    match pages::said(facts, &d.opts) {
        Ok(said) => {
            ui.label("");
            rec("pages-count", ui.label(quiet(said)));
            ui.end_row();
        }
        Err(why) if d.opts.tiled().is_some() => {
            ui.label("");
            rec("pages-refused", crate::theme::problem(ui, why));
            ui.end_row();
        }
        Err(_) => {}
    }
}

/// The border around a drawing. Pages at a scale have the paper's own 10 mm.
fn drawing_margin(ui: &mut Ui, d: &mut ExportDialog, rec: &mut dyn FnMut(&str, egui::Response) -> egui::Response) {
    ui.add_enabled_ui(d.opts.tiled().is_none(), |ui| {
        let mut all = d.opts.margins_mm[0];
        if rec("margin", ui.add(egui::Slider::new(&mut all, 0.0..=40.0).suffix(" mm").step_by(1.0))).changed() {
            d.opts.margins_mm = [all; 4];
        }
    });
}

/// The boxes of what a drawing and an embed bring with them: the pictures, and the line of the makers below a drawing (SHAPE-113).
pub(crate) fn embed_boxes(ui: &mut Ui, opts: &mut ExportOptions, embeds: &str, rec: &mut dyn FnMut(&str, egui::Response) -> egui::Response) {
    rec("embeds", crate::clickable::pointer(ui.checkbox(&mut opts.embeds, embeds)));
    rec("notices", crate::clickable::pointer(ui.checkbox(&mut opts.notices, crate::i18n::tr("export-notices"))));
}

/// The "Save as" field, with the button that picks the place and name with the file picker (PICK-010).
fn path_field(ui: &mut Ui, path: &mut String, rec: &mut impl FnMut(&str, egui::Response) -> egui::Response) {
    ui.horizontal(|ui| {
        rec("path", ui.add(egui::TextEdit::singleline(path).desired_width(180.0)));
        let browse = crate::file_picker::browse_button(ui, "export-save", "Browse…", |typed| crate::file_picker::save_request("Save the PDF as", typed, crate::file_picker::Filter::new("PDF files", &["pdf"])), path);
        rec("browse", browse);
    });
}

pub fn show(ui: &mut Ui, d: &mut ExportDialog) {
    d.rects.clear();
    let mut rects: Vec<(String, Rect)> = Vec::new();
    let mut rec = |k: &str, r: egui::Response| -> egui::Response {
        rects.push((k.to_string(), r.rect));
        r
    };
    let muted = |t: &str| egui::RichText::new(t).color(theme::palette().muted);
    top_notes(ui, d, &muted, &mut rec);
    if d.tex.is_some() || d.typst_offered() {
        let busy = d.tex.as_ref().is_some_and(|t| t.working()) || d.book.as_ref().is_some_and(|b| b.working()) || d.note_working();
        ui.horizontal(|ui| {
            ui.label(muted("Engine"));
            ui.add_enabled_ui(!busy, |ui| {
                for (e, label, key) in [(ExportEngine::Builtin, "Built-in", "engine:builtin"), (ExportEngine::Latex, "LaTeX template", "engine:latex"), (ExportEngine::Typst, "Typst", "engine:typst")] {
                    let offered = match e {
                        ExportEngine::Latex => d.tex.is_some(),
                        ExportEngine::Typst => d.typst_offered(),
                        ExportEngine::Builtin => true,
                    };
                    if !offered {
                        continue;
                    }
                    if rec(key, ui.selectable_label(d.engine == e, label)).clicked() {
                        d.engine = e;
                    }
                }
            });
        });
    }
    if let (ExportEngine::Latex, Some(tex)) = (d.engine, d.tex.as_deref_mut()) {
        tex.show(ui, &mut d.opts, &mut rec);
        egui::Grid::new("export-save-grid").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
            if !d.drawing {
                fonts_row(ui, &mut d.font_fields, d.fonts.as_ref(), &muted, &mut rec);
            }
            ui.label(muted("Save as"));
            path_field(ui, &mut d.path, &mut rec);
            ui.end_row();
        });
        // a folder's reading order is the same through LaTeX (BOOK-013), with the books of their own when the box says so (BOOK-026)
        let include_books = d.opts.include_books;
        if let Some(book) = d.book.as_deref_mut() {
            book.show(ui, include_books, &mut rec);
        }
        rec("open-after", crate::clickable::pointer(ui.checkbox(&mut d.open_after, "Open the PDF after exporting")));
        d.rects = rects;
        return;
    }
    if d.engine == ExportEngine::Typst && d.typst_offered() {
        typst_choices(ui, d, &muted, &mut rec);
        d.rects = rects;
        return;
    }
    egui::Grid::new("export-grid").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
        ui.label(muted("Paper"));
        let choices: &[Paper] = if d.drawing { &Paper::DRAWING } else { &Paper::NOTE };
        // a note can bring a paper size of its own (`print-paper: 215.9x279.4mm`, PDF-018)
        let custom = d.opts.custom_mm.map(|[w, h]| format!("Custom ({} × {} mm)", trim_mm(w), trim_mm(h)));
        let shown = custom.clone().unwrap_or_else(|| d.opts.paper.label().to_string());
        let combo = egui::ComboBox::from_id_salt("export-paper").width(250.0).selected_text(shown).show_pointer(ui, |ui| {
            if let Some(label) = &custom {
                rec("paper:custom", ui.selectable_label(true, label));
            }
            for p in choices {
                if rec(&format!("paper:{}", p.label()), ui.selectable_label(custom.is_none() && d.opts.paper == *p, p.label())).clicked() {
                    d.opts.paper = *p;
                    d.opts.custom_mm = None;
                }
            }
        });
        rec("paper", combo.response);
        ui.end_row();

        let fit = d.opts.paper == Paper::FitDrawing;
        ui.label(muted("Orientation"));
        ui.horizontal(|ui| {
            ui.add_enabled_ui(!fit, |ui| {
                if rec("portrait", ui.selectable_label(!d.opts.landscape, "Portrait")).clicked() {
                    d.opts.landscape = false;
                }
                if rec("landscape", ui.selectable_label(d.opts.landscape, "Landscape")).clicked() {
                    d.opts.landscape = true;
                }
            });
        });
        ui.end_row();

        ui.label(muted(if fit { "Border" } else { "Margins" }));
        if d.drawing {
            drawing_margin(ui, d, &mut rec);
        } else {
            // top, right, bottom, left (PDF-018)
            ui.horizontal(|ui| {
                for (side, (key, name)) in ["top", "right", "bottom", "left"].iter().zip(["↑", "→", "↓", "←"]).enumerate().map(|(i, (k, n))| (i, (*k, n))) {
                    ui.label(muted(name));
                    rec(&format!("margin:{key}"), ui.add(egui::DragValue::new(&mut d.opts.margins_mm[side]).range(0.0..=100.0).speed(0.5).suffix(" mm")).on_hover_text(key));
                }
            });
        }
        ui.end_row();

        if d.drawing {
            drawing_rows(ui, d, fit, &muted, &mut rec);
        } else {
            ui.label(muted("Text size"));
            rec("font", ui.add(egui::Slider::new(&mut d.opts.font_pt, 4.0..=72.0).suffix(" pt").step_by(0.5)));
            ui.end_row();
            // what the note sets for itself and the export reads from it (PDF-013)
            if let Some(label) = d.opts.text_properties_label().filter(|_| d.book.is_none()) {
                ui.label(muted("From the note"));
                ui.label(muted(&label));
                ui.end_row();
            }
            fonts_row(ui, &mut d.font_fields, d.fonts.as_ref(), &muted, &mut rec);
            ui.label(muted("Include"));
            ui.vertical(|ui| {
                rec("title", crate::clickable::pointer(ui.checkbox(&mut d.opts.title, if d.book.is_some() { "Title page" } else { "The note's name as a title" })));
                rec("toc", crate::clickable::pointer(ui.checkbox(&mut d.opts.toc, "Table of contents")));
                let on = d.opts.toc;
                toc_break_box(ui, &mut d.opts, on, &mut rec);
                if d.book.is_some() {
                    rec("new-page-each", crate::clickable::pointer(ui.checkbox(&mut d.opts.new_page_each, "Each note on a new page")));
                }
                if d.book.as_ref().is_some_and(|b| b.has_nested_books()) {
                    // a folder that is a book of its own (BOOK-026) is left out unless this box prints it as a part, in both engines
                    let r = rec("include-books", crate::clickable::pointer(ui.checkbox(&mut d.opts.include_books, "Include the books of their own as parts (each with its bibliography)")));
                    if r.changed() {
                        d.include_books_asked = Some(d.opts.include_books);
                    }
                }
                if d.book.is_none() {
                    break_before_box(ui, &mut d.opts, true, &mut rec);
                    thesis_boxes(ui, &mut d.opts, &mut rec);
                }
                rec("pagenumbers", crate::clickable::pointer(ui.checkbox(&mut d.opts.page_numbers, "Page numbers")));
                embed_boxes(ui, &mut d.opts, "Embedded pictures, drawings, PDFs, videos and sounds", &mut rec);
                rec("web-images", crate::clickable::pointer(ui.checkbox(&mut d.opts.web_images, "Include images from the web"))).on_hover_text("Downloads the images that the note links from the web and prints them. Off: they stay links.");
                rec("plain-tables", crate::clickable::pointer(ui.checkbox(&mut d.opts.plain_tables, "Export plain text (tables as raw text lines)")));
            });
            ui.end_row();
        }

        ui.label(muted("Save as"));
        path_field(ui, &mut d.path, &mut rec);
        ui.end_row();
    });
    let include_books = d.opts.include_books;
    if let Some(book) = d.book.as_deref_mut() {
        book.show(ui, include_books, &mut rec);
    }
    if d.fonts_wait.is_some() {
        spinner_line(ui, "waiting-for-fonts", muted("Looking up fonts… the export starts then. Cancel stops it."), &mut rec);
    }
    if d.note_working() {
        spinner_line(ui, "working", muted("Exporting to PDF… Cancel stops it."), &mut rec);
    }
    rec("open-after", crate::clickable::pointer(ui.checkbox(&mut d.open_after, "Open the PDF after exporting")));
    d.rects = rects;
}

/// A spinner with a line of text beside it.
fn spinner_line(ui: &mut Ui, key: &str, text: egui::RichText, rec: &mut impl FnMut(&str, egui::Response) -> egui::Response) {
    ui.horizontal(|ui| {
        ui.add(crate::spinner::Spinner::new().size(14.0));
        rec(key, ui.label(text));
    });
}

/// The dialog's footer (NAV-028): the error of the last try, Export and Cancel. Call it after
/// [`show`] in the same frame.
pub fn footer(ui: &mut Ui, d: &mut ExportDialog) -> DialogResult {
    let mut result = DialogResult::Open;
    if let Some(e) = &d.error {
        crate::theme::problem(ui, e);
    }
    // LaTeX needs a TeX, a kind and no export running (TEX-016)
    // the built-in export of a note: none runs, here or in a dialog that was closed while it stopped (JOB-005)
    let note_free = d.latex() || d.book.is_some() || (d.note.is_none() && !d.busy.is_running(&PDF_EXPORT));
    // the engine Typst needs its add-on (EXT-227)
    let engine_ready = d.typst().is_none() || d.typst_missing.is_none();
    let ready = engine_ready && !d.pages_refused() && (!d.latex() || d.tex.as_ref().is_some_and(|t| t.can_export(&d.busy))) && d.book.as_ref().is_none_or(|b| b.can_export()) && note_free && d.fonts_wait.is_none();
    ui.horizontal(|ui| {
        let mut rec = |k: &str, r: egui::Response| -> egui::Response {
            d.rects.push((k.to_string(), r.rect));
            r
        };
        if rec("export", ui.add_enabled(ready, egui::Button::new(egui::RichText::new("Export").strong()))).clicked() {
            result = DialogResult::Export;
        }
        if rec("cancel", ui.button("Cancel")).clicked() {
            result = DialogResult::Cancel;
        }
    });
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Vec2};

    struct H {
        ctx: egui::Context,
        t: f64,
        last: DialogResult,
    }

    impl H {
        fn frame(&mut self, d: &mut ExportDialog, events: Vec<Event>) {
            self.t += 0.05;
            let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 900.0))), time: Some(self.t), events, ..Default::default() };
            let mut res = DialogResult::Open;
            let mut out = self.ctx.run_ui(raw, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    // the content and the footer, as the dialog window shows them together
                    show(ui, d);
                    let r = footer(ui, d);
                    if r != DialogResult::Open {
                        res = r;
                    }
                });
            });
            out.textures_delta.clear();
            if res != DialogResult::Open {
                self.last = res;
            }
        }
        fn click(&mut self, d: &mut ExportDialog, key: &str) {
            let r = d.rects.iter().find(|(k, _)| k == key).map(|r| r.1).unwrap_or_else(|| panic!("no control {key}: {:?}", d.rects.iter().map(|r| &r.0).collect::<Vec<_>>()));
            self.click_at(d, r.center());
        }
        /// Press at `from`, move to `to` in steps and release there: the drag of a handle.
        fn drag(&mut self, d: &mut ExportDialog, from: Pos2, to: Pos2) {
            let b = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
            self.frame(d, vec![Event::PointerMoved(from)]);
            self.frame(d, vec![b(from, true)]);
            for i in 1..=4 {
                self.frame(d, vec![Event::PointerMoved(from + (to - from) * (i as f32 / 4.0))]);
            }
            self.frame(d, vec![b(to, false)]);
            self.frame(d, vec![]);
        }
        fn key(&mut self, d: &mut ExportDialog, key: egui::Key, modifiers: Modifiers) {
            self.frame(d, vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }]);
            self.frame(d, vec![]);
        }
        fn click_at(&mut self, d: &mut ExportDialog, p: Pos2) {
            let b = |pressed| Event::PointerButton { pos: p, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
            self.frame(d, vec![Event::PointerMoved(p)]);
            self.frame(d, vec![b(true)]);
            self.frame(d, vec![b(false)]);
            self.frame(d, vec![]);
        }
    }

    fn setup(drawing: bool) -> (H, ExportDialog) {
        let opts = if drawing { ExportOptions::for_drawing(&crate::drawing::Scene::parse(crate::drawing::SAMPLE_SCENE).unwrap()) } else { ExportOptions::for_note() };
        let mut d = ExportDialog::new(PathBuf::from("x.md"), drawing, "X".into(), opts, PathBuf::from("/tmp/x.pdf"));
        let mut h = H { ctx: egui::Context::default(), t: 0.0, last: DialogResult::Open };
        h.frame(&mut d, vec![]);
        h.frame(&mut d, vec![]);
        (h, d)
    }

    fn has(d: &ExportDialog, key: &str) -> bool {
        d.rects.iter().any(|r| r.0 == key)
    }

    /// The dialog of the sample drawing with what the window gives it, with `wide` one more element that far to the right.
    fn drawing_dialog(wide: Option<f64>) -> (H, ExportDialog) {
        let (mut h, mut d) = setup(true);
        let mut scene = crate::drawing::Scene::parse(crate::drawing::SAMPLE_SCENE).unwrap();
        if let Some(x) = wide {
            let mut far = scene.elements[0].clone();
            far.id = "far".into();
            far.x = x;
            scene.elements.push(far);
        }
        d.facts = Some(DrawingFacts::of(&scene));
        h.frame(&mut d, vec![]);
        h.frame(&mut d, vec![]);
        (h, d)
    }

    // spec: DRAW-064
    #[test]
    fn draw_064_pages_at_a_scale_are_a_choice_of_a_din_paper_and_the_dialog_says_how_many() {
        let (mut h, mut d) = drawing_dialog(None);
        assert!(d.opts.tiles.is_none() && has(&d, "pages-count") && !has(&d, "scale-percent"), "one page unless it is chosen");
        h.click(&mut d, "scale:pages");
        assert!(d.opts.tiles.is_none(), "not on a page that fits the drawing");
        h.click(&mut d, "paper");
        h.click(&mut d, &format!("paper:{}", Paper::A4.label()));
        h.click(&mut d, "scale:pages");
        assert_eq!(d.opts.tiles, Some(Tiles { percent: 100.0, anchor: None, overlap: false }));
        h.frame(&mut d, vec![]);
        assert!(has(&d, "scale-percent") && has(&d, "pages-count"));
        h.click(&mut d, "overlap");
        assert!(d.opts.tiles.is_some_and(|t| t.overlap));
        let margins = d.opts.margins_mm;
        let slider = d.rects.iter().find(|r| r.0 == "margin").unwrap().1;
        h.click_at(&mut d, Pos2::new(slider.min.x + 3.0, slider.center().y));
        assert_eq!(d.opts.margins_mm, margins, "the pages have the paper's margins");
        h.click(&mut d, "scale:fill");
        assert!(d.opts.tiles.is_none() && d.opts.fill_page);
        h.click(&mut d, "paper");
        for p in [Paper::A2, Paper::A1, Paper::A0] {
            assert!(has(&d, &format!("paper:{}", p.label())), "{p:?} is offered");
        }
    }

    // spec: DRAW-064
    #[test]
    fn draw_064_with_too_many_pages_the_dialog_says_so_and_export_is_off() {
        let (mut h, mut d) = drawing_dialog(Some(200_000.0));
        h.click(&mut d, "paper");
        h.click(&mut d, &format!("paper:{}", Paper::A4.label()));
        h.click(&mut d, "scale:pages");
        h.frame(&mut d, vec![]);
        h.frame(&mut d, vec![]);
        assert!(has(&d, "pages-refused") && !has(&d, "pages-count"));
        h.last = DialogResult::Open;
        h.click(&mut d, "export");
        assert_eq!(h.last, DialogResult::Open, "Export is off");
    }

    // spec: DRAW-075
    #[test]
    fn draw_075_the_dialog_counts_the_pages_again_only_when_something_changes() {
        let (mut h, mut d) = drawing_dialog(None);
        d.opts.paper = Paper::A4;
        d.opts.tiles = Some(Tiles { percent: 100.0, anchor: None, overlap: false });
        h.frame(&mut d, vec![]);
        let counted = |d: &ExportDialog| d.facts.as_ref().map(DrawingFacts::times_counted);
        let before = counted(&d);
        for _ in 0..5 {
            h.frame(&mut d, vec![]);
        }
        assert!(has(&d, "pages-count") && counted(&d) == before, "{before:?} {:?}", counted(&d));
        d.opts.tiles = Some(Tiles { percent: 200.0, anchor: None, overlap: false });
        h.frame(&mut d, vec![]);
        h.frame(&mut d, vec![]);
        assert_eq!(counted(&d), before.map(|n| n + 1));
    }

    /// Tab until the focused control is the one recorded as `key`.
    fn tab_to(h: &mut H, d: &mut ExportDialog, key: &str) {
        for _ in 0..80 {
            h.key(d, egui::Key::Tab, Modifiers::NONE);
            let focused = h.ctx.memory(|m| m.focused()).and_then(|id| h.ctx.read_response(id)).map(|r| r.rect);
            let wanted = d.rects.iter().find(|r| r.0 == key).map(|r| r.1);
            if focused.zip(wanted).is_some_and(|(at, wanted)| wanted.expand(1.0).contains(at.center())) {
                return;
            }
        }
        panic!("Tab does not reach {key}");
    }

    // spec: DRAW-064, UX-002
    #[test]
    fn draw_064_pages_at_a_scale_work_with_the_keyboard_alone() {
        let (mut h, mut d) = drawing_dialog(None);
        d.opts.paper = Paper::A4;
        h.frame(&mut d, vec![]);
        tab_to(&mut h, &mut d, "scale:pages");
        h.key(&mut d, egui::Key::Space, Modifiers::NONE);
        assert!(d.opts.tiles.is_some(), "chosen with Space");
        h.frame(&mut d, vec![]);
        tab_to(&mut h, &mut d, "scale-percent");
        h.key(&mut d, egui::Key::ArrowUp, Modifiers::NONE);
        assert_eq!(d.opts.tiles.map(|t| t.percent), Some(101.0));
        tab_to(&mut h, &mut d, "overlap");
        h.key(&mut d, egui::Key::Space, Modifiers::NONE);
        assert!(d.opts.tiles.is_some_and(|t| t.overlap));
    }

    // spec: TYP-004
    #[test]
    fn typ_004_the_engine_typst_is_offered_for_a_note_only_and_shows_its_template_and_its_limits() {
        let (mut h, mut d) = setup(false);
        assert!(d.rects.iter().any(|r| r.0 == "engine:typst"), "a note's dialog offers Typst");
        assert_eq!(d.typst(), None, "the built-in engine until the person chooses otherwise");
        h.click(&mut d, "engine:typst");
        assert_eq!((d.engine, d.typst()), (ExportEngine::Typst, Some("thesis")));
        for id in ["typst:thesis", "typst:pub", "typst:beamer", "web-images", "open-after"] {
            assert!(d.rects.iter().any(|r| r.0 == id), "{id}: {:?}", d.rects.iter().map(|r| &r.0).collect::<Vec<_>>());
        }
        assert!(d.rects.iter().all(|r| r.0 != "paper"), "the paper of the built-in export is not a choice of Typst");
        h.click(&mut d, "typst:pub");
        assert_eq!(d.typst(), Some("pub"));
        h.click(&mut d, "web-images");
        assert!(d.opts.web_images);
        h.click(&mut d, "export");
        assert_eq!(h.last, DialogResult::Export, "Export is on");
        h.click(&mut d, "engine:builtin");
        assert_eq!(d.typst(), None);
        // a drawing has the built-in engine only
        let (_, drawing) = setup(true);
        assert!(!drawing.typst_offered() && !drawing.rects.iter().any(|r| r.0 == "engine:typst"));
    }

    // spec: BOOK-033
    #[test]
    fn book_033_the_line_about_unnumbered_headings_and_its_link_show_only_with_numbering_off() {
        let (mut h, mut d) = setup(false);
        assert!(d.opts.numbered_headings && d.rects.iter().all(|r| r.0 != "numbering-note" && r.0 != "numbering-setting"), "numbered: no line");
        d.opts.numbered_headings = false;
        h.frame(&mut d, vec![]);
        h.frame(&mut d, vec![]);
        for id in ["numbering-note", "numbering-setting"] {
            assert!(d.rects.iter().any(|r| r.0 == id), "{id}: {:?}", d.rects.iter().map(|r| &r.0).collect::<Vec<_>>());
        }
        assert!(d.open_setting_asked.is_none());
        h.click(&mut d, "numbering-setting");
        assert_eq!(d.open_setting_asked.take(), Some("editor.numbered_headings"), "the window is told to open Settings at the setting");
        assert!(crate::settings::registry::entry(NUMBER_HEADINGS_SETTING).is_some(), "the id is a row of the table");
        // the words follow the engine
        assert!(numbering_line(ExportEngine::Latex, true, false).contains("References name the chapter, figures are counted on."));
        assert!(!numbering_line(ExportEngine::Builtin, false, false).contains("References"));
        assert!(numbering_line(ExportEngine::Builtin, false, false).contains("starts from the setting Number headings"));
        // the note's own property is the other source: it says so and has no link to the setting; it also beats a setting that is off
        let (mut h, mut d) = setup(false);
        d.numbering_property = Some(false);
        h.frame(&mut d, vec![]);
        h.frame(&mut d, vec![]);
        assert!(d.rects.iter().any(|r| r.0 == "numbering-note") && d.rects.iter().all(|r| r.0 != "numbering-setting"), "the line, no link: {:?}", d.rects.iter().map(|r| &r.0).collect::<Vec<_>>());
        assert!(numbering_line(ExportEngine::Latex, false, true).contains("this note's property numbered-headings is false"));
        let (mut h, mut d) = setup(false);
        d.opts.numbered_headings = false;
        d.numbering_property = Some(true);
        h.frame(&mut d, vec![]);
        h.frame(&mut d, vec![]);
        assert!(d.rects.iter().all(|r| r.0 != "numbering-note"), "the note numbers its headings whatever the setting says");
        // a drawing has no headings
        let (_, drawing) = setup(true);
        assert!(drawing.rects.iter().all(|r| r.0 != "numbering-note"));
    }

    // spec: EXT-227
    #[test]
    fn ext_227_the_typst_engine_without_the_add_on_shows_a_note_and_a_button_that_opens_the_install_and_export_stays_off() {
        let (mut h, mut d) = setup(false);
        h.click(&mut d, "engine:typst");
        assert!(d.rects.iter().all(|r| r.0 != "typst-addon"), "no note while the add-on is there");
        d.typst_missing = Some(EngineNote { addon: "typst".into(), name: "Typst".into(), off: false });
        h.frame(&mut d, vec![]);
        h.frame(&mut d, vec![]);
        assert!(d.rects.iter().any(|r| r.0 == "typst-addon"), "the button of the note: {:?}", d.rects.iter().map(|r| &r.0).collect::<Vec<_>>());
        // Export is off without the add-on, and nothing else of the dialog changed
        h.last = DialogResult::Open;
        h.click(&mut d, "export");
        assert_eq!(h.last, DialogResult::Open, "a click on the disabled Export does nothing");
        assert!(d.open_addon_asked.is_none() && d.typst() == Some("thesis"), "the choices stay");
        h.click(&mut d, "typst-addon");
        assert_eq!(d.open_addon_asked.take().as_deref(), Some("typst"), "the window is told to open the page of the add-on");
        // an add-on that is installed and switched off: the same button, its page
        d.typst_missing = Some(EngineNote { addon: "typst".into(), name: "Typst".into(), off: true });
        h.frame(&mut d, vec![]);
        h.click(&mut d, "typst-addon");
        assert_eq!(d.open_addon_asked.take().as_deref(), Some("typst"));
        // the other engines are not affected
        h.click(&mut d, "engine:builtin");
        assert!(d.rects.iter().all(|r| r.0 != "typst-addon"));
        h.click(&mut d, "export");
        assert_eq!(h.last, DialogResult::Export, "the built-in export does not need the add-on");
    }

    // spec: PDF-001, PDF-008, EDIT-024, PDF-019
    #[test]
    fn note_dialog_controls() {
        let (mut h, mut d) = setup(false);
        for p in [Paper::Letter, Paper::A5, Paper::A3, Paper::Legal, Paper::A4] {
            h.click(&mut d, "paper");
            h.click(&mut d, &format!("paper:{}", p.label()));
            assert_eq!(d.opts.paper, p, "paper {p:?}");
        }
        h.click(&mut d, "landscape");
        assert!(d.opts.landscape);
        // the line of the makers (SHAPE-113) is on, and can be turned off
        assert!(d.opts.notices);
        h.click(&mut d, "notices");
        assert!(!d.opts.notices);
        h.click(&mut d, "portrait");
        assert!(!d.opts.landscape);
        for side in ["top", "right", "bottom", "left"] {
            assert!(d.rects.iter().any(|r| r.0 == format!("margin:{side}")), "a margin field for the {side}");
        }
        let f = d.rects.iter().find(|r| r.0 == "font").unwrap().1;
        h.click_at(&mut d, Pos2::new(f.min.x + 3.0, f.center().y));
        assert!(d.opts.font_pt < 9.0, "text size slider: {}", d.opts.font_pt);
        assert!(!d.opts.plain_tables, "tables are a grid unless asked otherwise");
        // EDIT-186: the box "Include images from the web" is off until it is ticked
        assert!(!d.opts.web_images);
        assert!(d.opts.toc, "a note gets a table of contents unless asked otherwise (PDF-008)");
        for (key, get) in [("title", 0), ("pagenumbers", 1), ("embeds", 2), ("plain-tables", 3), ("toc", 4), ("web-images", 5)] {
            let before = [d.opts.title, d.opts.page_numbers, d.opts.embeds, d.opts.plain_tables, d.opts.toc, d.opts.web_images][get];
            h.click(&mut d, key);
            assert_ne!([d.opts.title, d.opts.page_numbers, d.opts.embeds, d.opts.plain_tables, d.opts.toc, d.opts.web_images][get], before, "checkbox {key}");
        }
        h.click(&mut d, "open-after");
        assert!(d.open_after);
        h.click(&mut d, "export");
        assert_eq!(h.last, DialogResult::Export);
        h.click(&mut d, "cancel");
        assert_eq!(h.last, DialogResult::Cancel);
    }

    // spec: PDF-001
    #[test]
    fn drawing_dialog_controls() {
        let (mut h, mut d) = setup(true);
        assert!(!d.opts.toc, "a drawing has no contents (PDF-008)");
        assert_eq!(d.opts.paper, Paper::FitDrawing);
        for (key, b) in [("bg:Dark", Background::Dark), ("bg:Transparent", Background::None), ("bg:White", Background::White)] {
            h.click(&mut d, key);
            assert_eq!(d.opts.background, b, "{key}");
        }
        h.click(&mut d, "paper");
        h.click(&mut d, &format!("paper:{}", Paper::A4.label()));
        assert_eq!(d.opts.paper, Paper::A4);
        h.click(&mut d, "scale:actual");
        assert!(!d.opts.fill_page);
        h.click(&mut d, "scale:fill");
        assert!(d.opts.fill_page);
        h.click(&mut d, "portrait");
        assert!(!d.opts.landscape);
        h.click(&mut d, "landscape");
        assert!(d.opts.landscape);
        let m = d.rects.iter().find(|r| r.0 == "margin").unwrap().1;
        h.click_at(&mut d, Pos2::new(m.min.x + 3.0, m.center().y));
        assert!(d.opts.margins_mm.iter().all(|m| *m < 5.0), "border slider: {:?}", d.opts.margins_mm);
        h.click(&mut d, "export");
        assert_eq!(h.last, DialogResult::Export);
    }

    // spec: PDF-018, PDF-019, PDF-024
    #[test]
    fn the_dialog_shows_the_notes_paper_margins_size_and_contents_and_what_the_note_sets_for_itself_pdf_019() {
        let text = "---\nprint-paper: 215.9x279.4mm\nprint-margins: 25.4 20 25.4 20\nprint-font-size: 12\nprint-toc: false\nprint-font: serif\nprint-align: justify\nprint-line-spacing: 1.15\n---\nx";
        let opts = ExportOptions::for_note().with_note_properties(text);
        let mut d = ExportDialog::new(PathBuf::from("x.md"), false, "X".into(), opts, PathBuf::from("/tmp/x.pdf"));
        let mut h = H { ctx: egui::Context::default(), t: 0.0, last: DialogResult::Open };
        h.frame(&mut d, vec![]);
        h.frame(&mut d, vec![]);
        assert!(!d.opts.toc && d.opts.font_pt == 12.0 && d.opts.margins_mm == [25.4, 20.0, 25.4, 20.0]);
        assert_eq!(d.opts.custom_mm, Some([215.9, 279.4]));
        // the custom paper is a choice of the list, and any other paper takes its place
        h.click(&mut d, "paper");
        assert!(d.rects.iter().any(|r| r.0 == "paper:custom"), "the custom size is listed");
        h.click(&mut d, &format!("paper:{}", Paper::A5.label()));
        assert_eq!((d.opts.paper, d.opts.custom_mm), (Paper::A5, None));
        assert_eq!(d.opts.text_properties_label().as_deref(), Some("paper look, justified, line spacing 1.15"));
    }

    // spec: PDF-039
    #[test]
    fn pdf_039_the_dialog_has_three_font_fields_with_a_list_of_the_families_that_narrows_as_one_types() {
        let has = |d: &ExportDialog, key: &str| d.rects.iter().any(|r| r.0 == key);
        let (mut h, mut d) = setup(false);
        for key in ["font:text", "font:headings", "font:code", "font:text:list"] {
            assert!(has(&d, key), "{key}");
        }
        d.font_fields.list = FamilyList { names: std::sync::Arc::new(vec!["Alpha Sans".into(), "Beta Mono".into(), "Gamma Serif".into(), "Gamma Sans".into()]), pending: false };
        h.frame(&mut d, vec![]);
        // the list offers every family, and a pick fills the field it belongs to
        h.click(&mut d, "font:code:list");
        for name in ["Alpha Sans", "Beta Mono", "Gamma Serif", "Gamma Sans"] {
            assert!(has(&d, &format!("font:code:pick:{name}")), "{name} is offered");
        }
        h.click(&mut d, "font:code:pick:Beta Mono");
        assert_eq!(d.font_fields.values, ["", "", "Beta Mono"]);
        assert_eq!(d.font_fields.values(), Values { text: None, sans: None, mono: Some("Beta Mono".into()) }, "an empty field is a missing value");
        // what is typed narrows the list (ignoring case and spaces), and a typed name stays as it is
        d.font_fields.values[1] = "gamma s".into();
        h.frame(&mut d, vec![]);
        h.click(&mut d, "font:headings:list");
        assert!(has(&d, "font:headings:pick:Gamma Serif") && has(&d, "font:headings:pick:Gamma Sans"));
        assert!(!has(&d, "font:headings:pick:Alpha Sans"), "a family that does not fit is not offered");
        h.click(&mut d, "font:headings:pick:Gamma Sans");
        assert_eq!(d.font_fields.values[1], "Gamma Sans");
        d.font_fields.values[0] = "My Own Name".into();
        h.frame(&mut d, vec![]);
        assert_eq!(d.font_values(), None, "the window has not filled the fields yet");
        d.font_fields.loaded = true;
        assert_eq!(d.font_values().and_then(|v| v.text), Some("My Own Name".into()), "any typed name is a value");
        // a drawing has no fonts to choose
        let (_, d) = setup(true);
        assert!(!has(&d, "font:text") && d.font_values().is_none());
    }

    // spec: PDF-021
    #[test]
    fn the_dialog_has_a_box_for_starting_headings_on_new_pages_filled_from_the_note_pdf_021() {
        let has = |d: &ExportDialog, key: &str| d.rects.iter().any(|r| r.0 == key);
        // a note without the property: off, no level shown; ticking it takes level 1
        let (mut h, mut d) = setup(false);
        assert_eq!(d.opts.break_before, 0);
        assert!(has(&d, "break-before") && !has(&d, "break-before-level"));
        h.click(&mut d, "break-before");
        assert_eq!(d.opts.break_before, 1);
        assert!(has(&d, "break-before-level"), "the level can be changed once it is on");
        h.click(&mut d, "break-before");
        assert_eq!(d.opts.break_before, 0);
        // a note that says 2: the box is on with the level it says
        let opts = ExportOptions::for_note().with_note_properties("---\nprint-break-before: 2\n---\nx");
        let mut d = ExportDialog::new(PathBuf::from("x.md"), false, "X".into(), opts, PathBuf::from("/tmp/x.pdf"));
        let mut h = H { ctx: egui::Context::default(), t: 0.0, last: DialogResult::Open };
        h.frame(&mut d, vec![]);
        h.frame(&mut d, vec![]);
        assert_eq!(d.opts.break_before, 2);
        assert!(has(&d, "break-before-level"));
        h.click(&mut d, "break-before");
        assert_eq!(d.opts.break_before, 0, "unticked: none");
        // a drawing has no headings, a folder as a book has its own page rules (BOOK-005)
        let (_, d) = setup(true);
        assert!(!has(&d, "break-before"));
    }

    // spec: PDF-032
    #[test]
    fn pdf_032_the_dialog_has_boxes_for_the_lists_of_figures_and_tables_and_a_citation_style() {
        let has = |d: &ExportDialog, key: &str| d.rects.iter().any(|r| r.0 == key);
        let (mut h, mut d) = setup(false);
        assert!(has(&d, "list-of-figures") && has(&d, "list-of-tables") && has(&d, "citation-style"));
        assert!(!d.opts.list_of_figures && !d.opts.list_of_tables && d.opts.citation_style.is_none(), "off, and the note's style, by default");
        h.click(&mut d, "list-of-figures");
        h.click(&mut d, "list-of-tables");
        assert!(d.opts.list_of_figures && d.opts.list_of_tables);
        h.click(&mut d, "list-of-figures");
        assert!(!d.opts.list_of_figures);
        h.click(&mut d, "citation-style");
        h.click(&mut d, "citation-style:numeric");
        assert_eq!(d.opts.citation_style, Some(crate::bibliography::format::Style::Numeric));
        // a drawing has no thesis, and a folder as a book has them in a later phase
        let (_, d) = setup(true);
        assert!(!has(&d, "list-of-figures") && !has(&d, "citation-style"));
    }

    // spec: PDF-031
    #[test]
    fn the_dialog_has_a_box_for_the_page_break_after_the_table_of_contents_filled_from_the_note_pdf_031() {
        let (mut h, mut d) = setup(false);
        assert!(d.rects.iter().any(|r| r.0 == "toc-break") && d.opts.toc_break, "there, and on by default");
        h.click(&mut d, "toc-break");
        assert!(!d.opts.toc_break);
        h.click(&mut d, "toc-break");
        assert!(d.opts.toc_break);
        // the box belongs to the contents: with those off it is greyed and a click changes nothing
        h.click(&mut d, "toc");
        h.click(&mut d, "toc-break");
        assert!(!d.opts.toc && d.opts.toc_break);
        // a note that says no: the dialog opens with the box off
        let opts = ExportOptions::for_note().with_note_properties("---\nprint-toc-page-break: false\n---\nx");
        let mut d = ExportDialog::new(PathBuf::from("x.md"), false, "X".into(), opts, PathBuf::from("/tmp/x.pdf"));
        let mut h = H { ctx: egui::Context::default(), t: 0.0, last: DialogResult::Open };
        h.frame(&mut d, vec![]);
        h.frame(&mut d, vec![]);
        assert!(!d.opts.toc_break);
        // a drawing has no contents and so no such box
        let (_, d) = setup(true);
        assert!(!d.rects.iter().any(|r| r.0 == "toc-break"));
    }

    // spec: TYP-005, BOOK-028
    #[test]
    fn typ_005_the_dialog_of_a_folder_offers_typst_as_a_thesis_or_an_article_and_shows_its_reading_order() {
        let dir = test_dir::TestDir::new("dialog-typst-folder");
        for (name, text) in [("G/index.md", "x\n"), ("G/a.md", "# a\n\ntext\n"), ("G/Thesis/Thesis.md", "---\nbibliography: refs.bib\n---\nx\n"), ("G/Thesis/b.md", "# b\n"), ("G/Thesis/refs.bib", "@book{a, title = {A}}\n")] {
            std::fs::create_dir_all(dir.join(name).parent().unwrap()).unwrap();
            std::fs::write(dir.join(name), text).unwrap();
        }
        let vault = crate::vault::Vault::open(&dir).unwrap();
        let busy = Busy::default();
        let has = |d: &ExportDialog, key: &str| d.rects.iter().any(|r| r.0 == key);
        let mut d = ExportDialog::new(PathBuf::from("G"), false, "G".into(), ExportOptions::for_note(), PathBuf::from("/tmp/g.pdf")).with_book(BookExport::new(&vault, std::path::Path::new("G"), &busy));
        let mut h = H { ctx: egui::Context::default(), t: 0.0, last: DialogResult::Open };
        h.frame(&mut d, vec![]);
        h.frame(&mut d, vec![]);
        assert!(has(&d, "engine:typst") && d.typst().is_none(), "offered, not chosen");
        h.click(&mut d, "engine:typst");
        assert_eq!(d.typst(), Some("thesis"));
        for id in ["typst:thesis", "typst:pub", "order", "include-books", "web-images", "open-after", "export"] {
            assert!(has(&d, id), "{id}: {:?}", d.rects.iter().map(|r| &r.0).collect::<Vec<_>>());
        }
        assert!(!has(&d, "typst:beamer"), "slides take a single note");
        // Slides chosen for a note before are a thesis for a folder
        d.typst_template = "beamer";
        assert_eq!(d.typst(), Some("thesis"));
        h.click(&mut d, "typst:pub");
        assert_eq!(d.typst(), Some("pub"));
        // the book of a board is not a folder's
        let board = ExportDialog::new(PathBuf::from("Map.md"), false, "Map".into(), ExportOptions::for_note(), PathBuf::from("/tmp/m.pdf")).with_book(BookExport::for_board(&vault, std::path::Path::new("Map.md"), &busy));
        assert!(!board.typst_offered());
    }

    // spec: BOOK-026, BOOK-027
    #[test]
    fn book_026_the_include_box_is_in_the_dialog_of_a_folder_with_a_book_of_its_own_and_prints_it() {
        let dir = test_dir::TestDir::new("dialog-include-books");
        for (name, text) in [
            ("G/index.md", "---\norder: [Thesis]\n---\nx\n"),
            ("G/x.md", "# x\n"),
            ("G/Thesis/Thesis.md", "---\nbibliography: refs.bib\n---\nx\n"),
            ("G/Thesis/a.md", "# a\n\ntext\n"),
            ("G/Thesis/refs.bib", "@book{a, title = {A}}\n"),
            ("P/P.md", "x\n"),
            ("P/b.md", "# b\n"),
        ] {
            std::fs::create_dir_all(dir.join(name).parent().unwrap()).unwrap();
            std::fs::write(dir.join(name), text).unwrap();
        }
        let vault = crate::vault::Vault::open(&dir).unwrap();
        let busy = Busy::default();
        let has = |d: &ExportDialog, key: &str| d.rects.iter().any(|r| r.0 == key);
        let mut d = ExportDialog::new(PathBuf::from("G"), false, "G".into(), ExportOptions::for_note(), PathBuf::from("/tmp/g.pdf")).with_book(BookExport::new(&vault, std::path::Path::new("G"), &busy));
        let mut h = H { ctx: egui::Context::default(), t: 0.0, last: DialogResult::Open };
        h.frame(&mut d, vec![]);
        h.frame(&mut d, vec![]);
        assert!(d.book.as_ref().unwrap().has_nested_books(), "{:?}", d.book.as_ref().unwrap().plan.as_ref().map(|p| p.lines()));
        assert!(has(&d, "include-books") && !d.opts.include_books, "there, and off: the book of its own is left out: {:?}", d.rects.iter().map(|r| &r.0).collect::<Vec<_>>());
        assert!(d.book.as_ref().unwrap().has_nested_books());
        assert_eq!(d.include_books_asked, None);
        h.click(&mut d, "include-books");
        assert!(d.opts.include_books);
        assert_eq!(d.include_books_asked.take(), Some(true), "the window is told, to write it into the folder note (#781)");
        h.click(&mut d, "include-books");
        assert!(!d.opts.include_books);
        assert_eq!(d.include_books_asked.take(), Some(false));
        // a folder with no book of its own in it has no such box
        let mut d = ExportDialog::new(PathBuf::from("P"), false, "P".into(), ExportOptions::for_note(), PathBuf::from("/tmp/p.pdf")).with_book(BookExport::new(&vault, std::path::Path::new("P"), &busy));
        h.frame(&mut d, vec![]);
        h.frame(&mut d, vec![]);
        assert!(!has(&d, "include-books"));
    }

    /// The dialog of the folder `dir` of the vault, with its warnings as the window makes them.
    fn folder_dialog(vault: &crate::vault::Vault, dir: &str, busy: &Busy) -> ExportDialog {
        let mut d = ExportDialog::new(PathBuf::from(dir), false, dir.into(), ExportOptions::for_note(), PathBuf::from("/tmp/g.pdf")).with_book(BookExport::new(vault, std::path::Path::new(dir), busy));
        d.book_warnings = crate::pdf::book::warnings(vault, std::path::Path::new(dir), None);
        d
    }

    fn write_files(tag: &str, files: &[(&str, &str)]) -> test_dir::TestDir {
        let dir = test_dir::TestDir::new(tag);
        for (name, text) in files {
            std::fs::create_dir_all(dir.join(name).parent().unwrap()).unwrap();
            std::fs::write(dir.join(name), text).unwrap();
        }
        dir
    }

    // spec: BOOK-034, BOOK-035
    #[test]
    fn book_034_the_dialog_has_a_line_for_a_note_that_is_not_its_folders_note_with_a_button_and_one_for_a_missing_bibliography() {
        let note = "261213_Abschlussarbeit (HsH).md";
        let dir = write_files(
            "dialog-folder-note",
            &[
                ("T/261213_Abschlussarbeit (HsH).md", "---\norder: [01 Einleitung]\n---\nx\n"),
                ("T/01 Einleitung.md", "# a\n"),
                ("U/U.md", "---\nbibliography: refs.bib\n---\nx\n"),
                ("U/a.md", "# a\n"),
                ("U/literatur.bib", "@book{a, title = {A}}\n"),
                ("V/V.md", "x\n"),
                ("V/a.md", "# a\n"),
            ],
        );
        let vault = crate::vault::Vault::open(&dir).unwrap();
        let busy = Busy::default();
        let has = |d: &ExportDialog, key: &str| d.rects.iter().any(|r| r.0 == key);
        let mut h = H { ctx: egui::Context::default(), t: 0.0, last: DialogResult::Open };
        // the folder's dialog
        let mut d = folder_dialog(&vault, "T", &busy);
        h.frame(&mut d, vec![]);
        h.frame(&mut d, vec![]);
        assert!(has(&d, "book-warning:0") && has(&d, "book-warning:0:folder-note") && !has(&d, "book-warning:1"), "{:?}", d.rects.iter().map(|r| &r.0).collect::<Vec<_>>());
        h.click(&mut d, "book-warning:0:folder-note");
        assert_eq!(d.folder_note_asked.take(), Some(PathBuf::from("T").join(note)), "the window is told which note to mark");
        // the note's dialog says the same
        let mut n = ExportDialog::new(PathBuf::from("T").join(note), false, "n".into(), ExportOptions::for_note(), PathBuf::from("/tmp/n.pdf"));
        n.book_warnings = crate::pdf::book::warnings(&vault, std::path::Path::new("T"), Some(&PathBuf::from("T").join(note)));
        h.frame(&mut n, vec![]);
        h.frame(&mut n, vec![]);
        assert!(has(&n, "book-warning:0:folder-note"));
        // a bibliography without its file: a line that names the .bib files, no button
        let mut d = folder_dialog(&vault, "U", &busy);
        h.frame(&mut d, vec![]);
        h.frame(&mut d, vec![]);
        assert!(has(&d, "book-warning:0") && !has(&d, "book-warning:0:folder-note"));
        assert_eq!(d.book_warnings[0].text(), "The bibliography “refs.bib” is not a file of the vault. The .bib files here: literatur.bib.");
        // nothing to say: no line
        let mut d = folder_dialog(&vault, "V", &busy);
        h.frame(&mut d, vec![]);
        h.frame(&mut d, vec![]);
        assert!(d.book_warnings.is_empty() && !has(&d, "book-warning:0"));
    }

    // spec: BOOK-037, BOOK-038
    #[test]
    fn book_037_dragging_a_handle_and_alt_up_move_a_line_among_its_siblings_and_the_export_follows() {
        let dir = write_files(
            "dialog-order",
            &[("B/index.md", "x\n"), ("B/a.md", "# a\n"), ("B/b.md", "# b\n"), ("B/c.md", "# c\n"), ("B/Hidden.md", "---\nexport: false\n---\nh\n"), ("B/Sub/Sub.md", "x\n"), ("B/Sub/s1.md", "# s1\n"), ("B/Sub/s2.md", "# s2\n")],
        );
        let vault = crate::vault::Vault::open(&dir).unwrap();
        let busy = Busy::default();
        let mut d = folder_dialog(&vault, "B", &busy);
        let mut h = H { ctx: egui::Context::default(), t: 0.0, last: DialogResult::Open };
        h.frame(&mut d, vec![]);
        h.frame(&mut d, vec![]);
        h.click(&mut d, "order");
        let titles = |d: &ExportDialog| d.book.as_ref().unwrap().plan.as_ref().unwrap().lines().iter().map(|l| format!("{}{}", l.number.clone().unwrap_or_else(|| "-".into()), l.title)).collect::<Vec<_>>();
        let center = |d: &ExportDialog, key: &str| d.rects.iter().find(|r| r.0 == key).unwrap_or_else(|| panic!("no {key}")).1.center();
        assert_eq!(titles(&d), ["1a", "2b", "3c", "-Hidden", "4Sub", "4.1s1", "4.2s2"]);
        assert!(!d.book.as_ref().unwrap().order_changed() && !d.rects.iter().any(|r| r.0 == "order-save"), "nothing moved, nothing to save");
        // the handle of c dragged onto a
        let (from, to) = (center(&d, "order:2:grip"), center(&d, "order:0"));
        h.drag(&mut d, from, to);
        assert_eq!(titles(&d), ["1c", "2a", "3b", "-Hidden", "4Sub", "4.1s1", "4.2s2"], "the numbers follow at once");
        assert!(d.book.as_ref().unwrap().order_changed());
        let order = d.book.as_ref().unwrap().order.clone();
        assert_eq!(order.0[std::path::Path::new("B")], ["c", "a", "b", "Hidden", "Sub"]);
        // what the export reads is the plan of the folder with that order
        let plan = crate::pdf::book::plan_ordered(&vault, std::path::Path::new("B"), false, &order).unwrap();
        assert_eq!(&plan, d.book.as_ref().unwrap().plan.as_ref().unwrap());
        // a line is not moved into another folder: s1 dropped on a stays where it is
        let (from, to) = (center(&d, "order:5:grip"), center(&d, "order:1"));
        h.drag(&mut d, from, to);
        assert_eq!(titles(&d), ["1c", "2a", "3b", "-Hidden", "4Sub", "4.1s1", "4.2s2"]);
        // Alt+Up on the selected line: b moves above a; Alt+Down on Hidden (left out, greyed) moves it down
        h.click(&mut d, "order:2");
        h.key(&mut d, egui::Key::ArrowUp, Modifiers::ALT);
        assert_eq!(titles(&d), ["1c", "2b", "3a", "-Hidden", "4Sub", "4.1s1", "4.2s2"]);
        h.click(&mut d, "order:3");
        h.key(&mut d, egui::Key::ArrowDown, Modifiers::ALT);
        assert_eq!(titles(&d), ["1c", "2b", "3a", "4Sub", "4.1s1", "4.2s2", "-Hidden"], "its place is part of the order");
        // the top line cannot go further up
        h.click(&mut d, "order:0");
        h.key(&mut d, egui::Key::ArrowUp, Modifiers::ALT);
        assert_eq!(titles(&d)[0], "1c");
        // a part moves among its siblings, its chapters with it
        h.click(&mut d, "order:3");
        h.key(&mut d, egui::Key::ArrowUp, Modifiers::ALT);
        assert_eq!(titles(&d), ["1c", "2b", "3Sub", "3.1s1", "3.2s2", "4a", "-Hidden"]);
        // Save and Reset are there while the order differs; Save asks the window, Reset goes back
        assert!(d.rects.iter().any(|r| r.0 == "order-save"));
        h.click(&mut d, "order-save");
        assert!(d.book.as_ref().unwrap().save_order_asked);
        h.click(&mut d, "order-reset");
        assert_eq!(titles(&d), ["1a", "2b", "3c", "-Hidden", "4Sub", "4.1s1", "4.2s2"]);
        assert!(!d.book.as_ref().unwrap().order_changed() && !d.rects.iter().any(|r| r.0 == "order-save"));
    }

    // spec: JOB-005, JOB-010, JOB-017
    #[test]
    fn export_is_off_while_a_built_in_export_runs_in_this_dialog_or_another_and_the_dialog_says_it_works() {
        use crate::pdf::note_export::{NoteExport, What, Work};
        let busy = Busy::default();
        let opts = ExportOptions::for_note();
        let mut d = ExportDialog::new(PathBuf::from("x.md"), false, "X".into(), opts.clone(), PathBuf::from("/tmp/x.pdf")).with_busy(&busy);
        let mut h = H { ctx: egui::Context::default(), t: 0.0, last: DialogResult::Open };
        h.frame(&mut d, vec![]);
        h.frame(&mut d, vec![]);
        assert!(!d.note_working() && !d.rects.iter().any(|r| r.0 == "working"));
        // an export of a folder (or a dialog that was closed while its export stopped) holds the key
        let held = busy.begin(PDF_EXPORT, "Exporting “Handbook” to PDF…").unwrap();
        h.click(&mut d, "export");
        assert_eq!(h.last, DialogResult::Open, "Export is off beside another export (JOB-005)");
        drop(held);
        h.click(&mut d, "export");
        assert_eq!(h.last, DialogResult::Export);
        // this dialog's own export: the spinner and the line, Export off, Cancel still there
        let root = test_dir::TestDir::new("dialog-note-job");
        d.note = NoteExport::start(&busy, Work { root: root.to_path_buf(), rel: PathBuf::from("x.md"), name: "X".into(), opts, what: What::Note("x\n".into()) }, crate::one_state::Mark::now(&root).unwrap(), || {});
        assert!(d.note_working());
        h.last = DialogResult::Open;
        h.frame(&mut d, vec![]);
        assert!(d.rects.iter().any(|r| r.0 == "working"), "the dialog says that it works");
        h.click(&mut d, "export");
        assert_eq!(h.last, DialogResult::Open, "no second export beside the running one");
        h.click(&mut d, "cancel");
        assert_eq!(h.last, DialogResult::Cancel, "Cancel is there while it works");
        d.cancel_note();
        assert!(!d.note_working());
    }

    // spec: TYP-012
    #[test]
    fn typ_012_the_template_list_has_no_button_without_an_entry_and_an_install_runs_as_a_task_and_says_how_it_ended() {
        use crate::digest::sha256_hex;
        use crate::pdf::typst::packages::Store;
        use crate::pdf::typst::packages_tests::{fixture_archive, fixture_entry, Fake};
        use std::sync::Arc;
        let busy = Busy::default();
        let mut d = ExportDialog::new(PathBuf::from("x.md"), false, "X".into(), ExportOptions::for_note(), PathBuf::from("/tmp/x.pdf")).with_busy(&busy);
        d.engine = ExportEngine::Typst;
        // the three templates of Shale and the shipped entry; no install row for a template of Shale
        assert_eq!(d.typst_templates().map(|t| t.0).collect::<Vec<_>>(), ["thesis", "pub", "beamer", "modern-hsh-thesis"]);
        let mut h = H { ctx: egui::Context::default(), t: 0.0, last: DialogResult::Open };
        h.frame(&mut d, vec![]);
        assert!(!d.rects.iter().any(|r| r.0 == "typst-install"), "no button for a template of Shale");
        assert!(d.typst_entry().is_none());
        // the entry of the catalogue, not installed (the test's data folder is empty): the Install button; showing it downloads nothing
        d.typst_template = "modern-hsh-thesis";
        h.frame(&mut d, vec![]);
        assert!(d.typst_entry().is_some() && d.rects.iter().any(|r| r.0 == "typst-install"), "the button of a template that is not installed");
        assert!(d.typst_install.is_none() && busy.list().is_empty());
        let store_dir = test_dir::TestDir::new("dialog-typst-install");
        let store = Store::new(store_dir.path().join("packages"));
        let archive = fixture_archive();
        let entry: &'static _ = Box::leak(Box::new(fixture_entry(&sha256_hex(&archive))));
        let wait = |d: &mut ExportDialog| {
            let until = std::time::Instant::now() + test_dir::HANG_GUARD;
            while !d.typst_install_tick() {
                assert!(std::time::Instant::now() < until, "the install ends");
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };
        // a wrong archive: the install says why and nothing is installed
        assert!(d.start_install_of(entry, store.clone(), Arc::new(Fake::new(b"not it".to_vec())), || {}));
        assert!(!d.start_install_of(entry, store.clone(), Arc::new(Fake::new(archive.clone())), || {}), "one install at a time");
        assert_eq!(busy.list().len(), 1, "the install is a task of the registry until its end is taken in");
        wait(&mut d);
        let said = d.typst_install_note.clone().unwrap_or_default();
        assert!(said.contains("could not be installed") && said.contains("Fixture thesis"), "{said}");
        assert!(!store.installed(entry) && busy.list().is_empty());
        // the right one
        assert!(d.start_install_of(entry, store.clone(), Arc::new(Fake::new(archive.clone())), || {}));
        wait(&mut d);
        assert_eq!(d.typst_install_note.as_deref(), Some("“Fixture thesis” is installed."));
        assert!(store.installed(entry));
        assert!(!d.start_install_of(entry, store, Arc::new(Fake::new(archive)), || {}), "installed: nothing to do");
    }
}
